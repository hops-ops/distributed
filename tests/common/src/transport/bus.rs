//! The bus contract as one suite that every `Bus + BusConsumer` runs.
//!
//! The contract is written down in `docs/bus-contract.md`. A transport joins
//! the suite by implementing [`BusHarness`] and calling
//! `bus_conformance_tests!(TheHarness);` in its test target.
//!
//! Where transports legitimately differ, the harness declares it in
//! [`BusHarness::CAPABILITIES`] and the scenario checks the declared
//! behaviour, whichever way it goes. Nothing is left out silently.
//!
//! Every consumer names its group through its router
//! ([`Handlers::named`]), never through the bus, so one scenario reads the
//! same on every transport. Event scenarios first drain an empty subscription
//! for each group: the group then exists on every transport, so events
//! published afterwards reach it. (RabbitMQ drops events no queue is bound
//! for.)
//!
//! Nothing here waits on a timer to make a test pass. A consumer that runs
//! until shutdown is shut down by its own handler once it has seen what the
//! scenario expects; the one timeout ([`GUARD`]) only turns a hang into a
//! failure.

use std::collections::BTreeMap;
use std::future::{ready, Future, Ready};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use distributed::bus::{
    Bus, BusConsumer, DeadLetter, Handlers, RetryBackoff, RunOptions, Shutdown, TransportError,
    TransportErrorKind, DEAD_LETTER_EVENT,
};
use distributed::bus::{Message, MessageKind};
use distributed::outbox_worker::{SOURCE_AGGREGATE_ID, SOURCE_AGGREGATE_TYPE};
use tracing::Level;

use crate::logs::{capture, LogLine};

/// How a test target connects its transport.
pub trait BusHarness: Sized {
    type Bus: Bus + BusConsumer + 'static;

    /// Where this transport differs from the others.
    const CAPABILITIES: BusCapabilities;

    /// Set up an isolated transport (fresh database, namespace or stream).
    /// `None` when the service this transport needs is not configured.
    fn start() -> impl Future<Output = Option<Self>>;

    /// A connected bus with no consumer group of its own. Every bus of one
    /// harness shares the same queues and logs.
    fn bus(&self) -> impl Future<Output = Self::Bus>;
}

/// The declared differences between transports.
#[derive(Clone, Copy, Debug)]
pub struct BusCapabilities {
    /// How `send` / `listen` behaves.
    pub commands: KindCapabilities,
    /// How `publish` / `subscribe` behaves.
    pub events: KindCapabilities,
    /// While consumers of one group join or leave, a message one of them has
    /// handled but not yet acknowledged may be delivered to another (Kafka's
    /// partition rebalance). Without it, competing consumers handle each
    /// message exactly once.
    pub rebalance_may_redeliver: bool,
    /// Replicas of an [ordered](distributed::bus::MessageRouter::ordered)
    /// router's group, and a replica that takes over from one that died
    /// holding a delivery, keep the order the group is delivered in: a later
    /// message never goes out while an earlier one is held or handed back.
    /// Stream-ordered projections need it (see
    /// `projector_conformance_tests!`).
    pub orders_a_group_across_replicas: bool,
    /// Metadata keys the transport adds to every delivery (Knative's
    /// CloudEvent `source`). Everything else a consumer receives is what
    /// was sent.
    pub added_metadata: &'static [&'static str],
}

/// The declared behaviour of one message kind.
#[derive(Clone, Copy, Debug)]
pub struct KindCapabilities {
    /// A stable message id produced twice is stored once. Otherwise both
    /// copies are delivered, identical, and the consumer's inbox removes the
    /// second.
    pub dedupes_ids: bool,
    /// A message retried at once is delivered again before the messages
    /// behind it. Otherwise a later message may overtake it.
    pub retry_holds_position: bool,
    /// Messages of different names are delivered in the order they were
    /// produced. Otherwise only each name keeps its own order.
    pub ordered_across_names: bool,
    /// Every delivery of a message is counted, so
    /// [`RunOptions::with_max_attempts`] gives up on the delivery it names.
    /// Otherwise the count stays low and the limit is never reached.
    pub counts_attempts: bool,
    /// The count survives the consumer: a new consumer of the group (another
    /// process, or the same one restarted) continues it. Otherwise each
    /// consumer counts from 1, and a consumer that keeps restarting before
    /// the limit never reaches it.
    pub counts_attempts_across_consumers: bool,
    /// A redelivery waits for the backoff the runner asked for. Otherwise
    /// the message is delivered again at once.
    pub honours_backoff: bool,
    /// A message waiting out a retry backoff keeps its place: nothing behind
    /// it is handled before it succeeds or is given up on. Otherwise a later
    /// message is handled before its next attempt, so one failing message
    /// does not hold up its group.
    pub backoff_holds_position: bool,
    /// Replicas of one group handle its messages at the same time. Otherwise
    /// one replica reads at a time (a group lease, one partition) and the
    /// others stand by.
    pub replicas_work_side_by_side: bool,
}

impl KindCapabilities {
    /// One ordered log or queue for the kind that stores a stable id once.
    pub const LOG: Self = Self {
        dedupes_ids: true,
        retry_holds_position: true,
        ordered_across_names: true,
        counts_attempts: true,
        counts_attempts_across_consumers: true,
        honours_backoff: true,
        backoff_holds_position: true,
        replicas_work_side_by_side: false,
    };
}

impl BusCapabilities {
    fn of(&self, kind: MessageKind) -> KindCapabilities {
        match kind {
            MessageKind::Command => self.commands,
            MessageKind::Event => self.events,
        }
    }
}

/// Turns a hung consumer into a failed test. Never what a test waits for.
const GUARD: Duration = Duration::from_secs(120);

