//! Bus transport tests — subscribe (pub/sub fan-out), over the async `InMemoryBus`.
//!
//! Events are published to the bus and drained into a subscribed `Service`,
//! proving the async bus facade dispatches pub/sub events end-to-end.

use std::sync::Arc;

use distributed::bus::{Bus, BusConsumer, InMemoryBus, RunOptions};
use distributed::bus::{Message, MessageKind};
use distributed::microsvc::{Context, HandlerError, Routes, Service};
use distributed::{AggregateBuilder, InMemoryRepository, Queueable};
use serde_json::{json, Value};

use crate::microsvc::handlers::{counter_state_message, Repo};
use crate::microsvc::models::counter::{Counter, CreateCounter, IncrementCounter};

const INITIALIZE: &str = "counter.initialize";
const INCREMENT: &str = "counter.increment";

async fn on_initialize(ctx: &Context<'_, Repo>) -> Result<Value, HandlerError> {
    let input = ctx.input::<CreateCounter>()?;
    if ctx.repo().get(&input.id).await?.is_some() {
        return Err(HandlerError::Rejected(format!(
            "counter {} already exists",
            input.id
        )));
    }
    let mut counter = Counter::default();
    counter.create(input.id.clone())?;
    let message = counter_state_message(&counter, "counter.initialized")?;
    ctx.repo().outbox(message).commit(&mut counter).await?;
    Ok(json!({ "id": input.id }))
}

async fn on_increment(ctx: &Context<'_, Repo>) -> Result<Value, HandlerError> {
    let input = ctx.input::<IncrementCounter>()?;
    let mut counter: Counter = ctx
        .repo()
        .get(&input.id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.id.clone()))?;
    counter.increment(input.amount)?;
    let message = counter_state_message(&counter, "counter.incremented")?;
    ctx.repo().outbox(message).commit(&mut counter).await?;
    Ok(json!({ "id": input.id, "value": counter.value }))
}

fn counter_service(store: InMemoryRepository) -> Arc<Service> {
    Arc::new(
        Service::new().routes(
            Routes::new()
                .with_repo(store.queued().aggregate::<Counter>())
                .event(INITIALIZE)
                .guarded(|ctx| ctx.has_fields(&["id"]), on_initialize)
                .event(INCREMENT)
                .guarded(|ctx| ctx.has_fields(&["id", "amount"]), on_increment),
        ),
    )
}

