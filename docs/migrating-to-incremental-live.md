# Migrating to incremental live queries

A commit now wakes only the live queries that its rows can change, and a live
query is sent only what changed. This page lists what an existing application
can notice, how to find out whether it is affected, and what to change. How
live queries work is in [live query delivery](live-query-delivery.md).

Most applications need only the first section and the check for hand-written
rows. Upgrade the Rust framework, the CLI and the JavaScript client together.

- [Before you deploy](#before-you-deploy)
- [Writing rows](#writing-rows)
- [Values in GraphQL results and filters](#values-in-graphql-results-and-filters)
- [Rust API](#rust-api)
- [Live queries](#live-queries)
- [Gateways](#gateways)
- [JavaScript client](#javascript-client)
- [New and optional](#new-and-optional)

## Before you deploy

### Breaking: migration 0023

- **Was:** a commit told the live queries of its own process what it changed.
  On PostgreSQL it also sent a `NOTIFY`.
- **Now:** every commit that changes a read model also writes one entry to the
  table `distributed_read_model_changes`, in the same transaction. Migration
  0023 creates the table. Without it, those commits fail.
- **Are you affected?** Yes, with SQLite and with PostgreSQL. The in-memory
  repository has no table.
- **What to do:** run the migration before the new version serves traffic.
  `connect_and_migrate(..)` and `migrate()` apply it. If you copy the SQL files
  to a tool of your own, add `0023_read_model_changes.sql` from
  `migrations/sqlite` or `migrations/postgres`.

### Do not serve both versions at once

An old and a new process tell each other of no commit. This is who hears what:

| Live queries in | a commit of an old process | a commit of a new process |
|---|---|---|
| a new process | never told | told within 25 ms |
| an old process | told only of its own | never told |

Nothing wrong is written, and queries over HTTP are right in both. But a live query
shows old rows:

- **In a new process there is no time limit.** A missed change appears when something
  else runs the query, or when the client subscribes again. A later commit to the same
  table need not do it, because it runs only the queries that its own rows can change.
- **In an old process** a missed change appears after the next commit of that process to
  the same table. So it was before, between old processes: they sent a `NOTIFY`, but
  the framework never listened to it. If your application listens itself, it hears
  nothing from new processes.

So stop the old version before you start the new one:

1. Run migration 0023. Old processes that are running go on as before. An old process
   that starts after this and calls `migrate()` fails, so restart none, and plan a
   rollback before you deploy.
2. Stop all old processes, those that only write read models too. In Kubernetes,
   `strategy: Recreate` does this for one Deployment.
3. Start the new ones.

If you cannot stop serving, keep the time in which both run short, and replace processes
that only write read models first. After the last old process has stopped, run this
once. Every live query in the new processes then runs once and shows what it missed:

```sql
INSERT INTO distributed_read_model_changes (change) VALUES ('{}');
```

Replace a gateway that shares live queries before you serve the new JavaScript client.
That client asks for frames that hold only what changed. An old gateway refuses them, and
ends a live query with `LIVE_RESET_REQUIRED` at each change. The other way round is no
problem: a browser tab that still has the old client works with the new gateway and
server.

### Breaking: PostgreSQL 13 or later

The migration uses `xid8` and `pg_current_xact_id()`, which older servers do not
have. Check with `SHOW server_version;`.

### Database roles

Skip this if one role owns the tables and runs everything. Otherwise grant the
new table to each role that needs it:

```sql
-- A process that commits to read models. It reads back the position it wrote.
GRANT SELECT, INSERT, DELETE ON distributed_read_model_changes TO app_writer;
-- A process that only serves live queries.
GRANT SELECT, DELETE ON distributed_read_model_changes TO app_reader;
```

`DELETE` is for removing old entries. A role without it logs a warning and
leaves that to the others, so at least one role needs it.

### The table holds copies of row values

An entry repeats the columns of each row that was written, except values longer
than 1,024 bytes. The last 65,536 entries are kept. So deleting a row from a read
model does not delete its data: the entries of earlier writes keep its values, and the
entry of the delete keeps its key. They go when 65,536 later commits have changed read
models. In a quiet application that can take years.

- **Are you affected?** Yes, if people or tools query the database directly, if
  you rely on column grants or row-level security, or if you must erase data
  within a time limit.
- **What to do:** do not grant `SELECT` on this table to a role that people query
  with. Include the table in the rules for your backups. To erase data, delete the rows
  first, and then run the statements below. Keep their order: the new entry tells every
  live query to run once, so none misses a change whose entry was deleted.

```sql
BEGIN;
DELETE FROM distributed_read_model_changes;
INSERT INTO distributed_read_model_changes (change) VALUES ('{}');
COMMIT;
```

### Each process follows the table

An engine built with `.change_stream(repo.read_model_changes())` looks at the
table every 25 ms, for as long as the engine exists. It does so also when nobody
has a live query open.

- **PostgreSQL:** following takes one connection per process, beside the pool.
  Count it against `max_connections`. It must reach a primary. On a standby every
  live query runs again and again instead, at growing distances of up to 30
  seconds.
- **SQLite:** following reads through the pool you already have. An in-memory
  database is not followed.

## Writing rows

### Breaking: a value must fit its column

- **Was:** a hand-written row or patch could give a column any `RowValue`. The
  database decided what to store, and sometimes stored something else.
- **Now:** the column's type decides. A value that does not fit is refused before
  any SQL runs, in every repository, the in-memory one too. The same holds for
  keys, deletes, loads and scan filters. The table of what each column takes is in
  [Row Values](guides/projections-and-read-models.md#row-values).
- **Are you affected?** Only if you build rows, patches or keys by hand. Derived
  read models and `projection!` mutations always gave fitting values for
  scalar columns. Search for these:

  ```bash
  grep -rnE 'RowValue::|set_serde|insert_serde|RowPatch|RowKey::new' src
  ```

  At run time the error names the model, the column and what it takes: ``model
  `Document` column `score` is Float: it takes a RowValue::F64 or an integer an
  f64 holds exactly, not this string``.
- **What to do:** use the variant of the column.

```rust,ignore
// Before
RowPatch::new()
    .set("score", RowValue::String("7".into()))           // a float column
    .set("settings", RowValue::String(r#"{"a":1}"#.into())) // a JSON column
    .set_serde("avatar", &bytes)?;                        // a Vec<u8>, a bytes column

// After
RowPatch::new()
    .set("score", RowValue::F64(7.0))
    .set("settings", RowValue::Json(serde_json::json!({ "a": 1 })))
    .set("avatar", RowValue::Bytes(bytes));
```

Also, `to_row()` and `primary_key()` of a derived model give `RowValue::U64` for an
unsigned field. They gave `I64`. Change code and tests that compare the variant.
A key that you write as a non-negative `I64` still finds the row.

### Rows that were stored wrongly stay as they are

The upgrade repairs nothing. Only hand-written rows could be wrong in a scalar
column. These queries find suspects; put your table and column in:

```sql
-- PostgreSQL, a float column
SELECT * FROM t WHERE abs(col) BETWEEN 4.3e18 AND 4.9e18
   OR col = 'NaN' OR (col <> 0 AND abs(col) < 2.3e-308);

-- PostgreSQL, a bigint column
SELECT * FROM t WHERE col BETWEEN 4300000000000000000 AND 4900000000000000000
   OR col BETWEEN -4900000000000000000 AND -4300000000000000000;

-- SQLite, a float column. For others: 'text', 'integer' or 'blob'.
SELECT * FROM t WHERE typeof(col) NOT IN ('real', 'null');
```

They find suspects, not proof: a value in these ranges can be right, and one that
was rounded leaves no trace.

JSON columns are different: derived models were affected too. Lists and objects
were always right. A single string or boolean in a JSON column, such as an enum
under `#[readmodel(jsonb)]`, was not:

- On SQLite the string `"1"` was stored as the number `1`, and `true` as `1`. Most
  other strings made every read of the row fail.
- On PostgreSQL a string that spells JSON, such as `"1"`, was stored as what it
  spells. Other strings and booleans were refused.

Such a row is right only after it is written again. If you have such a column,
[rebuild its projection](guides/projections-and-read-models.md#rebuilding-existing-snapshot-projections)
or write the rows again.

## Values in GraphQL results and filters

### Breaking: three values are spelled differently

| Column | Was | Now |
|---|---|---|
| Boolean, SQLite | `1`, `0` | `true`, `false` |
| null `Bytea`, SQLite | `""` | `null` |
| `Bytea`, PostgreSQL | base64 with a line break after every 76 characters | base64 without line breaks |

- **Are you affected?** Yes, if something other than the generated client reads
  the results, or if tests compare them. Search for `=== 1` and `=== 0` on Boolean
  fields, and for `=== ""` on `Bytea` fields.
- **What to do:** expect the values in the last column.

### Breaking: filters on a JSON column compare JSON

- **Was:** a string, number or boolean in `_eq` was compared as plain text or as a
  plain number. `_eq: "1"` could match the number `1`.
- **Now:** it is a JSON value. The string `"1"` and the number `1` are different.
- **Are you affected?** Search your queries for `_eq`, `_neq`, `_in` and `_nin` on
  columns that hold JSON. Row policies written in Rust compare as before.
- **What to do:** write the value with the type that is stored.

```graphql
# Before: matched the number 1
{ settings(where: { level: { _eq: "1" } }) { id } }
# After
{ settings(where: { level: { _eq: 1 } }) { id } }
```

### Floats in JSON are read exactly

The framework turns on the `float_roundtrip` feature of `serde_json`. Cargo turns
it on for your whole build. A float that your own code parses from JSON can
differ from before in its last bit. Change tests that compare the old digits.

## Rust API

The compiler finds every item that is gone or renamed. What it cannot find is
said below. Most applications use none of these.

### Repositories and change streams

| Was | Now |
|---|---|
| `SqliteRepository` and `PostgresRepository` `::without_read_model_change_notify()` | Gone. Remove the call. Nothing uses `NOTIFY` any more. |
| `ReadModelChange { tables }` | There is a second field, `rows`. Write `ReadModelChange::new(tables)`. |
| `ReadModelChange: Eq` | `PartialEq` only. |
| `ChangeHub::subscribe()` | Gone. Use `repo.read_model_changes()`. |
| `graphql::subscribe::footprint_from_tables(&tables)` | Gone. Use `tables.iter().cloned().collect::<BTreeSet<_>>()`. |
| `TableWritePlan::validate(&self)` | `conform(&mut self)`. It also converts each value to what its column stores. |

```rust,ignore
// Before
plan.validate()?;
let change = ReadModelChange { tables };

// After
plan.conform()?; // `plan` must be `mut`
let change = ReadModelChange::new(tables);
```

If you read `read_model_changes()` yourself, and do not only pass it to
`.change_stream(..)`, four things are new. The compiler does not find them:

- It also delivers the commits of other processes on the same database.
- It can deliver an empty change, and does so at the start. It means "anything may
  have changed". Do not skip it: reload what you hold.
- Call it inside a Tokio runtime, because it starts a task.
- `tables` no longer names the framework's own log of projection changes.

If you have a `PgListener` on the channel `distributed_read_model_changes`, for
example to pass changes between processes, remove it. It hears nothing now, and
the framework does this itself.

### GraphQL server

`graphql::http::serve_graphql_ws` is no longer an `async fn`. It returns a future,
so `serve_graphql_ws(..).await` compiles as before.

### Session claims

- **Was:** `session.get("X-Tenant")` and `session.has("X-Tenant")` looked for
  exactly that key.
- **Now:** if that key is not there, they look for `x-tenant`. Keys in a gRPC
  payload are stored in lower case.
- **Are you affected?** Search for `session.get(`, `.has(`, `.remove(` and loops
  over the session's variables with a key in capitals.
- **What to do:** nothing for `get` and `has`, unless you relied on a miss. With
  gRPC, use lower-case keys in `remove` and when you loop.

Row policies always looked a claim up in both ways, so nobody sees more rows through
them than before. What can change is code that took a miss for an answer. A handler
that refused because `session.get("X-Admin")` found nothing goes on if the request has
the header `x-admin`. A leaderboard with `member_claim("X-Player")` now answers, with the
reader's own entry, where it refused with `FORBIDDEN`.

### Gateway types

`ProxyLimits` has a new public field, `idle_timeout`. A literal that names every
field does not compile. Zero is refused.

```rust,ignore
let limits = ProxyLimits {
    concurrent_requests: 500,
    ..Default::default() // 60 seconds for `idle_timeout`
};
```

The rest concerns only a gateway adapter of your own, built on
`distributed::gateway::delivery`. The native and the Worker gateway need no
change.

| Was | Now |
|---|---|
| `LiveRuntime::Frame`, `LiveRuntime::frame()` | Gone. Frames are `Arc<LiveFrame>`. |
| `LiveOutlet<F>`, `offer(&mut self, frame: F)` | `LiveOutlet`, `offer(&mut self, frame: Arc<LiveFrame>)` |
| `LiveCoordinator::new(limits)` | `new(limits, bytes)`: the most bytes its frames may hold together. `usize::MAX` sets no limit. |
| `LiveCoordinator::upstream(..)` returns `Option<LiveInput<_>>` | returns `Option<LiveUpstream<_>>`. The input is its field `input`. |
| `LiveCoordinator::emit(generation, frame, ..)` | `hear(&mut upstream, said, ..)`, where `said` is `upstream.read(next)` |
| `LiveFrame: Clone` | Gone. Clone the `Arc`. |
| `SnapshotResponse::live_shareable(..)` | Gone. `LiveFrame::from_origin(..)` makes the same check. |
| `LiveEnd` | has a new variant, `Alone`: open an upstream for this consumer only. A `match` without `_` must name it. |

```rust,ignore
// Before
while let Some(frame) = source.next().await {
    if !live.emit(generation, accept(frame), now_ms, now) { break; }
}

// After. `upstream` comes from `live.upstream(generation, now)`.
loop {
    let said = upstream.read(source.next().await);
    if !live.hear(&mut upstream, said, now_ms, now) { break; }
}
// Then ask `live.upstream(generation, now)` whether to open another one.
```

Call `take_differences(&mut request)` before you admit a consumer, and write its
frames with `LiveSent::text`. `src/gateway/native/live.rs` is a complete example.

## Live queries

### When a live query answers

- **Was:** a live query ran about 100 ms after a commit to one of its tables,
  whatever the commit wrote there.
- **Now:** a commit that cannot change the result does not run it. A change to a
  row that its reader certainly sees is answered at once, and then at most every
  25 ms. Every other change is answered at the next tick. Ticks are 102 ms apart, so
  that takes 51 ms on average. A commit of another process is heard of within 25 ms.
- **Are you affected?** Only tests that count frames, count SQL statements, or
  sleep for a fixed time. Two commits close together can now give two frames where
  they gave one.
- **What to do:** in tests, wait for the data you expect, not for a number of frames.

For the shortest delay, put `#[index]` on the column that a relationship in a row
policy or filter compares. Without it, the query runs for every change to those
tables. So does a query that is too large to follow row by row: one that holds more
than 4,096 rows, those before its page included, or has more than 64 counts and
conditions on related rows. See
[which commits execute a live read](live-query-delivery.md#which-commits-execute-a-live-read).

<!-- TODO when #685 is merged (not merged as of 020589674): the engine asks the database
whom a commit concerns. Then revise "When a live query answers" and the advice on
`#[index]` above. -->

### Rows written in plain SQL

- **Was:** SQL of your own told nobody. But the next commit of the framework to the
  same table ran every live query on it, which then also showed your rows.
- **Now:** that commit runs only the queries that its own rows can change. Your rows
  can stay unseen for longer.
- **Are you affected?** Yes, if anything but a projection writes to read-model
  tables while live queries are open: a job, a trigger, a script, another service.
- **What to do:** announce the tables in the transaction that writes them. Every
  process that serves live queries hears of it.

```sql
BEGIN;
UPDATE todos SET done = true WHERE list_id = '7';
INSERT INTO distributed_read_model_changes (change) VALUES ('{"tables":["todos"]}');
COMMIT;
```

`change_hub().publish(..)` still works, for live queries of the same process.

### Breaking: one root field for each subscription

- **Was:** a subscription with several root fields was accepted. GraphQL does not
  allow it.
- **Now:** it is refused with the code `BAD_REQUEST` and the message `a subscription
  has exactly one root field`.
- **What to do:** send one subscription for each field. Generated live queries
  already do.

### Frames that a client reads by itself

These matter only if you read GraphQL responses or WebSocket frames without the
framework's client.

- **The client's live queries get differences.** After the first frame, the
  server sends the JavaScript client only what changed. Your components get
  complete results as before. A proxy, a browser test or a log that reads the
  frames sees `"data": null` and `extensions.distributed.difference`. In the demo
  application, a chat message that took 20,008 to 20,022 bytes takes 1,635 to
  1,641 ([report](live/e2e-check-3.md)). A client of your own gets complete frames
  unless it asks for differences. The format is in
  [Differences](live-query-delivery.md#differences).
- **Responses name their user.** `extensions.distributed.user` holds the session's
  `x-user-id`, in query responses and complete live frames, if the session has
  one. Change tests that compare the whole envelope. Anyone who can read a
  user's responses can read this id.
- **Live frames carry field errors.** When one field fails, the frame has `data`
  and `errors`, as the answer to a query has. The field was just missing before. One
  way to get there is a JSON `null` in a JSON column that is not nullable. Both gateways
  pass such frames on. Do not treat every frame with `errors` as the end of the
  subscription.
- **A refused role has a code.** When the session has no role that may open the
  surface, the error has the code `FORBIDDEN`. The message and the HTTP status 200
  are as before.

### PostgreSQL compiles no GraphQL reads

The engine sets `jit = off` for the transactions in which it reads. Other
statements are not touched. There is nothing to change.

## Gateways

### Breaking: the Worker gateway reserves more memory

- **Was:** live sharing reserved
  `groups * (queue_frames + history_frames + 2) * frame_bytes`.
- **Now:** it reserves `groups * (queue_frames + 4) * 2 * frame_bytes`. The limit for
  live sharing, snapshots and coalescing together is still 16 MiB.
- **Are you affected?** The gateway refuses to start with the message `Worker
  delivery reserves more than 16 MiB`, which names the limits to lower. With 64 KiB
  frames and a queue of 16, 6 groups fit, where 9 did with a history of 8. With
  1 MiB frames and a queue of 8, none fits.
- **What to do:** lower `groups`, `queue_frames` or `frame_bytes`. The table in
  [the Worker guide](gateway/worker.md#optional-coordination) shows what fits.

```rust,ignore
// Before: fits no longer
LiveLimits { groups: 9, frame_bytes: 64 * 1024, ..Default::default() }
// After
LiveLimits { groups: 6, frame_bytes: 64 * 1024, ..Default::default() }
```

### An answer above `frame_bytes`

- **Was:** a gateway that shares live queries ended one whose answer was larger than
  `LiveLimits::frame_bytes` with `LIVE_RESET_REQUIRED`. It did so again each time the
  client came back.
- **Now:** such a live query is not shared. Each client gets an upstream of its own. If
  an answer grows above the limit while it is open, its clients are reset once.
- **Are you affected?** Only in cost: many clients of a large answer are many
  subscriptions at the GraphQL server. The limit counts the whole frame, with the
  evidence in `extensions`, not only `data`.
- **What to do:** if such a query should be shared, raise `frame_bytes`, or ask for less.
  On a Worker, `websocket_buffer_bytes` (256 KiB by default) still ends what is larger.

### The native gateway pings

- **Was:** the native gateway sent no pings to the clients of shared live queries.
- **Now:** it sends each one a WebSocket ping three times in
  `ProxyLimits::idle_timeout`, which is every 20 seconds by default. It drops a
  client that answers none of three in a row. It does the same with the server
  behind it.
- **Are you affected?** Browsers and common WebSocket libraries answer pings by
  themselves. Check a client that handles the protocol by hand.

The GraphQL server pinged before, and dropped a client after `idle_timeout` without a
word, 60 seconds by default. It now counts as the gateway does, so a client that is gone
is dropped 60 to 80 seconds after its last message.

### What a client is told when the server is gone

- Subscribing through a gateway while the GraphQL server cannot be reached gives
  the error `LIVE_RESET_REQUIRED`. It gave an error result and then `complete`,
  which says that the query is over. A client of your own should subscribe again
  after a pause. The framework's client does.
- `DELIVERY_UNAVAILABLE` is gone. When the server cannot check whether a request
  may be shared, the gateway runs that request alone. Remove code that handles the
  error.

## JavaScript client

### Breaking: a failed `fetch` is a `GraphqlNetworkError`

- **Was:** without a network, a request rejected with the `TypeError` of `fetch`.
- **Now:** it rejects with `GraphqlNetworkError`. The message is the same, and the
  `TypeError` is its `cause`.
- **Are you affected?** Search for `instanceof TypeError` and for `'TypeError'`
  near GraphQL requests.

```ts
// Before
if (error instanceof TypeError) showNoNetwork();

// After
import { GraphqlNetworkError } from '@hops-ops/distributed';
if (error instanceof GraphqlNetworkError) showNoNetwork();
```

### Breaking: optimistic layers by hand need the command code

- **Was:** `client.replica.createOptimisticLayer(..)` worked at any time.
- **Now:** it throws until the command code is loaded.
- **Are you affected?** Only if you call `createOptimisticLayer` yourself, and use
  `provideDistributedLazy` or have no commands. Generated commands, the default
  `provideDistributed`, and a replica from `@hops-ops/distributed/replica` are not
  affected.
- **What to do:** load the code first. An application without commands has none to
  load. It can use `createDistributedReplica` from `@hops-ops/distributed/replica`.

```ts
await client.preloadCommands();
client.replica.createOptimisticLayer(id, update);
```

### The end of a session closes the WebSockets

- **Was:** the client kept one WebSocket for each credential, also after
  `invalidateAuthorization()`.
- **Now:** the sockets are closed when a session ends, and live queries open again on
  a new one.
- **Are you affected?** Bearer tokens need no change: a new token is a new session.
  A session cookie that scripts cannot read is different. The client cannot see
  that another user signed in, and its socket keeps the user it was opened with. So
  the next user could see live rows of the one before.
- **What to do:** with cookies, tell the client. Name the user in the page data
  (`session.user.id`), or call `invalidateAuthorization()` after each sign-in and
  sign-out that does not load a new page. See
  [Cookie sessions](../js/README.md#cookie-sessions).

```ts
await signOut();                   // the cookie has changed
client.invalidateAuthorization();  // drops the data, closes the sockets, reads again
```

### A `getAuth` that rejects is asked again

- **Was:** when `getAuth` rejected, the queries on the page asked it again at once,
  without end.
- **Now:** it is asked again after about 1 second, then after growing pauses of up to
  30 seconds, or at once after a notification or `invalidateAuthorization()`.
  Requests in between fail with its error.
- **Are you affected?** Look at what your `onAuthError` does. It is called once for
  each attempt, and now also when a request was the first to ask.
- **What to do:** make `onAuthError` safe to call more than once. For example, go to
  the sign-in page only if you are not there yet.

### A live query beside another query of its list

Two queries have the same list if they select the same field with the same arguments,
whatever else they select.

- **Was:** a live query could stop showing new rows, and say `ready`, once another query
  of its list had been answered. This concerned lists in `snapshot` mode, such as those
  under a row policy.
- **Now:** both show new rows. While a live query of the list is open, it alone says
  which rows are in the list. Answers to other queries fill in fields.
- **Are you affected?** Three things can surprise you:
  - `refresh()` can end before a new row is there. The row comes with the next frame of
    the live query.
  - With two or more live queries of one list, a row that was deleted can come back for
    a moment, until the slower one has its next frame. With one that does not happen.
  - Once the last live query of a list is closed, nobody tells the other queries of
    later changes. One of them is asked for again about 30 seconds later
    (`retentionGraceMs`), and then no more.
- **What to do:** in tests, wait for the row, not for `refresh()`. Where a page keeps
  showing a list after its live query is closed, keep that query live or call
  `refresh()`.

The rules are in [live query delivery](live-query-delivery.md).

### Breaking: transports and mocks of your own

TypeScript finds these. Applications that use the client's own transport change
nothing.

- `GraphqlWsConnection` has two new required methods, `disconnect()` and
  `newConnection()`.
- `ReplicaDocumentTransport`, which leaderboard stores use, has a new required
  property, `session`: an `AbortSignal` that aborts when the session ends.
- `ReplicaDiagnosticEvent` has a new kind, `differences-refused`. A `switch` that
  must name every kind needs it.

```ts
const transport = { session: new AbortController().signal, query, live };
```

### Smaller changes

- A response whose `errors` is not a list is an error. `errors: null` counts as no
  errors.
- An answer with the code `FORBIDDEN` and no protocol envelope is a `GraphqlHttpError`
  with the status 403. It was a protocol error.
- A leaderboard store drops its board when the session ends.
- The getters of a SvelteKit query store (`store.data`, `store.status`) give the
  current state also when nobody is subscribed to the store.

## New and optional

- **A copy for use without a network.** `openOffline` from
  `@hops-ops/distributed/offline` keeps what a user last saw in the browser and
  shows it when there is no network. It is off until you call it, and has no default
  for the user, the tables or the lifetime. It only shows data: commands are refused
  while the copy is not confirmed by the server. Read
  [Offline use](../js/README.md#offline-use) first. It says what is stored, who can
  see it and when it is deleted.
- **Less JavaScript on the first load** for applications that use
  `provideDistributedLazy` or have no commands. Others load as much as before.

<!-- TODO when #666 is merged (not merged as of 020589674): commands that are issued without
a network. To describe: a request may name its session (`extensions.distributed.cacheScope`)
and is refused with `SESSION_CHANGED` if it arrives in another one; answers have
`extensions.distributed.tenant`; what the scope covers changes, so every session gets
another scope once; the codes `REPLICA_COMMAND_QUEUE_FULL` and
`REPLICA_COMMAND_ID_IN_USE`; a command that was already on its way ends with
`REPLICA_COMMAND_TRANSPORT_AMBIGUOUS`, not `REPLICA_COMMAND_ABORTED` or
`REPLICA_COMMAND_SCOPE_INVALIDATED`. Rollout: finish the server before you serve the new
client. Also revise "commands are refused while ..." above. -->

## Where the numbers come from

| Number | Source |
|---|---|
| 25 ms between looks at the table, 30 seconds, 65,536 entries | `src/sqlx_repo/repo/changes.rs` |
| 1,024 bytes for a value in the table | `src/read_model/change.rs` |
| 102 ms between ticks, 25 ms between answers | `src/graphql/subscribe.rs` |
| 4,096 rows, 64 counts and conditions | `src/graphql/compile/evidence.rs` and `src/graphql/compile/reads.rs` |
| 60 to 80 seconds until a silent client is dropped | `Heartbeat` in `src/graphql/http.rs`: three pings, each with a third of `idle_timeout` |
| 20 seconds between gateway pings | `src/gateway/native/mod.rs`: a third of the default `idle_timeout` |
| Worker gateway reservation | `src/gateway/worker/coordinator.rs` and [the Worker guide](gateway/worker.md#optional-coordination) |
| 30 seconds until a list is asked for again | `OPERATION_RETENTION_GRACE_MS` in `js/src/replica/` |
| 1 to 30 seconds for `getAuth` | `js/src/client.ts` and `js/src/replica/distributed-replica/constants.ts` |
| Bytes of a chat message | [the third application check](live/e2e-check-3.md) |
