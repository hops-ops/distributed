//! RabbitMQ bus: the bus contract over `RabbitBus` against a broker. Skips
//! when `AMQP_URL` is unset.

use common::env as env_support;
use common::ids::unique;
use common::transport::bus::{BusCapabilities, BusHarness, KindCapabilities};
use distributed::bus::RabbitBus;

/// One namespace (exchange and queue prefix) per test; every bus is its own
/// connection.
struct Rabbit {
    url: String,
    namespace: String,
}

impl BusHarness for Rabbit {
    type Bus = RabbitBus;

    const CAPABILITIES: BusCapabilities = BusCapabilities {
        // A command goes to the queue named by its name, declared on send so
        // nothing sent before a listener starts is lost; a listener of two
        // names reads two queues. Replicas poll a queue side by side; a
        // retry queues a copy that carries the count behind the queue's
        // other messages. (An ordered router's queue has one active consumer
        // and requeues a retry in its place.)
        commands: KindCapabilities {
            dedupes_ids: false,
            retry_holds_position: false,
            ordered_across_names: false,
            backoff_holds_position: false,
            replicas_work_side_by_side: true,
            ..KindCapabilities::LOG
        },
        // A group's events share one queue bound to every name it handles.
        events: KindCapabilities {
            dedupes_ids: false,
            retry_holds_position: false,
            backoff_holds_position: false,
            replicas_work_side_by_side: true,
            ..KindCapabilities::LOG
        },
        rebalance_may_redeliver: false,
        orders_a_group_across_replicas: true,
        added_metadata: &[],
    };

    async fn start() -> Option<Self> {
        Some(Self {
            url: env_support::require_service("AMQP_URL", "rabbitmq transport test")?,
            namespace: unique("ns").to_lowercase(),
        })
    }

    async fn bus(&self) -> RabbitBus {
        RabbitBus::connect(&self.url)
            .namespace(&self.namespace)
            .await
            .expect("connect bus")
    }
}

common::bus_conformance_tests!(Rabbit);
#[cfg(all(feature = "sqlite", feature = "graphql"))]
common::projector_conformance_tests!(Rabbit);

/// A dead letter is kept in the namespace's durable `dead-letters` queue
/// even when no group subscribes to dead letters (a topic exchange drops an
/// event no queue is bound for), as a persistent message, so it outlives a
/// broker restart.
#[tokio::test]
async fn a_dead_letter_is_kept_with_no_subscriber() {
    use distributed::bus::{
        Bus as _, BusConsumer as _, DeadLetter, Handlers, Message, MessageKind, RunOptions,
        TransportError,
    };
    use lapin::options::BasicGetOptions;
    use std::sync::Arc;

    let Some(harness) = <Rabbit as BusHarness>::start().await else {
        return;
    };
    let bus = harness.bus().await;
    bus.send_message(
        Message::new("conformance.ship", MessageKind::Command, b"{}".to_vec()).with_id("poison"),
    )
    .await
    .expect("send");
    let router = Arc::new(
        Handlers::new()
            .named("rabbit-dead")
            .on_command("conformance.ship", |_: &Message| async {
                Err::<(), _>(TransportError::permanent("never"))
            }),
    );
    tokio::time::timeout(
        std::time::Duration::from_secs(120),
        bus.listen(router, RunOptions::until_idle()),
    )
    .await
    .expect("the consumer returned")
    .expect("the consumer drains");

    let connection =
        lapin::Connection::connect(&harness.url, lapin::ConnectionProperties::default())
            .await
            .expect("connect");
    let channel = connection.create_channel().await.expect("channel");
    let kept = channel
        .basic_get(
            format!("{}.dead-letters", harness.namespace)
                .as_str()
                .into(),
            BasicGetOptions { no_ack: true },
        )
        .await
        .expect("the dead-letter queue exists")
        .expect("the dead letter is in it");
    let dead: DeadLetter = serde_json::from_slice(&kept.delivery.data).expect("a dead letter");
    assert_eq!(dead.message.id(), Some("poison"));
    assert!(dead.reason.contains("never"), "{}", dead.reason);
    assert_eq!(
        *kept.delivery.properties.delivery_mode(),
        Some(PERSISTENT),
        "a transient message is dropped when the broker restarts"
    );
}

/// `delivery_mode` of a message the broker writes to disk.
const PERSISTENT: u8 = 2;

