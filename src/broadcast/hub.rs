//! In-process fan-out hub: subscribe, publish, event-bus ingest, history.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::bus::{Message, MessageKind, MessageRouter, SubscriptionPlan, TransportError};
use crate::microsvc::Session;

use super::authorizer::{ChannelAuthorizer, DefaultChannelAuthorizer};
use super::channel::{interpolate_channel, ChannelKind, ChannelName};
use super::error::BroadcastError;
use super::protocol::{rfc3339_utc, BroadcastMessage};

/// Default per-channel broadcast buffer. A receiver that falls this far
/// behind observes [`broadcast::error::RecvError::Lagged`].
pub const DEFAULT_CHANNEL_CAPACITY: usize = 64;
/// Default number of recent events kept per channel for `Last-Event-ID`.
pub const DEFAULT_HISTORY: usize = 128;

/// One event-to-channel routing rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRoute {
    /// Bus event name this rule matches.
    pub event: String,
    /// Channel name, or a template with `{field}` placeholders filled from
    /// the event payload (`user:{owner_id}`).
    pub channel: String,
}

/// Fan-out hub: local subscribers, channel history, and bus ingest.
pub struct BroadcastHub {
    authorizer: Arc<dyn ChannelAuthorizer>,
    capacity: usize,
    history_limit: usize,
    consumer_group: String,
    routes: Vec<EventRoute>,
    channels: Mutex<HashMap<String, ChannelState>>,
}

struct ChannelState {
    tx: broadcast::Sender<Arc<BroadcastMessage>>,
    history: VecDeque<Arc<BroadcastMessage>>,
    members: HashMap<String, PresenceMember>,
}

/// Who is currently on a presence channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceMember {
    /// Connection that joined.
    pub connection_id: String,
    /// [`Session::user_id`] at join, if any.
    pub user_id: Option<String>,
}

/// Builder for [`BroadcastHub`].
pub struct BroadcastHubBuilder {
    authorizer: Arc<dyn ChannelAuthorizer>,
    capacity: usize,
    history_limit: usize,
    consumer_group: String,
    routes: Vec<EventRoute>,
}

impl BroadcastHub {
    /// A hub with the default authorizer, capacity, and history, and no routes.
    pub fn new() -> Self {
        Self::builder().build()
    }

    /// Start a builder.
    pub fn builder() -> BroadcastHubBuilder {
        BroadcastHubBuilder {
            authorizer: Arc::new(DefaultChannelAuthorizer),
            capacity: DEFAULT_CHANNEL_CAPACITY,
            history_limit: DEFAULT_HISTORY,
            consumer_group: format!("broadcast-{}", Uuid::now_v7()),
            routes: Vec::new(),
        }
    }

    /// Authorize `session` for `channel` without subscribing.
    pub fn authorize(
        &self,
        session: &Session,
        channel: &str,
    ) -> Result<ChannelName, BroadcastError> {
        let parsed = ChannelName::parse(channel)?;
        self.authorizer.authorize(session, parsed.as_str())?;
        Ok(parsed)
    }

    /// Subscribe `session` to `channel`. Presence channels record `connection_id`.
    pub fn subscribe(
        &self,
        session: &Session,
        channel: &str,
        connection_id: &str,
    ) -> Result<broadcast::Receiver<Arc<BroadcastMessage>>, BroadcastError> {
        let parsed = self.authorize(session, channel)?;
        let mut channels = lock(&self.channels);
        let state = channels
            .entry(parsed.as_str().to_string())
            .or_insert_with(|| ChannelState::new(self.capacity));
        let rx = state.tx.subscribe();
        if parsed.kind() == ChannelKind::Presence {
            let member = PresenceMember {
                connection_id: connection_id.to_string(),
                user_id: session.user_id().map(str::to_string),
            };
            let inserted = state
                .members
                .insert(connection_id.to_string(), member.clone())
                .is_none();
            if inserted {
                drop(channels);
                self.publish_presence(parsed.as_str(), "presence.join", &member);
            }
        }
        Ok(rx)
    }

