# GraphQL reads inside an application transaction

Use `GraphqlEngine::execute_in_transaction` when the application already owns
a SQLx transaction. It runs one authorized relational query on that connection,
including any nested relationships. The application controls locks, isolation,
timeouts in the database, subsequent work and the final commit or rollback.

The [standalone example](../../examples/transactional-query/src/main.rs)
creates temporary PostgreSQL tables, inserts two tasks and queries them before
rolling back. Alice sees only her own task. Set `DATABASE_URL` to a PostgreSQL
database where you can create temporary tables, then run

```sh
cargo run -p distributed-transactional-query
```

## Integrate with an existing application

Enable `graphql` and either `postgres` or `sqlite`. Use SQLx 0.9 and
async-graphql 7 with the same versions as the engine. See the example's
[dependencies](../../examples/transactional-query/Cargo.toml).
The existing `graphql` feature includes HTTP dependencies. No HTTP server,
gateway, command service, event store, bus or projection worker needs to run.

1. Keep your migrations. Derive `ReadModel` on a Rust struct per table or
   view. Match SQL names, scalar types, nullability, collation and a stable,
   unique, non-null key. Use a view to adapt incompatible types or names.
   Use PostgreSQL `COLLATE "C"` or SQLite `BINARY` for text comparisons.
   A declared key on a view is a promise the application must uphold.
   Building the engine does no database introspection, bootstrap or migration.
2. Build the engine once with `GraphqlEngine::builder(pool.clone())`. Register
   the models and role grants with `.model`. Declare joins on the Rust models
   or compose relationships with `.model_schema`. Grant the target model
   separately. The example filters both projects and tasks by `x-user-id`
   while keeping the owner column private.
3. Authenticate the caller. Populate a trusted `Session` with asserted roles
   and claims. The direct Rust API accepts that session as authoritative.
   Never copy arbitrary client headers into it. The builder still requires
   an HTTP identity configuration. The example's development setting is
   unused by direct execution and unsafe for a public endpoint.
4. Acquire your connection, begin your transaction, coordinate access and
   establish any database-dependent claims. Inspect the GraphQL response
   before deciding whether to commit.

```rust,ignore
let mut tx = pool.begin_with("BEGIN ISOLATION LEVEL READ COMMITTED").await?;
// Acquire application locks and refresh authorization here.
let response = engine.execute_in_transaction(&session, request, &mut tx).await;
if response.is_ok() {
    // Any additional operations here still use the same transaction.
    tx.commit().await?;
} else {
    tx.rollback().await?;
}
Ok(response)
```

Pass a mutable SQLx transaction, including one borrowed from a connection.
The engine checks the dialect. The application must ensure the transaction
uses the intended database, trusted search path, database role and schema.
Use a trusted view definition and appropriate database privileges. The engine
does not set the transaction read-only. It does no pool checkout, replica
routing, transaction control, savepoint or settings change. A gateway build
retains the primary check in the PostgreSQL result statement.

## What the read guarantees

The input and output are the same `async_graphql::Request` and
`async_graphql::Response` as `execute`. Select a single query root (list,
by primary key or aggregate). Aliases, variables, fragments, filters,
ordering, limits and nested selections work as usual. The single-root
check counts field occurrences through fragments before directive evaluation.
A skipped root runs no SQL. Split multiple roots into calls if separate
statement snapshots are acceptable.

The ordinary authority resolver selects the role schema. No roles selects
the anonymous role. With multiple asserted roles, explicitly select a
permitted role via `extensions.distributed.client`. Bare role selection on a
non-protocol engine checks membership or the anonymous role and does not
validate a protocol schema hash. Each call validates and compiles against
the current engine and session. No authorized plan escapes the request.
The same compiler enforces column and aggregate grants, row predicates at
each scan, relationship permissions, typed claim binds and
[query cost limits](../graphql-query-cost.md). The common executor decodes
the dialect's JSON and strips compiler-only keys. The dynamic schema shapes
the result, including nulls and aliases.

