# Migrating to v5

v5 is a breaking release. This page lists the public types, APIs, features
and wire formats that were removed or renamed, and what to use instead. It
does not cover internal changes.

What changed after 5.0.0 is in
[migrating to incremental live queries](migrating-to-incremental-live.md). It adds
storage migration 0023 and changes how a new version is rolled out.

## Imports

- **One public path per item.** Most crate-root re-exports are gone. The
  root keeps the event-sourcing core (`Entity`, `EventRecord`, `Aggregate`,
  `AggregateRepository`, the `Repository` traits and backends, snapshots,
  `QueuedRepository`) and the macros. Import everything else from its module
  (`distributed::command::…`, `distributed::microsvc::…`,
  `distributed::outbox::…`), or use `distributed::prelude::*`.
- **Derives live with their traits:** `distributed::read_model::ReadModel`,
  `distributed::domain_event::{DomainEvent, DomainState}`,
  `distributed::command::{CommandInput, CommandOutput}`,
  `distributed::table::JsonType`.
- **`GraphqlInput` / `GraphqlOutput`** are `CommandInput` / `CommandOutput`
  in `distributed::command`. Hand-written metadata uses
  `CommandInputType` / `CommandOutputType`.
- **`distributed::leaderboard`** moved to the `distributed_leaderboard` crate.
  `GraphqlEngineBuilder::leaderboard` is `external_read_source(LeaderboardRoots)`.

## Aggregates and macros

- `#[sourced]` requires `aggregate_type = "…"`; there is no default.
- An `#[event]` method may not declare a return type, use `?` or `return`.
  Validate in the public method, then call the recorder.
- Removed macros: `aggregate!`, `impl_aggregate!`, `#[digest]`, `#[enqueue]`,
  `#[sourced(enqueue)]`, `graphql_models!`, `module!`, `application!`, the
  classic `mutation!` grammar and the fn-form `#[command(id = …)]` attribute.
  `portable_command!` is `command!`. The method form
  `#[command("agg.verb", …)]` inside `#[sourced]` is unchanged.
- `#[readmodel(skip)]` / `#[readmodel(private)]` are spelled
  `#[readmodel(skip_query)]`.

## Repositories and commits

- One commit builder, `AggregateCommit`: `repo.commit(&mut agg)` is its
  zero-option form; `repo.outbox(..)`, `repo.publish_events()` and friends
  return it. The `commit_builder` module, `CommitBuilderExt`,
  `commit_entities`, `repo_mut`, `Entity::rehydrate`, `ReplayGuard`,
  `PayloadCodec`, `InboxOutcome` and `GetWithOpts` / `GetAllWithOpts` are
  removed.
- Read models are written only by projections. `read_models(..)` on a
  commit, `ReadModelWritePlanCommitExt` and read-model plans on `CommitBatch`
  are removed; declare the command `Atomic<Model>` when its response must
  carry the committed row.
- A projection declares no epoch: remove `epoch:` from `projection!` and
  `.change_epoch(..)` from surface projection builders
  (`ProjectionDescriptor::epoch()` and the epoch argument of
  `ProjectionBindingActivation::new` are gone too). The store mints a
  partition's change epoch when it creates the partition; existing
  partitions keep theirs, with no rebuild.
- A queued repository's lock is owned by the loaded aggregate: committing or
  dropping it releases the lock.

## Commands

- Typed commands are the only command path, and every command is recorded
  in the command ledger. Removed: `Service::dispatch`, `Routes::command`,
  `Routes::handler`, the `command` arm of `routes!` (event arms remain),
  `Context::command_name`, `LocalCommandHost`, `AggregateCell::dispatch`,
  `Routes::invoke_cell`, `CommandMount::from_handler` /
  `from_request_handler` / `invoke`, `CommandRequest`, `CommandResponse`,
  `Service::dispatch_mount` and `dispatch_request`. Register commands with
  `#[command]`, `command!` or `typed_command(..)`; `Service` implements
  `CommandHost` (`invoke`).
- HTTP and gRPC accept only `{ "commandId", "input" }`; any other body is a
  400. An unknown command is a 400, not a 404. HTTP command routes are off
  unless you call `with_http_command(command, edge)` or
  `with_http_command_routes()`.