const COMMAND: &str = "conformance.ship";
const EVENT: &str = "conformance.shipped";
/// A second name of each kind, for the cross-name scenarios.
const OTHER_COMMAND: &str = "conformance.pack";
const OTHER_EVENT: &str = "conformance.packed";
const GROUP: &str = "conformance";
const OTHER_GROUP: &str = "conformance-audit";
const DEAD_LETTER_GROUP: &str = "conformance-dead-letters";

fn name_for(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Command => COMMAND,
        MessageKind::Event => EVENT,
    }
}

fn other_name_for(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Command => OTHER_COMMAND,
        MessageKind::Event => OTHER_EVENT,
    }
}

fn message(kind: MessageKind, id: &str) -> Message {
    Message::new(name_for(kind), kind, b"{}".to_vec()).with_id(id)
}

async fn produce<B: Bus>(bus: &B, message: Message) {
    match message.kind {
        MessageKind::Command => bus.send_message(message).await.expect("send command"),
        MessageKind::Event => bus.publish_message(message).await.expect("publish event"),
    }
}

async fn produce_all<B: Bus>(bus: &B, kind: MessageKind, ids: &[String]) {
    for id in ids {
        produce(bus, message(kind, id)).await;
    }
}

fn numbered(prefix: &str, total: usize) -> Vec<String> {
    (0..total).map(|n| format!("{prefix}{n}")).collect()
}

/// The ids a consumer handled, in the order it handled them.
#[derive(Clone, Default)]
struct Handled(Arc<Mutex<Vec<String>>>);

impl Handled {
    fn push(&self, message: &Message) -> usize {
        let mut handled = self.0.lock().unwrap();
        handled.push(message.id().unwrap_or_default().to_string());
        handled.len()
    }

