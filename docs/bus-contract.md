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
| **Retryable failures are redelivered, a bounded number of times** | The message is handed back and delivered again after a backoff that grows with each delivery (`RunOptions::with_backoff`). On its `max_attempts`th failed delivery (100 by default, about 7 min 46 s with the default backoff; `with_max_attempts`) it is given up on like a permanent failure. An ordered router (`MessageRouter::ordered`, a projector's consumer) is never handed back: the runner holds the delivery through the backoff and retries it itself, so no later message overtakes it on any transport, and its last failure is recorded as the projector's terminal failure, never dead-lettered. On NATS its durable allows one unacknowledged delivery (`max_ack_pending` 1), so no replica or restarted process receives a later message while one is held. |
| **Permanent failures are dead-lettered** | The runner stores `{message, reason, consumer, subscriber, error_kind, attempts, failed_at_ms}` as a `distributed.dead_letter` event on the same bus (its id is `dead-letter:{consumer}:{message id}:{failed_at_ms}`, so a message that dies twice is stored twice), then acknowledges the delivery. Later messages are not held up. A payload the handler cannot decode is a permanent failure like any other, and so is a delivery the transport cannot decode, except that a projector's consumer retains such a delivery and stops (`MessageRouter::undecodable`). |
| **A consumer runs until shutdown** | A quiet transport does not end a run. `Shutdown::trigger` ends it with `Ok(())` after the delivery in hand is settled. `RunOptions::until_idle()` is the drain for tests: it ends when the transport has nothing to deliver (a Kafka consumer: its group joined and every assigned partition read to its end). |

Retry, the attempt limit, dead-lettering, shutdown and the log line for each
failed delivery are done by the runner above the transport, which is why they
are the same everywhere. A transport
only receives, acknowledges, and hands a delivery back with a delay.

## Where transports differ

Declared in each harness and checked by the suite:

| Capability | In-memory | SQLite / Postgres | NATS | Kafka | RabbitMQ | Redis Streams | Knative (emulated) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Same id produced twice is stored once | events | events | yes, within the dedupe window | no | no | yes, within the dedupe window | events |
| A message retried at once keeps its place | yes | yes | no | yes | yes | yes | yes |
| Delivery count seen by `max_attempts` | yes | yes | yes | yes | yes | yes | yes |
| A consumer that takes over continues the count | yes | commands; events start again at 1 | yes | no, starts again at 1 | no, starts again at 2 | yes | yes |
| Backoff delay honoured | no, redelivered at once | yes | yes | yes, by holding the consumer | yes, by holding the consumer | yes, capped at the lease | no |
| Order across names (one stream) | yes | yes | yes | yes, keyed by stream | events only | yes | yes |
| A group member joining or leaving may redeliver | no | no | no | yes (partition rebalance) | no | no | no |
| Replicas and a crashed replica keep the group's order | yes | yes | yes | yes | yes | yes | not declared (a Knative broker gives none) |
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
  shuffled or repeated.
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
| RabbitMQ | yes: single-active-consumer queues read with a prefetch of one; a retry is requeued in its place |
| Redis Streams | yes: one reader per group (the group's reader key); the group's oldest pending entry is delivered before any new one |
| Knative (default broker) | **no**: a broker delivers each event by its own HTTP request, with retries, in no particular order |
| celld Queue | **no**: relaying a cell's outbox to a native bus, it retries each failed delivery on its own, so a retried event can reach the native bus after a later one of its aggregate, and the native bus keeps that wrong order |

A stream-ordered projection behind Knative or celld Queue stops whenever
the order breaks. Make such a projection a snapshot projection, or consume
it from a bus in the table that orders. Nothing partitions a queue by
aggregate: one reader per group (or per queue) is how these buses keep
order, so a group's throughput is one consumer's.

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
  queues. A group's events share one queue. Every queue is declared with
  `x-single-active-consumer`, and a consumer reads it with `basic.consume`
  and a prefetch of one: one consumer of a queue is active at a time, and
  when it stops (or its connection dies) the broker hands its unacknowledged
  delivery back in its place and activates the next. Dead letters are also
  kept in the durable `{ns}.dead-letters` queue, declared before the first
  one is published, so none is lost when no group subscribes to them. Every
  message is published persistent (`delivery_mode` 2), so a durable queue
  keeps it across a broker restart. A retry holds the delivery for the
  backoff and then requeues it (`basic.nack`, requeue), in its place, so it
  is delivered again before the messages behind it. AMQP only flags a
  redelivery, so the consumer counts the deliveries of a message it hands
  back itself; a consumer that takes a requeued message over counts it from
  2.
- **The SQL log** (SQLite / Postgres events) has no per-entry delivery
  count; the subscriber counts the deliveries of the entry it holds, so a
  restart or a lease handed to another subscriber starts again at 1. Kafka
  counts the same way, per consumer, for the record it holds. On both, a
  consumer that restarts more often than its attempts run out never gives
  up on a message.
- **Redis Streams** sends every message of a kind to one stream
  (`<prefix>:{<ns>}:cmd`, `…:evt`) read with a consumer group. One consumer
  of a group reads at a time: it holds the group's reader key
  (`<stream>:reader:<group>`), renewed on every read, which expires a lease
  after its holder stops; the others wait. The reader delivers the group's
  oldest pending entry before any new one, waiting until it is claimable: a
  nacked entry after its backoff, an entry a dead consumer held after the
  lease.
- **Knative** delivers by HTTP push through Triggers and has no in-process
  consumer. Its suite runs `KnativeBus` against a broker emulator that
  decodes each CloudEvent with the ingress decoder (`decode_cloud_event`)
  and keeps it in an in-memory bus: it proves the produce path and the
  CloudEvent round trip, and its delivery semantics are the in-memory bus's.

## Adding a transport

Implement `BusHarness` in the transport's test target and call
`bus_conformance_tests!(TheHarness);`. `start` sets up an isolated namespace
and returns `None` when the service is not configured; `bus()` returns a
connected bus with no group of its own (every suite consumer names its group
through its router). Declare `CAPABILITIES` honestly: the suite fails a
transport that promises more than it does, and a deduping transport that
says it does not.
