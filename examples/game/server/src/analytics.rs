//! Local product analytics for the Mob Pit host.
//!
//! The host owns the sink. `MOBPIT_ANALYTICS_SINK` selects `memory`
//! (default), `fail`, or `full`. Capture stays off the Crawler handler.
//! `name` is excluded; the allowlist is `xp` and `kills`.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use distributed::analytics::{
    AnalyticsBusForwarder, AnalyticsClient, AnalyticsConfig, AnalyticsEvent, AnalyticsSink,
    AnalyticsSinkError, EventMapping, InMemoryAnalyticsSink,
};
use distributed::bus::{BusConsumer, RunOptions, SqliteBus};

/// Custom fields the host allows onto the local sink.
pub const CUSTOM_PROPERTY_ALLOWLIST: &[&str] = &["xp", "kills"];

/// Sink mode for the running host and the analytics tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkMode {
    /// Record batches in process.
    Memory,
    /// Every batch fails. Commands must still succeed.
    Fail,
    /// Queue capacity 1 and a sink that never finishes a batch.
    Full,
}

impl SinkMode {
    /// Read `MOBPIT_ANALYTICS_SINK`. Unknown values use the memory sink.
    pub fn from_env() -> Self {
        match std::env::var("MOBPIT_ANALYTICS_SINK").as_deref() {
            Ok("fail") => Self::Fail,
            Ok("full") => Self::Full,
            _ => Self::Memory,
        }
    }
}

/// Running client plus the recording sink when the mode keeps one.
#[derive(Clone)]
pub struct LocalAnalytics {
    /// Client attached to native cell dispatch and the bus forwarder.
    pub client: AnalyticsClient,
    /// Present for [`SinkMode::Memory`].
    pub sink: Option<InMemoryAnalyticsSink>,
}

struct FailingSink;

#[async_trait]
impl AnalyticsSink for FailingSink {
    async fn send_batch(&self, _events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        Err(AnalyticsSinkError::new("mobpit analytics sink unavailable"))
    }
}

struct BlockedSink;

#[async_trait]
impl AnalyticsSink for BlockedSink {
    async fn send_batch(&self, _events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        std::future::pending::<()>().await;
        Ok(())
    }
}

/// Application config. `full` shrinks the queue so one in-flight batch fills it.
pub fn app_config(mode: SinkMode) -> AnalyticsConfig {
    let mut config = AnalyticsConfig::default().batch_size(1);
    if mode == SinkMode::Full {
        config = config
            .max_queue_size(1)
            .flush_interval(Duration::from_secs(30));
    }
    config.custom_property_allowlist = Some(
        CUSTOM_PROPERTY_ALLOWLIST
            .iter()
            .map(|key| (*key).to_string())
            .collect(),
    );
    config
}

/// Start a client for `mode`.
pub fn start(mode: SinkMode) -> LocalAnalytics {
    match mode {
        SinkMode::Memory => {
            let sink = InMemoryAnalyticsSink::new();
            let client = AnalyticsClient::start(app_config(mode), Arc::new(sink.clone()));
            LocalAnalytics {
                client,
                sink: Some(sink),
            }
        }
        SinkMode::Fail => LocalAnalytics {
            client: AnalyticsClient::start(app_config(mode), Arc::new(FailingSink)),
            sink: None,
        },
        SinkMode::Full => LocalAnalytics {
            client: AnalyticsClient::start(app_config(mode), Arc::new(BlockedSink)),
            sink: None,
        },
    }
}

/// Domain event mapping for a settled kill. `name` is requested and then
/// dropped by the allowlist.
pub fn event_mappings() -> Vec<EventMapping> {
    vec![EventMapping::new(mobpit_crawler::MOB_KILLED_EVENT).properties(["name", "xp", "kills"])]
}

/// Subscribe the analytics forwarder on the projection bus.
pub fn spawn_forwarder(pool: sqlx::SqlitePool, client: AnalyticsClient) {
    tokio::spawn(async move {
        let bus = SqliteBus::new(pool);
        let forwarder = Arc::new(AnalyticsBusForwarder::new(client, event_mappings()));
        loop {
            if let Err(error) = bus
                .subscribe(Arc::clone(&forwarder), RunOptions::default())
                .await
            {
                eprintln!("mobpit analytics forwarder: {error}");
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    });
}
