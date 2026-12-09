//! Where a consumer puts a message it has given up on.
//!
//! Dead-lettering is done by the runner, above the transport: it hands the
//! message and the reason to a [`DeadLetterSink`], and only when the sink has
//! stored it does it acknowledge the original delivery. No adapter implements
//! its own dead-letter operation.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use super::{Bus, Message, MessageKind, TransportError, TransportErrorKind};

/// Name of the event a [`PublishDeadLetters`] sink publishes.
pub const DEAD_LETTER_EVENT: &str = "distributed.dead_letter";

/// A message a consumer could not handle, and why.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeadLetter {
    /// The message exactly as it was delivered.
    pub message: Message,
    /// The failure that ended handling.
    pub reason: String,
    /// The consumer group that gave up, with its scope, or an empty string
    /// if it has none.
    pub consumer: String,
    /// The subscriber within the consumer that failed (a projector), if the
    /// consumer runs one; `None` for a service's handler consumer.
    pub subscriber: Option<String>,
    /// Whether the failure was retryable (and the attempts ran out) or
    /// permanent.
    pub error_kind: TransportErrorKind,
    /// How many times the message had been delivered to this consumer.
    pub attempts: u32,
    /// When the consumer gave up, in milliseconds since the Unix epoch.
    pub failed_at_ms: u64,
}

impl DeadLetter {
    /// The identity of this death: the consumer, the message id and the time
    /// it failed. A dead letter delivered twice has one id; a message that
    /// dies twice (redriven and failing again) has two.
    ///
    /// A message without an id is identified by the consumer and the time
    /// alone, so two such messages that die in the same millisecond in the
    /// same consumer share an id; [`PublishDeadLetters`] does not give such a
    /// dead letter this id.
    pub fn id(&self) -> String {
        format!(
            "dead-letter:{}:{}:{}",
            self.consumer,
            self.message.id().unwrap_or_default(),
            self.failed_at_ms
        )
    }
}

/// Durable storage for dead letters.
pub trait DeadLetterSink: Send + Sync {
    /// Store `dead`. The runner acknowledges the original delivery only after
    /// this returns `Ok`; on `Err` the delivery is retained and the run ends.
    fn dead_letter<'a>(
        &'a self,
        dead: DeadLetter,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'a>>;
}

/// Publishes each dead letter as a [`DEAD_LETTER_EVENT`] event.
///
/// The event payload is the JSON [`DeadLetter`]. When the message has an id,
/// the event's id is [`DeadLetter::id`], so a message that dies twice
/// (redriven, failing again) is stored twice, also on a broker that
/// deduplicates by id. A message without an id has no stable identity, so
/// its dead letter gets whatever id the bus assigns.
pub struct PublishDeadLetters<B>(pub B);

impl<B: Bus> DeadLetterSink for PublishDeadLetters<B> {
    fn dead_letter<'a>(
        &'a self,
        dead: DeadLetter,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'a>> {
        Box::pin(async move {
            let payload = serde_json::to_vec(&dead).map_err(|error| {
                TransportError::permanent(format!("encode dead letter: {error}"))
            })?;
            let mut event = Message::new(DEAD_LETTER_EVENT, MessageKind::Event, payload);
            if dead.message.id().is_some() {
                event = event.with_id(dead.id());
            }
            self.0.publish_message(event).await
        })
    }
}

/// Keeps dead letters in memory. For tests and the in-memory bus.
#[derive(Clone, Default)]
pub struct InMemoryDeadLetters(Arc<Mutex<Vec<DeadLetter>>>);

impl InMemoryDeadLetters {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every dead letter stored so far, oldest first.
    pub fn all(&self) -> Vec<DeadLetter> {
        match self.0.lock() {
            Ok(stored) => stored.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
}

impl DeadLetterSink for InMemoryDeadLetters {
    fn dead_letter<'a>(
        &'a self,
        dead: DeadLetter,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransportError>> + Send + 'a>> {
        Box::pin(async move {
            self.0
                .lock()
                .map_err(|_| TransportError::permanent("in-memory dead-letter lock poisoned"))?
                .push(dead);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::future::ready;

    use super::*;
    use crate::bus::{BusConsumer as _, Handlers, InMemoryBus, RunOptions, TransportErrorKind};

    fn dead_letter(failed_at_ms: u64) -> DeadLetter {
        DeadLetter {
            message: Message::new("orders.create", MessageKind::Command, b"{}".to_vec())
                .with_id("order-1"),
            reason: "the order cannot be created".into(),
            consumer: "billing".into(),
            subscriber: None,
            error_kind: TransportErrorKind::Permanent,
            attempts: 1,
            failed_at_ms,
        }
    }

    /// A message that dies twice (it was redelivered by hand and failed
    /// again) is stored twice: the dead letter's id is not only the
    /// consumer and the message id, which a deduplicating bus stores once.
    #[tokio::test]
    async fn a_message_that_dies_twice_is_stored_twice() {
        let bus = InMemoryBus::new();
        let read = || {
            let stored = Arc::new(Mutex::new(Vec::new()));
            let store = stored.clone();
            let router = Arc::new(Handlers::new().named("dead-letters").on_event(
                DEAD_LETTER_EVENT,
                move |message: &Message| {
                    store.lock().unwrap().push(message.clone());
                    ready(Ok(()))
                },
            ));
            (stored, router)
        };
        let (_, router) = read();
        bus.subscribe(router, RunOptions::until_idle())
            .await
            .unwrap();

        let sink = PublishDeadLetters(bus.clone());
        sink.dead_letter(dead_letter(1_000)).await.unwrap();
        sink.dead_letter(dead_letter(2_000)).await.unwrap();

        let (stored, router) = read();
        bus.subscribe(router, RunOptions::until_idle())
            .await
            .unwrap();
        let stored = stored.lock().unwrap();
        assert_eq!(stored.len(), 2, "{stored:?}");
        assert_ne!(stored[0].id(), stored[1].id());
    }
}