/// A [`Handlers`](distributed::bus::Handlers) router that is
/// [ordered](distributed::bus::MessageRouter::ordered), as a stream-ordered
/// projector's consumer is.
struct Ordered(distributed::bus::Handlers);

impl distributed::bus::MessageRouter for Ordered {
    fn consumer_group(&self) -> Option<&str> {
        self.0.consumer_group()
    }

    fn handles(&self, kind: distributed::bus::MessageKind, name: &str) -> bool {
        self.0.handles(kind, name)
    }

    fn subscription_plan(&self) -> distributed::bus::SubscriptionPlan {
        self.0.subscription_plan()
    }

    fn dispatch(
        &self,
        message: &distributed::bus::Message,
    ) -> impl std::future::Future<Output = Result<(), distributed::bus::TransportError>> + Send
    {
        self.0.dispatch(message)
    }

    fn ordered(&self) -> bool {
        true
    }
}

/// Declare `queue` durable with no arguments, as an earlier version did.
async fn declare_plain(url: &str, queue: &str) {
    let connection = lapin::Connection::connect(url, lapin::ConnectionProperties::default())
        .await
        .expect("connect");
    let channel = connection.create_channel().await.expect("channel");
    channel
        .queue_declare(
            queue.into(),
            lapin::options::QueueDeclareOptions {
                durable: true,
                ..Default::default()
            },
            lapin::types::FieldTable::default(),
        )
        .await
        .expect("declare");
}

/// Queues declared by something else without `x-single-active-consumer`:
/// the dead-letter queue (never single-active) keeps taking dead letters,
/// and an ordered group's queue is refused with a permanent error that says
/// what to do. The broker closes the channel of a refused declaration, and
/// the bus keeps publishing.
#[tokio::test]
async fn a_queue_declared_with_other_arguments_is_refused_and_publishing_goes_on() {
    use distributed::bus::{
        Bus as _, BusConsumer as _, DeadLetter, Handlers, Message, MessageKind, RunOptions,
        TransportError, TransportErrorKind, DEAD_LETTER_EVENT,
    };
    use std::sync::Arc;

    let Some(harness) = <Rabbit as BusHarness>::start().await else {
        return;
    };
    let ns = &harness.namespace;
    declare_plain(&harness.url, &format!("{ns}.dead-letters")).await;
    declare_plain(&harness.url, &format!("{ns}.evt.rabbit-ordered.ordered")).await;
    let bus = harness.bus().await;
    let dead_letter = || {
        let dead = DeadLetter {
            message: Message::new("conformance.ship", MessageKind::Command, b"{}".to_vec())
                .with_id("poison"),
            reason: "never".into(),
            consumer: "rabbit-ordered".into(),
            subscriber: None,
            error_kind: TransportErrorKind::Permanent,
            attempts: 1,
            failed_at_ms: 1,
        };
        Message::new(
            DEAD_LETTER_EVENT,
            MessageKind::Event,
            serde_json::to_vec(&dead).unwrap(),
        )
        .with_id(uuid::Uuid::now_v7().to_string())
    };
    bus.publish_message(dead_letter())
        .await
        .expect("a dead letter goes to the plain dead-letter queue");

    let router = Arc::new(Ordered(
        Handlers::new()
            .named("rabbit-ordered")
            .on_event("conformance.shipped", |_: &Message| async {
                Ok::<(), TransportError>(())
            }),
    ));
    let error = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        bus.subscribe(router, RunOptions::until_idle()),
    )
    .await
    .expect("the consumer returned")
    .expect_err("the plain queue is refused to an ordered group");
    assert!(error.is_permanent(), "{error}");
    let text = error.to_string();
    assert!(
        text.contains(&format!("{ns}.evt.rabbit-ordered.ordered")),
        "{text}"
    );
    assert!(text.contains("deleted"), "{text}");

    bus.publish_message(
        Message::new("conformance.shipped", MessageKind::Event, b"{}".to_vec()).with_id("after"),
    )
    .await
    .expect("an event is published after the refusal");
    bus.send_message(
        Message::new("conformance.ship", MessageKind::Command, b"{}".to_vec()).with_id("after"),
    )
    .await
    .expect("a command is sent after the refusal");
    bus.publish_message(dead_letter())
        .await
        .expect("a dead letter is published after the refusal");
}