    fn ids(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    fn sorted(&self) -> Vec<String> {
        let mut ids = self.ids();
        ids.sort();
        ids
    }
}

/// A router for `group` that runs `handle` for every name in `names`.
fn handlers<F>(kind: MessageKind, group: &str, names: &[&str], handle: F) -> Arc<Handlers>
where
    F: Fn(&Message) -> Result<(), TransportError> + Clone + Send + Sync + 'static,
{
    let mut handlers = Handlers::new().named(group);
    for name in names {
        let handle = handle.clone();
        let handler = move |message: &Message| -> Ready<Result<(), TransportError>> {
            ready(handle(message))
        };
        handlers = match kind {
            MessageKind::Command => handlers.on_command(*name, handler),
            MessageKind::Event => handlers.on_event(*name, handler),
        };
    }
    Arc::new(handlers)
}

/// A router for `group` that records every message of `names` it handles.
fn recording(kind: MessageKind, group: &str, names: &[&str], handled: &Handled) -> Arc<Handlers> {
    let handled = handled.clone();
    handlers(kind, group, names, move |message| {
        handled.push(message);
        Ok(())
    })
}

async fn consume<B: BusConsumer>(
    bus: &B,
    kind: MessageKind,
    router: Arc<Handlers>,
    options: RunOptions,
) -> Result<(), TransportError> {
    let run = async {
        match kind {
            MessageKind::Command => bus.listen(router, options).await,
            MessageKind::Event => bus.subscribe(router, options).await,
        }
    };
    tokio::time::timeout(GUARD, run)
        .await
        .expect("the consumer returned")
}

/// Run `router` until it is idle.
async fn drain<B: BusConsumer>(bus: &B, kind: MessageKind, router: Arc<Handlers>) {
    consume(bus, kind, router, RunOptions::until_idle())
        .await
        .expect("the consumer drains");
}

/// Make `group` exist for `names` before anything is published to them.
async fn establish<B: BusConsumer>(bus: &B, kind: MessageKind, group: &str, names: &[&str]) {
    if kind == MessageKind::Command {
        return;
    }
    drain(bus, kind, handlers(kind, group, names, |_| Ok(()))).await;
}

/// Id, payload, metadata and content type arrive as they were sent.
pub async fn message_round_trips_unchanged<H: BusHarness>(harness: &H, kind: MessageKind) {
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;

    let mut sent = Message::new(name_for(kind), kind, br#"{"n":1}"#.to_vec())
        .with_id("m1")
        .with_metadata("x-tenant", "acme");
    sent.content_type = "application/vnd.conformance+json".to_string();
    produce(&bus, sent).await;

    let seen = Arc::new(Mutex::new(Vec::new()));
    let store = seen.clone();
    drain(
        &bus,
        kind,
        handlers(kind, GROUP, &[name_for(kind)], move |message| {
            store.lock().unwrap().push(message.clone());
            Ok(())
        }),
    )
    .await;

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "delivered once");
    let received = &seen[0];
    assert_eq!(received.name(), name_for(kind));
    assert_eq!(received.kind, kind);
    assert_eq!(received.id(), Some("m1"));
    assert_eq!(received.payload(), br#"{"n":1}"#);
    assert_eq!(received.content_type, "application/vnd.conformance+json");
    let added = H::CAPABILITIES.added_metadata;
    for key in added {
        assert!(received.metadata(key).is_some(), "{key} is added");
    }
    let sent: Vec<_> = received
        .metadata
        .iter()
        .filter(|(key, _)| !added.contains(&key.as_str()))
        .cloned()
        .collect();
    assert_eq!(
        sent,
        vec![("x-tenant".to_string(), "acme".to_string())],
        "user metadata survives and no wire header leaks into it"
    );
}

/// Metadata naming a reserved wire header is refused at the publish
/// boundary, in any letter case, before anything reaches the transport.
pub async fn reserved_header_override_is_refused<H: BusHarness>(harness: &H, kind: MessageKind) {
    let bus = harness.bus().await;
    for key in [
        "x-distributed-id",
        "X-Distributed-Kind",
        "x-distributed-content-type",
        "X-DISTRIBUTED-NAME",
        "x-distributed-failed-deliveries",
    ] {
        let forged = message(kind, "forged").with_metadata(key, "command");
        let error = match kind {
            MessageKind::Command => bus.send_message(forged).await,
            MessageKind::Event => bus.publish_message(forged).await,
        }
        .expect_err("a reserved metadata key is refused");
        assert!(error.is_permanent(), "{key}: {error}");
    }
}

/// Consumers of one group share the work: run side by side, they handle each
/// message once between them, and acknowledge it, so the group's next run
/// finds nothing. For commands this is point-to-point delivery; for events,
/// competition inside a group.
pub async fn one_group_shares_the_work<H: BusHarness>(harness: &H, kind: MessageKind) {
    let producer = harness.bus().await;
    establish(&producer, kind, GROUP, &[name_for(kind)]).await;
    let expected = numbered("w", 8);
    produce_all(&producer, kind, &expected).await;

    let handled = Handled::default();
    let shutdown = Shutdown::new();
    let replica = || {
        let (handled, shutdown, total) = (handled.clone(), shutdown.clone(), expected.len());
        handlers(kind, GROUP, &[name_for(kind)], move |message| {
            if handled.push(message) >= total {
                shutdown.trigger();
            }
            Ok(())
        })
    };
    let (a, b) = (harness.bus().await, harness.bus().await);
    let (ra, rb) = tokio::join!(
        consume(
            &a,
            kind,
            replica(),
            RunOptions::until_shutdown(shutdown.clone())
        ),
        consume(
            &b,
            kind,
            replica(),
            RunOptions::until_shutdown(shutdown.clone())
        ),
    );
    ra.expect("replica a stops cleanly");
    rb.expect("replica b stops cleanly");

    let mut distinct = handled.sorted();
    distinct.dedup();
    assert_eq!(distinct, expected, "every message was handled");
    if !H::CAPABILITIES.rebalance_may_redeliver {
        assert_eq!(handled.sorted(), expected, "and handled once");
    }

    let again = Handled::default();
    drain(
        &harness.bus().await,
        kind,
        recording(kind, GROUP, &[name_for(kind)], &again),
    )
    .await;
    assert_eq!(again.ids(), Vec::<String>::new(), "all were acknowledged");
}

/// Replicas of one group work side by side where the transport declares it:
/// each replica holds one message until the other holds one too, which only
/// happens when both are handling a message at once.
pub async fn replicas_of_a_group_work_side_by_side<H: BusHarness>(harness: &H, kind: MessageKind) {
    if !H::CAPABILITIES.of(kind).replicas_work_side_by_side {
        return;
    }
    let producer = harness.bus().await;
    establish(&producer, kind, GROUP, &[name_for(kind)]).await;
    let expected = numbered("s", 2);
    produce_all(&producer, kind, &expected).await;

    let handled = Handled::default();
    let alone = Arc::new(Mutex::new(Vec::<String>::new()));
    let both = Arc::new(tokio::sync::Barrier::new(2));
    let shutdown = Shutdown::new();
    let replica = || {
        let (handled, alone, both, shutdown) = (
            handled.clone(),
            alone.clone(),
            both.clone(),
            shutdown.clone(),
        );
        let handle = move |message: &Message| {
            let (handled, alone, both, shutdown, message) = (
                handled.clone(),
                alone.clone(),
                both.clone(),
                shutdown.clone(),
                message.clone(),
            );
            async move {
                if tokio::time::timeout(SIDE_BY_SIDE, both.wait())
                    .await
                    .is_err()
                {
                    let id = message.id().unwrap_or_default().to_string();
                    alone.lock().unwrap().push(id);
                }
                if handled.push(&message) >= 2 {
                    shutdown.trigger();
                }
                Ok::<(), TransportError>(())
            }
        };
        let handlers = Handlers::new().named(GROUP);
        Arc::new(match kind {
            MessageKind::Command => handlers.on_command(name_for(kind), handle),
            MessageKind::Event => handlers.on_event(name_for(kind), handle),
        })
    };
    let (a, b) = (harness.bus().await, harness.bus().await);
    let (ra, rb) = tokio::join!(
        consume(
            &a,
            kind,
            replica(),
            RunOptions::until_shutdown(shutdown.clone())
        ),
        consume(
            &b,
            kind,
            replica(),
            RunOptions::until_shutdown(shutdown.clone())
        ),
    );
    ra.expect("replica a stops cleanly");
    rb.expect("replica b stops cleanly");
    assert_eq!(handled.sorted(), expected, "each message handled once");
    assert_eq!(
        alone.lock().unwrap().clone(),
        Vec::<String>::new(),
        "no replica handled a message while the other stood by"
    );
}

/// How long a replica waits for the other one to hold a message too.
const SIDE_BY_SIDE: Duration = Duration::from_secs(20);

/// Every group sees every event.
pub async fn every_group_sees_every_event<H: BusHarness>(harness: &H) {
    let kind = MessageKind::Event;
    let producer = harness.bus().await;
    for group in [GROUP, OTHER_GROUP] {
        establish(&producer, kind, group, &[EVENT]).await;
    }
    let expected = numbered("e", 4);
    produce_all(&producer, kind, &expected).await;

    for group in [GROUP, OTHER_GROUP] {
        let handled = Handled::default();
        drain(
            &harness.bus().await,
            kind,
            recording(kind, group, &[EVENT], &handled),
        )
        .await;
        assert_eq!(handled.ids(), expected, "group {group} sees every event");
    }
}

/// The group named by the consumer keeps its position between runs: a
/// second run of the group starts after the events the first acknowledged.
pub async fn a_named_group_keeps_its_position<H: BusHarness>(harness: &H) {
    let kind = MessageKind::Event;
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[EVENT]).await;
    produce_all(&bus, kind, &numbered("first", 2)).await;

    let first = Handled::default();
    drain(&bus, kind, recording(kind, GROUP, &[EVENT], &first)).await;
    assert_eq!(first.ids(), numbered("first", 2));

    produce_all(&bus, kind, &numbered("second", 2)).await;
    let second = Handled::default();
    drain(
        &harness.bus().await,
        kind,
        recording(kind, GROUP, &[EVENT], &second),
    )
    .await;
    assert_eq!(second.ids(), numbered("second", 2));
}

/// Fails `id` the first time it is handled, with a retryable error.
fn fail_first(
    id: &'static str,
    handled: &Handled,
) -> impl Fn(&Message) -> Result<(), TransportError> + Clone + Send + Sync + 'static {
    let attempts = Arc::new(Mutex::new(BTreeMap::<String, u32>::new()));
    let handled = handled.clone();
    move |message| {
        let this = message.id().unwrap_or_default().to_string();
        let attempt = {
            let mut attempts = attempts.lock().unwrap();
            let attempt = attempts.entry(this.clone()).or_default();
            *attempt += 1;
            *attempt
        };
        if this == id && attempt == 1 {
            return Err(TransportError::retryable("not yet"));
        }
        handled.push(message);
        Ok(())
    }
}

