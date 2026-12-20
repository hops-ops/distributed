//! Bounded queue and background batcher. Recording never waits on the sink.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::time::{interval, MissedTickBehavior};

use super::config::AnalyticsConfig;
use super::event::AnalyticsEvent;
use super::sink::AnalyticsSink;
#[cfg(test)]
use super::sink::AnalyticsSinkError;

enum QueueItem {
    Event(AnalyticsEvent),
    Flush(oneshot::Sender<()>),
    Shutdown(oneshot::Sender<()>),
}

/// Config and counters retained by the worker. The channel sender lives only
/// on [`AnalyticsClient`], so dropping the last handle closes the queue.
struct Shared {
    config: AnalyticsConfig,
    dropped: AtomicU64,
    sent: AtomicU64,
    failed: AtomicU64,
}

/// Handle used by command middleware and the bus forwarder to enqueue events.
///
/// Clone is cheap. Dropping the last clone closes the queue; the worker
/// flushes any buffered events and exits. Call [`Self::shutdown`] to wait
/// for that flush.
#[derive(Clone)]
pub struct AnalyticsClient {
    shared: Arc<Shared>,
    tx: mpsc::Sender<QueueItem>,
}

impl AnalyticsClient {
    /// Start the background batcher on the current Tokio runtime.
    ///
    /// When no runtime is available, events are dropped with a warning so
    /// command dispatch still succeeds.
    pub fn start(config: AnalyticsConfig, sink: Arc<dyn AnalyticsSink>) -> Self {
        let capacity = config.max_queue_size.max(1);
        let (tx, rx) = mpsc::channel(capacity);
        let shared = Arc::new(Shared {
            config: config.clone(),
            dropped: AtomicU64::new(0),
            sent: AtomicU64::new(0),
            failed: AtomicU64::new(0),
        });
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                let worker_shared = Arc::clone(&shared);
                handle.spawn(run_batcher(rx, sink, worker_shared));
            }
            Err(_) => {
                tracing::warn!(
                    target: "distributed.analytics",
                    "analytics client started without a Tokio runtime; events will be dropped"
                );
            }
        }
        Self { shared, tx }
    }

    /// Batching and filter configuration.
    pub fn config(&self) -> &AnalyticsConfig {
        &self.shared.config
    }

    /// Enqueue `event` without waiting. A full queue drops the event.
    pub fn record(&self, event: AnalyticsEvent) {
        match self.tx.try_send(QueueItem::Event(event)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                let dropped = self.shared.dropped.fetch_add(1, Ordering::Relaxed) + 1;
                tracing::warn!(
                    target: "distributed.analytics",
                    dropped,
                    "analytics queue is full; dropping event"
                );
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                let dropped = self.shared.dropped.fetch_add(1, Ordering::Relaxed) + 1;
                tracing::warn!(
                    target: "distributed.analytics",
                    dropped,
                    "analytics worker is stopped; dropping event"
                );
            }
        }
    }

    /// Events dropped because the queue was full or the worker had stopped.
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// Events accepted by a sink.
    pub fn sent(&self) -> u64 {
        self.shared.sent.load(Ordering::Relaxed)
    }

    /// Sink batches that returned an error.
    pub fn failed(&self) -> u64 {
        self.shared.failed.load(Ordering::Relaxed)
    }

    /// Wait until every event recorded before this call has been flushed.
    pub async fn flush(&self) {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(QueueItem::Flush(tx)).await.is_err() {
            return;
        }
        let _ = rx.await;
    }

    /// Flush remaining events and stop the worker.
    pub async fn shutdown(&self) {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(QueueItem::Shutdown(tx)).await.is_err() {
            return;
        }
        let _ = rx.await;
    }
}

