# Outbox, bus and transports

How committed messages leave the process (the outbox), how they travel (the
service bus and its adapters), and how consumers settle them.

## Outbox Pattern

Each outbox message is a durable delivery row committed alongside your domain
entity. Aggregate event records are write-side replay history. A
domain-marked transition captures a separate canonical outward occurrence,
which is published only when the unit of work selects `publish_events()`.

```rust,ignore
let mut todo = Todo::default();
todo.entity.set_correlation_id("req-abc");
todo.initialize("todo-1".into(), "user-1".into(), "Buy milk".into())?;

// Commit replay history + the typed TodoState occurrence + outbox atomically.
// Snapshots remain a private hydration cache and are never published implicitly.
repo.publish_events().commit(&mut todo).await?;
```

For an explicitly authored outward DTO, use `publish(event)`. For low-level
integration envelopes or custom IDs, use `encode_for_entity`:

```rust,ignore
use distributed::outbox::OutboxMessage;

let message = OutboxMessage::encode_for_entity(
    format!("{}:init", todo.entity.id()),
    "todo.initialized",
    &custom_payload,
    &todo.entity,
)?;
```

### Facts derived by event handlers

An event handler may verify an external result without making another aggregate
decision—for example, extracting document metadata after an upload. Derive a
typed fact from the incoming canonical occurrence:

```rust,ignore
#[derive(serde::Serialize, distributed::domain_event::DomainEvent)]
#[domain_event(name = "document.indexed", version = 1)]
struct DocumentIndexed {
    document_id: String,
    word_count: u64,
}

let indexed = source.derive(
    "document-indexer",
    "metadata-v1",
    &DocumentIndexed { document_id, word_count },
)?;
```

The same source, producer, output key and body produce identical canonical bytes
and an identical event ID. Different outputs or changed bodies have different
IDs. `indexed.derivation()` identifies the immediate source and producer; the
aggregate fields retain the original transition's provenance, not an invented
commit. Timestamp, causation, correlation and trace metadata come from the source.
Ordinary typed projections can consume the derived fact. Aggregate-snapshot
projections reject it because it does not establish a new aggregate version.

Publish the canonical bytes using the existing bus API and `indexed.id()` as
the message ID. Propagate its causal metadata. Acknowledge the incoming delivery
only after every output publish succeeds; a failure retries the source and may
republish an accepted prefix with the same IDs. This is at-least-once delivery,
not an atomic external effect plus publish. Aggregate decisions still use a
transactional outbox. Bound external reads and make effects idempotent before
using this pattern.

### Schedules, sagas and fenced leases

A command schedules future work for its aggregate with `ctx.schedule(Schedule)`
(`distributed::schedule`): one durable row per (aggregate, name), committed
with the aggregate's events, that a host fires back into the service as a
command, once per generation. On a shared SQL or in-memory repository that
host is `microsvc::schedule::ScheduleWorker`. The route declares
`.requires(Capability::Scheduling)`; the fired command runs with the trusted
`schedule` role (`microsvc::schedule::SCHEDULE_ROLE`, admitted by
`schedule_guard`). It is the one timer mechanism: cross-cell workflows use the
event-sourced `Saga<D>` (`distributed::saga`), an ordered sequence of steps
with compensation, whose step
timeouts are a schedule that fires the definition's `TIMEOUT_COMMAND` through
the `SagaTimeouts` route, mounted on the service over the saga repository.
Single-owner work uses TTL leases with monotonic fencing tokens
(`distributed::lease`). See
[coordination primitives](../coordination-primitives.md).

### Publishing the Outbox

How a committed row reaches the bus depends on whether a bus is attached to the
service:

- **Bus attached (`service.with_bus(bus)`)** — the row is committed `pending`
  and its id is handed to a bounded background worker, which claims it,
  publishes it and deletes it. The commit does not wait for the broker. The
  same worker also polls pending rows, so a crash or a full mailbox is
  recovered in process. Without the `runtime-tokio` feature there is no
  worker: the commit path publishes its new rows before returning, and a
  failed publish leaves them pending for a dispatcher you run.