    /// Drop `connection_id` from `channel`. Presence channels emit `presence.leave`.
    pub fn unsubscribe(&self, channel: &str, connection_id: &str) {
        let Ok(parsed) = ChannelName::parse(channel) else {
            return;
        };
        let mut channels = lock(&self.channels);
        let Some(state) = channels.get_mut(parsed.as_str()) else {
            return;
        };
        if parsed.kind() != ChannelKind::Presence {
            return;
        }
        let Some(member) = state.members.remove(connection_id) else {
            return;
        };
        drop(channels);
        self.publish_presence(parsed.as_str(), "presence.leave", &member);
    }

    /// Current members of a presence channel.
    pub fn presence_members(&self, channel: &str) -> Vec<PresenceMember> {
        let channels = lock(&self.channels);
        channels
            .get(channel)
            .map(|state| state.members.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Publish `event` with `payload` on `channel`. Creates the channel if needed.
    pub fn publish(
        &self,
        channel: &str,
        event: impl Into<String>,
        payload: Value,
    ) -> Result<Arc<BroadcastMessage>, BroadcastError> {
        let parsed = ChannelName::parse(channel)?;
        Ok(self.publish_parsed(parsed.as_str(), event.into(), payload))
    }

    /// Events on `channel` after `last_event_id`. Unknown ids yield an empty replay
    /// so a reconnect does not dump the whole buffer.
    pub fn history_after(
        &self,
        channel: &str,
        last_event_id: Option<&str>,
    ) -> Vec<Arc<BroadcastMessage>> {
        let Some(last) = last_event_id.filter(|id| !id.is_empty()) else {
            return Vec::new();
        };
        let channels = lock(&self.channels);
        let Some(state) = channels.get(channel) else {
            return Vec::new();
        };
        let mut seen = false;
        let mut out = Vec::new();
        for message in &state.history {
            if seen {
                out.push(Arc::clone(message));
            } else if message.id == last {
                seen = true;
            }
        }
        out
    }

    /// Map a bus event onto matching channels and publish locally.
    ///
    /// Literal routes always fire. Template routes fire when every `{field}`
    /// is present on a JSON object payload. A non-JSON payload still fires
    /// literal routes, with the raw bytes wrapped as a JSON string.
    pub fn ingest(&self, message: &Message) {
        if message.kind != MessageKind::Event {
            return;
        }
        let payload = decode_payload(&message.payload);
        for route in self
            .routes
            .iter()
            .filter(|route| route.event == message.name)
        {
            let Some(channel) = interpolate_channel(&route.channel, &payload) else {
                continue;
            };
            if ChannelName::parse(&channel).is_err() {
                continue;
            }
            let _ = self.publish(&channel, message.name.clone(), payload.clone());
        }
    }

    /// Event names this hub consumes from the bus.
    pub fn routed_events(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .routes
            .iter()
            .map(|route| route.event.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    fn publish_parsed(
        &self,
        channel: &str,
        event: String,
        payload: Value,
    ) -> Arc<BroadcastMessage> {
        let message = Arc::new(BroadcastMessage {
            channel: channel.to_string(),
            event,
            payload,
            id: Uuid::now_v7().to_string(),
            timestamp: rfc3339_utc(crate::time::now()),
        });
        let mut channels = lock(&self.channels);
        let state = channels
            .entry(channel.to_string())
            .or_insert_with(|| ChannelState::new(self.capacity));
        state.history.push_back(Arc::clone(&message));
        while state.history.len() > self.history_limit {
            state.history.pop_front();
        }
        let _ = state.tx.send(Arc::clone(&message));
        message
    }

    fn publish_presence(&self, channel: &str, event: &str, member: &PresenceMember) {
        let payload = json!({
            "connection_id": member.connection_id,
            "user_id": member.user_id,
        });
        let _ = self.publish(channel, event, payload);
    }
}

impl Default for BroadcastHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ChannelState {
    fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self {
            tx,
            history: VecDeque::new(),
            members: HashMap::new(),
        }
    }
}

impl BroadcastHubBuilder {
    /// Replace the default authorizer.
    pub fn authorizer(mut self, authorizer: impl ChannelAuthorizer + 'static) -> Self {
        self.authorizer = Arc::new(authorizer);
        self
    }

    /// Per-channel broadcast buffer. Values below 1 become 1.
    pub fn capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity.max(1);
        self
    }

    /// Recent events kept per channel for `Last-Event-ID`.
    pub fn history(mut self, history: usize) -> Self {
        self.history_limit = history;
        self
    }

    /// Durable consumer group used when this hub is a [`MessageRouter`].
    /// Each process that fans out to its own sockets needs its own group.
    pub fn consumer_group(mut self, group: impl Into<String>) -> Self {
        self.consumer_group = group.into();
        self
    }

    /// Route bus event `event` onto `channel` (literal or `{field}` template).
    pub fn route(mut self, event: impl Into<String>, channel: impl Into<String>) -> Self {
        self.routes.push(EventRoute {
            event: event.into(),
            channel: channel.into(),
        });
        self
    }

    /// Finish the hub.
    pub fn build(self) -> BroadcastHub {
        BroadcastHub {
            authorizer: self.authorizer,
            capacity: self.capacity,
            history_limit: self.history_limit,
            consumer_group: self.consumer_group,
            routes: self.routes,
            channels: Mutex::new(HashMap::new()),
        }
    }
}

impl MessageRouter for BroadcastHub {
    fn consumer_group(&self) -> Option<&str> {
        Some(&self.consumer_group)
    }

    fn handles(&self, kind: MessageKind, name: &str) -> bool {
        kind == MessageKind::Event && self.routes.iter().any(|route| route.event == name)
    }

    fn subscription_plan(&self) -> SubscriptionPlan {
        SubscriptionPlan {
            commands: Vec::new(),
            events: self.routed_events(),
        }
    }

    fn dispatch(
        &self,
        message: &Message,
    ) -> impl Future<Output = Result<(), TransportError>> + Send {
        let message = message.clone();
        async move {
            self.ingest(&message);
            Ok(())
        }
    }
}

/// Connection-scoped set of subscribed channels, used by the transports.
pub struct ConnectionSubscriptions {
    hub: Arc<BroadcastHub>,
    connection_id: String,
    channels: HashSet<String>,
}

impl ConnectionSubscriptions {
    /// Track subscriptions for one connection.
    pub fn new(hub: Arc<BroadcastHub>) -> Self {
        Self {
            hub,
            connection_id: Uuid::now_v7().to_string(),
            channels: HashSet::new(),
        }
    }

    /// This connection's id (presence membership key).
    pub fn connection_id(&self) -> &str {
        &self.connection_id
    }

    /// Subscribe and remember the channel.
    pub fn subscribe(
        &mut self,
        session: &Session,
        channel: &str,
    ) -> Result<broadcast::Receiver<Arc<BroadcastMessage>>, BroadcastError> {
        let rx = self.hub.subscribe(session, channel, &self.connection_id)?;
        self.channels.insert(channel.to_string());
        Ok(rx)
    }

    /// Unsubscribe one channel.
    pub fn unsubscribe(&mut self, channel: &str) {
        if self.channels.remove(channel) {
            self.hub.unsubscribe(channel, &self.connection_id);
        }
    }

    /// Channels currently held.
    pub fn channels(&self) -> impl Iterator<Item = &str> {
        self.channels.iter().map(String::as_str)
    }
}

impl Drop for ConnectionSubscriptions {
    fn drop(&mut self) {
        for channel in self.channels.drain() {
            self.hub.unsubscribe(&channel, &self.connection_id);
        }
    }
}

fn decode_payload(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