/// A retryable failure is delivered again, once, and the messages behind it
/// are still delivered.
pub async fn retryable_failure_is_redelivered<H: BusHarness>(harness: &H, kind: MessageKind) {
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    produce(&bus, message(kind, "flaky")).await;
    produce(&bus, message(kind, "next")).await;

    let handled = Handled::default();
    drain(
        &bus,
        kind,
        handlers(
            kind,
            GROUP,
            &[name_for(kind)],
            fail_first("flaky", &handled),
        ),
    )
    .await;

    assert_eq!(
        handled.sorted(),
        vec!["flaky".to_string(), "next".to_string()]
    );
}

/// A failed delivery that will be retried is logged once, at `warn`, with
/// the consumer, the message's name and id, the attempt, the error and its
/// kind, and the backoff chosen. The runner logs it above the transport, so
/// every bus logs the same line.
pub async fn retried_delivery_is_logged<H: BusHarness>(harness: &H, kind: MessageKind) {
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    produce(&bus, message(kind, "flaky")).await;

    let handled = Handled::default();
    let router = handlers(
        kind,
        GROUP,
        &[name_for(kind)],
        fail_first("flaky", &handled),
    );
    let (consumed, logs) = capture(consume(&bus, kind, router, RunOptions::until_idle())).await;
    consumed.expect("the consumer drains");
    assert_eq!(
        handled.ids(),
        vec!["flaky".to_string()],
        "then it succeeded"
    );

    let retried = logs.containing("will be redelivered");
    assert_eq!(retried.len(), 1, "one line per failed attempt: {retried:?}");
    let line = &retried[0];
    assert_eq!(line.level, Level::WARN);
    assert_failed_delivery(line, kind, "flaky", "retryable");
    #[cfg(not(feature = "failure-logs"))]
    assert!(line.field("error").unwrap().contains("not yet"), "{line:?}");
    // `until_idle` redelivers at once.
    assert_eq!(line.field("backoff_ms"), Some("0"));
}

/// The fields every failed-delivery line carries, on a consumer with no
/// projector (so no `subscriber`) on its first attempt.
fn assert_failed_delivery(line: &LogLine, kind: MessageKind, id: &str, error_kind: &str) {
    assert_eq!(line.field("consumer"), Some(GROUP), "{line:?}");
    assert_eq!(line.field("subscriber"), None, "{line:?}");
    #[cfg(not(feature = "failure-logs"))]
    {
        assert_eq!(line.field("message_name"), Some(name_for(kind)), "{line:?}");
        assert_eq!(line.field("message_id"), Some(id), "{line:?}");
    }
    #[cfg(feature = "failure-logs")]
    {
        let _ = (kind, id);
        assert_eq!(line.field("operation"), Some("delivery"));
        for key in ["message_name", "message_id", "error"] {
            assert_eq!(line.field(key), None);
        }
    }
    assert_eq!(line.field("attempt"), Some("1"), "{line:?}");
    assert_eq!(line.field("error_kind"), Some(error_kind), "{line:?}");
}