- **No bus** — the row is committed `pending` and stays there until an
  `OutboxDispatcher` you run publishes it.

A publish that fails is retried with a growing delay (250 ms doubling to one
minute). A retryable failure, such as the broker being down, never marks a row
`failed`; only a permanent failure does, once the row has been attempted
`max_attempts` times. `OutboxStore::requeue_failed(id)` puts a failed row back
in the queue.

**A stream's rows reach the bus in its order.** A row carries the stream it
publishes: an aggregate event's aggregate type and id, sequence and
publication ordinal, or an external fact's producer entity and position
(`source_aggregate_type`, `source_aggregate_id`, `source_sequence`,
`source_ordinal`). A stream is the rows of one source **and one
destination**: a point-to-point send an aggregate commit stamps with its
source is ordered among the sends to the same queue, never against the
source's events or its sends to other queues, so a send that fails holds
only the later sends to its queue, and a worker of one destination
(`OutboxSource::with_destination`) is never held by a row bound elsewhere. A
row with no source sequence is in no stream. The claim takes a row only when
no earlier row of its stream is left in the outbox, unless the same claim has
already taken that row; a published row is deleted, so an earlier row still
there is pending, in flight or failed. So:

- a row released for a retry holds the rows behind it until it is published:
  an after-commit hint for a later row, a poll, or a claim past a batch's
  limit takes none of them. A row a pass claimed behind the failing one is
  handed back unpublished and that claim is not counted as an attempt, so it
  goes out on its first attempt once the head is published;
- a worker that dies holding a row holds its stream until the row's lease
  runs out; the next claim takes the row and the rows behind it, in order;
- **a failed row holds its stream until it is requeued or discarded**: none
  of its aggregate's later events (or its entity's later facts) is
  published (for a failed send, none of the later sends to its queue).
  `distributed outbox failed` names the stream each failed row holds
  (`HOLDS`: `type/id from sequence.ordinal`, then `to <queue>` for a send). Fix the cause and requeue the row; for a row the broker
  will never accept, discard it.