- Commands delivered by a bus, Knative or the schedule worker run as the
  transport principal: their declaration must list
  `microsvc::TRANSPORT_ROLE`, and the message must carry an id, which becomes
  the ledger command id. `Bus::send(name, payload)` no longer mints one.
- `GET /health` and the gRPC `Health` RPC add `status` (`"ok"` or
  `"degraded"`) and the stopped projections. They still answer `200` / `ok`
  while a projection is stopped; alert on `status`. A client that builds
  `HealthResponse` or `StoppedProjection` with a struct literal must set
  the new fields.
- `CommandTypeField`, the portable `application::CommandTypeField`,
  `SurfaceTypeField` and `ClientTypeField` have a `json_type` field (the
  exact shape of a `JSON` field). Struct literals set it, usually to `None`.
  `Atomic<M>` outputs fill it from `M`'s JSON columns, so generated command
  output types use the column's type instead of `ReplicaValue`.

## Outbox, sagas and schedules

- The outbox has no delayed delivery: `deliver_at`, `deliver_after` and
  `deliver_now` are removed, and delivered rows are deleted rather than kept
  as `Published`. Use `ctx.schedule(Schedule)` for future work.
- `SagaSignal::TimedOut` is removed; saga step timeouts are schedules and a
  saga needs its `TIMEOUT_COMMAND` route.
- `outbox_message_schema` and `OUTBOX_MESSAGES_TABLE` are removed.

## Bus and wire format

- Reserved headers are `x-distributed-*` (were `x-sourced-*`);
  `X-Distributed-Occurrence-Id` is gone. Old and new versions cannot share a
  broker, and metadata that names a reserved header is refused.
- Kafka topics are keyed by stream id and the topic layout changed;
  `with_strip_prefix` is removed. `MessageSource` has a `finish()` method.
- The `redis` feature is `redis-streams` (`bus::RedisStreamBus`).
- The SQL buses fence their log with `bus::SqlLogEpoch`:
  `with_source_epoch(ProjectionEpoch)` is `with_log_epoch(SqlLogEpoch)` and
  `reset_ordered_log` is `reset_log`.
