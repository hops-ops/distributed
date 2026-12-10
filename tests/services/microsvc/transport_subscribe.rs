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

    /// Dead letters of `orders` recorded straight in `repo` and requested,
    /// as an operator leaves them: `evt-0` .. `evt-{n-1}`, oldest first.
    async fn requested(repo: &InMemoryRepository, n: usize) -> Vec<String> {
        let store = repo.outbox_store();
        let mut ids = Vec::new();
        for i in 0..n {
            let dead = distributed::bus::DeadLetter {
                message: Message::from(
                    OutboxMessage::create(format!("evt-{i}"), PLACED, b"{}".to_vec()).unwrap(),
                ),
                reason: "a dependency was down".into(),
                consumer: "orders".into(),
                subscriber: None,
                error_kind: distributed::bus::TransportErrorKind::Retryable,
                attempts: 3,
                failed_at_ms: 1_000 + i as u64,
            };
            store.record_dead_letter(&dead.id(), &dead).await.unwrap();
            store.request_redrive(&dead.id()).await.unwrap();
            ids.push(dead.id());
        }
        ids
    }

    /// A replica of `orders` over `repo` whose handler takes `takes`,
    /// recording each start in `started`, and whose redrives are cut off
    /// after `timeout`.
    fn replica(
        repo: &InMemoryRepository,
        timeout: Duration,
        takes: Duration,
        started: Arc<Mutex<Vec<String>>>,
    ) -> Service {
        Service::new()
            .named("orders")
            .redrive_timeout(timeout)
            .routes(
                Routes::for_stores(repo.clone(), repo.clone())
                    .event(PLACED)
                    .handle(move |ctx: &Context<_>| {
                        let id = ctx.message().id().unwrap_or_default().to_owned();
                        started.lock().unwrap().push(id);
                        async move {
                            tokio::time::sleep(takes).await;
                            Ok(Value::Null)
                        }
                    }),
            )
            .with_bus(InMemoryBus::new())
    }

    fn start(service: Service, shutdown: &Shutdown) -> tokio::task::JoinHandle<()> {
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            service
                .run(RunOptions::until_shutdown(shutdown))
                .await
                .unwrap()
        })
    }

    async fn statuses(repo: &InMemoryRepository, ids: &[String]) -> Vec<DeadLetterStatus> {
        let store = repo.outbox_store();
        let mut statuses = Vec::new();
        for id in ids {
            statuses.push(store.dead_letter(id).await.unwrap().unwrap().status);
        }
        statuses
    }

    async fn wait_for(repo: &InMemoryRepository, ids: &[String], status: DeadLetterStatus) {
        // Hang guard only.
        tokio::time::timeout(Duration::from_secs(30), async {
            while statuses(repo, ids)
                .await
                .iter()
                .any(|actual| *actual != status)
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("every row {status}"));
    }

    /// Two replicas redriving one consumer's rows each dispatch a row at
    /// most once, even when the rows together take far longer than a
    /// claim's lease (here 2 s: ten rows of 300 ms). A replica claims one row
    /// at a time, so it never acts on a claim that expired.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_replicas_redrive_each_dead_letter_once() {
        let repo = InMemoryRepository::new();
        let ids = requested(&repo, 10).await;
        let started = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Shutdown::new();
        let replicas = [0, 1].map(|_| {
            let replica = replica(
                &repo,
                Duration::from_secs(1),
                Duration::from_millis(300),
                started.clone(),
            );
            start(replica, &shutdown)
        });
        wait_for(&repo, &ids, DeadLetterStatus::Redriven).await;
        shutdown.trigger();
        for replica in replicas {
            replica.await.unwrap();
        }
        let mut started = started.lock().unwrap().clone();
        started.sort();
        let mut expected: Vec<String> = (0..10).map(|i| format!("evt-{i}")).collect();
        expected.sort();
        assert_eq!(started, expected, "each row dispatched once");
    }

    /// A redrive still running at its timeout is cut off and the row is
    /// dead again with that as its failure, before its claim could expire:
    /// another replica never dispatches it meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_redrive_running_past_its_timeout_is_cut_off_and_dead_again() {
        let repo = InMemoryRepository::new();
        let ids = requested(&repo, 1).await;
        let started = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Shutdown::new();
        let replicas = [0, 1].map(|_| {
            let replica = replica(
                &repo,
                Duration::from_millis(300),
                Duration::from_secs(3600),
                started.clone(),
            );
            start(replica, &shutdown)
        });
        wait_for(&repo, &ids, DeadLetterStatus::Dead).await;
        // Past a lease (600 ms): nobody took the row over.
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        shutdown.trigger();
        for replica in replicas {
            replica.await.unwrap();
        }
        let record = repo
            .outbox_store()
            .dead_letter(&ids[0])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.status, DeadLetterStatus::Dead);
        assert!(
            record
                .dead_letter
                .reason
                .contains("did not finish within 300ms"),
            "{}",
            record.dead_letter.reason
        );
        assert_eq!(record.dead_letter.attempts, 4);
        assert_eq!(*started.lock().unwrap(), ["evt-0"]);
    }

    /// Shutdown stops the redrives: the dispatch in flight finishes, as a
    /// consumer finishes the delivery in hand, and nothing more is claimed.
    /// The rest stay requested for the next run.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn shutdown_finishes_the_redrive_in_flight_and_claims_no_more() {
        let repo = InMemoryRepository::new();
        let ids = requested(&repo, 4).await;
        let started = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Shutdown::new();
        let run = start(
            replica(
                &repo,
                Duration::from_secs(10),
                Duration::from_secs(1),
                started.clone(),
            ),
            &shutdown,
        );
        tokio::time::timeout(Duration::from_secs(30), async {
            while started.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        let triggered = std::time::Instant::now();
        shutdown.trigger();
        run.await.unwrap();
        let took = triggered.elapsed();
        assert!(
            took < Duration::from_millis(1_800),
            "the run ended {took:?} after shutdown"
        );
        assert_eq!(*started.lock().unwrap(), ["evt-0"]);
        assert_eq!(
            statuses(&repo, &ids).await,
            [
                DeadLetterStatus::Redriven,
                DeadLetterStatus::RedriveRequested,
                DeadLetterStatus::RedriveRequested,
                DeadLetterStatus::RedriveRequested
            ]
        );
    }

    /// A handler that never returns holds shutdown up no longer than the
    /// redrive timeout; its row is dead with the timeout as its failure.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hung_redrive_holds_shutdown_no_longer_than_its_timeout() {
        let repo = InMemoryRepository::new();
        let ids = requested(&repo, 2).await;
        let started = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Shutdown::new();
        let run = start(
            replica(
                &repo,
                Duration::from_millis(500),
                Duration::from_secs(3600),
                started.clone(),
            ),
            &shutdown,
        );
        tokio::time::timeout(Duration::from_secs(30), async {
            while started.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        shutdown.trigger();
        tokio::time::timeout(Duration::from_secs(5), run)
            .await
            .expect("the run ends once the hung dispatch times out")
            .unwrap();
        assert_eq!(
            statuses(&repo, &ids).await,
            [DeadLetterStatus::Dead, DeadLetterStatus::RedriveRequested]
        );
    }

    /// A dead-letter store whose writes all fail, counting them.
    #[derive(Clone, Default)]
    struct FailingStore(Arc<std::sync::atomic::AtomicUsize>);

    impl DeadLetterStore for FailingStore {
        async fn record_dead_letter(
            &self,
            _id: &str,
            _dead: &distributed::bus::DeadLetter,
        ) -> Result<bool, distributed::RepositoryError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(distributed::RepositoryError::Model(
                "the store is down".into(),
            ))
        }
        async fn dead_letters(
            &self,
            _status: Option<DeadLetterStatus>,
            _limit: usize,
        ) -> Result<Vec<distributed::dead_letters::DeadLetterRecord>, distributed::RepositoryError>
        {
            Ok(Vec::new())
        }
        async fn dead_letter(
            &self,
            _id: &str,
        ) -> Result<Option<distributed::dead_letters::DeadLetterRecord>, distributed::RepositoryError>
        {
            Ok(None)
        }
        async fn request_redrive(
            &self,
            id: &str,
        ) -> Result<RedriveRequest, distributed::RepositoryError> {
            Err(distributed::RepositoryError::NotFound { id: id.into() })
        }
        async fn discard_dead_letter(&self, id: &str) -> Result<(), distributed::RepositoryError> {
            Err(distributed::RepositoryError::NotFound { id: id.into() })
        }
        async fn prune_dead_letters(
            &self,
            _settled_before: std::time::SystemTime,
        ) -> Result<u64, distributed::RepositoryError> {
            Ok(0)
        }
        async fn claim_redrive(
            &self,
            _consumer: &str,
            _worker: &str,
            _lease: Duration,
        ) -> Result<Option<distributed::dead_letters::DeadLetterRecord>, distributed::RepositoryError>
        {
            Ok(None)
        }
        async fn settle_redrive(
            &self,
            _id: &str,
            _worker: &str,
            _outcome: &distributed::dead_letters::RedriveOutcome,
        ) -> Result<bool, distributed::RepositoryError> {
            Ok(false)
        }
    }

    /// A recorder whose store fails: its failure dead-letters the dead
    /// letter, and the recorder, failing on that one too, logs it and drops
    /// it instead of starting an endless chain. The run ends.
    #[tokio::test]
    async fn a_failing_recorder_drops_the_second_level_dead_letter() {
        let store = FailingStore::default();
        let bus = InMemoryBus::new();
        bus.publish_message(Message::from(
            OutboxMessage::create("evt-1", PLACED, b"{}".to_vec()).unwrap(),
        ))
        .await
        .unwrap();
        let service = Service::new()
            .named("orders")
            .routes(
                Routes::new()
                    .with_dead_letter_store(store.clone())
                    .with_dependencies(())
                    .event(PLACED)
                    .handle(|_: &Context<()>| async { Err(HandlerError::Rejected("no".into())) }),
            )
            .with_bus(bus);
        let (ran, logs) = common::logs::capture(async {
            tokio::time::timeout(
                Duration::from_secs(30),
                service.run(RunOptions::until_idle().with_max_attempts(1)),
            )
            .await
        })
        .await;
        ran.expect("the chain ends")
            .expect("the run settles every delivery");
        assert_eq!(
            store.0.load(Ordering::SeqCst),
            2,
            "the dead letter, then the dead letter of the dead letter"
        );
        let dropped =
            logs.containing("a dead letter of the dead-letter recorder could not be recorded");
        assert_eq!(dropped.len(), 1, "{dropped:?}");
        assert_eq!(dropped[0].field("consumer"), Some("orders"));
    }

    /// The dead-letter store survives the dependency builders in any order.
    #[tokio::test]
    async fn a_dead_letter_store_set_before_the_dependencies_is_kept() {
        type Build = fn(&InMemoryRepository) -> Service;
        let builds: [(&str, Build); 2] = [
            ("with_dependencies", |repo| {
                Service::new().named("orders").routes(
                    Routes::new()
                        .with_dead_letter_store(repo.outbox_store())
                        .with_dependencies(())
                        .event(PLACED)
                        .handle(|_: &Context<()>| async {
                            Err(HandlerError::Rejected("no".into()))
                        }),
                )
            }),
            ("with_repo", |repo| {
                Service::new().named("orders").routes(
                    Routes::new()
                        .with_dead_letter_store(repo.outbox_store())
                        .with_repo(distributed::AggregateRepository::<_, ()>::new(repo.clone()))
                        .event(PLACED)
                        .handle(|_: &Context<_>| async {
                            Err(HandlerError::Rejected("no".into()))
                        }),
                )
            }),
        ];
        for (builder, build) in builds {
            let repo = InMemoryRepository::new();
            let bus = InMemoryBus::new();
            bus.publish_message(Message::from(
                OutboxMessage::create("evt-1", PLACED, b"{}".to_vec()).unwrap(),
            ))
            .await
            .unwrap();
            build(&repo)
                .with_bus(bus)
                .run(RunOptions::until_idle())
                .await
                .unwrap();
            assert_eq!(
                repo.outbox_store()
                    .dead_letters(None, 10)
                    .await
                    .unwrap()
                    .len(),
                1,
                "{builder}"
            );
        }
    }
}