**Discarding a failed row** (`distributed outbox discard <id>`, or
`OutboxStore::discard_failed` on the service's outbox store) records it as a
dead letter, already `discarded`, with id `outbox-discard:<message id>`,
consumer `outbox`, and as its reason the row's last error and the stream it
held; then it deletes the row, in one transaction. Only a `failed` row is
discarded. The message is never published, so downstream it never happened:
no subscriber receives that event, a snapshot projection keeps the state of
the events it did receive, and a stream-ordered projection never sees it, so
the next event of the stream is not late (nothing later arrived before it)
and is applied over the gap. If the discarded event matters to a read model,
rebuild it from the event store. A cell keeps no dead letters and refuses
the discard.

Rows with no stream (a message an aggregate commit does not stamp, or one
without a source sequence) are never held. Rows enqueued at one version (several messages a commit stamps with the
aggregate's version, or variants of one external position) have no order
among them. The outbox orders the rows it holds: an external fact enqueued
after a later fact of its entity was already published (two commands that
relay them commit in the other order) still reaches the bus late, and a
stream-ordered projector stops on it; use `source: external_snapshot` for
facts that can arrive that way.

Each claim checks every candidate for an earlier row of its stream, an index
search (`outbox_messages_stream_idx`, on source, destination, sequence and
ordinal). A claim of 100 rows from a backlog of 100,000 took the same time
with and without the check on Postgres (about 1.5 ms). Rows held behind an
unpublished row are skipped one by one: with 50,000 rows held behind one
failed row and older than every claimable row, each claim took about 440 ms
on Postgres, until the row is requeued and published (or discarded).

The polling worker is the `OutboxDispatcher` primitive composed with your
runtime's timer. Run it when no bus is attached, or as an extra competing
drainer beside one, in the service process or as a separate worker against
the same outbox store:

```rust,ignore
use distributed::microsvc::HasOutboxStore;
use distributed::outbox_worker::{BusPublisher, OutboxDispatcher};
use std::{sync::Arc, time::Duration};

let dispatcher = OutboxDispatcher::new(
    repo.outbox_store(),
    BusPublisher::new(Arc::new(bus)),   // routes commands/events by kind
    "outbox-worker-1",
    Duration::from_secs(30),            // claim lease
    5,                                  // max publish attempts
);

loop {
    dispatcher.dispatch_batch(100).await?;          // claim → publish → complete
    tokio::time::sleep(Duration::from_secs(1)).await;
}
```

A row completes (is deleted) only after `publish()` resolves `Ok`; an unknown or
failed publish releases it for a later attempt, and only a permanent failure at
the attempt ceiling moves it to `Failed`.
Claims use leases, so the immediate path and competing workers never publish the
same row concurrently.

## Service Bus

The service bus is a thin, ergonomic facade over the transport adapters. It exposes
two messaging patterns through two traits:

- **`Bus` (produce)** — `send` a point-to-point command (1:1, competing consumers) or `publish` a fan-out event (1:N).
- **`BusConsumer` (consume)** — `listen` for commands (competing) or `subscribe` to events (fan-out). `listen`/`subscribe` derive the message names from the service's registered handlers, build the transport's source with the right topology, and run it through the shared runner — handler code never changes.

A concrete `*Bus` implements both, so the **application surface is identical across
transports; only the constructor line changes.**

```rust,ignore
use std::sync::Arc;
use distributed::bus::{Bus, BusConsumer, InMemoryBus, RunOptions};

// Built once — handlers are transport-agnostic. The service name becomes the
// default durable consumer group for broker-backed buses.
let service = Arc::new(build_service().named("order-api"));

// Dev/test: in-memory.
let bus = InMemoryBus::new();
bus.send("place.bet", payload.clone()).await?;  // point-to-point command (1:1)
bus.publish("seat.reserved", payload).await?;   // fan-out event (1:N)
bus.listen(service.clone(), RunOptions::default()).await?;     // competing
bus.subscribe(service.clone(), RunOptions::default()).await?;  // fan-out

// Production: swap the one constructor line — send/listen/publish/subscribe
// and the handlers are unchanged. A named Service supplies the consumer group.
let namespace = "orders-prod";
//   let bus = NatsBus::connect("nats://localhost:4222").namespace(namespace).await?;
//   let bus = PostgresBus::new(pool);
//   let bus = SqliteBus::new(pool);
//   let bus = RabbitBus::connect("amqp://localhost:5672/%2f").namespace(namespace).await?;
//   let bus = KafkaBus::connect("localhost:9092").namespace(namespace).await?;
//   let bus = RedisStreamBus::connect("redis://localhost:6379")?.namespace(namespace);
```

This is the low-level facade. For a `microsvc::Service`, the one-call convenience
is `service.with_bus(bus).run(opts)`: it derives the command names to `listen`
and the event names to `subscribe` from the registered handlers, and makes
`repo.outbox(msg).commit(&mut agg)` publish on commit. Drop to `listen` / `subscribe`
/ `send` / `publish` directly when you need finer control.

Consumer identity controls the durable broker state in each transport. Command
handlers should normally be owned by one service deployment, with every replica
using the same `group` so the deployment competes as one logical consumer. Event
handlers use distinct `group`s when each service needs its own copy.

The `group` is not a list of handler names. Handler names come from
`subscription_plan()`; `group` tells the broker which durable consumer, offset, or
queue belongs to this running service. `Service::named(..)` supplies that group
for `service.with_bus(bus).run(..)`; direct `Handlers` or manual
`listen`/`subscribe` calls can set it with `bus.group(..)` or `Handlers::named(..)`.
Groups/service names should use portable deployment IDs (`A-Z`, `a-z`, `0-9`,
`_`, `-`); namespaces may also include `.`. Blank names, whitespace, control
characters, path separators, broker wildcards, and names longer than 128 bytes
are rejected before broker topology is created.

| `*Bus` | Feature | `send` / `listen` (competing) | `publish` / `subscribe` (fan-out) |
|---|---|---|---|
| `InMemoryBus` | (always) | one queue, each command taken once | one retained log + a position per group |
| `PostgresBus` | `postgres` | `bus_queue`, `FOR UPDATE SKIP LOCKED` | `bus_log` + `bus_offset` per group, one reader per group (Kafka-style) |
| `SqliteBus` | `sqlite` | `bus_queue`, atomic `UPDATE ... RETURNING` lease claim | `bus_log` + `bus_offset` per group, one reader per group |
| `NatsBus` | `nats` | shared durable `{group}_cmd` on the stream | durable `{group}_evt` per group |
| `RabbitBus` | `rabbitmq` | default exchange → durable queue `{ns}.cmd.{name}` | topic exchange → queue `{ns}.evt.{group}` per group (`{ns}.evt.{group}.ordered` for a stream-ordered projector) |
| `KafkaBus` | `kafka` | topic `{ns}.cmd` keyed by stream, shared consumer group `{ns}.{group}.cmd` | topic `{ns}.evt` keyed by stream, consumer group per service `{ns}.{group}.evt` |
| `RedisStreamBus` | `redis-streams` | stream `<prefix>:{ns}:cmd`, Redis consumer group per service | stream `<prefix>:{ns}:evt`, Redis consumer group per service |
| `KnativeBus` | `knative` | POST CloudEvent → `{target}-commands` broker ingress | POST → `{source}-events` broker; consume via generated Triggers |

`SqliteBus` uses the same single-database pattern scaled down to SQLite:
`bus_queue` is claimed with a conditional `UPDATE ... RETURNING` lease because
SQLite has no `FOR UPDATE SKIP LOCKED`, and `bus_log` / `bus_offset` provide
fan-out. It is intended for local durable transport, tests, demos, and small
single-node deployments, not as a high-throughput broker replacement.

A SQL `listen` claims one `bus_queue` row per receive and renews its lease
every third of the lease while the handler runs, so a handler may outlive the
lease without a second worker running the same row. The lease (`with_lease`,
default 30 s) is how long a crashed worker's command waits for redelivery.

### One wire envelope

Every adapter writes and reads a `Message` through `WireEnvelope`. The id,
kind and content type travel as the reserved headers `x-distributed-id`,
`x-distributed-kind` and `x-distributed-content-type`, ahead of the metadata
(Kafka record headers, NATS headers, the AMQP header table, Redis
`header:<key>` fields). Kafka, which has one topic per kind, also carries the
message name in `x-distributed-name`. Knative maps them onto CloudEvents attributes: `ce-id`,
`content-type` and the `distributedkind` extension. Metadata that names a
reserved header in any letter case is refused at publish with a permanent
error, and a delivery that repeats one is refused on receive. The same
validation (message name, stable id, content type, metadata keys) runs at the
publish boundary of the SQL, in-memory and celld Queue transports. NATS also
writes `Nats-Msg-Id` for JetStream deduplication and refuses `Nats-*`
metadata. A delivery without `x-distributed-kind` is an event.

`KnativeBus` implements only `Bus` (produce → broker-ingress POST). It has no
in-process consume loop: `KnativeBus::manifests(&plan, &subscriptions)` renders the
role-based `Broker` + per-name `Trigger` YAML, and the service mounts
`cloud_events_router` so those Triggers reach `dispatch_message`. A command a
Trigger delivers runs as the transport identity, so its declaration lists
`TRANSPORT_ROLE`, and the CloudEvent id is the id its ledger deduplicates on.

Knative owns retries and dead-lettering. Each generated Trigger has a
`delivery` block: `KNATIVE_DELIVERY_RETRIES` (5) redeliveries, exponential
from `KNATIVE_DELIVERY_BACKOFF` (`PT0.2S`), then a `deadLetterSink` on the
same service at `KNATIVE_DEAD_LETTER_PATH` (`/dead-letter`). That route,
part of `cloud_events_router`, records the event in the service's
`dead_letters` table like `Service::run` does for a bus: consumer = the
service, reason = the last attempt's status, destination and response body,
`error_kind` permanent for a 4xx other than 408/429, `attempts` = the
Trigger's 6. It answers `501` for a service whose routes carry no
dead-letter store.

Each POST to the sink is a new row, keyed
`dead-letter:{service}:knative:{source}:{event id}:{fresh id}`. Knative
gives a dead-lettered event no attempt identity, so an event republished
with the same id that dies again cannot be told from Knative retrying the
sink after a lost answer. The sink records both: a real second death is
never dropped, at the cost of a possible duplicate row (same `source` and
id, recorded moments apart), which an operator discards. Events from two
sources with one id are two rows.

**Expose these routes only inside the cluster.** `cloud_events_router`
(`POST /`, `/cloudevent/{type}` and `/dead-letter`) authenticates nothing:
a command it receives runs as the transport identity, and every POST to
`/dead-letter` writes a row, an `error` log line and a
`distributed_dead_letters_recorded_total` increment, so a caller outside
the cluster could fill the table and fire the dead-letter alert. Make the
Knative Service cluster-local (label
`networking.knative.dev/visibility: cluster-local`) or restrict ingress to
the broker with a NetworkPolicy. `KnativeBus::manifests` renders the Broker
and Triggers only, not the Service, so this is the deployment's job.

**Not yet run on a cluster.** The Trigger `delivery` block and the handling
of the `knativeerrorcode`, `knativeerrordest` and `knativeerrordata`
attributes follow the Knative Eventing documentation; the tests exercise
them against a local HTTP server, not a Knative installation. Verify them
on your Knative version before relying on the dead-letter alert.

- **One Trigger per message name, so a service's handlers of that name share
  a delivery.** If two handlers (or two lanes) of one service consume
  `order.placed` and one fails, Knative redelivers the event to both, and
  the dead letter names the service, not the handler. Handlers of one
  message must therefore be idempotent on redelivery (the command ledger and
  inbox already make the framework's own paths so).
- **No redrive on Knative.** `Service::run` never runs, so no loop claims a
  requested redrive; the row stays `redrive_requested`, and
  `distributed dead-letters list` shows how long it has waited. Republish the
  event from its producer, or discard the row.

### Running, retries and dead letters

`RunOptions` decides how a consumer run behaves. The same options mean the
same thing on every transport, because the runner applies them above the
adapter.

```rust,ignore
use distributed::bus::{FailurePolicy, RunOptions, Shutdown};

let shutdown = Shutdown::new();
bus.listen(
    service.clone(),
    RunOptions::until_shutdown(shutdown.clone())
        .with_max_attempts(8)
        .with_failure_policy(FailurePolicy::DeadLetter),
).await?;
// elsewhere: shutdown.trigger();
```

- **When a run ends.** `RunOptions::default()` and `until_shutdown(signal)`
  keep consuming while the source is quiet. The run returns `Ok(())` only when
  the signal is triggered, after settling the delivery in hand.
  `RunOptions::until_idle()` returns as soon as nothing is available; it is for
  tests and one-shot drains. On Kafka "nothing is available" means the
  consumer has joined its group and read every assigned partition to its
  end (checked against the broker's high watermarks each time it is asked),
  not that the topic was quiet for a while; `with_fetch_timeout` (8 s by
  default) only bounds one wait on the broker, for the group to be joined or
  for the next record.
- **Retries.** A retryable failure (for example a transient `NotFound`) is
  redelivered after a backoff that doubles with each delivery (50 ms up to 5 s
  by default; `with_backoff`). A message that still fails on its
  `max_attempts`th delivery is given up on: dead-lettered, or, for a
  projector, recorded as its terminal failure so the projector stops on it
  (`with_max_attempts(n)`; 100 by default). With the default backoff the
  hundredth delivery comes about 7 min 46 s after the first: a dependency
  down for a few minutes (a restart, a failover, a deploy) is retried
  through, and a handler that can never succeed stops blocking its consumer
  within minutes. To wait for a dependency however long it is down, set
  `with_max_attempts(u32::MAX)`: 5 s apart, that outlives any process. A host
  that runs its consumer with `spawn_service_consumer_loop` passes the
  options through `spawn_service_consumer_loop_with(build, options)`.
- **Permanent failures** follow the `FailurePolicy`: `DeadLetter` (default),
  `Retry`, `LogAndAck`, or `Stop`. A typed command the handler rejected is
  not a failure of the delivery: the command ledger records the rejection
  (every redelivery replays it), so the consumer logs it at `info` and
  acknowledges it rather than dead-lettering it.
- **Dead letters.** The runner stores `{message, reason, consumer,
  subscriber, error_kind, attempts, failed_at_ms}`
  and only then acknowledges the delivery. A bus stores dead letters by
  publishing a `distributed.dead_letter` event to itself; `with_dead_letters`
  names another `DeadLetterSink`. If the dead letter cannot be stored the
  delivery is handed back and the run ends with an error.
- **A service records its own dead letters.** `Service::run` consumes
  `distributed.dead_letter` with an ordinary event handler and writes each
  dead letter of its own consumers (its group, or `{group}-{projector}`) to
  the `dead_letters` table of its event store (migration 19), keyed by the
  dead-letter event's id, which is `DeadLetter::id` (consumer, message id,
  failure time) when the message has an id: a dead letter delivered twice is
  one row, a message that dies twice on the bus is two. A message without an
  id has no stable identity; its dead letter is keyed by the id the bus gave
  the event.
  Routes built with `Routes::for_aggregate` or `Routes::for_stores` carry the
  store; a hand-wired bundle opts in with
  `.with_dead_letter_store(repo.outbox_store())`, before or after
  `with_repo`. A new row logs one
  `error` line ("a dead letter was recorded") with `dead_letter_id`,
  `consumer`, `subscriber`, `message_name`, `message_id`, `attempts` and
  `error_kind`, and counts
  `distributed_dead_letters_recorded_total{service, message, failure_class}`
  (`message` is a name the service consumes, else `unknown`). The failure's
  text is in the row's `reason` and in the runner's log line; it is never a
  metric label. A service whose bus was configured with a consumer group
  other than the service's name does not recognise its dead letters.
- **Redrive is the consumer trying the message again**, not a republish: the
  bus would drop the repeated id, and every other subscriber would be handed
  the message again. `DeadLetterStore::request_redrive` only changes the row;
  the running service that owns the consumer claims it, dispatches the stored
  message, unchanged and with its original id, to its handler consumer
  in-process (all of that consumer's handlers for the message, as a
  redelivery would), and settles it:

  | from | to | by |
  |---|---|---|
  | `dead` | `redrive_requested` | an operator (`request_redrive`); again is a no-op |
  | `redrive_requested` | `redriving` | the consumer's service: one row at a time, a claim for twice `Service::redrive_timeout` |
  | `redriving` (claim expired) | `redriving` | another replica takes the claim over |
  | `redriving` | `redriven` | the dispatch returned success (terminal) |
  | `redriving` | `dead` | it failed again, or ran past the timeout: new `reason`, `error_kind`, failure time, `attempts + 1` |
  | `dead`, `redrive_requested`, `redriving` (claim expired) | `discarded` | an operator (terminal; the row stays until pruned) |
  | `redriven`, `discarded` | deleted | an operator (`prune_dead_letters`, `distributed dead-letters prune`) |

  Each transition is one conditional update, so a repeated request or two
  replicas claiming give one dispatch at a time. A replica claims one row,
  dispatches it, settles it, then claims the next. The dispatch is cut off
  at `Service::redrive_timeout` (30 s by default) and the row is `dead`
  again with "did not finish within ..." as its failure; the claim lasts
  twice that, so a replica has stopped before another can take its row
  over. A handler that legitimately runs longer needs a longer timeout.
  Cutting a dispatch off cancels it at its next await: effects it already
  committed stay (the ledger and inbox make a later redrive of them a
  replay), and nothing after the cut runs. A late outcome from a replica
  whose claim expired is not recorded.

  The redrive runs inside `Service::run`: a drain (`until_idle`) redrives
  what is requested before it consumes, a long run (`until_shutdown`) looks
  every second (backing off to 30 s while the store fails), and it stops
  with the run. Shutdown is checked before every claim; a dispatch in
  flight finishes or times out, as a consumer finishes the delivery in hand,
  and the rows not yet claimed stay `redrive_requested` for the next run. A
  run that ends abruptly (a crash, or another consumer's error ending the
  run) leaves its row `redriving` until the claim expires; another replica
  then redrives it, or an operator discards it. A request for a service that
  is not running, or whose consumer is gone from the build, stays
  `redrive_requested`; `distributed dead-letters list` shows how long. A
  projector's dead letter is refused: its consumer is an ordered route,
  which `Service::repair_projection` restarts.

  A typed command is dead-lettered only for a server error or a refusal
  before the ledger; the ledger records neither (it records, and replays,
  answers below 500, which are acknowledged instead), so a redrive runs the
  command again. If a later delivery of the same message did get an answer
  recorded, the request is refused: a redrive would replay that answer, not
  run the command. `redriven` means the consumer accepted the message, as a
  bus delivery it acknowledges: for a typed command that includes a
  business rejection the ledger records (a redrive the handler rejects
  below 500 is `redriven`, and the ledger holds the rejection). Read the
  command ledger for what the command answered. Knative services have no
  `Service::run` and no redrive loop (see the Knative section).
- **What a row keeps, and for how long.** A row holds the message as it was
  (payload, metadata, id), the consumer, and the last failure's `reason`,
  which is the failure's own text and can carry payload or tenant data. Rows
  are never deleted by the framework. Pruning is the operator's job:
  `distributed dead-letters prune --older-than 30d` deletes the `redriven`
  and `discarded` rows settled before then, and never a row still to act on
  (`dead`, `redrive_requested`, `redriving`).
- **Every failed delivery is logged**, once per attempt, by the runner, so
  the line is the same on every bus. A delivery that will be retried logs at
  `warn` ("a delivery failed; it will be redelivered after the backoff"); one
  that is dead-lettered, dropped (`LogAndAck`) or stops the consumer logs at
  `error`. With [structured failures](observability.md#structured-failures) enabled, the delivery event omits the message name, ID and error text. The default fields include `consumer` (the group with its scope), `subscriber` (the
  projector, for a projector's consumer), `message_name`, `message_id`,
  `attempt`, `error`, `error_kind` (`retryable` or `permanent`) and, for a
  retry, `backoff_ms`. Nothing is rate-limited: a delivery that keeps
  failing logs at the pace of its backoff. The
  `distributed_transport_failures_total` metric carries the same
  `message` name (`unknown` when the transport could not decode it).

Kafka, RabbitMQ and the SQL log count deliveries in the consumer process, so
a restart starts the count again. Positional sources (Kafka, the SQL log)
cannot deliver a later message first: they hold their position for the
backoff.

The [bus contract](../bus-contract.md) lists what every transport promises
and where they differ. One conformance suite runs it against every bus.

A service can place independent route bundles in named delivery lanes
(`Service::lane(name, routes)`). Each lane keeps broker order and runs
concurrently with the others, and a delivery is settled only after every lane
finished it. See [consumer delivery lanes](../consumer-delivery-lanes.md) for
the contract and when a route may leave the default lane.

### Operating dead letters, stopped projections and the outbox

The `distributed` CLI reads and changes a service's rows in its database
(`--database-url`, or `DATABASE_URL`; SQLite or Postgres, migrated by the
service). It never dispatches or publishes: the running service does.

```sh
distributed dead-letters list [--status redrive_requested] [--limit 100]
distributed dead-letters show <id>        # reason, message, metadata, payload
distributed dead-letters redrive <id>     # dead -> redrive_requested
distributed dead-letters discard <id>     # dead | redrive_requested | expired redriving -> discarded
distributed dead-letters prune --older-than 30d   # delete redriven and discarded rows settled before then
distributed projections stopped           # projector, failure code, repair handle
distributed outbox failed [--limit 100]  # HOLDS: the stream a failed row holds
distributed outbox requeue <message-id>   # failed -> pending, attempts reset
distributed outbox discard <message-id>   # failed -> a discarded dead letter; the stream goes on
```

Each takes `--json`. `list` ages a redrive that has not finished
(`REQUESTED`, `redrive_waiting_seconds`): one that keeps growing is a request
no running service picks up, because its service is down, is a Knative
service, or no longer has that consumer. `redrive` explains a refusal: a
projector's dead letter (repair the projection), a discarded or redriven one,
or a command the ledger already answered. `prune` takes an age in
`s`, `m`, `h` or `d` and never deletes a row still to act on. `projections stopped` lists every
stopped partition in the database, whichever service owns it. Acting on one
still takes the service that owns it: `Service::repair_projection` retries the
input after a fix, and `Service::discard_projection_input` passes it over,
recording it as a discarded dead letter `projection-discard:<failure id>`
(see [input identity and order](projections-and-read-models.md#input-identity-and-order)).

### Alerting

The framework generates no alert rules. These are examples to copy into a
`PrometheusRule` (or `rules.yml`); each label they use is a bounded set
(service, message name, failure class, outcome), never an id or error text.

```yaml
groups:
  - name: distributed-delivery
    rules:
      # A consumer gave up on a message and the service recorded it.
      - alert: DistributedDeadLetterRecorded
        expr: increase(distributed_dead_letters_recorded_total[15m]) > 0
        labels: { severity: warning }
        annotations:
          summary: "{{ $labels.service }} dead-lettered {{ $labels.message }} ({{ $labels.failure_class }})"
          runbook: "distributed dead-letters list --status dead; show <id>; fix the cause; redrive <id> or discard <id>"
      # The outbox gave up publishing a row (a permanent publish failure).
      - alert: DistributedOutboxRowFailed
        expr: increase(distributed_outbox_messages_total{outcome="failed"}[15m]) > 0
        labels: { severity: warning }
        annotations:
          summary: "{{ $labels.service }} has failed outbox rows"
          runbook: "distributed outbox failed; fix the cause; distributed outbox requeue <id>"
      # Pending outbox rows are not being published (worker down, broker down).
      - alert: DistributedOutboxBacklogStale
        expr: distributed_outbox_oldest_pending_age_seconds > 300
        for: 5m
        labels: { severity: critical }
        annotations:
          summary: "{{ $labels.service }}'s oldest pending outbox row is {{ $value | humanizeDuration }} old"
```

A stopped projection has no metric: `GET /health` answers `200` with
`"status": "degraded"` and lists it. Alert on the body, for example with the
blackbox exporter's `fail_if_body_matches_regexp: ['"status":\s*"degraded"']`
on an HTTP probe of `/health`, and act with `distributed projections stopped`
and `Service::repair_projection` or `Service::discard_projection_input`.

A redrive request no service picks up does not alert by itself; `distributed
dead-letters list --status redrive_requested` shows how long each has waited.

### Transport boundaries (producer vs consumer)

`microsvc` owns registration, guards, typed decoding, and dispatch. **Transport
adapters** own receive/ack/retry/publish and topic mapping. Shared vocabulary lives
in `bus` (no concrete broker dependency).

| Type | Purpose |
| --- | --- |
| `TransportError` / `TransportErrorKind` | Retryable vs permanent — drives redelivery vs failure policy |
| `FailurePolicy` / `FailureAction` | Permanent failure: `Retry`, `DeadLetter`, `LogAndAck`, `Stop` |
| `RunOptions` | When a run ends, retry backoff, max attempts, dead-letter sink |
| `DeadLetterSink` | Where a given-up message is stored before it is acknowledged |
| `MessageSource` + `run_source` | Pull loop: `recv`, dispatch, settle only after the handler finishes; `finish` once when the run ends (writes a batched offset, gives up claims) |
| `MessagePublisher` + `outbox_worker::OutboxDispatcher` | Publish threshold for outbox completion; claim → publish → complete |

**Two confirmation thresholds** (do not collapse them):

1. **Producer publish** — when an outbox row may be deleted (SQL commit,
   broker confirm/ack, Knative 2xx, in-memory accept). Unknown outcomes stay retryable.
2. **Consumer ack** — only after the handler (and optional inbox receipt) committed.
   Never silently ack a handler error.

```rust,ignore
use distributed::bus::{run_source, RunOptions};

// Low-level receive loop (facade buses wrap this). A bare source has no
// dead-letter sink; name one or choose another failure policy.
run_source(service, source, RunOptions::default().with_dead_letters(sink)).await?;
```
