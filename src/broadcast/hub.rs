//! In-process fan-out hub: subscribe, publish, event-bus ingest, history.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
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
/// Default cap on retained channels, including idle channels kept for replay.
pub const DEFAULT_MAX_CHANNELS: usize = 4096;
/// Default cap on channels one connection may subscribe to at once.
pub const DEFAULT_MAX_SUBSCRIPTIONS: usize = 32;

/// What a reconnect cursor can still recover from hub history.
#[derive(Debug, Clone)]
pub enum HistoryReplay {
    /// No cursor: start from live events only.
    Live,
    /// Cursor is still in retained history; these events follow it.
    CatchUp(Vec<Arc<BroadcastMessage>>),
    /// Cursor is older than retained history or unknown. Refresh read models.
    Expired {
        /// The cursor the client presented.
        last_event_id: String,
    },
}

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
    max_channels: usize,
    max_subscriptions: usize,
    consumer_group: String,
    routes: Vec<EventRoute>,
    channels: Mutex<HashMap<String, ChannelState>>,
    next_seq: AtomicU64,
}

struct ChannelState {
    tx: broadcast::Sender<Arc<BroadcastMessage>>,
    history: VecDeque<Arc<BroadcastMessage>>,
    members: HashMap<String, PresenceMember>,
    subscribers: usize,
    idle_seq: u64,
    seen_occurrences: HashSet<String>,
    seen_order: VecDeque<String>,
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
    max_channels: usize,
    max_subscriptions: usize,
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
            max_channels: DEFAULT_MAX_CHANNELS,
            max_subscriptions: DEFAULT_MAX_SUBSCRIPTIONS,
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
        self.ensure_channel(&mut channels, parsed.as_str())?;
        let state = channels
            .get_mut(parsed.as_str())
            .expect("channel inserted above");
        let rx = state.tx.subscribe();
        state.subscribers = state.subscribers.saturating_add(1);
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

    /// Drop one subscriber of `channel`. Presence channels emit `presence.leave`.
    pub fn unsubscribe(&self, channel: &str, connection_id: &str) {
        let Ok(parsed) = ChannelName::parse(channel) else {
            return;
        };
        let mut channels = lock(&self.channels);
        let Some(state) = channels.get_mut(parsed.as_str()) else {
            return;
        };
        state.subscribers = state.subscribers.saturating_sub(1);
        let leave = if parsed.kind() == ChannelKind::Presence {
            state.members.remove(connection_id)
        } else {
            None
        };
        let idle = state.subscribers == 0 && state.members.is_empty();
        if idle {
            state.idle_seq = next_idle_seq();
        }
        let drop_now = idle && self.history_limit == 0;
        drop(channels);
        if let Some(member) = leave {
            self.publish_presence(parsed.as_str(), "presence.leave", &member);
        }
        if drop_now {
            self.evict_if_idle(parsed.as_str());
        }
    }