/// A message that keeps failing with a retryable error is given up on its
/// `max_attempts`th delivery: dead-lettered with the attempts it took, not
/// delivered again, and the messages behind it are delivered. Where the bus
/// cannot count deliveries this is declared, and the message is retried
/// past the limit until it succeeds.
pub async fn retries_stop_at_max_attempts<H: BusHarness>(harness: &H, kind: MessageKind) {
    const MAX_ATTEMPTS: u32 = 3;
    // The poison message succeeds on its fifth delivery, past the limit, so a
    // bus that never reaches the limit shows it instead of hanging.
    const SUCCEEDS_ON: u32 = 5;
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    establish(
        &harness.bus().await,
        MessageKind::Event,
        DEAD_LETTER_GROUP,
        &[DEAD_LETTER_EVENT],
    )
    .await;
    produce(&bus, message(kind, "poison")).await;
    produce(&bus, message(kind, "ok")).await;

    let calls = Arc::new(Mutex::new(0u32));
    let handled = Handled::default();
    let router = {
        let (calls, handled) = (calls.clone(), handled.clone());
        handlers(kind, GROUP, &[name_for(kind)], move |message| {
            if message.id() == Some("poison") {
                let mut calls = calls.lock().unwrap();
                *calls += 1;
                if *calls < SUCCEEDS_ON {
                    return Err(TransportError::retryable("still down"));
                }
            }
            handled.push(message);
            Ok(())
        })
    };
    consume(
        &bus,
        kind,
        router,
        RunOptions::until_idle().with_max_attempts(MAX_ATTEMPTS),
    )
    .await
    .expect("the consumer drains");

    let dead = stored_dead_letters(harness).await;
    if H::CAPABILITIES.of(kind).counts_attempts {
        assert_eq!(
            *calls.lock().unwrap(),
            MAX_ATTEMPTS,
            "delivered up to the limit"
        );
        assert_eq!(handled.ids(), vec!["ok".to_string()]);
        assert_eq!(dead.len(), 1, "one dead letter was stored");
        assert_eq!(dead[0].message.id(), Some("poison"));
        assert_eq!(dead[0].attempts, MAX_ATTEMPTS);
        assert!(dead[0].reason.contains("still down"), "{}", dead[0].reason);
        assert_eq!(dead[0].error_kind, TransportErrorKind::Retryable);
        assert_eq!(dead[0].consumer, GROUP);
        assert_failed_recently(&dead[0]);
    } else {
        assert_eq!(
            *calls.lock().unwrap(),
            SUCCEEDS_ON,
            "the limit is not reached"
        );
        assert_eq!(
            handled.sorted(),
            vec!["ok".to_string(), "poison".to_string()]
        );
        assert!(dead.is_empty(), "{dead:?}");
    }
}

/// A consumer that fails a message twice and stops, and a new consumer of the
/// group that takes over: where the bus declares it, the new consumer
/// continues the attempt count, so the message is given up on its
/// `max_attempts`th delivery in all. Otherwise the new consumer loses at
/// least part of the count and delivers it more often.
pub async fn attempts_are_counted_across_consumers<H: BusHarness>(harness: &H, kind: MessageKind) {
    const MAX_ATTEMPTS: u32 = 4;
    // Twice, so a bus that only flags a redelivery (and counts it as the
    // second delivery) shows that it lost the count.
    const FIRST_CONSUMER_FAILS: u32 = 2;
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    establish(
        &harness.bus().await,
        MessageKind::Event,
        DEAD_LETTER_GROUP,
        &[DEAD_LETTER_EVENT],
    )
    .await;
    produce(&bus, message(kind, "poison")).await;

    let shutdown = Shutdown::new();
    let first = {
        let (shutdown, calls) = (shutdown.clone(), Arc::new(Mutex::new(0u32)));
        handlers(kind, GROUP, &[name_for(kind)], move |_| {
            let mut calls = calls.lock().unwrap();
            *calls += 1;
            if *calls == FIRST_CONSUMER_FAILS {
                shutdown.trigger();
            }
            Err(TransportError::retryable("still down"))
        })
    };
    consume(
        &bus,
        kind,
        first,
        RunOptions::until_shutdown(shutdown)
            .with_backoff(RetryBackoff::immediate())
            .with_max_attempts(MAX_ATTEMPTS),
    )
    .await
    .expect("the first consumer stops on shutdown");

    // Another consumer of the group, on its own connection, takes over.
    let calls = Arc::new(Mutex::new(0u32));
    let second = {
        let calls = calls.clone();
        handlers(kind, GROUP, &[name_for(kind)], move |_| {
            *calls.lock().unwrap() += 1;
            Err(TransportError::retryable("still down"))
        })
    };
    consume(
        &harness.bus().await,
        kind,
        second,
        RunOptions::until_idle().with_max_attempts(MAX_ATTEMPTS),
    )
    .await
    .expect("the second consumer drains");

    let dead = stored_dead_letters(harness).await;
    assert_eq!(dead.len(), 1, "one dead letter was stored: {dead:?}");
    assert_eq!(dead[0].message.id(), Some("poison"));
    assert_eq!(dead[0].attempts, MAX_ATTEMPTS);
    let calls = *calls.lock().unwrap();
    if H::CAPABILITIES.of(kind).counts_attempts_across_consumers {
        assert_eq!(
            calls,
            MAX_ATTEMPTS - FIRST_CONSUMER_FAILS,
            "the second consumer continued the count"
        );
    } else {
        assert!(
            calls > MAX_ATTEMPTS - FIRST_CONSUMER_FAILS,
            "the second consumer counted afresh: {calls} deliveries"
        );
    }
}

/// A redelivery waits at least the backoff the runner asked for, where the
/// bus declares it does. The check is a lower bound, so a slow machine
/// cannot fail it.
pub async fn redelivery_waits_for_the_backoff<H: BusHarness>(harness: &H, kind: MessageKind) {
    const BACKOFF: Duration = Duration::from_millis(300);
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    produce(&bus, message(kind, "slow")).await;

    let calls = Arc::new(Mutex::new(Vec::new()));
    // A delayed redelivery is not visible yet, so an idle drain would stop
    // before it: run until the handler has seen the redelivery.
    let shutdown = Shutdown::new();
    let router = {
        let (calls, shutdown) = (calls.clone(), shutdown.clone());
        handlers(kind, GROUP, &[name_for(kind)], move |_| {
            let mut calls = calls.lock().unwrap();
            calls.push(std::time::Instant::now());
            if calls.len() == 1 {
                return Err(TransportError::retryable("not yet"));
            }
            shutdown.trigger();
            Ok(())
        })
    };
    consume(
        &bus,
        kind,
        router,
        RunOptions::until_shutdown(shutdown).with_backoff(RetryBackoff::new(BACKOFF, BACKOFF)),
    )
    .await
    .expect("the consumer stops on shutdown");

    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 2, "failed once, then succeeded");
    if H::CAPABILITIES.of(kind).honours_backoff {
        let waited = calls[1] - calls[0];
        assert!(waited >= BACKOFF, "redelivered after {waited:?}");
    }
}

