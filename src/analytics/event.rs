//! The product-analytics event recorded for a command or a domain event.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Where an [`AnalyticsEvent`] was captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalyticsSource {
    /// A typed command dispatch.
    Command,
    /// A committed domain event forwarded from the bus.
    DomainEvent,
}

impl AnalyticsSource {
    /// Wire token used in payloads and filters.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::DomainEvent => "domain_event",
        }
    }
}

/// One product-analytics event.
///
/// `properties` always carries the framework fields (`aggregate_type`,
/// `aggregate_id`, `outcome`, `error_kind`, `latency_ms`, `correlation_id`,
/// `source`) after redaction. Custom properties are included only when they
/// survive the allow/deny lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsEvent {
    /// Event name, for example `command.todo.create` or `todo.created`.
    pub event_name: String,
    /// [`crate::microsvc::Session`] user id, or `"anonymous"`.
    pub distinct_id: String,
    /// Group id from the session org claim, when present.
    pub group_id: Option<String>,
    /// Same value as [`Self::group_id`]; kept for sinks that name the field `org_id`.
    pub org_id: Option<String>,
    /// RFC 3339 UTC timestamp of capture.
    pub timestamp: String,
    /// Safe JSON properties. Sensitive keys are replaced with `"[redacted]"`.
    pub properties: Map<String, Value>,
    /// Command dispatch or domain-event forwarder.
    pub source: AnalyticsSource,
}

impl AnalyticsEvent {
    /// JSON object a generic webhook or in-memory inspector can store.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "event_name": self.event_name,
            "distinct_id": self.distinct_id,
            "group_id": self.group_id,
            "org_id": self.org_id,
            "timestamp": self.timestamp,
            "properties": self.properties,
            "source": self.source.as_str(),
        })
    }
}
