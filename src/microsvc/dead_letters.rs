//! The framework's `distributed.dead_letter` handler: an ordinary event route
//! that records a service's own dead letters in its event store.
//!
//! [`Service::run`](super::Service::run) adds it when a route bundle carries a
//! [`DeadLetterStore`] (routes built from service stores do). It records only
//! the dead letters of this service's consumers: on a fan-out bus every
//! service subscribed to the event receives every dead letter.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;

use super::{Context, HandlerError, Routes};
use crate::dead_letters::{DeadLetter, DeadLetterStore, DEAD_LETTER_EVENT};
use crate::repository::RepositoryError;

type RecordFuture<'a> = Pin<Box<dyn Future<Output = Result<bool, RepositoryError>> + Send + 'a>>;

/// The one operation the handler needs from a [`DeadLetterStore`], erased so a
/// route bundle of any dependency type can carry it.
pub(crate) trait RecordDeadLetters: Send + Sync {
    fn record<'a>(&'a self, dead: &'a DeadLetter) -> RecordFuture<'a>;
}

impl<S: DeadLetterStore> RecordDeadLetters for S {
    fn record<'a>(&'a self, dead: &'a DeadLetter) -> RecordFuture<'a> {
        Box::pin(self.record_dead_letter(dead))
    }
}

/// Where a route bundle's service records its dead letters.
pub(crate) type DeadLetterRecords = Arc<dyn RecordDeadLetters>;

/// The handler's dependency: the store, and whose dead letters to record.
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
    /// consumer is the service's group, scoped by the subscriber (a
    /// projector) when there is one. A service without a name runs its
    /// consumers without a group.
    fn owns(&self, dead: &DeadLetter) -> bool {
        match (&self.service, &dead.subscriber) {
            (Some(service), Some(scope)) => dead.consumer == format!("{service}-{scope}"),
            (Some(service), None) => dead.consumer == *service,
            (None, _) => dead.consumer.is_empty(),
        }
    }

    /// The route bundle with the handler.
    pub(crate) fn routes(self) -> Routes<Self> {
        Routes::from_dependencies(self)
            .event(DEAD_LETTER_EVENT)
            .handle(record)
    }
}

async fn record(ctx: &Context<'_, DeadLetterRecorder>) -> Result<Value, HandlerError> {
    let dead: DeadLetter = serde_json::from_slice(&ctx.message().payload)
        .map_err(|error| HandlerError::DecodeFailed(format!("dead letter: {error}")))?;
    let recorder = ctx.dependencies();
    if !recorder.owns(&dead) {
        return Ok(Value::Null);
    }
    match recorder.records.record(&dead).await {
        Ok(true) => {}
        Ok(false) => return Ok(Value::Null),
        // The dead letter of a dead letter this handler could not record:
        // failing again would dead-letter it again, a chain with no end.
        // Stop at the first link and say so (without the error, which can
        // carry the record's data).
        Err(error) if dead.message.name() == DEAD_LETTER_EVENT => {
            tracing::error!(
                dead_letter_id = %dead.id(),
                consumer = %dead.consumer,
                retry_class = ?error.kind(),
                "a dead letter of the dead-letter recorder could not be recorded; it is dropped"
            );
            return Ok(Value::Null);
        }
        Err(error) => return Err(error.into()),
    }
    let message = &dead.message;
    // The failure's text (`dead.reason`) can carry payload or tenant data:
    // it is stored for the operator, never logged.
    tracing::error!(
        dead_letter_id = %dead.id(),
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
        recorder.service.as_deref(),
        if recorder.consumed.contains(message.name()) {
            message.name()
        } else {
            crate::telemetry::metric_values::UNKNOWN_MESSAGE
        },
        crate::telemetry::transport_failure_class(dead.error_kind),
    );
    Ok(Value::Null)
}