/// A group switching between unordered and ordered gets a queue of its own
/// for the new mode (`{ns}.evt.{group}.ordered` when ordered), declared and
/// bound beside the old one instead of refused: both queues take every
/// event published once both are bound, so the old queue can be retired
/// after the new one is in place.
#[tokio::test]
async fn a_group_switching_mode_gets_a_queue_beside_the_old_one() {
    use distributed::bus::{Bus as _, Handlers, Message, MessageKind, TransportError};
    use lapin::options::{BasicGetOptions, QueueDeleteOptions};

    let Some(harness) = <Rabbit as BusHarness>::start().await else {
        return;
    };
    let ns = &harness.namespace;
    let handlers = || {
        Handlers::new()
            .named("rabbit-switch")
            .on_event("conformance.shipped", |_: &Message| async {
                Ok::<(), TransportError>(())
            })
    };
    let bus = harness.bus().await;
    bus.ensure_subscription(&handlers())
        .await
        .expect("the unordered group's queue");
    bus.ensure_subscription(&Ordered(handlers()))
        .await
        .expect("the ordered group's queue is declared beside the unordered one");
    bus.publish_message(
        Message::new("conformance.shipped", MessageKind::Event, b"{}".to_vec()).with_id("both"),
    )
    .await
    .expect("publish");

    let connection =
        lapin::Connection::connect(&harness.url, lapin::ConnectionProperties::default())
            .await
            .expect("connect");
    let channel = connection.create_channel().await.expect("channel");
    for queue in [
        format!("{ns}.evt.rabbit-switch"),
        format!("{ns}.evt.rabbit-switch.ordered"),
    ] {
        let got = channel
            .basic_get(queue.as_str().into(), BasicGetOptions { no_ack: true })
            .await
            .expect("the queue exists")
            .unwrap_or_else(|| panic!("`{queue}` holds the event"));
        assert_eq!(got.delivery.routing_key.as_str(), "conformance.shipped");
        channel
            .queue_delete(queue.as_str().into(), QueueDeleteOptions::default())
            .await
            .expect("delete");
    }
}

/// An ordered consumer of several queues whose consumer of one queue the
/// broker cancels (here: the queue is deleted) ends its run with an error,
/// so it is restarted, instead of reading the other queues alone.
#[tokio::test]
async fn a_cancelled_consumer_ends_an_ordered_run() {
    use distributed::bus::{
        Bus as _, BusConsumer as _, Handlers, Message, MessageKind, RunOptions, Shutdown,
        TransportError,
    };
    use std::sync::Arc;

    let Some(harness) = <Rabbit as BusHarness>::start().await else {
        return;
    };
    let bus = harness.bus().await;
    let handled = Arc::new(tokio::sync::Notify::new());
    let router = {
        let handled = handled.clone();
        Arc::new(Ordered(
            Handlers::new()
                .named("rabbit-cancelled")
                .on_command("conformance.ship", move |_: &Message| {
                    handled.notify_one();
                    async { Ok::<(), TransportError>(()) }
                })
                .on_command("conformance.pack", |_: &Message| async {
                    Ok::<(), TransportError>(())
                }),
        ))
    };
    let listening = {
        let bus = harness.bus().await;
        tokio::spawn(async move {
            bus.listen(router, RunOptions::until_shutdown(Shutdown::new()))
                .await
        })
    };
    bus.send_message(
        Message::new("conformance.ship", MessageKind::Command, b"{}".to_vec()).with_id("first"),
    )
    .await
    .expect("send");
    tokio::time::timeout(std::time::Duration::from_secs(60), handled.notified())
        .await
        .expect("the consumer runs");

    let connection =
        lapin::Connection::connect(&harness.url, lapin::ConnectionProperties::default())
            .await
            .expect("connect");
    let channel = connection.create_channel().await.expect("channel");
    channel
        .queue_delete(
            format!("{}.cmd.conformance.pack", harness.namespace)
                .as_str()
                .into(),
            lapin::options::QueueDeleteOptions::default(),
        )
        .await
        .expect("delete");

    let ended = tokio::time::timeout(std::time::Duration::from_secs(30), listening)
        .await
        .expect("the run ends when the broker cancels a consumer")
        .expect("the run did not panic");
    let error = ended.expect_err("it ends with an error");
    assert!(error.to_string().contains("cancelled"), "{error}");
}
