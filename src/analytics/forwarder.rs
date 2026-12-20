//! Optional bus adapter that forwards committed domain events as analytics.

use serde_json::{json, Map, Value};

use super::client::AnalyticsClient;
use super::event::{AnalyticsEvent, AnalyticsSource};
use super::filter::allowed;
use super::identity::{aggregate_id, aggregate_type, correlation_id, distinct_id, group_id};
use super::properties::is_reserved_property;
use super::redact::{redact_map, redact_value};
use super::time::rfc3339_utc;
use crate::bus::{Message, MessageKind, MessageRouter, SubscriptionPlan, TransportError};
use crate::domain_event::DomainEventOccurrence;
use crate::microsvc::Session;
use std::time::{Duration, UNIX_EPOCH};

/// Declarative mapping from a domain event name to an analytics event.
#[derive(Debug, Clone)]
pub struct EventMapping {
    /// Domain event name on the bus, for example `todo.created`.
    pub event: String,
    /// Analytics event name. Defaults to the domain event name.
    pub analytics_event: Option<String>,
    /// Payload field used as `distinct_id` when the session has no user.
    pub distinct_id_field: Option<String>,
    /// Payload field used as `group_id` / `org_id` when the session has no org.
    pub group_id_field: Option<String>,
    /// Payload fields copied into properties after redaction.
    ///
    /// An empty list copies [`super::AnalyticsConfig::custom_property_allowlist`]
    /// when that allowlist is set, and copies no custom fields otherwise.
    /// When the allowlist is set, only keys present in both lists are copied.
    pub properties: Vec<String>,
}

impl EventMapping {
    /// Map `event` onto an analytics event of the same name.
    pub fn new(event: impl Into<String>) -> Self {
        Self {
            event: event.into(),
            analytics_event: None,
            distinct_id_field: None,
            group_id_field: None,
            properties: Vec::new(),
        }
    }

    /// Override the analytics event name.
    pub fn named(mut self, analytics_event: impl Into<String>) -> Self {
        self.analytics_event = Some(analytics_event.into());
        self
    }

    /// Read `distinct_id` from this payload field when the session is anonymous.
    pub fn distinct_id_from(mut self, field: impl Into<String>) -> Self {
        self.distinct_id_field = Some(field.into());
        self
    }

    /// Read group / org id from this payload field when the session has none.
    pub fn group_id_from(mut self, field: impl Into<String>) -> Self {
        self.group_id_field = Some(field.into());
        self
    }

    /// Copy these payload fields into analytics properties.
    ///
    /// When [`super::AnalyticsConfig::custom_property_allowlist`] is set, a
    /// mapped key is copied only if it is also on that allowlist.
    pub fn properties(mut self, fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.properties = fields.into_iter().map(Into::into).collect();
        self
    }
}

/// Forwarder construction failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwarderConfigError {
    message: String,
}

impl ForwarderConfigError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ForwarderConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ForwarderConfigError {}

/// [`MessageRouter`] that turns subscribed domain events into analytics events.
///
/// `bus.subscribe(forwarder, ...)` delivers each matching event. Dispatch
/// always returns `Ok`: analytics must not nack or retry a committed event.
/// A full queue drops the analytics copy and leaves the bus delivery acked.
///
/// Brokers subscribe by concrete event name. Pass one [`EventMapping`] per
/// event (for example from [`crate::microsvc::Service::event_names`]). Prefix
/// filters on [`super::AnalyticsConfig`] still apply at dispatch.
#[derive(Clone)]
pub struct AnalyticsBusForwarder {
    client: AnalyticsClient,
    mappings: Vec<EventMapping>,
}

impl AnalyticsBusForwarder {
    /// Forward events listed in `mappings`.
    ///
    /// # Panics
    /// When [`Self::try_new`] would fail.
    pub fn new(client: AnalyticsClient, mappings: Vec<EventMapping>) -> Self {
        Self::try_new(client, mappings).unwrap_or_else(|error| panic!("{error}"))
    }

    /// Forward events listed in `mappings`.
    ///
    /// `mappings` must name at least one concrete event. Brokers such as
    /// RabbitMQ skip subscribe when [`MessageRouter::subscription_plan`] lists
    /// no events, so an empty mapping list would collect nothing.
    pub fn try_new(
        client: AnalyticsClient,
        mappings: Vec<EventMapping>,
    ) -> Result<Self, ForwarderConfigError> {
        if mappings.is_empty() {
            return Err(ForwarderConfigError::new(
                "AnalyticsBusForwarder requires at least one event mapping so the bus can subscribe",
            ));
        }
        for mapping in &mappings {
            if mapping.event.trim().is_empty() {
                return Err(ForwarderConfigError::new(
                    "AnalyticsBusForwarder mapping event name must not be empty",
                ));
            }
            if mapping.event.contains('*')
                || mapping.event.contains('#')
                || mapping.event.contains('>')
            {
                return Err(ForwarderConfigError::new(format!(
                    "AnalyticsBusForwarder mapping `{}` must be a concrete event name; put prefix filters on AnalyticsConfig::include_events",
                    mapping.event
                )));
            }
        }
        Ok(Self { client, mappings })
    }

