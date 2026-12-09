//! A service's own dead letters: the framework's `distributed.dead_letter`
//! handler that records them, and the redrive that hands one back to the
//! consumer that gave up on it.
//!
//! [`Service::run`](super::Service::run) adds both when a route bundle carries
//! a [`DeadLetterStore`] (routes built from service stores do). Both act only
//! on this service's consumers: on a fan-out bus every service subscribed to
//! the event receives every dead letter.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{Context, HandlerError, Routes, Service};
use crate::bus::MessageRouter;
use crate::dead_letters::{
    DeadLetter, DeadLetterRecord, DeadLetterStore, RedriveOutcome, DEAD_LETTER_EVENT,
};
use crate::repository::RepositoryError;

type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, RepositoryError>> + Send + 'a>>;

/// What the framework needs from a [`DeadLetterStore`], erased so a route
/// bundle of any dependency type can carry it.
pub(crate) trait ErasedDeadLetterStore: Send + Sync {
    fn record<'a>(&'a self, id: &'a str, dead: &'a DeadLetter) -> StoreFuture<'a, bool>;
    fn claim<'a>(
        &'a self,
        consumer: &'a str,
        worker: &'a str,
        lease: Duration,
        limit: usize,
    ) -> StoreFuture<'a, Vec<DeadLetterRecord>>;
    fn settle<'a>(
        &'a self,
        id: &'a str,
        worker: &'a str,
        outcome: &'a RedriveOutcome,
    ) -> StoreFuture<'a, bool>;
}

impl<S: DeadLetterStore> ErasedDeadLetterStore for S {
    fn record<'a>(&'a self, id: &'a str, dead: &'a DeadLetter) -> StoreFuture<'a, bool> {
        Box::pin(self.record_dead_letter(id, dead))
    }

    fn claim<'a>(
        &'a self,
        consumer: &'a str,
        worker: &'a str,
        lease: Duration,
        limit: usize,
    ) -> StoreFuture<'a, Vec<DeadLetterRecord>> {
        Box::pin(self.claim_redrives(consumer, worker, lease, limit))
    }

    fn settle<'a>(
        &'a self,
        id: &'a str,
        worker: &'a str,
        outcome: &'a RedriveOutcome,
    ) -> StoreFuture<'a, bool> {
        Box::pin(self.settle_redrive(id, worker, outcome))
    }
}

/// Where a route bundle's service keeps its dead letters.
pub(crate) type DeadLetterRecords = Arc<dyn ErasedDeadLetterStore>;

/// The consumer name of a service's handler consumer: its group, which is
/// the service's name, or empty for a service without one.
fn handler_consumer(service: Option<&str>) -> &str {
    service.unwrap_or_default()
}

/// The recording handler's dependency: the store, and whose dead letters to
/// record.
pub(crate) struct DeadLetterRecorder {
    records: DeadLetterRecords,
    /// The service's name, the consumer group its consumers run as.
    service: Option<String>,
    /// The message names the service consumes: the `message` metric label
    /// is one of them or `unknown`, so it stays a bounded set.
    #[cfg_attr(not(feature = "metrics"), allow(dead_code))]
    consumed: BTreeSet<String>,
}

impl DeadLetterRecorder {
    pub(crate) fn new(
        records: DeadLetterRecords,
        service: Option<String>,
        consumed: BTreeSet<String>,
    ) -> Self {
        Self {
            records,
            service,
            consumed,
        }
    }

    /// Whether one of this service's consumers gave up on `dead`: its
    /// handler consumer, or a projector's, which is the group scoped by the
    /// projector.
    fn owns(&self, dead: &DeadLetter) -> bool {
        let group = handler_consumer(self.service.as_deref());
        match &dead.subscriber {
            Some(scope) => dead.consumer == format!("{group}-{scope}"),
            None => dead.consumer == group,
        }
    }

    /// The store it records in.
    pub(crate) fn store(&self) -> DeadLetterRecords {
        Arc::clone(&self.records)
    }

    /// The route bundle with the handler.
    pub(crate) fn routes(self) -> Routes<Self> {
        Routes::from_dependencies(self)
            .event(DEAD_LETTER_EVENT)
            .handle(record)
    }

    /// Record `dead` as `id`. A new row logs one line and counts it; a row
    /// already recorded changes nothing. Returns whether a row was written.
    pub(crate) async fn record(
        &self,
        id: &str,
        dead: &DeadLetter,
    ) -> Result<bool, RepositoryError> {
        if !self.records.record(id, dead).await? {
            return Ok(false);
        }
        let message = &dead.message;
        // The consumer logged the failure's text when it gave up; this line
        // says where the record is.
        tracing::error!(
            dead_letter_id = %id,
            consumer = %dead.consumer,
            subscriber = dead.subscriber.as_deref(),
            message_name = message.name(),
            message_id = message.id().unwrap_or_default(),
            attempts = dead.attempts,
            error_kind = dead.error_kind.as_str(),
            "a dead letter was recorded; inspect it with `distributed dead-letters show`"
        );
        #[cfg(feature = "metrics")]
        crate::metrics::record_dead_letter(
            self.service.as_deref(),
            if self.consumed.contains(message.name()) {
                message.name()
            } else {
                crate::telemetry::metric_values::UNKNOWN_MESSAGE
            },
            crate::telemetry::transport_failure_class(dead.error_kind),
        );
        Ok(true)
    }

    /// The service's handler consumer: what a dead letter the platform
    /// delivers (Knative's dead-letter sink) names as its consumer.
    #[cfg(feature = "knative")]
    pub(crate) fn consumer(&self) -> &str {
        handler_consumer(self.service.as_deref())
    }
}

