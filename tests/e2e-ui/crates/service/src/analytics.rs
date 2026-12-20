//! Local product analytics for the e2e-ui host.
//!
//! Capture stays in-process: the sink is [`InMemoryAnalyticsSink`], and
//! `capture_payload` stays off. Command outcomes and mapped todo events share
//! one client. `custom_property_allowlist` is `status`, so a mapping that also
//! names `title` or `owner_id` cannot export those fields.

use std::sync::Arc;
use std::time::Duration;

use distributed::analytics::{
    AnalyticsBusForwarder, AnalyticsClient, AnalyticsConfig, AnalyticsSink, EventMapping,
    InMemoryAnalyticsSink,
};
use distributed::bus::{BusConsumer, RunOptions};

/// Custom payload field the application allows onto the local sink.
pub const CUSTOM_PROPERTY_ALLOWLIST: &[&str] = &["status"];

/// Running analytics client and the local sink that receives its batches.
#[derive(Clone)]
pub struct LocalAnalytics {
    /// Client attached to command dispatch and the bus forwarder.
    pub client: AnalyticsClient,
    /// In-process sink. Nothing is exported from this host.
    pub sink: InMemoryAnalyticsSink,
}

/// Application analytics config: local batches, payload capture off, and the
/// `status` allowlist. Callers may tighten the queue for a failure test.
pub fn app_config() -> AnalyticsConfig {
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.custom_property_allowlist = Some(
        CUSTOM_PROPERTY_ALLOWLIST
            .iter()
            .map(|key| (*key).to_string())
            .collect(),
    );
    config
}

/// Start the local analytics client with the application allowlist.
pub fn start() -> LocalAnalytics {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(app_config(), Arc::new(sink.clone()));
    LocalAnalytics { client, sink }
}

/// Start a client with the application allowlist and a caller-owned sink.
pub fn start_with(config: AnalyticsConfig, sink: Arc<dyn AnalyticsSink>) -> AnalyticsClient {
    AnalyticsClient::start(config, sink)
}

/// Concrete todo event mappings. Brokers subscribe by these names.
///
/// Each mapping asks for more fields than the allowlist. The forwarder copies
/// only the intersection, so `title` and `owner_id` stay off the sink.
pub fn event_mappings() -> Vec<EventMapping> {
    vec![
        EventMapping::new("todo.created").properties(["title", "owner_id", "status"]),
        EventMapping::new("todo.renamed").properties(["title"]),
        EventMapping::new("todo.completed").properties(["status"]),
        EventMapping::new("todo.reopened").properties(["status"]),
        EventMapping::new("todo.reassigned").properties(["assignee_id"]),
        EventMapping::new("todo.archived").properties(["status"]),
        EventMapping::new("todo.force_archived").properties(["status"]),
        EventMapping::new("todo.purged"),
    ]
}

/// Subscribe the analytics forwarder on `bus` until the process ends.
pub fn spawn_forwarder<B>(bus: B, client: AnalyticsClient)
where
    B: BusConsumer + Clone + Send + Sync + 'static,
{
    tokio::spawn(async move {
        let forwarder = Arc::new(AnalyticsBusForwarder::new(client, event_mappings()));
        loop {
            if let Err(error) = bus
                .subscribe(Arc::clone(&forwarder), RunOptions::default())
                .await
            {
                eprintln!("e2e-ui analytics forwarder: {error}");
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    });
}