    /// Run `f` while publication is excluded.
    ///
    /// SSE uses this to take one consistent cut of every subscribed channel
    /// queue. The closure must not write to the network.
    pub(crate) fn with_publish_lock<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = lock(&self.channels);
        f()
    }

    /// Number of retained channels, including idle channels kept for replay.
    pub fn channel_count(&self) -> usize {
        lock(&self.channels).len()
    }

    /// Per-connection subscription cap.
    pub fn max_subscriptions(&self) -> usize {
        self.max_subscriptions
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
        self.publish_parsed(parsed.as_str(), event.into(), payload)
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
        let Some(last_seq) = state
            .history
            .iter()
            .find(|message| message.id == last)
            .map(|message| message.seq)
        else {
            return Vec::new();
        };
        state
            .history
            .iter()
            .filter(|message| message.seq > last_seq)
            .cloned()
            .collect()
    }

    /// Replay decision for a reconnect cursor.
    ///
    /// Broadcast history is a short catch-up buffer, not the system of
    /// record. [`HistoryReplay::Expired`] means the cursor is gone: the
    /// client must refresh from authorized read models, then continue live.
    pub fn replay_channels(
        &self,
        channels: &[String],
        last_event_id: Option<&str>,
    ) -> HistoryReplay {
        let Some(last) = last_event_id.filter(|id| !id.is_empty()) else {
            return HistoryReplay::Live;
        };
        let events = self.history_after_channels(channels, Some(last));
        let found = {
            let states = lock(&self.channels);
            channels.iter().any(|channel| {
                states
                    .get(channel)
                    .is_some_and(|state| state.history.iter().any(|message| message.id == last))
            })
        };
        if found {
            HistoryReplay::CatchUp(events)
        } else {
            HistoryReplay::Expired {
                last_event_id: last.to_string(),
            }
        }
    }

    /// Replay buffered events after `last_event_id` across every listed channel.
    ///
    /// SSE delivers one `Last-Event-ID` for the whole stream. Sequences are
    /// assigned under the history lock, so a channel that never saw that id
    /// still replays its own events with a greater sequence. An id that is
    /// not in any listed channel's history yields an empty replay.
    pub fn history_after_channels(
        &self,
        channels: &[String],
        last_event_id: Option<&str>,
    ) -> Vec<Arc<BroadcastMessage>> {
        let Some(last) = last_event_id.filter(|id| !id.is_empty()) else {
            return Vec::new();
        };
        let states = lock(&self.channels);
        let Some(last_seq) = channels.iter().find_map(|channel| {
            states.get(channel).and_then(|state| {
                state
                    .history
                    .iter()
                    .find(|message| message.id == last)
                    .map(|message| message.seq)
            })
        }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for channel in channels {
            let Some(state) = states.get(channel) else {
                continue;
            };
            for message in &state.history {
                if message.seq > last_seq {
                    out.push(Arc::clone(message));
                }
            }
        }
        out.sort_by_key(|message| message.seq);
        out
    }

    /// Map a bus event onto matching channels and publish locally.
    ///
    /// A canonical [`DomainEventOccurrence`] is decoded first: routes
    /// interpolate against its typed body, and the occurrence id is kept so a
    /// broker retry is not a second client-visible event. Payloads that are
    /// not occurrences are treated as raw integration events.
    ///
    /// Literal routes always fire. Template routes fire when every `{field}`
    /// is present on a JSON object payload. A non-JSON payload still fires
    /// literal routes, with the raw bytes wrapped as a JSON string.
    pub fn ingest(&self, message: &Message) {
        if message.kind != MessageKind::Event {
            return;
        }
        let decoded = decode_bus_event(message);
        for route in self
            .routes
            .iter()
            .filter(|route| route.event == decoded.event)
        {
            let Some(channel) = interpolate_channel(&route.channel, &decoded.payload) else {
                continue;
            };
            if ChannelName::parse(&channel).is_err() {
                continue;
            }
            let _ = self.publish_with_identity(
                &channel,
                decoded.event.clone(),
                decoded.payload.clone(),
                decoded.occurrence_id.clone(),
                decoded.timestamp.clone(),
            );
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
    ) -> Result<Arc<BroadcastMessage>, BroadcastError> {
        self.publish_with_identity(
            channel,
            event,
            payload,
            None,
            rfc3339_utc(crate::time::now()),
        )
    }

    fn publish_with_identity(
        &self,
        channel: &str,
        event: String,
        payload: Value,
        occurrence_id: Option<String>,
        timestamp: String,
    ) -> Result<Arc<BroadcastMessage>, BroadcastError> {
        let mut channels = lock(&self.channels);
        self.ensure_channel(&mut channels, channel)?;
        let state = channels.get_mut(channel).expect("channel inserted above");
        if let Some(occurrence_id) = occurrence_id.as_deref() {
            let cap = self.history_limit.max(self.capacity).max(1) * 4;
            if state.seen_occurrences.contains(occurrence_id) {
                return Ok(Arc::new(BroadcastMessage {
                    channel: channel.to_string(),
                    event,
                    payload,
                    id: String::new(),
                    seq: 0,
                    occurrence_id: Some(occurrence_id.to_string()),
                    timestamp,
                }));
            }
            state.remember_occurrence(occurrence_id, cap);
        }
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let message = Arc::new(BroadcastMessage {
            channel: channel.to_string(),
            event,
            payload,
            id: seq.to_string(),
            seq,
            occurrence_id,
            timestamp,
        });
        state.history.push_back(Arc::clone(&message));
        while state.history.len() > self.history_limit {
            state.history.pop_front();
        }
        let _ = state.tx.send(Arc::clone(&message));
        if state.subscribers == 0 && state.members.is_empty() {
            state.idle_seq = next_idle_seq();
        }
        Ok(message)
    }

    /// A fresh receiver for a channel this connection already holds.
    fn attach(
        &self,
        channel: &str,
    ) -> Result<broadcast::Receiver<Arc<BroadcastMessage>>, BroadcastError> {
        let channels = lock(&self.channels);
        let state = channels
            .get(channel)
            .ok_or_else(|| BroadcastError::UnknownChannel(channel.to_string()))?;
        Ok(state.tx.subscribe())
    }

    fn ensure_channel(
        &self,
        channels: &mut HashMap<String, ChannelState>,
        channel: &str,
    ) -> Result<(), BroadcastError> {
        if channels.contains_key(channel) {
            return Ok(());
        }
        self.evict_idle_locked(channels);
        if channels.len() >= self.max_channels {
            return Err(BroadcastError::TooManyChannels);
        }
        channels.insert(channel.to_string(), ChannelState::new(self.capacity));
        Ok(())
    }

    fn evict_if_idle(&self, channel: &str) {
        let mut channels = lock(&self.channels);
        let idle = channels
            .get(channel)
            .is_some_and(|state| state.subscribers == 0 && state.members.is_empty());
        if idle {
            channels.remove(channel);
        }
    }

    fn evict_idle_locked(&self, channels: &mut HashMap<String, ChannelState>) {
        while channels.len() >= self.max_channels {
            let oldest = channels
                .iter()
                .filter(|(_, state)| state.subscribers == 0 && state.members.is_empty())
                .min_by_key(|(_, state)| state.idle_seq)
                .map(|(name, _)| name.clone());
            let Some(name) = oldest else {
                break;
            };
            channels.remove(&name);
        }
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
            subscribers: 0,
            idle_seq: 0,
            seen_occurrences: HashSet::new(),
            seen_order: VecDeque::new(),
        }
    }

    /// Record `occurrence_id` if it is new. Evicts the oldest id once `cap`
    /// is exceeded so a broker retry inside the window is still dropped.
    fn remember_occurrence(&mut self, occurrence_id: &str, cap: usize) -> bool {
        if !self.seen_occurrences.insert(occurrence_id.to_string()) {
            return false;
        }
        self.seen_order.push_back(occurrence_id.to_string());
        while self.seen_order.len() > cap {
            if let Some(oldest) = self.seen_order.pop_front() {
                self.seen_occurrences.remove(&oldest);
            }
        }
        true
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

    /// Cap on retained channels. Values below 1 become 1.
    pub fn max_channels(mut self, max_channels: usize) -> Self {
        self.max_channels = max_channels.max(1);
        self
    }

    /// Cap on channels one connection may hold. Values below 1 become 1.
    pub fn max_subscriptions(mut self, max_subscriptions: usize) -> Self {
        self.max_subscriptions = max_subscriptions.max(1);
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
            max_channels: self.max_channels,
            max_subscriptions: self.max_subscriptions,
            consumer_group: self.consumer_group,
            routes: self.routes,
            channels: Mutex::new(HashMap::new()),
            next_seq: AtomicU64::new(1),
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
        if self.channels.contains(channel) {
            return self.hub.attach(channel);
        }
        if self.channels.len() >= self.hub.max_subscriptions() {
            return Err(BroadcastError::TooManySubscriptions);
        }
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

struct DecodedBusEvent {
    event: String,
    payload: Value,
    occurrence_id: Option<String>,
    timestamp: String,
}

fn decode_bus_event(message: &Message) -> DecodedBusEvent {
    if let Ok(occurrence) =
        crate::domain_event::DomainEventOccurrence::from_canonical_bytes(&message.payload)
    {
        let payload = decode_payload(occurrence.body_bytes());
        let timestamp = rfc3339_utc(
            std::time::UNIX_EPOCH
                + std::time::Duration::from_millis(occurrence.occurred_at_unix_ms()),
        );
        return DecodedBusEvent {
            event: occurrence.descriptor().name.to_string(),
            payload,
            occurrence_id: Some(occurrence.id().to_string()),
            timestamp,
        };
    }
    DecodedBusEvent {
        event: message.name.clone(),
        payload: decode_payload(&message.payload),
        occurrence_id: message.id.clone(),
        timestamp: rfc3339_utc(crate::time::now()),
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

fn next_idle_seq() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}
