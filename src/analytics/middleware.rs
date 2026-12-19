//! Command-dispatch capture: latency, Session identity, ok/error outcome.

use std::time::Instant;

use serde_json::{json, Map, Value};

use super::client::AnalyticsClient;
use super::config::AnalyticsConfig;
use super::event::{AnalyticsEvent, AnalyticsSource};
use super::filter::allowed;
use super::identity::{aggregate_id, aggregate_type, correlation_id, distinct_id, group_id};
use super::properties::is_reserved_property;
use super::redact::{redact_map, redact_value};
use super::time::rfc3339_utc;
use crate::microsvc::{CausalDispatchError, CausalDispatchResult, Session};

/// Records command outcomes onto an [`AnalyticsClient`].
///
/// [`crate::microsvc::Service::with_analytics`] installs this on the service
/// so HTTP command routes and every other ingress share one capture path.
#[derive(Clone)]
pub struct AnalyticsCommandMiddleware {
    client: AnalyticsClient,
}

impl AnalyticsCommandMiddleware {
    /// Middleware that records onto `client`.
    pub fn new(client: AnalyticsClient) -> Self {
        Self { client }
    }

    /// Client this middleware records onto.
    pub fn client(&self) -> &AnalyticsClient {
        &self.client
    }

    /// Start capturing one command. Returns `None` when filters skip it.
    pub fn begin(
        &self,
        command: &str,
        command_id: &str,
        input: &Value,
        session: &Session,
    ) -> Option<CommandCapture> {
        CommandCapture::begin(&self.client, command, command_id, input, session)
    }
}

/// In-flight command capture. [`Self::finish`] never fails the command.
pub struct CommandCapture {
    client: AnalyticsClient,
    command: String,
    command_id: String,
    input: Value,
    session: Session,
    started: Instant,
}

impl CommandCapture {
    /// Start capture when the command is not filtered out.
    pub fn begin(
        client: &AnalyticsClient,
        command: &str,
        command_id: &str,
        input: &Value,
        session: &Session,
    ) -> Option<Self> {
        let config = client.config();
        if !allowed(
            command,
            config.include_commands.as_deref(),
            &config.exclude_commands,
        ) {
            return None;
        }
        Some(Self {
            client: client.clone(),
            command: command.to_string(),
            command_id: command_id.to_string(),
            input: input.clone(),
            session: session.clone(),
            started: Instant::now(),
        })
    }

    /// Record ok/error, latency and Session identity, then enqueue.
    pub fn finish(self, result: &Result<CausalDispatchResult, CausalDispatchError>) {
        let event = build_command_event(
            self.client.config(),
            &self.command,
            &self.command_id,
            &self.input,
            &self.session,
            self.started,
            result,
        );
        self.client.record(event);
    }
}

pub(super) fn build_command_event(
    config: &AnalyticsConfig,
    command: &str,
    command_id: &str,
    input: &Value,
    session: &Session,
    started: Instant,
    result: &Result<CausalDispatchResult, CausalDispatchError>,
) -> AnalyticsEvent {
    let latency_ms = started.elapsed().as_millis() as u64;
    let (outcome, error_kind, replayed) = match result {
        Ok(result) => ("ok", None, result.replayed()),
        Err(error) => ("error", Some(error.code().to_string()), false),
    };
    let group = group_id(session, config);
    let mut properties = Map::new();
    properties.insert("aggregate_type".into(), json!(aggregate_type(command)));
    if let Some(id) = aggregate_id(command, input) {
        properties.insert("aggregate_id".into(), json!(id));
    }
    properties.insert("outcome".into(), json!(outcome));
    if let Some(kind) = error_kind {
        properties.insert("error_kind".into(), json!(kind));
    }
    properties.insert("latency_ms".into(), json!(latency_ms));
    properties.insert("command".into(), json!(command));
    properties.insert("command_id".into(), json!(command_id));
    properties.insert("idempotency_key".into(), json!(command_id));
    properties.insert("replayed".into(), json!(replayed));
    properties.insert("source".into(), json!(AnalyticsSource::Command.as_str()));
    if let Some(correlation) = correlation_id(session) {
        properties.insert("correlation_id".into(), json!(correlation));
    }
    if config.capture_payload {
        properties.insert("payload".into(), redact_value(input, &config.redact_keys));
    }
    copy_custom_properties(&mut properties, input, config);
    let properties = redact_map(&properties, &config.redact_keys);

    AnalyticsEvent {
        event_name: format!("command.{command}"),
        distinct_id: distinct_id(session, config),
        group_id: group.clone(),
        org_id: group,
        timestamp: rfc3339_utc(crate::time::now()),
        properties,
        source: AnalyticsSource::Command,
    }
}

fn copy_custom_properties(
    properties: &mut Map<String, Value>,
    input: &Value,
    config: &AnalyticsConfig,
) {
    let Some(allow) = config.custom_property_allowlist.as_ref() else {
        return;
    };
    let Some(object) = input.as_object() else {
        return;
    };
    for key in allow {
        if is_reserved_property(key) {
            continue;
        }
        if let Some(value) = object.get(key) {
            properties.insert(key.clone(), redact_value(value, &config.redact_keys));
        }
    }
}
