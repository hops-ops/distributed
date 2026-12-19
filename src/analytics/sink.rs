//! Pluggable analytics sinks: in-memory, PostHog `/batch/`, and generic webhook.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{json, Value};

use super::event::AnalyticsEvent;

/// Failure sending a batch to an analytics sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyticsSinkError {
    message: String,
}

impl AnalyticsSinkError {
    /// Sink error with a short operator-facing message. Must not contain secrets.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AnalyticsSinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AnalyticsSinkError {}

/// Destination for a batch of analytics events.
///
/// Implementations must be safe to call from the background batcher. A
/// returned error never fails the command that produced the events; the
/// client logs a warning and increments [`super::AnalyticsClient::failed`].
#[async_trait]
pub trait AnalyticsSink: Send + Sync {
    /// Deliver `events` as one batch. An empty slice is a no-op success.
    async fn send_batch(&self, events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError>;
}

/// In-process sink for tests and local development.
#[derive(Debug, Clone, Default)]
pub struct InMemoryAnalyticsSink {
    events: Arc<Mutex<Vec<AnalyticsEvent>>>,
}

impl InMemoryAnalyticsSink {
    /// Empty sink.
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot of events flushed so far.
    pub fn events(&self) -> Vec<AnalyticsEvent> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Number of flushed events.
    pub fn len(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    /// Whether no event has been flushed.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[async_trait]
impl AnalyticsSink for InMemoryAnalyticsSink {
    async fn send_batch(&self, events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend(events.iter().cloned());
        Ok(())
    }
}

/// Batches events to PostHog's `/batch/` capture endpoint.
#[derive(Clone)]
pub struct PostHogSink {
    client: reqwest::Client,
    endpoint: String,
    api_key: String,
}

impl PostHogSink {
    /// `host` is the PostHog origin, for example `https://us.i.posthog.com`.
    /// A trailing slash is ignored. The project API key is sent in the JSON body.
    pub fn new(host: impl Into<String>, api_key: impl Into<String>) -> Self {
        let host = host.into();
        let host = host.trim_end_matches('/');
        Self {
            client: reqwest::Client::new(),
            endpoint: format!("{host}/batch/"),
            api_key: api_key.into(),
        }
    }

    /// PostHog `/batch/` JSON body for `events`.
    pub fn batch_payload(api_key: &str, events: &[AnalyticsEvent]) -> Value {
        let batch: Vec<Value> = events.iter().map(posthog_event).collect();
        json!({
            "api_key": api_key,
            "batch": batch,
        })
    }
}

fn posthog_event(event: &AnalyticsEvent) -> Value {
    let mut properties = event.properties.clone();
    properties.insert("distinct_id".into(), json!(event.distinct_id));
    if let Some(group) = event.group_id.as_ref().or(event.org_id.as_ref()) {
        properties.insert("$groups".into(), json!({ "organization": group }));
        properties.insert("org_id".into(), json!(group));
    }
    let mut body = json!({
        "event": event.event_name,
        "distinct_id": event.distinct_id,
        "timestamp": event.timestamp,
        "properties": properties,
    });
    if let Some(insert_id) = event.properties.get("idempotency_key") {
        body["properties"]["$insert_id"] = insert_id.clone();
    }
    body
}

#[async_trait]
impl AnalyticsSink for PostHogSink {
    async fn send_batch(&self, events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        if events.is_empty() {
            return Ok(());
        }
        let payload = Self::batch_payload(&self.api_key, events);
        let response = self
            .client
            .post(&self.endpoint)
            .json(&payload)
            .send()
            .await
            .map_err(|error| AnalyticsSinkError::new(format!("posthog request failed: {error}")))?;
        if !response.status().is_success() {
            return Err(AnalyticsSinkError::new(format!(
                "posthog returned HTTP {}",
                response.status().as_u16()
            )));
        }
        Ok(())
    }
}

/// Generic JSON batch POST, compatible with Segment, RudderStack and custom pipelines.
#[derive(Clone)]
pub struct WebhookAnalyticsSink {
    client: reqwest::Client,
    url: String,
    headers: Vec<(String, String)>,
}

impl WebhookAnalyticsSink {
    /// POST batches to `url` with no extra headers.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            url: url.into(),
            headers: Vec::new(),
        }
    }

    /// Add `Authorization: Bearer <token>`.
    pub fn with_bearer(mut self, token: impl Into<String>) -> Self {
        self.headers
            .push(("authorization".into(), format!("Bearer {}", token.into())));
        self
    }

    /// Add an arbitrary request header.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// JSON body: `{ "batch": [ AnalyticsEvent, ... ] }`.
    pub fn batch_payload(events: &[AnalyticsEvent]) -> Value {
        json!({
            "batch": events.iter().map(AnalyticsEvent::to_json).collect::<Vec<_>>(),
        })
    }
}

#[async_trait]
impl AnalyticsSink for WebhookAnalyticsSink {
    async fn send_batch(&self, events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        if events.is_empty() {
            return Ok(());
        }
        let mut request = self
            .client
            .post(&self.url)
            .json(&Self::batch_payload(events));
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let response = request
            .send()
            .await
            .map_err(|error| AnalyticsSinkError::new(format!("webhook request failed: {error}")))?;
        if !response.status().is_success() {
            return Err(AnalyticsSinkError::new(format!(
                "webhook returned HTTP {}",
                response.status().as_u16()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::AnalyticsSource;
    use serde_json::Map;

    fn sample() -> AnalyticsEvent {
        let mut properties = Map::new();
        properties.insert("outcome".into(), json!("ok"));
        AnalyticsEvent {
            event_name: "command.todo.create".into(),
            distinct_id: "alice".into(),
            group_id: Some("acme".into()),
            org_id: Some("acme".into()),
            timestamp: "2024-01-01T00:00:00.000Z".into(),
            properties,
            source: AnalyticsSource::Command,
        }
    }

    #[test]
    fn posthog_payload_puts_api_key_and_batch_fields() {
        let payload = PostHogSink::batch_payload("phc_test", &[sample()]);
        assert_eq!(payload["api_key"], "phc_test");
        assert_eq!(payload["batch"][0]["event"], "command.todo.create");
        assert_eq!(payload["batch"][0]["distinct_id"], "alice");
        assert_eq!(
            payload["batch"][0]["properties"]["$groups"]["organization"],
            "acme"
        );
        assert_eq!(payload["batch"][0]["timestamp"], "2024-01-01T00:00:00.000Z");
    }

    #[test]
    fn webhook_payload_is_a_json_batch_of_events() {
        let payload = WebhookAnalyticsSink::batch_payload(&[sample()]);
        assert_eq!(payload["batch"][0]["event_name"], "command.todo.create");
        assert_eq!(payload["batch"][0]["source"], "command");
        assert_eq!(payload["batch"][0]["org_id"], "acme");
    }
}