async fn record(ctx: &Context<'_, DeadLetterRecorder>) -> Result<Value, HandlerError> {
    let dead: DeadLetter = serde_json::from_slice(&ctx.message().payload)
        .map_err(|error| HandlerError::DecodeFailed(format!("dead letter: {error}")))?;
    let recorder = ctx.dependencies();
    if !recorder.owns(&dead) {
        return Ok(Value::Null);
    }
    // The event's id is `DeadLetter::id` when the message has an id; an
    // id-less message's dead letter has only the id the bus gave the event.
    let id = ctx
        .message()
        .id()
        .map_or_else(|| dead.id(), str::to_owned);
    match recorder.record(&id, &dead).await {
        Ok(_) => Ok(Value::Null),
        // The dead letter of a dead letter this handler could not record:
        // failing again would dead-letter it again, a chain with no end.
        // Stop at the first link and say so.
        Err(error) if dead.message.name() == DEAD_LETTER_EVENT => {
            tracing::error!(
                dead_letter_id = %id,
                consumer = %dead.consumer,
                %error,
                "a dead letter of the dead-letter recorder could not be recorded; it is dropped"
            );
            Ok(Value::Null)
        }
        Err(error) => Err(error.into()),
    }
}

/// How long a replica holds a redrive it claimed before another may take it.
/// Longer than any one dispatch should run, so two replicas do not dispatch
/// the same dead letter at once.
pub(crate) const REDRIVE_LEASE: Duration = Duration::from_secs(5 * 60);
/// Dead letters claimed per round.
const REDRIVE_BATCH: usize = 16;
/// How often a long-running service looks for requested redrives.
#[cfg(feature = "runtime-tokio")]
pub(crate) const REDRIVE_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Redrives the dead letters of a service's handler consumer: claims each
/// requested one, dispatches its message to the service as the consumer
/// would, and settles the row.
pub(crate) struct Redriver {
    store: DeadLetterRecords,
    consumer: String,
    worker: String,
}

impl Redriver {
    pub(crate) fn new(store: DeadLetterRecords, service: Option<&str>) -> Self {
        Self {
            store,
            consumer: handler_consumer(service).to_owned(),
            worker: format!(
                "redrive:{}:{}",
                std::process::id(),
                uuid::Uuid::now_v7().simple()
            ),
        }
    }

    /// Redrive every requested dead letter of the consumer, one at a time,
    /// until none is left to claim. A storage failure is logged and ends the
    /// round; the next round tries again.
    pub(crate) async fn redrive_requested(&self, service: &Service) {
        loop {
            let claimed = match self
                .store
                .claim(&self.consumer, &self.worker, REDRIVE_LEASE, REDRIVE_BATCH)
                .await
            {
                Ok(claimed) => claimed,
                Err(error) => {
                    tracing::warn!(
                        consumer = %self.consumer,
                        %error,
                        "requested redrives could not be claimed; they stay requested"
                    );
                    return;
                }
            };
            if claimed.is_empty() {
                return;
            }
            for record in claimed {
                self.redrive(service, &record).await;
            }
        }
    }

    async fn redrive(&self, service: &Service, record: &DeadLetterRecord) {
        let message = &record.dead_letter.message;
        // Unchanged and with its original id, to this consumer only: the
        // same dispatch a redelivery from the bus would get.
        let outcome = match MessageRouter::dispatch(service, message).await {
            Ok(()) => RedriveOutcome::Handled,
            Err(error) => RedriveOutcome::Failed {
                reason: error.to_string(),
                error_kind: error.kind(),
            },
        };
        let settled = self.store.settle(&record.id, &self.worker, &outcome).await;
        let (consumer, message_name, message_id) = (
            &self.consumer,
            message.name(),
            message.id().unwrap_or_default(),
        );
        match (&outcome, settled) {
            (RedriveOutcome::Handled, Ok(true)) => tracing::info!(
                dead_letter_id = %record.id,
                consumer,
                message_name,
                message_id,
                "a dead letter was redriven and handled"
            ),
            (RedriveOutcome::Failed { reason, error_kind }, Ok(true)) => tracing::error!(
                dead_letter_id = %record.id,
                consumer,
                message_name,
                message_id,
                error = %reason,
                error_kind = error_kind.as_str(),
                "a redriven dead letter failed again; it is dead with the new failure"
            ),
            (_, Ok(false)) => tracing::warn!(
                dead_letter_id = %record.id,
                consumer,
                "a redrive outlasted its claim and another replica took it; its outcome is not recorded"
            ),
            (_, Err(error)) => tracing::warn!(
                dead_letter_id = %record.id,
                consumer,
                %error,
                "a redrive's outcome could not be recorded; the claim expires and it is redriven again"
            ),
        }
    }

    /// Redrive requested dead letters until `shutdown`, looking every
    /// [`REDRIVE_POLL_INTERVAL`].
    #[cfg(feature = "runtime-tokio")]
    pub(crate) async fn run(
        self,
        service: Arc<Service>,
        shutdown: crate::bus::Shutdown,
    ) -> Result<(), crate::bus::TransportError> {
        let mut triggered = std::pin::pin!(shutdown.triggered());
        loop {
            if shutdown.is_triggered() {
                return Ok(());
            }
            self.redrive_requested(&service).await;
            tokio::select! {
                () = &mut triggered => return Ok(()),
                () = tokio::time::sleep(REDRIVE_POLL_INTERVAL) => {}
            }
        }
    }
}