    /// One mapping per concrete event name, with no extra field mapping.
    pub fn for_events(
        client: AnalyticsClient,
        events: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, ForwarderConfigError> {
        Self::try_new(client, events.into_iter().map(EventMapping::new).collect())
    }

    /// Client this forwarder records onto.
    pub fn client(&self) -> &AnalyticsClient {
        &self.client
    }

    fn mapping_for(&self, name: &str) -> Option<&EventMapping> {
        self.mappings.iter().find(|mapping| mapping.event == name)
    }

    fn accepts(&self, name: &str) -> bool {
        let config = self.client.config();
        if !allowed(
            name,
            config.include_events.as_deref(),
            &config.exclude_events,
        ) {
            return false;
        }
        self.mappings.is_empty() || self.mapping_for(name).is_some()
    }
}

impl MessageRouter for AnalyticsBusForwarder {
    fn consumer_group(&self) -> Option<&str> {
        Some("distributed-analytics")
    }

    fn handles(&self, kind: MessageKind, name: &str) -> bool {
        kind == MessageKind::Event && self.accepts(name)
    }

    fn subscription_plan(&self) -> SubscriptionPlan {
        let events = self
            .mappings
            .iter()
            .map(|mapping| mapping.event.clone())
            .filter(|name| {
                allowed(
                    name,
                    self.client.config().include_events.as_deref(),
                    &self.client.config().exclude_events,
                )
            })
            .collect();
        SubscriptionPlan {
            commands: Vec::new(),
            events,
        }
    }

