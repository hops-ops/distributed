# Projections and read models

Read models are the query side; projections are the only thing that writes
them. For the short version see principles 04 and 06 in the
[README](../../README.md).

## Input identity and order

A projector takes the order of its inputs from the events, not from the bus.
Every input is a canonical domain event occurrence. It is identified by its
projector topology, its projection partition and its message id, and ordered
by its stream version:

- an aggregate's event belongs to the stream `(aggregate_type, aggregate_id)`
  and is ordered by `(aggregate_sequence, publication_ordinal)`;
- an external fact belongs to the stream `(producer, stream, member key)` and
  is ordered by the producer's position (see
  [external facts](../external-facts.md#what-a-producer-owes-a-projector)).
  Its producer owes one stream per entity, a position that only grows, and
  identical bytes for the same fact at the same position: one immutable fact
  per `(producer, stream, key, position, variant)`.

Inside the commit transaction the store classifies an input against two
durable facts of its partition: the receipt of its message id
(`projection_input_receipts`) and the newest position applied from its stream
(`projection_stream_heads`):

| Input | Classification | What happens |
|---|---|---|
| a receipt holds its message id, same bytes and causation | duplicate | nothing is written; the receipt's change is returned |
| a receipt holds its message id, other bytes or causation | message-id reuse | refused |
| no head for its stream, or a newer version | pending | applies, and the head moves to its version |
| the head's version under another message id | pending | applies; the head stays (in a snapshot program a row already at that version keeps the first arrival) |
| older than the head, no receipt | late | see below |

The fingerprint a receipt holds covers the occurrence's canonical bytes and
its causation id, never transport fields: the same event delivered again on
another broker, partition, offset or delivery id is the same input.

A late input runs in a snapshot program (`source: aggregate_snapshot` or
`source: external_snapshot`): each row it would write carries a newer stored
version, which proves it superseded, so it writes nothing, confirms what it
observes, and records its receipt. That proof holds only for writes fenced by
the input's own version: a late input whose batch stages any write without
that fence (an extra `create`, `patch` or `delete` the handler adds) is
refused whole with `out_of_order_input`. In a stream-ordered program (every
other program) a late input means its stream was delivered out of order, and
applying it would fold the stream wrongly. The commit refuses it with
`out_of_order_input`, naming both versions. The projector records that as the
partition's terminal failure and stops the partition.

Nothing applies an input older than its stream's head, a retry included. A
repair of any other failure retries the failed message first, and if a newer
input of its stream was applied meanwhile, the retry is late like any other.
An `out_of_order_input` failure cannot be repaired at all: `repair_projection`
refuses it, since its retry could only be late again.

**Recovering a stopped partition.** `distributed projections stopped` (or
`Service::stopped_projections`) lists each stopped partition's projector,
failure code and handle. In the service that owns the projector, with that
handle, the operator does one of two things, then restarts consumption:

- `Service::repair_projection`: after fixing the cause, retry the failed
  input first under a new generation. Not for `out_of_order_input`.
- `Service::discard_projection_input`: pass the input over. The delivered
  message is recorded first as a dead letter of the projector's consumer,
  its reason naming the failure (for `out_of_order_input`, both versions).
  Then one store transaction records the input's receipt (so a redelivery
  is a duplicate) and resumes the partition under the same generation. The
  dead letter is then marked discarded. `distributed dead-letters show
  projection-discard:<failure id>` prints it, and it cannot be redriven:
  the projector has already passed it over. The discard is refused, and
  nothing is recorded, unless the failure still stops its partition. If a
  step fails, running the discard again finishes it: before the store step
  it resumes the partition, after it it marks the dead letter discarded.

A discarded delivery the projector could not read (an `ingress_partition`
failure: the payload is not an occurrence, or disagrees with its envelope)
has its receipt in the projector's ingress partition, because no stream
partition can be named for it. Its redeliveries are duplicates only while
the projector still cannot read it. If a later build of the projector can
read the same message, a redelivery of it lands in its stream's partition,
which holds no receipt for it, and is applied there although its dead
letter says discarded.

