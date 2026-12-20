//! Batching, identity, redaction and include/exclude configuration.

use std::time::Duration;

use super::DEFAULT_REDACT_KEYS;

/// How the analytics client batches, identifies and filters events.
#[derive(Debug, Clone)]
pub struct AnalyticsConfig {
    /// Events collected before a sink flush. Default 20.
    pub batch_size: usize,
    /// Maximum time a partial batch waits. Default 1 second.
    pub flush_interval: Duration,
    /// Bounded queue capacity. A full queue drops the new event. Default 10_000.
    pub max_queue_size: usize,
    /// Case-insensitive property keys (and substrings) replaced with `"[redacted]"`.
    pub redact_keys: Vec<String>,
    /// When set, only these command names are captured. `*` suffix is a prefix match.
    pub include_commands: Option<Vec<String>>,
    /// Command names skipped even when included. `*` suffix is a prefix match.
    pub exclude_commands: Vec<String>,
    /// When set, only these domain event names are forwarded.
    pub include_events: Option<Vec<String>>,
    /// Domain event names skipped even when included.
    pub exclude_events: Vec<String>,
    /// Session keys read for [`crate::analytics::AnalyticsEvent::distinct_id`], in order.
    /// [`crate::microsvc::USER_ID_KEY`] is always tried first.
    pub user_claim_keys: Vec<String>,
    /// Session keys read for group / org id, in order.
    pub org_claim_keys: Vec<String>,
    /// When set, only these custom property keys are copied from command input
    /// or event payload (after redaction). Framework fields are always kept.
    ///
    /// Event mappings intersect this list: a mapped key is copied only when it
    /// is also named here. A mapping with no requested properties copies this
    /// list. `None` leaves command capture with no custom fields and lets an
    /// event mapping copy the keys it names.
    pub custom_property_allowlist: Option<Vec<String>>,
    /// Copy redacted command input / event payload into `properties.payload`.
    /// Off by default so payloads never leave the process unless asked.
    pub capture_payload: bool,
}

impl Default for AnalyticsConfig {
    fn default() -> Self {
        Self {
            batch_size: 20,
            flush_interval: Duration::from_secs(1),
            max_queue_size: 10_000,
            redact_keys: DEFAULT_REDACT_KEYS
                .iter()
                .map(|key| (*key).to_string())
                .collect(),
            include_commands: None,
            exclude_commands: Vec::new(),
            include_events: None,
            exclude_events: Vec::new(),
            user_claim_keys: Vec::new(),
            org_claim_keys: vec![
                "x-org-id".into(),
                "org_id".into(),
                "x-organization-id".into(),
                "organization_id".into(),
            ],
            custom_property_allowlist: None,
            capture_payload: false,
        }
    }
}

impl AnalyticsConfig {
    /// Config with the default batching, redaction and identity keys.
    pub fn new() -> Self {
        Self::default()
    }

    /// Skip these command names (exact or `prefix*`).
    pub fn exclude_commands(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.exclude_commands = names.into_iter().map(Into::into).collect();
        self
    }

    /// Capture only these command names (exact or `prefix*`).
    pub fn include_commands(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.include_commands = Some(names.into_iter().map(Into::into).collect());
        self
    }

    /// Skip these domain event names (exact or `prefix*`).
    pub fn exclude_events(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.exclude_events = names.into_iter().map(Into::into).collect();
        self
    }

    /// Capture only these domain event names (exact or `prefix*`).
    ///
    /// Prefix patterns filter dispatch. [`super::AnalyticsBusForwarder`] still
    /// subscribes to the concrete names in its mapping list.
    pub fn include_events(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.include_events = Some(names.into_iter().map(Into::into).collect());
        self
    }

    /// Bound the in-memory queue. Values below 1 become 1.
    pub fn max_queue_size(mut self, max_queue_size: usize) -> Self {
        self.max_queue_size = max_queue_size.max(1);
        self
    }

    /// Flush when this many events are queued.
    pub fn batch_size(mut self, batch_size: usize) -> Self {
        self.batch_size = batch_size.max(1);
        self
    }

    /// Flush a partial batch after this interval.
    pub fn flush_interval(mut self, flush_interval: Duration) -> Self {
        self.flush_interval = flush_interval;
        self
    }
}