    async fn dispatch(&self, message: &Message) -> Result<(), TransportError> {
        if message.kind != MessageKind::Event || !self.accepts(message.name()) {
            return Ok(());
        }
        if let Some(event) =
            event_from_message(&self.client, self.mapping_for(message.name()), message)
        {
            self.client.record(event);
        }
        Ok(())
    }
}

fn event_from_message(
    client: &AnalyticsClient,
    mapping: Option<&EventMapping>,
    message: &Message,
) -> Option<AnalyticsEvent> {
    let config = client.config();
    let decoded = decode_event_payload(message)?;
    let payload = &decoded.body;
    let session = session_from_message(message);
    let mut distinct = distinct_id(&session, config);
    if distinct == "anonymous" {
        if let Some(field) = mapping.and_then(|mapping| mapping.distinct_id_field.as_deref()) {
            if let Some(value) = payload.get(field).and_then(Value::as_str) {
                if !value.is_empty() {
                    distinct = value.to_string();
                }
            }
        }
    }
    let mut group = group_id(&session, config);
    if group.is_none() {
        if let Some(field) = mapping.and_then(|mapping| mapping.group_id_field.as_deref()) {
            if let Some(value) = payload.get(field).and_then(Value::as_str) {
                if !value.is_empty() {
                    group = Some(value.to_string());
                }
            }
        }
    }
    let event_name = mapping
        .and_then(|mapping| mapping.analytics_event.clone())
        .unwrap_or_else(|| message.name().to_string());

    let mut properties = Map::new();
    let aggregate = if decoded.aggregate_type.is_empty() {
        aggregate_type(message.name()).to_string()
    } else {
        decoded.aggregate_type.clone()
    };
    properties.insert("aggregate_type".into(), json!(aggregate));
    if let Some(id) = decoded
        .aggregate_id
        .clone()
        .or_else(|| aggregate_id(message.name(), payload))
    {
        properties.insert("aggregate_id".into(), json!(id));
    }
    properties.insert("outcome".into(), json!("ok"));
    properties.insert(
        "source".into(),
        json!(AnalyticsSource::DomainEvent.as_str()),
    );
    properties.insert("domain_event".into(), json!(message.name()));
    if let Some(id) = message.id() {
        properties.insert("message_id".into(), json!(id));
    }
    if let Some(id) = decoded.occurrence_id.as_deref() {
        properties.insert("occurrence_id".into(), json!(id));
        properties.insert("idempotency_key".into(), json!(id));
    } else if let Some(id) = message.id() {
        properties.insert("idempotency_key".into(), json!(id));
    }
    if let Some(correlation) = correlation_id(&session)
        .or_else(|| decoded.correlation_id.clone())
        .or_else(|| {
            message
                .metadata(crate::trace_context::CORRELATION_ID)
                .map(str::to_string)
        })
    {
        properties.insert("correlation_id".into(), json!(correlation));
    }
    for key in custom_property_keys(mapping, config) {
        insert_custom_property(&mut properties, key, payload.get(key), &config.redact_keys);
    }
    if config.capture_payload {
        properties.insert("payload".into(), redact_value(payload, &config.redact_keys));
    }
    let properties = redact_map(&properties, &config.redact_keys);

    Some(AnalyticsEvent {
        event_name,
        distinct_id: distinct,
        group_id: group.clone(),
        org_id: group,
        timestamp: decoded
            .timestamp
            .unwrap_or_else(|| rfc3339_utc(crate::time::now())),
        properties,
        source: AnalyticsSource::DomainEvent,
    })
}

struct DecodedEventPayload {
    body: Value,
    occurrence_id: Option<String>,
    aggregate_type: String,
    aggregate_id: Option<String>,
    correlation_id: Option<String>,
    timestamp: Option<String>,
}

/// Decode a canonical [`DomainEventOccurrence`] when the bus payload is one.
/// A payload that looks like an occurrence but fails validation is dropped
/// rather than forwarded as opaque bytes. Any other JSON is a raw integration
/// event.
fn decode_event_payload(message: &Message) -> Option<DecodedEventPayload> {
    match DomainEventOccurrence::from_canonical_bytes(message.payload()) {
        Ok(occurrence) => {
            let body =
                serde_json::from_slice::<Value>(occurrence.body_bytes()).unwrap_or(Value::Null);
            let aggregate_id = {
                let id = occurrence.aggregate_id();
                if id.is_empty() {
                    None
                } else {
                    Some(id.to_string())
                }
            };
            Some(DecodedEventPayload {
                body,
                occurrence_id: Some(occurrence.id().to_string()),
                aggregate_type: occurrence.aggregate_type().to_string(),
                aggregate_id,
                correlation_id: occurrence
                    .meta(crate::trace_context::CORRELATION_ID)
                    .map(str::to_string),
                timestamp: Some(rfc3339_utc(
                    UNIX_EPOCH + Duration::from_millis(occurrence.occurred_at_unix_ms()),
                )),
            })
        }
        Err(_) if looks_like_occurrence(message.payload()) => {
            tracing::warn!(
                target: "distributed.analytics",
                event = message.name(),
                "dropping analytics copy of an invalid domain-event occurrence"
            );
            None
        }
        Err(_) => Some(DecodedEventPayload {
            body: serde_json::from_slice::<Value>(message.payload()).unwrap_or(Value::Null),
            occurrence_id: None,
            aggregate_type: String::new(),
            aggregate_id: None,
            correlation_id: None,
            timestamp: None,
        }),
    }
}

fn looks_like_occurrence(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|value| value.get("occurrence_version").cloned())
        .is_some()
}

/// Custom payload keys copied for one forwarded event.
///
/// A mapping with requested properties starts from that list. A mapping with
/// no requested properties, or no mapping, starts from the client allowlist.
/// When the allowlist is set, the result is the intersection of those keys.
fn custom_property_keys<'a>(
    mapping: Option<&'a EventMapping>,
    config: &'a super::AnalyticsConfig,
) -> Vec<&'a str> {
    let requested: Vec<&str> = match mapping {
        Some(mapping) if !mapping.properties.is_empty() => {
            mapping.properties.iter().map(String::as_str).collect()
        }
        _ => config
            .custom_property_allowlist
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(String::as_str)
            .collect(),
    };
    match config.custom_property_allowlist.as_deref() {
        Some(allow) => requested
            .into_iter()
            .filter(|key| allow.iter().any(|allowed| allowed == key))
            .collect(),
        None => requested,
    }
}

fn insert_custom_property(
    properties: &mut Map<String, Value>,
    key: &str,
    value: Option<&Value>,
    redact_keys: &[String],
) {
    if is_reserved_property(key) {
        return;
    }
    if let Some(value) = value {
        properties.insert(key.to_string(), redact_value(value, redact_keys));
    }
}

fn session_from_message(message: &Message) -> Session {
    let vars = message
        .metadata
        .iter()
        .map(|(key, value)| (key.to_ascii_lowercase(), value.clone()))
        .collect();
    Session::from_map(vars)
}