**Only ordinary relational reads are supported.** Mutations, subscriptions,
introspection roots, command status, cell and external roots, multiple roots
and request extensions other than the client selector are refused.
This includes gateway freshness, delivery validation and live resume.
Protocol-enabled engines are refused even for a plain-looking query.
Named application surfaces require that protocol today. Use managed
execution for them. There is no fallback to a less privileged or differently
authorized query or to the engine pool.

The managed executor opens a read snapshot per root (PostgreSQL REPEATABLE
READ READ ONLY or SQLite BEGIN). A protocol read can collect revision,
live cursor and gateway version evidence in additional statements in that
snapshot. A caller transaction could see different snapshots between
statements, expose uncommitted changes or point at a different store.
Even checking isolation would leave the latter two problems. The borrowed
path never issues a causal envelope, freshness proof or live cursor.

## Snapshots and lock waits

Each result and all its nested SQL predicates use one statement. Previous
writes on the same transaction are visible. Session values are bound from
the supplied session and never refreshed implicitly.

| Caller configuration | What an authorization read sees |
|---|---|
| PostgreSQL READ COMMITTED | Each statement sees commits preceding its start. Acquire the lock in a separate statement, wait for it to return, then read authorization data and run GraphQL. A wait within a statement does not refresh that statement's snapshot. |
| PostgreSQL REPEATABLE READ | The first snapshot can predate the wait. A subsequent read can still see the old grants. Arrange coordination before establishing that snapshot or restart the transaction when fresh grants are required. |
| PostgreSQL SERIALIZABLE | The same snapshot caveat applies. Handle serialization failures across the entire transaction, including commit. |
| SQLite | The caller's locking and journal modes apply. An established WAL read snapshot can retain old data until the transaction ends. |

