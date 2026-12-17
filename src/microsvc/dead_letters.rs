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
    ) -> StoreFuture<'a, Option<DeadLetterRecord>>;
    fn settle<'a>(
        &'a self,
        id: &'a str,
        worker: &'a str,
        outcome: &'a RedriveOutcome,
    ) -> StoreFuture<'a, bool>;
    fn discard<'a>(&'a self, id: &'a str) -> StoreFuture<'a, ()>;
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
    ) -> StoreFuture<'a, Option<DeadLetterRecord>> {
        Box::pin(self.claim_redrive(consumer, worker, lease))
    }

    fn settle<'a>(
        &'a self,
        id: &'a str,
        worker: &'a str,
        outcome: &'a RedriveOutcome,
    ) -> StoreFuture<'a, bool> {
        Box::pin(self.settle_redrive(id, worker, outcome))
    }

    fn discard<'a>(&'a self, id: &'a str) -> StoreFuture<'a, ()> {
        Box::pin(self.discard_dead_letter(id))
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
    let id = ctx.message().id().map_or_else(|| dead.id(), str::to_owned);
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

/// How long a redrive's dispatch may run by default before it is cut off and
/// recorded as failed again ([`Service::redrive_timeout`] sets it).
pub(crate) const REDRIVE_TIMEOUT: Duration = Duration::from_secs(30);
/// How often a long-running service looks for requested redrives.
#[cfg(feature = "runtime-tokio")]
const REDRIVE_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// The longest wait between looks while the store keeps failing.
#[cfg(feature = "runtime-tokio")]
const REDRIVE_MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Redrives the dead letters of a service's handler consumer: claims one
/// requested row at a time, dispatches its message to the service as the
/// consumer would, and settles the row.
///
/// A claim's lease is twice the dispatch timeout, and the dispatch is cut off
/// at the timeout (where a Tokio runtime gives a timer), so a replica that
/// still acts on a claim holds it: another replica takes a row over only
/// once its claimant stopped (crashed, or its settle failed).
pub(crate) struct Redriver {
    store: DeadLetterRecords,
    consumer: String,
    worker: String,
    timeout: Duration,
}

impl Redriver {
    pub(crate) fn new(store: DeadLetterRecords, service: Option<&str>, timeout: Duration) -> Self {
        Self {
            store,
            consumer: handler_consumer(service).to_owned(),
            worker: format!(
                "redrive:{}:{}",
                std::process::id(),
                uuid::Uuid::now_v7().simple()
            ),
            timeout,
        }
    }

    fn lease(&self) -> Duration {
        self.timeout.saturating_mul(2)
    }

    /// Redrive the consumer's requested dead letters one at a time until
    /// none is left to claim or `shutdown` is triggered, which is checked
    /// before every claim. A dispatch in flight finishes (or times out), as a
    /// consumer finishes the delivery in hand. A storage failure is logged
    /// and returned; the rows stay requested.
    pub(crate) async fn redrive_requested(
        &self,
        service: &Service,
        shutdown: Option<&crate::bus::Shutdown>,
    ) -> Result<(), RepositoryError> {
        loop {
            if shutdown.is_some_and(crate::bus::Shutdown::is_triggered) {
                return Ok(());
            }
            let claimed = self
                .store
                .claim(&self.consumer, &self.worker, self.lease())
                .await
                .inspect_err(|error| {
                    tracing::warn!(
                        consumer = %self.consumer,
                        %error,
                        "requested redrives could not be claimed; they stay requested"
                    )
                })?;
            let Some(record) = claimed else {
                return Ok(());
            };
            self.redrive(service, &record).await;
        }
    }

    /// Dispatch, cut off at the timeout where there is a Tokio timer.
    async fn dispatch(&self, service: &Service, message: &crate::bus::Message) -> RedriveOutcome {
        let dispatched = MessageRouter::dispatch(service, message);
        #[cfg(feature = "runtime-tokio")]
        let dispatched = if tokio::runtime::Handle::try_current().is_ok() {
            match tokio::time::timeout(self.timeout, dispatched).await {
                Ok(dispatched) => dispatched,
                Err(_) => {
                    return RedriveOutcome::Failed {
                        reason: format!(
                            "the redrive did not finish within {:?} and was cut off",
                            self.timeout
                        ),
                        error_kind: crate::bus::TransportErrorKind::Retryable,
                    }
                }
            }
        } else {
            dispatched.await
        };
        #[cfg(not(feature = "runtime-tokio"))]
        let dispatched = dispatched.await;
        match dispatched {
            Ok(()) => RedriveOutcome::Handled,
            Err(error) => RedriveOutcome::Failed {
                reason: error.to_string(),
                error_kind: error.kind(),
            },
        }
    }

    async fn redrive(&self, service: &Service, record: &DeadLetterRecord) {
        let message = &record.dead_letter.message;
        // Unchanged and with its original id, to this consumer only: the
        // same dispatch a redelivery from the bus would get.
        let outcome = self.dispatch(service, message).await;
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
    /// second, and backing off up to 30 s while the store keeps failing.
    #[cfg(feature = "runtime-tokio")]
    pub(crate) async fn run(
        self,
        service: Arc<Service>,
        shutdown: crate::bus::Shutdown,
    ) -> Result<(), crate::bus::TransportError> {
        let mut triggered = std::pin::pin!(shutdown.triggered());
        let mut wait = REDRIVE_POLL_INTERVAL;
        loop {
            if shutdown.is_triggered() {
                return Ok(());
            }
            wait = match self.redrive_requested(&service, Some(&shutdown)).await {
                Ok(()) => REDRIVE_POLL_INTERVAL,
                Err(_) => wait.saturating_mul(2).min(REDRIVE_MAX_BACKOFF),
            };
            tokio::select! {
                () = &mut triggered => return Ok(()),
                () = tokio::time::sleep(wait) => {}
            }
        }
    }
}