#[tokio::test]
async fn dispatches_from_pubsub() {
    let bus = InMemoryBus::new();
    let store = InMemoryRepository::new();
    let service = counter_service(store.clone());

    for (id, name, payload) in [
        ("evt-1", INITIALIZE, r#"{"id":"c1"}"#),
        ("evt-2", INCREMENT, r#"{"id":"c1","amount":10}"#),
        ("evt-3", INCREMENT, r#"{"id":"c1","amount":5}"#),
    ] {
        bus.publish_message(
            Message::new(name, MessageKind::Event, payload.as_bytes().to_vec()).with_id(id),
        )
        .await
        .expect("event should publish");
    }

    // Drain the published events into the subscriber (create, then the increments).
    bus.subscribe(service.clone(), RunOptions::until_idle())
        .await
        .expect("subscriber should drain the bus");

    let counter: Counter = store
        .queued()
        .aggregate::<Counter>()
        .get("c1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(counter.value, 15);
}

/// A long-running host's consumer loop runs with the options it is given:
/// an application can set its own attempt limit (or `u32::MAX` to wait for a
/// dependency however long it is down) and its own dead-letter sink.
#[cfg(feature = "runtime-tokio")]
#[tokio::test]
async fn the_consumer_loop_runs_with_the_options_it_is_given() {
    use distributed::bus::{InMemoryDeadLetters, RetryBackoff, Shutdown};
    use distributed::microsvc::spawn_service_consumer_loop_with;

    let bus = InMemoryBus::new();
    let calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let build = {
        let (bus, calls) = (bus.clone(), calls.clone());
        move || {
            let calls = calls.clone();
            Service::new()
                .named("loop-options")
                .routes(
                    Routes::new()
                        .with_dependencies(())
                        .event("dependency.needed")
                        .handle(move |_ctx: &Context<()>| {
                            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            async { Err::<Value, _>(HandlerError::Other("still down".into())) }
                        }),
                )
                .with_bus(bus.clone())
        }
    };
    bus.publish_message(
        Message::new("dependency.needed", MessageKind::Event, b"{}".to_vec()).with_id("e1"),
    )
    .await
    .unwrap();

    let shutdown = Shutdown::new();
    let dead_letters = Arc::new(InMemoryDeadLetters::new());
    let consumer = spawn_service_consumer_loop_with(
        build,
        RunOptions::until_shutdown(shutdown.clone())
            .with_max_attempts(2)
            .with_backoff(RetryBackoff::immediate())
            .with_dead_letters(dead_letters.clone()),
    );
    // Hang guard only: the dead letter is what is waited for.
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while dead_letters.all().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the message was given up on after two attempts");
    shutdown.trigger();
    consumer.await.unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(dead_letters.all()[0].attempts, 2);
}

/// The `order.placed` handlers of two services on one bus: `orders` fails
/// while `broken` is set, `billing` always succeeds. Each call is noted in
/// `seen` as `service:message id`.
#[cfg(feature = "runtime-tokio")]
mod dead_letters {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use distributed::bus::{Bus, InMemoryBus, Message, RunOptions, Shutdown};
    use distributed::dead_letters::{DeadLetterStatus, DeadLetterStore, RedriveRequest};
    use distributed::microsvc::{Context, HandlerError, Routes, Service};
    use distributed::outbox::OutboxMessage;
    use distributed::InMemoryRepository;
    use serde_json::Value;

    const PLACED: &str = "order.placed";

    #[derive(Clone)]
    struct Fixture {
        bus: InMemoryBus,
        orders: InMemoryRepository,
        billing: InMemoryRepository,
        broken: Arc<AtomicBool>,
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl Fixture {
        async fn new() -> Self {
            let fixture = Self {
                bus: InMemoryBus::new(),
                orders: InMemoryRepository::new(),
                billing: InMemoryRepository::new(),
                broken: Arc::new(AtomicBool::new(true)),
                seen: Arc::default(),
            };
            let message = Message::from(
                OutboxMessage::create("evt-1", PLACED, br#"{"order":"o-1"}"#.to_vec()).unwrap(),
            );
            fixture.bus.publish_message(message).await.unwrap();
            fixture
        }

        fn service(&self, name: &'static str) -> Service {
            let (seen, broken) = (self.seen.clone(), self.broken.clone());
            let repo = if name == "orders" {
                &self.orders
            } else {
                &self.billing
            };
            Service::new()
                .named(name)
                .routes(
                    Routes::for_stores(repo.clone(), repo.clone())
                        .event(PLACED)
                        .handle(move |ctx: &Context<_>| {
                            let id = ctx.message().id().unwrap_or_default().to_owned();
                            seen.lock().unwrap().push(format!("{name}:{id}"));
                            let fails = name == "orders" && broken.load(Ordering::SeqCst);
                            async move {
                                if fails {
                                    Err(HandlerError::Rejected("order o-1 for tenant t-9".into()))
                                } else {
                                    Ok(Value::Null)
                                }
                            }
                        }),
                )
                .with_bus(self.bus.clone())
        }

        async fn drain(&self, name: &'static str) {
            self.service(name)
                .run(RunOptions::until_idle())
                .await
                .expect("the run settles every delivery");
        }

        fn seen(&self, name: &str) -> Vec<String> {
            let prefix = format!("{name}:");
            self.seen
                .lock()
                .unwrap()
                .iter()
                .filter(|seen| seen.starts_with(&prefix))
                .cloned()
                .collect()
        }

        async fn only_dead_letter(&self) -> distributed::dead_letters::DeadLetterRecord {
            let mut rows = self
                .orders
                .outbox_store()
                .dead_letters(None, 10)
                .await
                .unwrap();
            assert_eq!(rows.len(), 1, "{rows:?}");
            rows.remove(0)
        }
    }

    /// A service records its own dead letters, once; another service on the
    /// same bus records none of them.
    #[tokio::test]
    async fn a_service_records_its_own_dead_letters() {
        let fixture = Fixture::new().await;
        let (_, logs) = common::logs::capture(async {
            fixture.drain("orders").await;
            fixture.drain("billing").await;
        })
        .await;

        let record = fixture.only_dead_letter().await;
        assert_eq!(record.status, DeadLetterStatus::Dead);
        assert_eq!(record.dead_letter.consumer, "orders");
        assert_eq!(record.dead_letter.message.id(), Some("evt-1"));
        assert_eq!(record.dead_letter.attempts, 1);
        assert!(record
            .dead_letter
            .reason
            .contains("order o-1 for tenant t-9"));
        assert!(
            fixture
                .billing
                .outbox_store()
                .dead_letters(None, 10)
                .await
                .unwrap()
                .is_empty(),
            "billing handled the message and records no one else's dead letters"
        );

        let recorded = logs.containing("a dead letter was recorded");
        assert_eq!(recorded.len(), 1, "{recorded:?}");
        let line = &recorded[0];
        assert_eq!(line.field("dead_letter_id"), Some(record.id.as_str()));
        assert_eq!(line.field("message_name"), Some(PLACED));
        assert_eq!(line.field("error_kind"), Some("permanent"));

        // Counted by service, message name and failure class: no ids, no text.
        #[cfg(feature = "metrics")]
        {
            let text = distributed::metrics::prometheus_text();
            let sample = text
                .lines()
                .find(|line| line.starts_with("distributed_dead_letters_recorded_total{"))
                .unwrap_or_else(|| panic!("{text}"));
            assert_eq!(
                sample,
                "distributed_dead_letters_recorded_total{service=\"orders\",message=\"order.placed\",failure_class=\"permanent\"} 1"
            );
            assert!(!text.contains("tenant t-9") && !text.contains("evt-1"));
        }
    }

    /// A redrive hands the stored message, with its original id, to the
    /// consumer that gave up on it and to nobody else. One that fails again
    /// leaves the row dead with the new failure; one that is handled leaves
    /// it redriven. Nothing new is recorded either way.
    #[tokio::test]
    async fn a_redrive_hands_the_message_back_to_its_consumer_only() {
        let fixture = Fixture::new().await;
        fixture.drain("orders").await;
        fixture.drain("billing").await;
        let store = fixture.orders.outbox_store();
        let id = fixture.only_dead_letter().await.id;

        // Still broken: dead again, with one more attempt.
        assert_eq!(
            store.request_redrive(&id).await.unwrap(),
            RedriveRequest::Requested
        );
        fixture.drain("orders").await;
        let again = fixture.only_dead_letter().await;
        assert_eq!(again.status, DeadLetterStatus::Dead);
        assert_eq!(again.dead_letter.attempts, 2);
        assert_eq!(again.redrives, 1);

        // Fixed: handled.
        fixture.broken.store(false, Ordering::SeqCst);
        store.request_redrive(&id).await.unwrap();
        fixture.drain("orders").await;
        fixture.drain("billing").await;
        let handled = fixture.only_dead_letter().await;
        assert_eq!(handled.status, DeadLetterStatus::Redriven);
        assert_eq!(handled.redrives, 2);

        assert_eq!(
            fixture.seen("orders"),
            ["orders:evt-1"; 3],
            "the original id, each time"
        );
        assert_eq!(
            fixture.seen("billing"),
            ["billing:evt-1"],
            "never handed to billing again"
        );
        // Requesting it again changes nothing.
        assert!(store.request_redrive(&id).await.is_err());
    }

    /// A long-running service picks a requested redrive up by itself, and
    /// the redrive loop stops with the service.
    #[tokio::test]
    async fn a_running_service_redrives_what_is_requested_and_stops_with_it() {
        let fixture = Fixture::new().await;
        fixture.drain("orders").await;
        fixture.broken.store(false, Ordering::SeqCst);
        let id = fixture.only_dead_letter().await.id;

        let shutdown = Shutdown::new();
        let running = tokio::spawn({
            let (service, shutdown) = (fixture.service("orders"), shutdown.clone());
            async move { service.run(RunOptions::until_shutdown(shutdown)).await }
        });
        let store = fixture.orders.outbox_store();
        store.request_redrive(&id).await.unwrap();
        // Hang guard only: the redrive is what is waited for.
        tokio::time::timeout(Duration::from_secs(30), async {
            while store.dead_letter(&id).await.unwrap().unwrap().status
                != DeadLetterStatus::Redriven
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the running service redrives the requested dead letter");
        shutdown.trigger();
        tokio::time::timeout(Duration::from_secs(30), running)
            .await
            .expect("the run, its redrive loop with it, ends on shutdown")
            .unwrap()
            .unwrap();
        assert_eq!(fixture.seen("orders"), ["orders:evt-1"; 2]);
    }
}