- A stream-ordered projection needs each aggregate's events in order, which
  a default Knative broker and a celld Queue relay do not give (see
  the [bus contract](bus-contract.md#where-transports-differ)); snapshot
  projections run on every bus.
- **Breaking:** a snapshot program (`aggregate_snapshot` /
  `external_snapshot`) accepts facts derived from events of its declared
  origin, fencing each row on the parent's version, and
  `ProjectionProgramError::DerivedSourceSnapshot` is removed. A program fed
  by derived facts on a bus that does not order can now declare snapshot
  order instead of stopping on each reordering; its deriver then owes whole
  rows, a removal fact wherever a later parent removes a row an earlier one
  wrote, and one content per row per parent (see
  [derived occurrences](guides/projections-and-read-models.md#input-identity-and-order)).
- **Breaking:** `bus::knative_triggers` is removed; `KnativeBus::manifests`
  renders the Triggers. Each Trigger now has a `delivery` block (5
  exponential retries, then a `deadLetterSink` at the service's
  `/dead-letter`), and `cloud_events_router` serves that route, which records
  the dead letter. Re-render and apply the manifests. The router
  authenticates nothing: make the Knative Service cluster-local (or admit
  only the broker with a NetworkPolicy).
- Every projector consumes through a consumer group of its own,
  `<group>-<projector>`. These groups are new: on its first start each
  projector reads the event stream from the beginning once. Nothing carries
  an older consumer position over, so reset the environment when moving to
  v5; a stream that holds messages written before the header rename must be
  recreated.
- `distributed_transport_failures_total` has a `message` label (the failed
  message's name, `unknown` when there is none), and
  `metrics::record_transport_failure` takes the message name. A dashboard
  that sums the series by its old labels keeps working.
- **Breaking:** retries are bounded by default. `RunOptions::max_attempts`
  is a `u32` (was `Option<u32>`, `None` meaning unlimited) and defaults to
  `DEFAULT_MAX_ATTEMPTS` (100, about 7 min 46 s with the default backoff);
  `FailurePolicy::resolve` takes a `u32` limit. A message still failing on
  its last attempt is dead-lettered. To retry until a dependency returns,
  set `with_max_attempts(u32::MAX)`.
- **Breaking:** `spawn_service_consumer_loop_until(build, shutdown)` is
  `spawn_service_consumer_loop_with(build, options)`: pass
  `RunOptions::until_shutdown(shutdown)` and any other options (attempt
  limit, backoff, dead-letter sink).
- The SQL log and RabbitMQ now count deliveries, so `max_attempts` applies
  to SQL events and RabbitMQ. RabbitMQ keeps dead letters in a
  durable `{ns}.dead-letters` queue.
- RabbitMQ: every message is published persistent (`delivery_mode` 2);
  before, messages were transient and a broker restart dropped every queued
  command, event and dead letter. Every RabbitMQ channel the bus publishes
  on has publisher confirms on.
- **Breaking:** RabbitMQ: only a stream-ordered projector's group reads
  the queue `{ns}.evt.{group}.ordered`, declared with
  `x-single-active-consumer` and read with `basic.consume` and a prefetch of
  one, its retries requeued in place. Command queues, the dead-letter queue,
  handler groups and snapshot-projector groups (`{ns}.evt.{group}`) are
  declared without it and keep competing consumers and the copy-at-the-tail
  retry. A stream-ordered projector's group from an earlier version moves
  to the `.ordered` queue, which receives only the events published after
  it is bound; switching a projector between stream and snapshot order
  moves its group between the two queues. Follow the
  [mode switch procedure](bus-contract.md#switching-a-group-between-ordered-and-unordered).
  A queue that already exists with other arguments (declared by another
  program) is refused with a permanent error (`PRECONDITION_FAILED`),
  declared on a channel of its own so publishing goes on.
  `RabbitSource::new` is `async`, consumes, and with `RabbitSource::connect`
  takes an `ordered: bool`.
  `x-distributed-failed-deliveries` stays a reserved header: it carries the
  failed-delivery count of a retried copy.
- **Breaking:** Redis Streams: a stream-ordered projector's group is read by
  one consumer at a time, under the group's reader key, which delivers the
  group's oldest pending entry before any new one. Every other group's
  replicas read side by side, and an entry idle for the lease is claimed
  before new ones are read. A consumer renews, acknowledges and hands back
  only entries it still owns, so after a stall past the lease it leaves a
  claimed entry to the consumer that claimed it. A group keeps its name
  and position when its projector switches between stream and snapshot
  order, so every replica of the old mode must be stopped before the first
  replica of the new mode starts (see the
  [mode switch procedure](bus-contract.md#switching-a-group-between-ordered-and-unordered)).
- **Breaking:** a snapshot projector (`aggregate_snapshot` /
  `external_snapshot`) is no longer an ordered consumer: its replicas share
  the work, and a failed input is handed back to the bus with the backoff
  instead of holding the group; its last failure is still recorded, never
  dead-lettered.
- **Breaking:** the outbox claims a row only when no earlier row of its
  stream (an aggregate by sequence and publication ordinal, an external
  fact's entity by position; a point-to-point send only among the sends to
  its queue) is left, unless the same claim has already taken it,
  so a stream's rows reach the bus in its order across passes, retries,
  hints and workers. A row waiting out a retry, held by a worker, or failed
  holds the rows behind it: **a failed row holds its stream until it is
  requeued or discarded** (`distributed outbox failed` shows the stream
  under `HOLDS`; `distributed outbox discard <id>` records the row as a
  discarded dead letter and deletes it). A row a pass claimed but held back
  behind a failure is handed back without counting an attempt.
  `OutboxStore` has new required methods, `discard_failed` and `hand_back`.
  Migration 22 adds `outbox_messages.source_ordinal` and the
  `outbox_messages_stream_idx` index. External facts' rows now carry their
  entity as their source (`x-distributed-source-aggregate-*` headers; Kafka
  keys them by it). See the
  [bus guide](guides/bus-and-outbox.md#publishing-the-outbox).
- **Breaking:** `DeadLetter` has `subscriber` (the projector, if any),
  `error_kind` and `failed_at_ms`, and a published dead letter's id ends in
  `:{failed_at_ms}`, so a message that dies twice is stored twice. Code that
  builds a `DeadLetter` sets the new fields.
- `Service::run` consumes `distributed.dead_letter` and
  records its own dead letters in its event store and redrives those an
  operator requests (see the bus guide); a service run gains that event
  consumer and a redrive loop. The dead letters live beside the outbox: the
  outbox store of `ServiceStores::Events` and of the repository of
  `Routes::for_stores` must implement `dead_letters::DeadLetterStore` (the
  in-memory, SQLite and Postgres ones do). Generic code that calls
  `Routes::for_stores` with its own `R` adds
  `R: HasOutboxStore<OutboxStore: DeadLetterStore + 'static>`.
- A typed command a bus or Knative delivers and the handler rejects (a
  4xx the command ledger records) is acknowledged, not dead-lettered;
  `Service::dispatch_message` returns `Ok(null)` for it. Read rejections
  from the command ledger.
- NATS: a delivery whose envelope cannot be decoded (a repeated reserved
  header, a forged dedup id) is dead-lettered like on every other bus;
  `NatsJetStreamSource::recv` no longer fails with it, so it no longer ends
  the run.
- A projector's consumer retries a failed input itself, holding the
  delivery through the backoff, instead of handing it back to the bus. On
  NATS a retried input used to be overtaken by the next one and then skipped
  as already covered, so the read model silently missed it. A custom
  `MessageRouter` whose deliveries must stay in order overrides
  `MessageRouter::ordered`; it always runs on the sequential runner,
  whatever delivery lanes it reports.
- On NATS, a stream-ordered projector's durable consumer is created, or
  updated in place, with `max_ack_pending` 1 (a durable created that way is
  not relaxed back: delete it when its projection becomes a snapshot one), so no replica or restarted process receives a
  later input while one is held or unacknowledged. Before, another replica
  (or the next process after a crash) projected it first and the held input
  was later skipped as already covered.
- A projector's consumer no longer dead-letters a delivery its transport
  cannot decode: it retains the delivery and stops, so no input passes the
  projector unrecorded. A custom `MessageRouter` can do the same by
  overriding `MessageRouter::undecodable`.

## Storage

- Framework timestamp columns are integer microseconds. Migrations `0016`
  and `0017` convert existing SQLite and Postgres databases in place.
- Migration `0018` adds a partial index of stopped projection partitions,
  which the health check reads.
- Migration `0019` adds the `dead_letters` table.
- Migration `0020` orders projector inputs by their stream version and drops
  the old input evidence: broker cursors, delivery aliases, receipts and
  every terminal-failure record. Records, observations, ownership and the
  change log are kept. Receipts start empty, so an input delivered again
  after the upgrade applies again: a snapshot program ignores it, a
  stream-ordered program applies it a second time (rebuild one that cannot
  tolerate that). Stopped partitions are released and pending repairs
  cancelled; every partition is back at generation 1. A command waiting on
  read-your-writes for an input whose failure was recorded before the
  upgrade no longer sees that input as failed: it waits until the input
  applies, or until its own timeout.
- PostgreSQL text range comparisons and `order_by` use `COLLATE "C"`; an
  index meant to serve them must use that collation.

## Features

- Removed or renamed: `workers-rs`, `gateway-graphql`, `gateway-delivery`,
  `emitter`, `application-runtime`, `runtime`, `leaderboard-background`,
  `redis` (now `redis-streams`). Knative needs the `knative` feature.
- The application `Runtime`, `ProcessPreset`, `MountSelector` and
  `required_capabilities` are removed: a process is the `Service` you compose.

## GraphQL

- A comparison with a `null` operand in a client `where` (for example
  `_eq: null`) now matches every row instead of none.
- `GraphqlEngine::build()` requires an explicit `.identity(..)`.

## JavaScript client

- `@hops-ops/distributed/react`, replica persistence and the offline command
  outbox are removed, with `documentToString` and `GqlDocument`. The client
  core is framework-neutral; SvelteKit is the shipped adapter.

## CLI

- New operator commands over `--database-url`: `distributed dead-letters
  list|show|redrive|discard|prune`, `distributed projections stopped`,
  `distributed outbox failed|requeue`.
- `distributed contracts check` and `distributed contracts accept` are
  removed.