A discard is not a silent acknowledgement, but it does leave the read model
without that input's effect. For a stream-ordered program that means the
fold skipped an event, so the rows the input touched are suspect until the
read model is rebuilt from history. For a snapshot program, the
[snapshot rebuild](#rebuilding-existing-snapshot-projections) restores them.
There is no in-place rebuild of a stream-ordered program yet. The service
needs a dead-letter store (routes built from service stores have one), and
the failure must have been recorded with its message, which every failure
since migration 21 is.

**When a stream-ordered program is the wrong choice.** A stream-ordered
program is right only when its bus delivers each aggregate's events in order
to one consumer at a time, and when the program truly folds the stream (a
counter, a running total, an append-only log whose order matters). See
[the bus contract](../bus-contract.md) for which buses give that order. A
read model whose rows are whole snapshots of one aggregate (a todo list, a
game lobby, a lease table) should declare `source: aggregate_snapshot`
instead. Each row is then fenced on its aggregate's version, a late input
writes nothing, and the projection cannot stop on a bus that reorders. A
stream-ordered program on a bus that does not order its deliveries (the
celld Queue or Knative's default delivery) will stop on the first
reordering, and each stop needs an operator.

Receipts belong to the partition, not to a generation: after a repair, a
message the failed generation applied is still a duplicate.

A message id is one input per partition. Another partition of the same
topology applies the same message on its own.

**Derived occurrences.** A fact derived from an event
(`DomainEventOccurrence::derive`) carries its parent's stream version under
its own message id, and its parent's origin: a fact derived from an
aggregate's event belongs to that aggregate's stream, one derived from an
external fact to that fact's stream. Several facts derived from one event,
and the event itself, share one version and are unordered among themselves:
none is late against another, and they arrive in whatever order the bus
delivers them. Facts derived from different events of one stream are
ordered by their parents, so a bus that reorders the parents' facts makes
one late. In a stream-ordered program that stops the partition with
`out_of_order_input`, as a late event does.

On a bus that does not order (the celld Queue, Knative's default delivery),
declare the program fed by derived facts a snapshot program of its parents'
origin: `source: aggregate_snapshot` for facts derived from aggregates'
events, `source: external_snapshot` for facts derived from external facts.
The program refuses a fact of the other origin. Each row a derived fact
writes is then fenced on its parent's version, row by row: a fact older than
its stream's head still writes a row that no newer fact has written, and a
fact older than its row's version writes nothing, observes the row and
records its receipt (superseded, not dropped). A fact delivered again is a
duplicate. Rows are owned by one stream: a fact derived from another
aggregate's event cannot take over a row; it is refused and its partition
stops with a `modeled_apply` failure.

The framework cannot see how a fact was derived. Declaring snapshot order is
the deriver's promise that:

1. a fact is a function of its parent alone: deriving again from the same
   event gives the same facts with the same bytes, whatever has happened
   since;
2. each fact carries the whole state of every row it writes as of its
   parent's version, never a change to apply to the row's current state;
3. where a later parent must remove a row an earlier parent wrote, the
   removal is a fact of its own: the deriver publishes a fact that deletes
   the row (a tombstone at the later parent's version), because a fact that
   is not published removes nothing. A program whose later parents write
   other rows instead (keys that carry the parent's revision, say) and
   leave earlier rows as they are needs no removal facts;
4. facts of one parent, the parent itself included, never write one row with
   different content. They share a version, so the first to reach the row
   keeps it, and which one is first is up to the bus.

Break one and nothing fails: the read model quietly holds wrong rows.
A program that needs an order between facts derived from one event must not
rely on the stream version for it. Put the order in the facts themselves, or
derive one fact.

**Growth.** `projection_stream_heads` holds one row per stream a partition
has seen: for each projector, the number of distinct aggregates (or external
entities) whose events reached each partition. It grows with entities, not
with events. A demo that creates a few hundred todos and games under three
projectors of a unit partition holds a few hundred to a few thousand rows.
`projection_input_receipts` holds one row per applied message per partition
and grows with every event. Nothing prunes it yet. A receipt is needed while
the bus can deliver its message again, so a pruner may delete receipts older
than the longest bus retention (plus a margin), with one exception: never
the receipt of the message at a stream's head. Without it a redelivery of
that message is the head's version and pending, and would apply again. An
older pruned message delivered again is late: a snapshot program ignores it,
and a stream program stops with `out_of_order_input` rather than apply it
twice.

## Full-state projections and out-of-order events

Broker delivery order is not necessarily aggregate commit order. For a read
model whose rows are complete snapshots owned by one aggregate stream, opt in
to source-version fencing with `source: aggregate_snapshot`:

```rust,ignore
distributed::projection! {
    pub const TODOS: ProjectionDescriptor<EventualOnly> = {
        name: "project_todos",
        version: 2,
        model: Todos,
        source: aggregate_snapshot,
        on {
            events: [TodoCreatedDomainEvent, TodoCompletedDomainEvent],
            mutation: SaveTodo,
            input: { todo: body },
        },
        on {
            events: [TodoPurgedDomainEvent],
            mutation: DeleteTodo,
            input: { todo_id: aggregate_id },
        },
    };
}
```

The framework compares canonical `(aggregate_sequence, publication_ordinal)`
within the owning `(aggregate_type, aggregate_id)` stream. A late snapshot
cannot overwrite a newer row or resurrect a deleted one. Even deletion before
creation leaves a durable tombstone. A newer snapshot can recreate the row.
Source fences, physical rows, row revisions, input receipts, stream heads and
causal observations commit atomically in the memory, SQLite and PostgreSQL
adapters. A late input confirms the current row revision without generating a fake row
update; a concurrent change makes that confirmation retry through the normal
projection conflict path.

Use this only for complete replacement snapshots with stable row keys. Every
affected key must be owned by one aggregate stream; joins, counters, partial
patches and relationship side effects need their own ordering/fold semantics.
This mode rejects delta operations, expression partitions and direct placement.
Different aggregate streams cannot take over an existing fenced key. Matching
source versions with conflicting occurrence content fail closed.
`source: external_snapshot` is the same fence keyed by an external source's
own version (see [external facts](../external-facts.md)).

Migration `0005_projection_source_snapshots` persists the fence alongside each
record, including tombstones; compaction does not remove it. Rows a
stream-ordered program wrote carry no fence, and the snapshot program cannot
tell whether such a row is newer than an input. Against one it fails closed:
the first input that touches it is refused (`source snapshot requires
rebuilding an unversioned row`), recorded as a `modeled_apply` failure, and
its partition stops with the row unchanged; it is never overwritten out of
order. Changing the projection's version does not change this. So converting
a projection on a database it already wrote needs, before the new program
first runs, either a [snapshot rebuild](#rebuilding-existing-snapshot-projections)
from retained canonical events, or a reset of the read model, its receipts
and the history it is projected from together (a demo or development
database). A partition already stopped this way is not repaired by
`repair_projection` (the row is still unversioned): rebuild or reset, then
repair. Input receipts and message-id checks still apply; this is not a
replacement for reliable broker delivery or an incremental-event reorder
buffer.

A hand-built `ProjectionProgram` opts in with
`.with_source_ordering(SourceOrdering::AggregateSnapshot)` (or
`ExternalSnapshot`); the default, `SourceOrdering::Stream`, is the stream
order described above. The ordering is part of the canonical program
identity. Browser optimism uses the same
mutation program, and authoritative confirmation uses committed row revisions
rather than comparing browser timestamps.

## Rebuilding existing snapshot projections

Use explicit maintenance, not a startup fallback or republishing loop:

```rust,ignore
// Stop producers, drain outboxes, stop consumers, and back up the read model.
// Reuse the projector the application mounts.
let projector = projections().projector(TODOS);
let rebuild = projector.begin_snapshot_rebuild(&repository).await?;
// Read history AFTER capturing the target inventory. Another authoritative
// archive can supply these canonical occurrences; rebuilding is bus-neutral.
let events = nats_bus.retained_domain_events().await?;
let plan = rebuild.from_complete_history(&events)?;
println!("{} records to rebuild", plan.record_count());
plan.apply(&repository).await?;
```

Memory, SQLite and PostgreSQL commit complete rows/tombstones, source fences,
new record revisions and live-query changes atomically. A concurrent update,
insertion or deletion invalidates the captured inventory. Failure rolls back the
whole projection. Input receipts, stream heads, command ledgers and prior
causal observations are preserved; maintenance does not claim a domain command
occurred. No domain handlers, external effects or queue sends run.

The archive must cover every existing record and retain its stored source
occurrence, where present. Conflicting duplicate occurrences, missing aggregate
sequence prefixes and stale source heads fail closed. The caller must establish
history completeness: even a broker stream starting at sequence one may have
been created after its aggregates. The NATS reader verifies a stable, gap-free
retained stream without creating consumers or acknowledging messages, but cannot
prove that unpublished events or earlier deleted streams never existed.
`from_complete_history_with_coverage` additionally checks the history against
`AggregateRebuildCoverage` captured from the original event store.

A program fed by [derived facts](#input-identity-and-order) rebuilds from a
history of those facts, as one fed by external facts does from theirs. No
sequence prefix can be checked for them (a parent may derive nothing, and
the aggregate's event store never holds them), so the caller vouches that the
history holds every fact the deriver published. The other checks hold: every
existing row must be covered, its stored fact present and not newer than the
history's, so a rebuild from a partial history fails closed rather than take
a row back. When no such archive exists, re-derive instead: run the deriver
again over the parents' history and publish what it gives. By promise 1 each
fact has its old id, so one already applied is a duplicate, and a missing
one applies or is superseded by its row.

Rebuild is bounded offline maintenance for one active local, unit-partition
snapshot binding: at most 10,000 records and 100,000 occurrences / 64 MiB of
canonical history. It rejects delta folds and aggregate histories with sequence
gaps. It does not migrate schemas/topologies, perform online shadow swaps, or
make several independent projections one transaction. Keep services stopped if
a multi-projection maintenance run fails; capture fresh inventories and rerun
before resuming them.

## Read Models

Read models are query-optimized relational tables derived from aggregates,
event records, or published messages. They are written as declared relational
rows using table metadata from `#[derive(ReadModel)]`. Use JSON/JSONB columns
for whole-view or semistructured fields.

### Defining a Read Model

```rust,ignore
use serde::{Deserialize, Serialize};
use distributed::read_model::ReadModel;

#[derive(Clone, Debug, Serialize, Deserialize, ReadModel)]
#[table("game_views")]
pub struct GameView {
    #[id]
    pub id: String,
    pub player_name: String,
    pub score: i32,
    #[readmodel(jsonb)]
    pub metadata: serde_json::Value,
}
```

Read permissions live next to the model in `impl AuthorizedReadModel`, and one
`ReadModels` list feeds schema bootstrap, the GraphQL engine and client export
(see [GraphQL permissions](graphql.md#permissions-deny-by-default)).

### Typed JSON columns

A `Vec`, map or `#[readmodel(jsonb)]` field is a JSON column. Its Rust type
must implement `JsonType`, the serialized shape of the value. Generated
clients type the column from it instead of `unknown`: a
`Vec<Vec<Tile>>` with a unit-only `Tile` enum becomes
`readonly (readonly ("hole" | "player" | …)[])[]`. Derive it next to Serde:

```rust,ignore
#[derive(Clone, Copy, Serialize, Deserialize, distributed::table::JsonType)]
#[serde(rename_all = "snake_case")]
pub enum Tile { Hole, Unvisited, Visited, DeadBySuicide, DeadByHole, Player }
```

The derive covers named-field structs and unit-only enums, and follows
`rename` / `rename_all`. A Serde attribute that changes the shape
(`flatten`, `skip*`, `with`, `tag`, `untagged`, …) is a compile error. A
`serde_json::Value` column states that its shape is unknown.

The same shape types an `Atomic<M>` command's output, which is `M`'s stored
row: the generated `Command_<field>_Output` has the column's exact type, as a
query row does. A `serde_json::Value` field of a derived `CommandInput` or
`CommandOutput` stays `ReplicaValue`.

A generated client's contract (and its schema hash) does not depend on the
database. Its JSON-column filters are the dialect-neutral operators (`_eq`,
`_in`, `_is_null`, …); Postgres's `jsonb` operators (`_contains`,
`_contained_in`, `_has_key`) are on its GraphQL schema for raw GraphQL only.

### Eventual Projection

A projection maps domain events to a mutation program: on these events, run
this mutation with this input. The mutation is authored as a syntax-only
GraphQL-shaped document (`mutation_file!`), not a public GraphQL field, and
the same program runs in the server projector and in the browser replica for
optimism
([`todos.rs`](../../tests/e2e-ui/crates/projections/src/todos.rs)):

```rust,ignore
#[allow(non_snake_case)]
pub fn SaveTodo() -> Mutation<()> {
    mutation_file!("src/mutations/save_todo.mutation.graphql")
}

distributed::projection! {
    pub const TODOS: ProjectionDescriptor<EventualOnly> = {
        name: "project_todos",
        version: 1,
        model: Todos,
        on {
            events: [TodoCreatedDomainEvent, TodoCompletedDomainEvent /* … */],
            mutation: SaveTodo,
            input: { todo: body },
        },
        on {
            events: [TodoPurgedDomainEvent],
            mutation: DeleteTodo,
            input: { todo_id: aggregate_id },
        },
    };
}
```

```graphql
mutation SaveTodo {
  upsert_todos(object: $input.todo)
}
```

Mount it once per process with `LocalProjectionMounts` and consume it from
the module's routes
([`projections.rs`](../../tests/e2e-ui/crates/service/src/modules/projections.rs),
[`todo.rs`](../../tests/e2e-ui/crates/service/src/modules/todo.rs)):

```rust,ignore
let projections = LocalProjectionMounts::builder("e2e-ui", "ordered-domain-events")
    .eventual(TODOS)
    .direct(BLOB_GAMES)
    .build()?;

Routes::for_aggregate(stores)
    .mount(todo_domain::commands::create())
    .consume_projection(projections.projector(TODOS))
```

The projector consumes published domain events and commits the row changes,
row revisions, input receipt, stream head and causal observations in one
adapter transaction, so bus redelivery is idempotent.

Each projector consumes through a durable consumer of its own. `Service::run`
subscribes one per projector, in the consumer group `<group>-<projector>`, so
each keeps its own cursor, retry and dead-letter path and sees its events in
broker order. Event handlers registered with `.event(..)` share the service's
own consumer and never wait behind a projector.

A projector is itself a handler of the event, and the framework sets no order
between it and any other handler. A handler must not depend on a read-model
row written by the same event: take what it needs from the event or the
aggregate, or react to a later domain event.

`RunOptions::until_idle()` drains all of these consumers together. The run
ends when every consumer is idle at the same time, so an event a handler
publishes during the run is projected in that run.

A stream-ordered projector's input is never passed while it fails. A
retryable failure is retried by the consumer itself, which holds the delivery through the backoff
instead of handing it back to the bus: a bus that does not keep a retried
message's place (NATS JetStream) would otherwise deliver the next input
first, and the retried one, now older than its stream's head, would be late:
a stream-ordered program would stop with `out_of_order_input`. When the attempts run out
(`RunOptions::max_attempts`) the failure is recorded like a permanent one.
A snapshot projection takes its inputs in any order, so its consumer hands
a failed input back to the bus like any handler, and the inputs behind it
go on; its last failure is still recorded, never dead-lettered.

The same holds across processes. On NATS JetStream a stream-ordered
projector's durable
consumer allows one unacknowledged delivery (`max_ack_pending` 1; an
existing durable is updated in place), so while one replica holds an input,
or after a process died holding it, no replica receives a later one: the
held input comes back first, after the consumer's ack wait (30 s by
default). RabbitMQ gives the same with a single-active-consumer queue, Redis
Streams with one reader per group. Running several replicas of a service
therefore gives a stream-ordered projector failover, not parallelism, and
its group waits on its oldest input while that input is retried or held:
the order costs that head-of-line wait. The SQL log gets the same from its
group lease. A snapshot projector's replicas share its work on RabbitMQ,
Redis Streams and NATS.

Every projector input is a canonical domain event occurrence, as the outbox
publishes it: an aggregate's event, or an external fact published with
`publish_external`. Its id is the message id, its event name is the message
name, and its causation is the message's (for an external fact, its own id). A closure projector
(`Routes::causal_projector::<I>`) receives the occurrence's body decoded as
`I`, and a partition path reads that body. A delivery that is not such an
occurrence (any other payload, or one that disagrees with its envelope) is
recorded as an ingress failure and stops the projector before its handler
runs. A delivery without a message id or causation id cannot be recorded at
all; its consumer retains it and stops.

A projector that cannot accept an input records a durable failure for that
partition and its consumer stops, retaining the failed delivery. The other
projectors keep consuming, and `run` returns the stopped projector's error
when they finish. The error names the projection and carries a
`ProjectionRepairHandle`.

A long-running service does not finish, so do not wait for that error. Ask
instead: `Service::stopped_projections()` reads the stops from the projection
store and returns each stopped projection's name, failure code and repair
handle. Any service built over the same stores answers, in any process,
before and after a restart; an empty list means none is stopped. Fix the
cause, call `Service::repair_projection(&handle)`, and restart consumption:
the projector resumes from its failed input, so no later event passes it.

`GET /health` (and the gRPC `Health` RPC) report the same list, and say
`"status": "degraded"` while it is not empty. They still answer `200`: a
restart does not repair a stopped projection, so failing liveness would
crash-loop the pod, and the service still serves commands and its other read
models, so failing readiness would take working capacity away. Alert on the
body's `status`, not on the probe. The report gives the failure code (the
stage that failed, such as `handler_error` or `ingress_partition`), never the
recorded error text, which can carry event payload or tenant data and
stays in the projection store (`projection_failures.failure_bytes`). Each
poll costs one indexed query per projector that
reads only stopped partitions, bounded by a 500 ms timeout after which the
report is `degraded` with the list unknown (`null`).

A delivery the transport cannot decode at all (a corrupt row, an envelope
with a malformed header) is not an input the projector can record: there may
be no id or position to record it under. Its consumer retains the delivery
and stops instead, logging the projection and the decode error, and resumes
once the delivery can be decoded (a consumer that understands it). It is
never dead-lettered and passed. A delivery whose name is readable and is not
one of the projector's events goes the ordinary way.

A projector needs nothing from the bus but the event: it consumes from the
in-memory, SQL, NATS JetStream, Kafka, RabbitMQ and Redis Streams buses and
the Knative ingress alike. A snapshot projection runs correctly on every one
of them. A stream-ordered projection also needs each aggregate's events in
order, through retries, crashes and replicas, which the in-memory bus, the
SQL log, NATS JetStream, Kafka (keyed by stream), RabbitMQ
(a stream-ordered projector's queue has a single active consumer, prefetch
one, a retry requeued in its place) and Redis Streams (one reader per
stream-ordered projector's group, the oldest pending entry first) give. A default Knative broker and a celld Queue relay in front of a native
bus do not: a Knative broker delivers each event by its own request, and
celld Queue retries each failed delivery on its own, so a reordered pair of
one aggregate's events stops the projector with `out_of_order_input` (it
never folds the stream wrongly). Every bus runs the same projector suite
(`projector_conformance_tests!`); see the
[bus contract](../bus-contract.md#where-transports-differ).

### Changing a projection

A changed projection applies to the events delivered after it is deployed.
Rows already written stay as they are: starting a service with a new program
resets nothing and refuses nothing, and two nodes running different programs
can write the same partition during a rollout. To recompute existing rows,
rebuild them explicitly (see above).

A projection declares no epoch. The store gives each partition's change log
a random identity when the first write creates the partition, and every
later reader and writer uses the stored one. A partition created by an
earlier release keeps the epoch it was created with. A live query opened
before that first write is positioned before it: it receives the first write
as an ordinary update, with no reset.

### Atomic Commits (Read Model + Aggregate)

When the response to a command must include the fully consistent, updated
view, declare the command `Atomic<Model>` and mount its projection with
`.direct(..)` (a `ProjectionDescriptor<DirectCandidate>`). The handler builds
the row with the projection's own mutation (`Mutation::from_state`) and stages
it with the aggregate; the row commits in the same transaction as the
aggregate's events and the ledger receipt, and the response is that committed
row ([`blob.rs`](../../tests/e2e-ui/crates/service/src/modules/blob.rs)):

```rust,ignore
pub async fn handle_move(
    ctx: &CausalCommandContext<'_, BlobGame>,
    input: BlobMoveInput,
) -> Result<PreparedCommand<Atomic<BlobGames>>, HandlerError> {
    let owner = ctx.user_id()?.to_string();
    // … parse input.direction into `direction` …
    let repo = ctx.repo();
    let mut game = repo.get(&input.game_id).await?
        .ok_or_else(|| HandlerError::NotFound(input.game_id.clone()))?;
    game.move_dir(&owner, direction).map_err(HandlerError::rejected)?;
    let row = SaveBlobGame()
        .from_state(&BlobGameState::from(&*game))
        .map_err(|error| HandlerError::Other(Box::new(error)))?;
    repo.readmodel(row).publish_events().commit(game)?.atomic()
}
```

The commit is checked against the command's declared direct projection
target: it must stage exactly one upsert of the returned model, and that row
must equal the returned row. `CommitBatch` carries streams,
outbox messages, snapshots, schedules and inbox receipts only, never raw
read-model rows.

This is a deliberate consistency tradeoff: the row is in sync with the
aggregate only when the repository can write both in the same transaction
boundary. For cross-service or cross-database views, use an eventual
projection instead.

### Loading

```rust,ignore
use distributed::read_model::ReadModelWorkspaceExt;
use distributed::table::{RowKey, RowValue};

let loaded = repo
    .workspace()
    .load::<GameView>(RowKey::new([("id", RowValue::String("view-1".into()))]))
    .one()
    .await?;
```

`one()` returns `Option<Versioned<GameView>>`.

### Relational metadata, includes, and schema

- **Derive:** `#[derive(ReadModel)]` + `#[table("...")]` (or `#[readmodel(table = "...")]`)
  emit `RelationalReadModel` metadata, row conversion, PKs, indexes, FKs, and an
  adapter-owned version column. Use `#[id]`, `#[index]` / `#[unique]`,
  `#[readmodel(jsonb)]`, and relationship attributes (`has_many` / `belongs_to` /
  `many_to_many` + `foreign_key` / `through` / `target_foreign_key`).
- **Relationship keys:** `foreign_key` lists columns on the FK-holding table in
  the other end's PK order (comma-separated, same arity as that PK). GraphQL
  ANDs those equalities for `has_many` and `belongs_to`, including composite
  identities. `many_to_many` uses a `through` table that holds each end's full
  PK (same-named columns, or `foreign_key` / `target_foreign_key` in PK order).
  A one-column `foreign_key` on a composite PK is an error, not a silent
  `.first()`.
- **Unique-key joins:** direct relationships can set
  `references = "namespace,revision"` alongside
  `foreign_key = "object_namespace,object_revision"`. The referenced columns
  must be a complete declared unique key, such as
  `#[unique(columns = ["namespace", "revision"])]`, on the target of
  `belongs_to` or the source of `has_many`. Foreign-key columns pair in the
  declared reference order. This lets a model retain a surrogate primary key
  for row identity while relating by a domain key. Missing/null foreign keys
  produce no match; nested target permissions still apply. Omitting `references`
  selects the primary key. `references` is not supported on `many_to_many`.
- **Cyclic singular relationships:** use `Option<Box<T>>` for a `belongs_to`
  field when two models refer to each other. For example,
  `#[readmodel(belongs_to = "Profile", foreign_key = "id")]`
  `profile: Option<Box<Profile>>`. The box only gives Rust a finite-sized type;
  GraphQL still exposes one nullable `Profile`, not a list or embedded JSON
  column. Ordinary `Option<T>` remains the same singular relationship.
- **Writes:** only projections write read models: eventual projectors, or the
  `Atomic` path above for a direct projection.
- **Internal loads:** PK-anchored includes —
  `store.workspace().load(...).include(...).one()` (one-level, opt-in;
  `has_many` / `belongs_to` only, single-column join). Nested queries go
  through GraphQL.
- **Read-model cache:** wrap the service read-model store in
  [`CachedReadModelStore`](../../src/read_model/cache.rs) and mount that
  wrapper as the store projectors commit through. Loads and scans are
  served from a TTL + LRU cache. A successful write-plan commit, modeled
  `aggregate_snapshot` / causal projection commit, or snapshot rebuild
  through the wrapper invalidates every cached load or scan that depends
  on a written table, including parent graphs that included that table.
  Invalidation runs after the commit succeeds, so a concurrent miss cannot
  keep serving the pre-commit row. A miss records the cache generation
  before reading the store and skips the insert if a write invalidated in
  between. `ReadModelCache::invalidate_event` remains available for a
  writer that bypasses the wrapper; call it only after that write commits.
  The cache is process-local. Wrapping a store does not install
  `Service::with_rate_limit`, and a rate limiter does not invalidate a
  cache. A write on instance B does not clear instance A's cache. A
  reader on another process, a replica that lags the writer, or a
  same-transaction direct projection committed on the unwrapped
  repository stays bounded by the TTL unless that process invalidates
  from the committed `ReadModelChange` stream
  (`ReadModelCache::invalidate_change`). An in-flight miss that overlaps
  that invalidation must not insert the pre-write graph. `stats()`
  reports hits, misses, invalidations, and evictions.
- **Schema lifecycle:** `ReadModels::catalog()` returns the `ReadModelCatalog`;
  `SqlStores::bootstrap_read_models(catalog)` creates its tables for
  development and tests, and `distributed schema` renders migration SQL (or an
  Atlas resource) from the service's `read_model_catalog()` entrypoint (see the
  [CLI guide](cli.md)).
- **Non-goals:** public query APIs belong on the [GraphQL layer](graphql.md)
  (not the include loader).

```rust,ignore
#[derive(Clone, Debug, ReadModel)]
#[readmodel(table = "projects", primary_key = ["workspace_id", "path"])]
pub struct ProjectView {
    pub workspace_id: String,
    pub path: String,
    #[readmodel(belongs_to = "WorkspaceView", foreign_key = "workspace_id")]
    pub workspace: Option<WorkspaceView>,
    #[readmodel(has_many = "ProjectFileView", foreign_key = "workspace_id,path")]
    pub files: Vec<ProjectFileView>,
    #[readmodel(
        many_to_many = "LabelView",
        through = "project_labels",
        foreign_key = "workspace_id,path",
        target_foreign_key = "label_id"
    )]
    pub labels: Vec<LabelView>,
}
```