/// `failed_at_ms` is a time during this test run, not a default.
fn assert_failed_recently(dead: &DeadLetter) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    assert!(
        dead.failed_at_ms <= now_ms && now_ms - dead.failed_at_ms < GUARD.as_millis() as u64 * 2,
        "failed at {} ms, now {now_ms} ms",
        dead.failed_at_ms
    );
}

/// Every dead letter stored on the bus so far, read by a dead-letter group.
async fn stored_dead_letters<H: BusHarness>(harness: &H) -> Vec<DeadLetter> {
    let stored = Arc::new(Mutex::new(Vec::new()));
    let store = stored.clone();
    drain(
        &harness.bus().await,
        MessageKind::Event,
        handlers(
            MessageKind::Event,
            DEAD_LETTER_GROUP,
            &[DEAD_LETTER_EVENT],
            move |message| {
                let dead: DeadLetter =
                    serde_json::from_slice(message.payload()).expect("dead letter payload decodes");
                store.lock().unwrap().push(dead);
                Ok(())
            },
        ),
    )
    .await;
    let stored = stored.lock().unwrap().clone();
    stored
}

/// Reordered delivery: whether a message retried at once can be overtaken
/// by the one behind it is declared, and holds.
pub async fn retried_message_keeps_its_declared_position<H: BusHarness>(
    harness: &H,
    kind: MessageKind,
) {
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    let sent = numbered("r", 3);
    produce_all(&bus, kind, &sent).await;

    let handled = Handled::default();
    drain(
        &bus,
        kind,
        handlers(kind, GROUP, &[name_for(kind)], fail_first("r0", &handled)),
    )
    .await;

    if H::CAPABILITIES.of(kind).retry_holds_position {
        assert_eq!(handled.ids(), sent, "the retried message kept its place");
    } else {
        assert_eq!(handled.sorted(), sent, "each delivered once, in any order");
    }
}

/// A message waiting out its retry backoff holds up the messages behind it
/// only where the transport declares it. Otherwise the next message is
/// handled before the failing one's next attempt.
pub async fn a_message_in_backoff_holds_its_place_as_declared<H: BusHarness>(
    harness: &H,
    kind: MessageKind,
) {
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    produce(&bus, message(kind, "stuck")).await;
    produce(&bus, message(kind, "next")).await;

    const ATTEMPTS: u32 = 3;
    let handled = Handled::default();
    let shutdown = Shutdown::new();
    let router = {
        let (handled, shutdown) = (handled.clone(), shutdown.clone());
        handlers(kind, GROUP, &[name_for(kind)], move |message| {
            let seen = handled.push(message);
            if seen == ATTEMPTS as usize + 1 {
                shutdown.trigger();
            }
            if message.id() == Some("stuck") {
                return Err(TransportError::retryable("not yet"));
            }
            Ok(())
        })
    };
    let backoff = Duration::from_millis(300);
    consume(
        &bus,
        kind,
        router,
        RunOptions::until_shutdown(shutdown)
            .with_backoff(RetryBackoff::new(backoff, backoff))
            .with_max_attempts(ATTEMPTS),
    )
    .await
    .expect("the consumer stops on shutdown");

    let handled = handled.ids();
    let next = handled.iter().position(|id| id == "next");
    let last_stuck = handled.iter().rposition(|id| id == "stuck");
    assert_eq!(handled.len(), ATTEMPTS as usize + 1, "{handled:?}");
    if H::CAPABILITIES.of(kind).backoff_holds_position {
        assert_eq!(next, Some(ATTEMPTS as usize), "next waited: {handled:?}");
    } else {
        assert!(
            next < last_stuck,
            "next went ahead of the message in backoff: {handled:?}"
        );
    }
}

/// A permanent failure is stored on the bus as a dead letter, is not
/// delivered again, and does not hold up the messages behind it.
pub async fn permanent_failure_is_dead_lettered<H: BusHarness>(harness: &H, kind: MessageKind) {
    let poison = message(kind, "poison");
    let reason = dead_letter_scenario(harness, kind, poison, |message| {
        if message.id() == Some("poison") {
            Err(TransportError::permanent("unprocessable"))
        } else {
            Ok(())
        }
    })
    .await;
    assert!(reason.contains("unprocessable"), "{reason}");
}

/// A payload the handler cannot decode is a permanent failure: dead-lettered
/// once, and the messages behind it are handled.
pub async fn undecodable_payload_is_dead_lettered<H: BusHarness>(harness: &H, kind: MessageKind) {
    let garbage = Message::new(name_for(kind), kind, vec![0xff, 0xfe, b'{']).with_id("poison");
    let reason = dead_letter_scenario(harness, kind, garbage, |message| {
        serde_json::from_slice::<serde_json::Value>(message.payload())
            .map(|_| ())
            .map_err(|error| TransportError::permanent(format!("undecodable: {error}")))
    })
    .await;
    assert!(reason.contains("undecodable"), "{reason}");
}