On READ COMMITTED, use a lock respected by **all** relevant writers if
permissions must remain stable between a separate authorization statement
and the read. Refresh stale session claims after acquiring it. Avoid publishing
results that depend on a successful commit until it succeeds.
See [PostgreSQL isolation](https://www.postgresql.org/docs/17/transaction-iso.html)
and [SQLite isolation](https://www.sqlite.org/isolation.html).

## Errors, timeout and cancellation

Validation and compilation failures return GraphQL errors before SQL.
The engine's `statement_timeout` bounds the wait for statement execution
and decoding (default five seconds). It excludes request preparation and
final GraphQL shaping. Set a database timeout yourself when required.
The engine returns `TIMEOUT` for its deadline and PostgreSQL SQLSTATE 57014
(including external query cancellation). Other database failures become
`INTERNAL` without SQL details. This API returns no raw SQLx error.

Dropping the future stops waiting. No background resolver retains the
transaction. Database or SQLite worker activity can continue, and the next
operation, including rollback, may need to wait for it. PostgreSQL errors
can abort the transaction and cause subsequent statements to fail with
25P02. Roll back or recover using a savepoint the caller established.
After cancellation or timeout, prefer rollback and handle connection
failure. Distributed does no automatic retry or recovery.

## Client and replica adoption

The engine exports role SDL with `ir_sdl_for_role` and a client manifest with
`client_manifest_for_role` after setting a stable `service_id`. No projector
is needed for ordinary code generation. With the example's environment set,
generate an operation from the repository root with

```sh
mkdir -p target/transactional
cargo run -p distributed-transactional-query -- --manifest > target/transactional/manifest.json
echo 'query Projects { projects { project_id tasks { title } } }' > target/transactional/projects.graphql
cargo run -p distributed_cli -- client --role member \
  --manifest target/transactional/manifest.json \
  --documents 'target/transactional/*.graphql' --out target/transactional/client
```

The same example manifest also compiles a query marked `@load`. Since
the example disables subscriptions, the compiler rejects `@live` with
`client.live.unavailable`.

| Capability | Adoption boundary |
|---|---|
| Ordinary query | Use the generated document and data/variable types with your own transport. The canonical document can request extra authorized identity fields under wire aliases. Select the public result shape if returning it directly. |
| Caching and deduplication | The normalized replica deduplicates in-flight reads and reuses complete results in an authorized scope. It rejects a response missing `extensions.distributed`. Plain reads need application-managed caching, partitioned by effective authority, or a separate protocol-enabled endpoint. |
| SvelteKit islands and `@load` | The compiler can emit bindings and boundary metadata. Built-in SSR normalization, dehydration and first-request reuse require protocol responses and matching server-issued hydration authority. Ordinary SvelteKit loaders can call an application endpoint directly. |
| `@live` | Managed subscriptions re-execute on change notifications. An external writer must publish relevant changes after commit, for example via `change_hub().publish(...)` or a change stream, covering every serving instance. SQL writes alone emit no notification. |
| Causal state | Visible keys can identify normalized objects. Comparable revisions, tombstones, resumable cursors and command confirmation need the corresponding projection ownership, durable evidence and protocol participation. Invalidation alone cannot supply those guarantees. |

The [JS client guide](../../js/README.md) describes the full runtime.
Potential follow-ups are a transport-free builder for direct sessions, a
plain typed fetch adapter, and an explicit integration for durable external
change notifications. A pool-free builder would save a handle for callers
without a pool. It would also need to separate dialect selection and disable
pool-backed operations. For existing pool owners the clone shares the pool.

## Execution cost

Run the [release benchmark](../../src/graphql/engine/transaction/benchmark.rs)
with a test `DATABASE_URL` and permission to create temporary tables.

```sh
cargo test --release -p distributed --lib --features graphql,postgres \
  transaction_latency -- --ignored --nocapture
```

These local measurements used PostgreSQL 17.12 in Docker on ARM64, SQLx
0.9.1 with default connection checks and a four-thread Tokio runtime.
Each worker read ten IDs from 100 rows with an owner predicate. Each cell
is the median of three runs with 20 warmups and 500 timed samples per worker.
These small, local, warm reads illustrate the cost of the calls. They exclude
HTTP, response serialization, application coordination and commit of an
application transaction. Tail latency varied between runs.

| Path | Workers | p50 µs | p95 µs | p99 µs | Calls/s |
|---|---:|---:|---:|---:|---:|
| Prepare through compilation | 1 | 8 | 11 | 12 | 107,429 |
| Direct SQL | 1 | 122 | 176 | 251 | 7,751 |
| Caller transaction | 1 | 147 | 231 | 326 | 6,250 |
| Managed | 1 | 495 | 801 | 1,002 | 1,868 |
| Prepare through compilation | 8 | 17 | 103 | 178 | 213,039 |
| Direct SQL | 8 | 269 | 490 | 678 | 25,352 |
| Caller transaction | 8 | 347 | 537 | 681 | 21,854 |
| Managed | 8 | 1,319 | 1,897 | 2,405 | 5,910 |

The compile measurement stops when the resolver supplies the plan. It includes
parsing, authorization, schema validation and SQL generation. Direct SQL
uses that exact statement, binds and SQLx JSON decoding. Both GraphQL paths
compile afresh and shape the response. The benchmark sizes the pool to one
or eight connections. Compilation uses none. SQL and borrowed execution hold
one transaction per worker for the run. Managed execution checks a connection
out per call. The measurements do not imply that holding long transactions
improves overall pool capacity.

A separate local PostgreSQL wire trace counted simple query and extended
protocol Sync cycles. The single-worker run produced 520 Bind/Execute cycles
for each SQL path including warmups. The borrowed loop added no other
cycles. The enclosing benchmark transaction began and rolled back once per
worker. A cold statement added a Parse/Describe cycle per connection.
Managed execution added 520 combined BEGIN and SET LOCAL messages, 520
commits and 1,040 standalone Syncs for pool checkout and release checks.
That is **one warm exchange** in an existing transaction and **five per
managed read** with this pool. The asynchronous release check can fall
outside the latency of the returning call. Changing SQLx connection
validation affects pool safety and was outside this change.
