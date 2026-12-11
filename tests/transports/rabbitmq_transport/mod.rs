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
        // names reads two queues. Every queue has one active consumer with a
        // prefetch of one, and a retry is requeued in its place. A requeue
        // keeps the message as it was, so the consumer that handed it back
        // keeps the count; another one counts it as a redelivery (2).
        commands: KindCapabilities {
            dedupes_ids: false,
            ordered_across_names: false,
            counts_attempts_across_consumers: false,
            ..KindCapabilities::LOG
        },
        // A group's events share one queue bound to every name it handles.
        events: KindCapabilities {
            dedupes_ids: false,
            counts_attempts_across_consumers: false,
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
