# Bus contract

What every `Bus + BusConsumer` promises, and where a transport differs. The
promises are tested by one suite, `tests/common/src/transport/bus.rs`, which
the in-memory, SQLite, Postgres, NATS, Kafka, RabbitMQ, Redis Streams and
Knative buses all run. Where a transport differs, its harness declares the
difference (`BusCapabilities`) and the suite checks the declared behaviour.

## What every bus does

| Promise | Meaning |
| --- | --- |
| **At least once** | A message is delivered until a handler finishes it. A handler may see the same message more than once, so handlers must be idempotent. |
| **Commands are point-to-point** | `send` + `listen`: within one consumer group, one consumer handles each command. |
| **Events fan out** | `publish` + `subscribe`: every consumer group gets every event published after the group first subscribed. A group keeps its position between runs. |
| **A group shares its work** | Consumers of one group running side by side handle each message once between them (Kafka: see below). |
| **The message arrives unchanged** | Name, kind, id, payload, content type and user metadata are what was sent. |
| **One stream keeps its order** | Messages of one aggregate (the `x-distributed-source-aggregate-id` metadata the outbox sets) of one name arrive in the order they were produced. |
| **Retryable failures are redelivered, a bounded number of times** | The message is handed back and delivered again after a backoff that grows with each delivery (`RunOptions::with_backoff`). On its `max_attempts`th failed delivery (100 by default, about 7 min 46 s with the default backoff; `with_max_attempts`) it is given up on like a permanent failure. An ordered router (`MessageRouter::ordered`, a stream-ordered projector's consumer) is never handed back: the runner holds the delivery through the backoff and retries it itself, so no later message overtakes it on any transport, and its last failure is recorded as the projector's terminal failure, never dead-lettered. On NATS its durable allows one unacknowledged delivery (`max_ack_pending` 1), so no replica or restarted process receives a later message while one is held. Every other router's failed delivery is handed back to the transport with the backoff. |
| **Permanent failures are dead-lettered** | The runner stores `{message, reason, consumer, subscriber, error_kind, attempts, failed_at_ms}` as a `distributed.dead_letter` event on the same bus (its id is `dead-letter:{consumer}:{message id}:{failed_at_ms}`, so a message that dies twice is stored twice), then acknowledges the delivery. Later messages are not held up. A payload the handler cannot decode is a permanent failure like any other, and so is a delivery the transport cannot decode, except that a projector's consumer retains such a delivery and stops (`MessageRouter::undecodable`). |
| **A consumer runs until shutdown** | A quiet transport does not end a run. `Shutdown::trigger` ends it with `Ok(())` after the delivery in hand is settled. `RunOptions::until_idle()` is the drain for tests: it ends when the transport has nothing to deliver (a Kafka consumer: its group joined and every assigned partition read to its end). |

Retry, the attempt limit, dead-lettering, shutdown and the log line for each
failed delivery are done by the runner above the transport, which is why they
are the same everywhere. A transport
only receives, acknowledges, and hands a delivery back with a delay.

A delivery a transport handed to a consumer that shut down before any
handler saw it goes back to the transport. Redis Streams puts its delivery
count back, so it is not counted. NATS JetStream counts it (the delivered
count is the server's, and a nak cannot lower it), and so does RabbitMQ
(the broker flags it redelivered; a `basic.get` in flight at shutdown, or
an ordered consumer's prefetched delivery): such a message arrives one
attempt further on, so rolling restarts bring an input closer to its last
attempt without a handler having failed.

## Where transports differ

Declared in each harness and checked by the suite:

| Capability | In-memory | SQLite / Postgres | NATS | Kafka | RabbitMQ | Redis Streams | Knative (emulated) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Same id produced twice is stored once | events | events | yes, within the dedupe window | no | no | yes, within the dedupe window | events |
| A message retried at once keeps its place | yes | yes | no | yes | no, a copy goes to the tail | yes | yes |
| A message waiting out its backoff holds up the ones behind it | yes | events; commands no | no | yes | no | no | yes |
| Replicas of a group handle messages at the same time | commands | commands | yes | no (one partition per kind) | yes | yes | commands |
| Delivery count seen by `max_attempts` | yes | yes | yes | yes | yes | yes | yes |
| A consumer that takes over continues the count | yes | commands; events start again at 1 | yes | no, starts again at 1 | yes (an ordered group's queue: no, starts again at 2) | yes | yes |
| Backoff delay honoured | no, redelivered at once | yes | yes | yes, by holding the consumer | yes, by holding the consumer | yes, capped at the lease | no |
| Order across names (one stream) | yes | yes | yes | yes, keyed by stream | events only | yes | yes |
| A group member joining or leaving may redeliver | no | no | no | yes (partition rebalance) | no | no | no |
| Replicas and a crashed replica keep an ordered router's group in order | yes | yes | yes | yes | yes | yes | not declared (a Knative broker gives none) |
| Metadata added on delivery | none | none | none | none | none | none | `source` |

Not covered by the suite; do not rely on it across transports:

| Behaviour | In-memory | SQLite / Postgres | NATS | Kafka | RabbitMQ | Redis Streams |
| --- | --- | --- | --- | --- | --- | --- |
| Events published before a group first subscribes | delivered | delivered | delivered | delivered | dropped | delivered |

**Projectors.** A projector takes its order from the events (see
[projections and read models](guides/projections-and-read-models.md#input-identity-and-order)).
What each kind of projection needs from a bus, checked on all eight
harnesses by `tests/common/src/transport/projector.rs`
(`projector_conformance_tests!`):

- A **snapshot projection** (`source: aggregate_snapshot` or
  `external_snapshot`) runs on every bus. A late event proves itself
  superseded and changes nothing, so it converges however its events are
  shuffled or repeated. The same holds for one fed by facts derived from
  events (`DomainEventOccurrence::derive`), each fenced on its parent's
  version row by row, given the deriver's promises in
  [derived occurrences](guides/projections-and-read-models.md#input-identity-and-order).
- Every projection applies each occurrence once: a redelivered event finds
  its receipt and writes nothing, and a restarted projector resumes where it
  stopped.
- A **stream-ordered projection** (every other projection) needs each
  aggregate's events in order, through retries, crashes and replicas. Given
  an event after a later one of its stream it stops with
  `out_of_order_input`; the operator discards the input
  (`Service::discard_projection_input`), and that input, redelivered or
  redriven from its dead letter, is a duplicate.

| Bus | Each aggregate's events in order to a stream-ordered projector |
| --- | --- |
| In-memory | yes: one subscriber of a group reads at a time |
| SQLite / Postgres | yes: one subscriber of a group reads the log, under the group's lease |
| NATS JetStream | yes: a projector's durable allows one unacknowledged delivery (`max_ack_pending` 1) |
| Kafka | yes: keyed by stream, one consumer per partition |
| RabbitMQ | yes: a stream-ordered projector's queue has a single active consumer and is read with a prefetch of one; a retry is requeued in its place |
| Redis Streams | yes: a stream-ordered projector's group has one reader (the group's reader key); its oldest pending entry is delivered before any new one |
| Knative (default broker) | **no**: a broker delivers each event by its own HTTP request, with retries, in no particular order |
| celld Queue | **no**: relaying a cell's outbox to a native bus, it retries each failed delivery on its own, so a retried event can reach the native bus after a later one of its aggregate, and the native bus keeps that wrong order |

A stream-ordered projection behind Knative or celld Queue stops whenever
the order breaks. Make such a projection a snapshot projection, or consume
it from a bus in the table that orders. Nothing partitions a queue by
aggregate: one reader per group (or per queue) is how these buses keep
order, so a stream-ordered projector's throughput is one consumer's, and
its group waits on its head: while the oldest input is retried, held by
a consumer that stalled, or orphaned by one that died (until the lease or
the broker hands it back), nothing behind it is delivered. That wait is
the price of the order, and only a stream-ordered projector pays it: the
consumers of handlers, commands and snapshot projectors are unordered, so
their replicas share the work and a failing message does not hold up the
others (on RabbitMQ, Redis Streams and NATS; see the table above).

The shapes behind the table:

- **In-memory** keeps one command queue and one event log, both in publish
  order. A nacked command goes back to the head of the queue. One subscriber
  of a group reads at a time; the others wait until it stops.
- **SQLite / Postgres** keep commands in `bus_queue` (claimed under a lease,
  `SKIP LOCKED` on Postgres) and events in `bus_log`. One subscriber of a
  group reads the log at a time, under the group's lease in
  `bus_consumer_lease`; the others receive nothing until it stops or its
  lease expires. A subscriber reads 16 events per transaction and writes its
  offset once per batch and when it stops. A held claim or group lease is
  renewed every third of the lease, counted from when each renewal started,
  so it lapses only if the holder stalls, or one renewal takes, longer than
  two thirds of the lease. Starting a consumer reads the catalog and runs
  the schema DDL only when a bus table or index is missing: `CREATE INDEX IF
  NOT EXISTS` locks the table, which would queue every claim, renewal and
  ack behind the longest write in flight.
- **Kafka** sends every message of a kind to one topic (`{ns}.cmd`,
  `{ns}.evt`), keyed by the stream id (else the message id), and carries the
  name in the `x-distributed-name` header. A consumer acknowledges names it
  does not handle. A consumer is idle once it has joined its group and read
  every partition assigned to it to its end (a topic that does not exist yet
  assigns none), and the broker's high watermarks show nothing past what it
  has read, so a drain that looks again after another consumer's dispatch
  sees what that dispatch produced; the fetch timeout (8 s) only bounds one wait on the broker,
  for the group to be joined or for the next record, so a broker that stops
  answering cannot hang a drain.
- **RabbitMQ** declares one queue per command name on send, so a command
  sent before any listener is kept; a listener of two names reads two
  queues. A group's events share one queue. Dead letters are also kept in
  the durable `{ns}.dead-letters` queue, declared before the first one is
  published, so none is lost when no group subscribes to them. Every
  message is published persistent (`delivery_mode` 2), so a durable queue
  keeps it across a broker restart. Every declaration runs on a channel of
  its own: a queue that exists with other arguments is refused by the
  broker (`PRECONDITION_FAILED`, 406), which closes only that channel, and
  the consumer fails with a permanent error that names the queue. Publishing
  goes on. The bus never declares one name with two sets of arguments (an
  ordered group has a queue name of its own), so this means another
  program declared the queue: it can be read once it is deleted and
  declared again.
  - An unordered consumer (handlers, commands, snapshot projectors) polls
    its queues with `basic.get`, so replicas compete for a queue's
    messages. A retry holds the delivery for the backoff, then queues a
    copy at the tail of the queue that counts the failed delivery in its
    `x-distributed-failed-deliveries` header, and acknowledges the
    original: the messages behind it go first, and whichever consumer
    takes the copy continues the count. Command and dead-letter queues are
    always of this kind.
  - A stream-ordered projector's group queue, `{ns}.evt.{group}.ordered`
    (other groups read `{ns}.evt.{group}`), is declared with
    `x-single-active-consumer` and read with `basic.consume` and a prefetch
    of one: one consumer of the queue is active at a time, and when it
    stops (or its connection dies) the broker hands its unacknowledged
    delivery back in its place and activates the next. A handed-back
    delivery is requeued (`basic.nack`, requeue) in its place. AMQP only
    flags a redelivery, so the consumer counts the deliveries of a message
    it hands back itself; a consumer that takes a requeued message over
    counts it from 2. A consumer the broker cancels (its queue deleted, a
    queue failover) ends the run with an error, so it is restarted.
  - A retry holds its delivery unacknowledged for at most `MAX_RETRY_HOLD`
    (60 s); a longer backoff is cut to it. The broker closes a channel that
    holds a delivery past its `consumer_timeout` (30 min by default). A
    stream-ordered projector's runner holds its input through every retry
    (see the retry row above), so its hold is the sum of its backoffs and
    handler runs: about 8 min with the defaults (100 attempts, at most 5 s
    apart). Keep `max_attempts` × the backoff's maximum well below the
    broker's `consumer_timeout`. Past it, the broker requeues the input in
    its place (the order holds), the consumer's acknowledgement fails, and
    the run ends with an error and is restarted; the attempt count starts
    again at 2, so with `with_max_attempts(u32::MAX)` this repeats every
    `consumer_timeout` while the input keeps failing.
- **The SQL log** (SQLite / Postgres events) has no per-entry delivery
  count; the subscriber counts the deliveries of the entry it holds, so a
  restart or a lease handed to another subscriber starts again at 1. Kafka
  counts the same way, per consumer, for the record it holds. On both, a
  consumer that restarts more often than its attempts run out never gives
  up on a message.
- **Redis Streams** sends every message of a kind to one stream
  (`<prefix>:{<ns>}:cmd`, `…:evt`) read with a consumer group. An entry
  stays pending until it is acknowledged; a nack makes it claimable once its
  backoff has passed, and an entry a consumer stopped renewing for the lease
  (a crash, a stall) is claimable by the others. A consumer renews,
  acknowledges and hands back an entry only while it still owns it: once
  another consumer claimed it, the stalled one leaves it to that consumer,
  which delivers it again (a duplicate its inbox removes).
  - An unordered consumer (handlers, commands, snapshot projectors) claims
    an entry idle for the lease (`XAUTOCLAIM`) before it reads new ones.
    One claim scans at most ten pending entries, starting where the
    consumer's previous claim stopped and wrapping at the end of the
    group's pending entries, so an idle entry behind many entries other
    consumers still hold is claimed within a few reads. Replicas read side
    by side, and the entries behind a nacked one are delivered while it
    waits out its backoff.
  - A stream-ordered projector's group has one reader at a time: it holds
    the group's reader key (`<stream>:reader:<group>`), renewed on every
    read, which expires a lease after its holder stops; the others wait.
    The reader delivers the group's oldest pending entry before any new
    one, waiting until it is claimable: a nacked entry after its backoff,
    an entry a dead consumer held after the lease. The reader key is a
    plain key: on Redis Cluster or Sentinel, a failover that loses a
    recent write (replication is asynchronous) can lose it, and until the
    old reader's next renewal two consumers may both read the group, so an
    input may be projected after a later one and stop the projector with
    `out_of_order_input` (it never folds the stream wrongly); discard the
    input to resume. A key on an asynchronously replicated primary cannot
    close this window.
- **Knative** delivers by HTTP push through Triggers and has no in-process
  consumer. Its suite runs `KnativeBus` against a broker emulator that
  decodes each CloudEvent with the ingress decoder (`decode_cloud_event`)
  and keeps it in an in-memory bus: it proves the produce path and the
  CloudEvent round trip, and its delivery semantics are the in-memory bus's.

## Switching a group between ordered and unordered

A projector's consumer group is ordered when the projector is
stream-ordered, and unordered when it is a snapshot projector
(`aggregate_snapshot` / `external_snapshot`). Switching a projector between
the two is a projection change: the read model it wrote must first be
rebuilt or reset as
[Full-state projections and out-of-order events](guides/projections-and-read-models.md#full-state-projections-and-out-of-order-events)
describes. On every bus, the replicas of the old mode and of the new one
must not run at the same time: both would apply the same events to one
read model under two programs. On the buses below, the group's delivery
changes as well.

**RabbitMQ.** The two modes read different queues: `{ns}.evt.{group}`
unordered, `{ns}.evt.{group}.ordered` ordered (the arguments differ, and a
queue's arguments cannot change). The new mode's queue is declared and
bound to the events exchange when its first consumer starts, or when
`RabbitBus::ensure_subscription` runs with the new router, and from then on
it receives every event published; it holds none published before. So:

1. Declare the new queue (`ensure_subscription` with the new router) before
   the rebuild or reset takes its cut, so every event is either in the
   history the rebuild reads or in the new queue.
2. Stop every replica of the old mode.
3. Rebuild or reset the read model.
4. Start the replicas of the new mode.
5. Delete the old queue once no replica of the old mode runs. It stays
   bound and collects every event until it is deleted, and nothing reads
   it; what is left in it is covered by the rebuild, so it need not be
   drained first.

**Redis Streams.** Both modes read the same consumer group, so the group
keeps its position and its pending entries: the first reader of the new
mode starts with the group's pending entries (oldest first when ordered),
then reads new ones, and no entry is lost or skipped. But an unordered
replica does not take the group's reader key: left running beside an
ordered reader, it reads new entries and claims idle ones side by side with
it, so an aggregate's events can be projected out of order and stop the
projector with `out_of_order_input`. So stop every replica of the old mode,
rebuild or reset the read model, then start the replicas of the new mode.
An old ordered reader's key is given up when it stops (or expires a lease
after a crash); unordered replicas ignore it.

On the other buses the group keeps its position, and the rule above is the
whole procedure. NATS JetStream updates the durable of a group that becomes
ordered in place to one unacknowledged delivery (`max_ack_pending` 1), and
leaves it so when the group becomes unordered again.

## Adding a transport

Implement `BusHarness` in the transport's test target and call
`bus_conformance_tests!(TheHarness);`. `start` sets up an isolated namespace
and returns `None` when the service is not configured; `bus()` returns a
connected bus with no group of its own (every suite consumer names its group
through its router). Declare `CAPABILITIES` honestly: the suite fails a
transport that promises more than it does, and a deduping transport that
says it does not.