async fn run_batcher(
    mut rx: mpsc::Receiver<QueueItem>,
    sink: Arc<dyn AnalyticsSink>,
    shared: Arc<Shared>,
) {
    let mut batch = Vec::with_capacity(shared.config.batch_size.max(1));
    let mut ticker = interval(nonzero_interval(shared.config.flush_interval));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker.tick().await; // interval fires immediately; skip the startup tick

    loop {
        tokio::select! {
            item = rx.recv() => {
                match item {
                    Some(QueueItem::Event(event)) => {
                        batch.push(event);
                        if batch.len() >= shared.config.batch_size.max(1) {
                            flush_batch(&sink, &shared, &mut batch).await;
                        }
                    }
                    Some(QueueItem::Flush(done)) => {
                        flush_batch(&sink, &shared, &mut batch).await;
                        let _ = done.send(());
                    }
                    Some(QueueItem::Shutdown(done)) => {
                        flush_batch(&sink, &shared, &mut batch).await;
                        let _ = done.send(());
                        break;
                    }
                    None => {
                        flush_batch(&sink, &shared, &mut batch).await;
                        break;
                    }
                }
            }
            _ = ticker.tick() => {
                if !batch.is_empty() {
                    flush_batch(&sink, &shared, &mut batch).await;
                }
            }
        }
    }
}

async fn flush_batch(
    sink: &Arc<dyn AnalyticsSink>,
    shared: &Arc<Shared>,
    batch: &mut Vec<AnalyticsEvent>,
) {
    if batch.is_empty() {
        return;
    }
    let events = std::mem::take(batch);
    let count = events.len() as u64;
    match sink.send_batch(&events).await {
        Ok(()) => {
            shared.sent.fetch_add(count, Ordering::Relaxed);
        }
        Err(error) => {
            shared.failed.fetch_add(count, Ordering::Relaxed);
            tracing::warn!(
                target: "distributed.analytics",
                error = %error,
                count,
                "analytics sink failed; dropping batch"
            );
        }
    }
}

fn nonzero_interval(duration: Duration) -> Duration {
    if duration.is_zero() {
        Duration::from_millis(1)
    } else {
        duration
    }
}

/// Test helper: a sink that waits until `release` gains a permit, then succeeds.
#[cfg(test)]
pub(super) struct GatedSink {
    pub started: Arc<tokio::sync::Notify>,
    pub release: Arc<tokio::sync::Semaphore>,
}

#[cfg(test)]
#[async_trait::async_trait]
impl AnalyticsSink for GatedSink {
    async fn send_batch(&self, _events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        self.started.notify_one();
        let permit = self
            .release
            .acquire()
            .await
            .expect("gated sink semaphore stays open");
        permit.forget();
        Ok(())
    }
}

/// Test helper: a sink that always fails.
#[cfg(test)]
pub(super) struct FailingSink;

#[cfg(test)]
#[async_trait::async_trait]
impl AnalyticsSink for FailingSink {
    async fn send_batch(&self, _events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        Err(AnalyticsSinkError::new("sink down"))
    }
}

/// Test helper: notifies waiters after each successful batch.
#[cfg(test)]
#[derive(Clone)]
pub(super) struct NotifyingSink {
    inner: super::sink::InMemoryAnalyticsSink,
    flushed: Arc<tokio::sync::Notify>,
}

#[cfg(test)]
impl NotifyingSink {
    pub(super) fn new() -> Self {
        Self {
            inner: super::sink::InMemoryAnalyticsSink::new(),
            flushed: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(super) fn events(&self) -> Vec<AnalyticsEvent> {
        self.inner.events()
    }

    pub(super) async fn wait_for_events(&self) {
        loop {
            let notified = self.flushed.notified();
            if !self.inner.is_empty() {
                return;
            }
            notified.await;
        }
    }
}

#[cfg(test)]
#[async_trait::async_trait]
impl AnalyticsSink for NotifyingSink {
    async fn send_batch(&self, events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        self.inner.send_batch(events).await?;
        self.flushed.notify_one();
        Ok(())
    }
}