/// Produce `poison` then a good message, run `handle` twice, and check the
/// poison message was dead-lettered once and the good one handled once.
/// Returns the dead letter's reason.
async fn dead_letter_scenario<H, F>(
    harness: &H,
    kind: MessageKind,
    poison: Message,
    handle: F,
) -> String
where
    H: BusHarness,
    F: Fn(&Message) -> Result<(), TransportError> + Clone + Send + Sync + 'static,
{
    let bus = harness.bus().await;
    let dead_letters = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    establish(
        &dead_letters,
        MessageKind::Event,
        DEAD_LETTER_GROUP,
        &[DEAD_LETTER_EVENT],
    )
    .await;
    produce(&bus, poison).await;
    produce(&bus, message(kind, "ok")).await;

    let handled = Handled::default();
    let router = || {
        let (handled, handle) = (handled.clone(), handle.clone());
        handlers(kind, GROUP, &[name_for(kind)], move |message| {
            handle(message)?;
            handled.push(message);
            Ok(())
        })
    };
    let ((), logs) = capture(drain(&bus, kind, router())).await;
    let dead_lettered = logs.containing("dead-lettering");
    assert_eq!(dead_lettered.len(), 1, "{dead_lettered:?}");
    assert_eq!(dead_lettered[0].level, Level::ERROR);
    assert_failed_delivery(&dead_lettered[0], kind, "poison", "permanent");
    // A second run finds nothing: the poison message was acknowledged.
    drain(&bus, kind, router()).await;
    assert_eq!(handled.ids(), vec!["ok".to_string()]);

    let stored = Arc::new(Mutex::new(Vec::new()));
    let store = stored.clone();
    drain(
        &dead_letters,
        MessageKind::Event,
        handlers(
            MessageKind::Event,
            DEAD_LETTER_GROUP,
            &[DEAD_LETTER_EVENT],
            move |message| {
                store.lock().unwrap().push(message.clone());
                Ok(())
            },
        ),
    )
    .await;
    let stored = stored.lock().unwrap();
    assert_eq!(stored.len(), 1, "one dead letter was stored");
    let dead: DeadLetter =
        serde_json::from_slice(stored[0].payload()).expect("dead letter payload decodes");
    assert_eq!(dead.message.id(), Some("poison"));
    assert_eq!(dead.message.name(), name_for(kind));
    assert_eq!(dead.attempts, 1);
    assert_eq!(dead.consumer, GROUP, "the consumer is named");
    assert_eq!(
        dead.subscriber, None,
        "a handler consumer has no subscriber"
    );
    assert_eq!(dead.error_kind, TransportErrorKind::Permanent);
    assert_failed_recently(&dead);
    dead.reason
}

/// One stream's messages of different names reach a consumer of both names
/// in the order they were produced (`packed` before `shipped`), when the
/// transport declares it; each name keeps its own order regardless.
pub async fn one_stream_keeps_its_order_across_names<H: BusHarness>(
    harness: &H,
    kind: MessageKind,
) {
    let names = [other_name_for(kind), name_for(kind)];
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &names).await;
    let mut sent = Vec::new();
    for n in 0..3 {
        for name in names {
            let id = format!("{name}-{n}");
            let message = Message::new(name, kind, b"{}".to_vec())
                .with_id(&id)
                .with_metadata(SOURCE_AGGREGATE_TYPE, "conformance")
                .with_metadata(SOURCE_AGGREGATE_ID, "stream-1");
            produce(&bus, message).await;
            sent.push(id);
        }
    }

    let handled = Handled::default();
    drain(&bus, kind, recording(kind, GROUP, &names, &handled)).await;

    let handled = handled.ids();
    if H::CAPABILITIES.of(kind).ordered_across_names {
        assert_eq!(handled, sent, "produced order across names");
    } else {
        for name in names {
            let of = |ids: &[String]| {
                ids.iter()
                    .filter(|id| id.starts_with(&format!("{name}-")))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            assert_eq!(of(&handled), of(&sent), "{name} keeps its own order");
        }
    }
}

