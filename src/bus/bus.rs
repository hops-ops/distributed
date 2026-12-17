//! The ergonomic bus surface: `send`/`listen` (point-to-point commands) and
//! `publish`/`subscribe` (fan-out events), mirroring the Node `servicebus`
//! family (`rabbitbus`/`kafkabus`/`knativebus`).
//!
//! The surface is split so producing (uniform across every transport) and
//! consuming (a `run_source` loop for pull transports, but generated manifests
//! for Knative) stay coherent:
//!
//! - [`Bus`] — produce: `send` a command, `publish` an event. Every transport.
//! - [`BusConsumer`] — consume: `listen` for commands (competing), `subscribe`
//!   to events (fan-out). Pull transports only (in-memory, NATS, RabbitMQ,
//!   Kafka, Postgres). Knative consumes via generated Triggers + the HTTP
//!   ingress, so it implements only [`Bus`].
//!
//! A concrete `*Bus` implements both, so `bus.send/listen/publish/subscribe` all
//! work on it. `send`/`publish` lower to the transport's [`MessagePublisher`];
//! `listen`/`subscribe` build the transport's [`MessageSource`] with the
//! right topology and run it through the shared [`run_source`](super::run_source).

use std::future::Future;
use std::sync::Arc;

use super::{Message, MessageKind, MessageRouter, RunOptions, TransportError};

/// Produce side of the bus — uniform across every transport.
pub trait Bus: Send + Sync {
    /// Send a point-to-point command (1:1, competing consumers).
    ///
    /// Provided: wraps the payload in a [`MessageKind::Command`] message and
    /// delegates to [`send_message`](Self::send_message).
    fn send(
        &self,
        name: &str,
        payload: Vec<u8>,
    ) -> impl Future<Output = Result<(), TransportError>> + Send {
        self.send_message(Message::new(name, MessageKind::Command, payload))
    }

    /// Publish a fan-out event (1:N).
    ///
    /// Provided: wraps the payload in a [`MessageKind::Event`] message and
    /// delegates to [`publish_message`](Self::publish_message).
    fn publish(
        &self,
        name: &str,
        payload: Vec<u8>,
    ) -> impl Future<Output = Result<(), TransportError>> + Send {
        self.publish_message(Message::new(name, MessageKind::Event, payload))
    }

    /// Send a fully-formed command message (explicit id/metadata/content-type).
    fn send_message(
        &self,
        message: Message,
    ) -> impl Future<Output = Result<(), TransportError>> + Send;

    /// Publish a fully-formed event message.
    fn publish_message(
        &self,
        message: Message,
    ) -> impl Future<Output = Result<(), TransportError>> + Send;

    /// Send an outbox-derived command without direct producer telemetry.
    ///
    /// This default preserves downstream custom bus compatibility. Built-in
    /// buses override it to bypass their direct producer instrumentation so the
    /// outbox remains the authoritative producer signal for outbox rows.
    fn send_outbox_message(
        &self,
        message: Message,
    ) -> impl Future<Output = Result<(), TransportError>> + Send {
        self.send_message(message)
    }

    /// Publish an outbox-derived event without direct producer telemetry.
    ///
    /// See [`send_outbox_message`](Self::send_outbox_message) for why this
    /// exists as a provided compatibility method instead of a required trait
    /// method.
    fn publish_outbox_message(
        &self,
        message: Message,
    ) -> impl Future<Output = Result<(), TransportError>> + Send {
        self.publish_message(message)
    }
}

// Built-in buses implement the two raw methods once. Both the convenience
// methods and fully formed direct messages cross this boundary exactly once.
macro_rules! direct_producer {
    ($transport:expr) => {
        async fn send_message(&self, message: Message) -> Result<(), TransportError> {
            super::bus::produce($transport, "send", message, |msg| {
                self.send_outbox_message(msg)
            })
            .await
        }
        async fn publish_message(&self, message: Message) -> Result<(), TransportError> {
            super::bus::produce($transport, "publish", message, |msg| {
                self.publish_outbox_message(msg)
            })
            .await
        }
    };
}
pub(super) use direct_producer;

pub(super) async fn produce<F: Future<Output = Result<(), TransportError>> + Send>(
    transport: &'static str,
    operation: &'static str,
    message: Message,
    publish: impl FnOnce(Message) -> F,
) -> Result<(), TransportError> {
    #[cfg(not(feature = "otel"))]
    let _ = operation;
    #[cfg(not(any(feature = "otel", feature = "metrics")))]
    let _ = transport;
    #[cfg(feature = "metrics")]
    let (kind, started) = (message.kind, std::time::Instant::now());
    #[cfg(feature = "otel")]
    let result = {
        use tracing::Instrument as _;
        let span = tracing::info_span!(
            "distributed.transport.publish",
            otel.kind = "producer",
            distributed.transport.name = transport,
            distributed.bus.operation = operation,
            distributed.message.kind = message.kind.as_str(),
            distributed.producer.source = "direct",
            distributed.outcome = tracing::field::Empty
        );
        crate::trace_context::set_span_parent_from_metadata_if_no_current_span(
            &span,
            &message.metadata,
        );
        let result = publish(message).instrument(span.clone()).await;
        span.record(
            "distributed.outcome",
            if result.is_ok() {
                "published"
            } else {
                "failed"
            },
        );
        result
    };
    #[cfg(not(feature = "otel"))]
    let result = publish(message).await;
    #[cfg(feature = "metrics")]
    crate::metrics::registry().direct_publish(
        transport,
        kind,
        started.elapsed(),
        result.as_ref().err(),
    );
    result
}

/// Consume side of the bus — pull transports that run a [`run_source`] loop.
///
/// `listen`/`subscribe` derive the message names from the router's registered
/// handlers ([`MessageRouter::subscription_plan`]) and use
/// [`MessageRouter::consumer_group`] as the default durable consumer identity
/// when the bus was not configured with an explicit group. They then build the
/// transport's source with the matching topology and run it. Both run until the
/// source drains/stops.
///
/// [`run_source`]: super::run_source
pub trait BusConsumer: Send + Sync {
    /// Run `router` as a command listener: consume its command names with
    /// competing-consumer (point-to-point) semantics.
    fn listen<R: MessageRouter>(
        &self,
        router: Arc<R>,
        options: RunOptions,
    ) -> impl Future<Output = Result<(), TransportError>> + Send;

    /// Run `router` as an event subscriber: consume its event names with
    /// fan-out semantics.
    fn subscribe<R: MessageRouter>(
        &self,
        router: Arc<R>,
        options: RunOptions,
    ) -> impl Future<Output = Result<(), TransportError>> + Send;
}
