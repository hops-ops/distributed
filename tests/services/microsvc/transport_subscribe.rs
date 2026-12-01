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