/// Duplicate delivery: the same message produced twice is stored once where
/// the transport dedupes stable ids; otherwise both copies arrive, identical,
/// so a consumer's inbox can drop the second.
pub async fn a_duplicate_is_stored_once_or_delivered_identically<H: BusHarness>(
    harness: &H,
    kind: MessageKind,
) {
    let bus = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    let original = Message::new(name_for(kind), kind, br#"{"n":7}"#.to_vec()).with_id("dup");
    produce(&bus, original.clone()).await;
    produce(&bus, original.clone()).await;
    produce(&bus, message(kind, "after")).await;

    let seen = Arc::new(Mutex::new(Vec::new()));
    let store = seen.clone();
    drain(
        &bus,
        kind,
        handlers(kind, GROUP, &[name_for(kind)], move |message| {
            store.lock().unwrap().push(message.clone());
            Ok(())
        }),
    )
    .await;

    let seen = seen.lock().unwrap();
    let copies: Vec<&Message> = seen.iter().filter(|m| m.id() == Some("dup")).collect();
    let expected = if H::CAPABILITIES.of(kind).dedupes_ids {
        1
    } else {
        2
    };
    assert_eq!(copies.len(), expected, "copies of the duplicate delivered");
    for copy in copies {
        assert_eq!(copy.payload(), original.payload());
        assert_eq!(copy.name(), original.name());
    }
    assert_eq!(
        seen.iter().filter(|m| m.id() == Some("after")).count(),
        1,
        "the message behind the duplicate is delivered once"
    );
}

/// A running consumer stays up while the transport is quiet, handles a
/// message produced later, and returns `Ok` when shut down.
pub async fn quiet_consumer_runs_until_shutdown<H: BusHarness>(harness: &H, kind: MessageKind) {
    let bus = harness.bus().await;
    let producer = harness.bus().await;
    establish(&bus, kind, GROUP, &[name_for(kind)]).await;
    produce(&producer, message(kind, "early")).await;

    let handled = Handled::default();
    let shutdown = Shutdown::new();
    let (early_tx, early_rx) = tokio::sync::oneshot::channel::<()>();
    let early_tx = Arc::new(Mutex::new(Some(early_tx)));
    let router = {
        let (handled, shutdown) = (handled.clone(), shutdown.clone());
        handlers(kind, GROUP, &[name_for(kind)], move |message| {
            handled.push(message);
            match message.id() {
                Some("early") => {
                    if let Some(tx) = early_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                }
                _ => shutdown.trigger(),
            }
            Ok(())
        })
    };
    let run = consume(
        &bus,
        kind,
        router,
        RunOptions::until_shutdown(shutdown.clone()),
    );
    let drive = async {
        // The consumer has handled everything there was; produce the next.
        early_rx
            .await
            .expect("the consumer handled the early message");
        produce(&producer, message(kind, "late")).await;
    };
    let (result, ()) = tokio::join!(run, drive);
    result.expect("shutdown ends the run cleanly");
    assert_eq!(handled.ids(), vec!["early".to_string(), "late".to_string()]);
}

/// Instantiate the bus contract for one [`BusHarness`].
#[macro_export]
macro_rules! bus_conformance_tests {
    ($harness:ty) => {
        mod bus_conformance {
            use super::*;
            use distributed::bus::MessageKind;
            use $crate::transport::bus::{self as suite, BusHarness};

            macro_rules! scenario {
                ($name:ident, $scenario:ident, $kind:ident) => {
                    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                    async fn $name() {
                        let Some(harness) = <$harness as BusHarness>::start().await else {
                            return;
                        };
                        suite::$scenario(&harness, MessageKind::$kind).await;
                    }
                };
                ($name:ident, $scenario:ident) => {
                    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                    async fn $name() {
                        let Some(harness) = <$harness as BusHarness>::start().await else {
                            return;
                        };
                        suite::$scenario(&harness).await;
                    }
                };
            }

            scenario!(
                command_round_trips_unchanged,
                message_round_trips_unchanged,
                Command
            );
            scenario!(
                event_round_trips_unchanged,
                message_round_trips_unchanged,
                Event
            );
            scenario!(
                command_reserved_header_is_refused,
                reserved_header_override_is_refused,
                Command
            );
            scenario!(
                event_reserved_header_is_refused,
                reserved_header_override_is_refused,
                Event
            );
            scenario!(
                commands_are_point_to_point_in_a_group,
                one_group_shares_the_work,
                Command
            );
            scenario!(
                events_compete_inside_a_group,
                one_group_shares_the_work,
                Event
            );
            scenario!(
                command_replicas_work_side_by_side,
                replicas_of_a_group_work_side_by_side,
                Command
            );
            scenario!(
                event_replicas_work_side_by_side,
                replicas_of_a_group_work_side_by_side,
                Event
            );
            scenario!(
                command_in_backoff_holds_its_place_as_declared,
                a_message_in_backoff_holds_its_place_as_declared,
                Command
            );
            scenario!(
                event_in_backoff_holds_its_place_as_declared,
                a_message_in_backoff_holds_its_place_as_declared,
                Event
            );
            scenario!(events_fan_out_to_every_group, every_group_sees_every_event);
            scenario!(
                named_group_keeps_its_position,
                a_named_group_keeps_its_position
            );
            scenario!(
                retryable_command_is_redelivered,
                retryable_failure_is_redelivered,
                Command
            );
            scenario!(
                retryable_event_is_redelivered,
                retryable_failure_is_redelivered,
                Event
            );
            scenario!(
                retried_command_is_logged,
                retried_delivery_is_logged,
                Command
            );
            scenario!(retried_event_is_logged, retried_delivery_is_logged, Event);
            scenario!(
                command_retries_stop_at_max_attempts,
                retries_stop_at_max_attempts,
                Command
            );
            scenario!(
                event_retries_stop_at_max_attempts,
                retries_stop_at_max_attempts,
                Event
            );
            scenario!(
                command_attempts_are_counted_across_consumers,
                attempts_are_counted_across_consumers,
                Command
            );
            scenario!(
                event_attempts_are_counted_across_consumers,
                attempts_are_counted_across_consumers,
                Event
            );
            scenario!(
                command_redelivery_waits_for_the_backoff,
                redelivery_waits_for_the_backoff,
                Command
            );
            scenario!(
                event_redelivery_waits_for_the_backoff,
                redelivery_waits_for_the_backoff,
                Event
            );
            scenario!(
                retried_command_keeps_declared_position,
                retried_message_keeps_its_declared_position,
                Command
            );
            scenario!(
                retried_event_keeps_declared_position,
                retried_message_keeps_its_declared_position,
                Event
            );
            scenario!(
                permanent_command_failure_is_dead_lettered,
                permanent_failure_is_dead_lettered,
                Command
            );
            scenario!(
                permanent_event_failure_is_dead_lettered,
                permanent_failure_is_dead_lettered,
                Event
            );
            scenario!(
                undecodable_command_is_dead_lettered,
                undecodable_payload_is_dead_lettered,
                Command
            );
            scenario!(
                undecodable_event_is_dead_lettered,
                undecodable_payload_is_dead_lettered,
                Event
            );
            scenario!(
                commands_keep_order_across_names,
                one_stream_keeps_its_order_across_names,
                Command
            );
            scenario!(
                events_keep_order_across_names,
                one_stream_keeps_its_order_across_names,
                Event
            );
            scenario!(
                duplicate_command_is_deduped_or_identical,
                a_duplicate_is_stored_once_or_delivered_identically,
                Command
            );
            scenario!(
                duplicate_event_is_deduped_or_identical,
                a_duplicate_is_stored_once_or_delivered_identically,
                Event
            );
            scenario!(
                quiet_command_consumer_runs_until_shutdown,
                quiet_consumer_runs_until_shutdown,
                Command
            );
            scenario!(
                quiet_event_consumer_runs_until_shutdown,
                quiet_consumer_runs_until_shutdown,
                Event
            );
        }
    };
}
