//! Framework-owned outbox and consumer worker loops.
//!
//! Applications should not reimplement dialect-specific spawn loops.

use std::sync::Arc;
use std::time::Duration;

use crate::bus::{Bus, RetryBackoff, RunOptions, RunUntil, Shutdown};
use crate::microsvc::service::LedgerCompaction;
use crate::microsvc::Service;
use crate::outbox_worker::{
    drain_worker_id, BusPublisher, OutboxDispatcher, OutboxDrainRunner, OutboxStore,
};

/// Rows one compaction pass tombstones per command ledger.
pub(crate) const LEDGER_COMPACTION_BATCH: usize = 256;

/// Time between compaction passes once the expired backlog is below a batch.
pub(crate) const LEDGER_COMPACTION_INTERVAL: Duration = Duration::from_secs(60);

/// One compaction pass: up to `batch` expired rows in each ledger. Returns
/// the rows compacted; a ledger that fails is logged and left for the next
/// pass.
pub(crate) async fn compact_command_ledgers(ledgers: &[LedgerCompaction], batch: usize) -> u64 {
    let mut compacted = 0;
    for compact in ledgers {
        match compact(batch).await {
            Ok(count) => compacted += count,
            Err(error) => tracing::warn!(%error, "command ledger compaction failed"),
        }
    }
    compacted
}

/// The command-ledger compaction loop of one [`Service`]; dropping it stops
/// the loop.
pub(crate) struct LedgerCompactionWorker(tokio::task::JoinHandle<()>);

impl LedgerCompactionWorker {
    /// Compact `ledgers` every [`LEDGER_COMPACTION_INTERVAL`], and again at
    /// once while a pass still finds a full batch.
    pub(crate) fn spawn(ledgers: Vec<LedgerCompaction>) -> Self {
        Self(tokio::spawn(async move {
            loop {
                let compacted = compact_command_ledgers(&ledgers, LEDGER_COMPACTION_BATCH).await;
                if compacted < LEDGER_COMPACTION_BATCH as u64 {
                    tokio::time::sleep(LEDGER_COMPACTION_INTERVAL).await;
                } else {
                    tokio::task::yield_now().await;
                }
            }
        }))
    }
}

impl Drop for LedgerCompactionWorker {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Spawn the standard outbox drain loop for a bus-backed store.
///
/// Fire-and-forget: the task lives until the process exits. Prefer
/// [`OutboxDrainRunner`] when the caller needs to stop the loop.
pub fn spawn_outbox_publish_loop<S, B>(
    store: S,
    bus: Arc<B>,
    service_name: impl Into<String>,
    lease: Duration,
    max_attempts: u32,
) where
    S: OutboxStore + 'static,
    B: Bus + Send + Sync + 'static,
{
    let dispatcher = OutboxDispatcher::new(
        store,
        BusPublisher::new(bus),
        drain_worker_id(),
        lease,
        max_attempts,
    )
    .with_service(service_name);
    let _handle = OutboxDrainRunner::new(dispatcher)
        .with_batch_size(32)
        .with_poll_interval(Duration::from_millis(25))
        .with_error_backoff(Duration::from_millis(100))
        .spawn();
}

/// Spawn the bus consumer for a long-running host.
///
/// The consumer runs until the process ends. `build_service` constructs the
/// route and projector graph once, and again only after a run fails; restarts
/// are spaced by the default [`RetryBackoff`], which resets after a run that
/// lasted longer than its longest delay.
pub fn spawn_service_consumer_loop<F>(build_service: F)
where
    F: Fn() -> Service + Send + Sync + 'static,
{
    spawn_service_consumer_loop_with(build_service, RunOptions::default());
}

/// [`spawn_service_consumer_loop`] with every run using `options`: the
/// attempt limit (`with_max_attempts(u32::MAX)` retries until a dependency
/// returns), backoff, failure policy and dead-letter sink. When
/// `options.until` is [`RunUntil::Shutdown`], triggering it ends the loop
/// once the consumer has settled the delivery it is handling.
pub fn spawn_service_consumer_loop_with<F>(
    build_service: F,
    options: RunOptions,
) -> tokio::task::JoinHandle<()>
where
    F: Fn() -> Service + Send + Sync + 'static,
{
    let shutdown = match &options.until {
        RunUntil::Shutdown(shutdown) => shutdown.clone(),
        RunUntil::Idle | RunUntil::AllIdle(_) => Shutdown::new(),
    };
    // One logical consumer across every restart: a run that ended without
    // giving its group leases up (it failed, or a sibling consumer's failure
    // dropped it) is recognised as this consumer by the next run, which
    // takes them back at once instead of waiting out the lease. Runs never
    // overlap: the next is built only after `run` returned, and a run spawns
    // nothing that outlives it but lease renewals, which it aborts on drop
    // and which only extend a lease this same id holds.
    let options = match options.consumer_id {
        Some(_) => options,
        None => options.with_consumer_id(uuid::Uuid::now_v7().to_string()),
    };
    tokio::spawn(async move {
        let backoff = RetryBackoff::default();
        let mut failures = 0u32;
        while !shutdown.is_triggered() {
            let started = std::time::Instant::now();
            let Err(error) = build_service().run(options.clone()).await else {
                return;
            };
            // A run that ends on shutdown still reports a projector that had
            // stopped; that is not a reason to wait and restart.
            if shutdown.is_triggered() {
                tracing::error!(%error, "bus consumer ended with a stopped projector");
                return;
            }
            if started.elapsed() > crate::bus::DEFAULT_RETRY_BACKOFF_MAX {
                failures = 0;
            }
            failures = failures.saturating_add(1);
            let delay = backoff.delay(failures);
            tracing::error!(%error, ?delay, "bus consumer stopped; restarting");
            tokio::time::sleep(delay).await;
        }
    })
}
