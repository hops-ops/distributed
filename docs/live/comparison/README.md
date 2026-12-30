# Live queries in five systems

How `distributed` and four other systems keep a signed-in user's data current,
as preparation for running one workload on all five. **Nothing here has been
measured by us on the other four systems.** The figures below come from
different machines, workloads and years, and cannot be compared with each
other or with ours.

- [`workload.md`](workload.md): the one workload, and which design each case
  favours.
- [`setups/`](setups/README.md): a self-hosted setup for each of the four.
- [`harness.md`](harness.md): how one load generator would drive all five.

Read on 2026-12-30: the vendors' documentation and the source of Convex
(`33f49647`), Zero (`b8f74dc9`), Hasura v2 (`15af4042`) and Supabase Realtime
(`c652d112`). Links to source go to those commits. **Inference** marks what we
concluded from the source or the design and the vendor does not say.

## At a glance

| | Client subscribes to | One row changes: the server | Client receives |
|---|---|---|---|
| [`distributed`](#distributed) | a GraphQL query | looks up which reads the row can alter and runs those again | the whole result |
| [Convex](#convex) | a server function and its arguments | finds the functions that read that range and runs those again | the function's whole result |
| [Zero](#zero) | a named query | passes the change through a standing query for each client | the rows that changed |
| [Hasura](#hasura) | a GraphQL query, or a stream of rows | nothing; it runs all queries again on a timer, many users to a statement | the whole result, or the next rows |
| [Supabase Realtime](#supabase-realtime) | the changes of a table | checks the row against each subscriber of the table | the changed row |

What that makes cheap and expensive:

| | Cheap | Expensive |
|---|---|---|
| `distributed` | One user's row changes among many users | Reads over several tables, and data that many users watch: one read for each user |
| Convex | The same, and joins too | One change that thousands watch: each subscriber is told and updated |
| Zero | Large results with small changes; joins | Many connected users: each has its own standing queries |
| Hasura | Many changes per second; many users with one query shape | A quiet system: the timer runs whether or not anything changed |
| Supabase Realtime | Few subscribers per table | Many subscribers on one table with row-level security |

## `distributed`

As it is on the branch `feat/incremental-live`, not in a release. The contract
is [live query delivery](../../live-query-delivery.md).

- **Subscribes to:** a GraphQL query with `@live`, over one WebSocket
  (`graphql-transport-ws`).
- **When a row changes:** the commit
  [publishes the rows it wrote](../../live-query-delivery.md#which-commits-execute-a-live-read).
  The engine wakes the reads whose last result holds the row, and those whose
  row policy admits its new version, and runs their SQL again.
- **Permissions:** a policy per role, with claims of the user, is part of the
  SQL. For a policy of the form `column = claim`, the engine looks the claim's
  value up, so the cost of a change does not grow with the number of users.
- **Client receives:** the whole authorized result, and only if it differs from
  the last one.
- **Consistency:** frames of one subscription are ordered. Two subscriptions of
  one client have
  [no common snapshot](../../live-query-delivery.md#failed-live-executions).
- **Offline:** the client keeps its data in memory and reconnects with a
  back-off. We document no offline writes and no persistent store.

**Where it falls back.** These are limits as real as those of the others:

- A read is routed by row only if it is a list from its first row over **one
  table**, without relationships in its selection, filter or policy, and in
  `snapshot` mode. **Every other read runs again for every change to any of its
  tables.** With a row policy per user, that is one execution per user.
- **Two users never share a read under the causal protocol**, which the generated
  client uses, because a read is shared only within one
  [cache scope](../../live-query-delivery.md#shared-execution-at-the-origin) and
  [the user is part of it](../../../src/graphql/engine/request.rs). A change to
  a feed that everybody watches runs one statement for each user. Without the
  protocol, reads with the same SQL and values share one.
- A policy that does not compare a column with a claim for equality wakes every
  read under it.
- A client's own `where` does not narrow the routing.
- **A write by plain SQL or by another process stays invisible** until a later
  change wakes the read, unless something forwards it. A forwarded change does
  not name its rows, so it wakes every read of the table.
- A change that is not singled out for a user waits 100 ms before it runs.
- At most 8 live reads run at once by default, which limits how fast many users
  can subscribe.

**Figures**, by us, on a busy 18-core machine that also ran the clients
([report](../engine-267903ee9.md)): one result statement per commit at every
subscriber count; 22 to 28 KB of server memory per subscriber from 5,000 up.
The largest count that finished was **50,000 subscribers on SQLite** (commit to
screen p50 1.7 ms, p99 32 ms) and **20,000 on Postgres** (p50 4.3 ms, p99
27 ms). p99 on Postgres was above 50 ms at 1,000 and at 10,000. Postgres at
50,000 did not finish. Nobody else has measured it.

## Convex

A database with server functions in TypeScript. Applications write no SQL.

- **Subscribes to:** a query function with arguments. Convex
  [tracks what the function read](https://docs.convex.dev/realtime).
- **When a row changes:** "Whenever any data on which a query depends changes,
  the query is rerun"
  ([docs](https://docs.convex.dev/understanding/overview)). Each function's
  reads are kept as
  [ranges of indexes](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/crates/database/src/subscription.rs#L661-L683),
  and a commit is matched against them.
- **Permissions:** code in the function, which
  [asks who the user is](https://docs.convex.dev/auth/functions-auth). There is
  no rule on the table; row-level security is
  [a helper library](https://stack.convex.dev/row-level-security).
  *Inference:* a change costs one function run for each user whose range it
  touches, and nothing for the others.
- **Client receives:** the
  [whole new result](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/npm-packages/convex/src/browser/sync/protocol.ts)
  of the function.
- **Consistency:** the strongest of the five on paper. Transactions are
  [serializable](https://docs.convex.dev/database/advanced/occ), and "every
  client subscription gets updated simultaneously to the same snapshot"
  ([docs](https://docs.convex.dev/realtime)).
- **Offline:** the client
  [queues mutations in memory](https://docs.convex.dev/understanding/overview)
  and can show
  [optimistic updates](https://docs.convex.dev/client/react/optimistic-updates).
  We found no documented store that survives a restart.

**Why it is cheap or expensive.** The read ranges come from what the function
really read, so (*inference*) joins and limits need no special case, and a user
who is not affected costs nothing. A function that does not ask who the user is
has
[one cached result for everybody](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/crates/application/src/cache/mod.rs#L208-L213).
But when one commit affects more than 200
subscriptions, each is told
[after a random delay](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/crates/database/src/subscription.rs#L577-L618)
of up to 5 ms times their number. *Inference:* 1,000 users on one shared feed
see a change after up to 5 s, and 10,000 after up to 50 s, with the
[default settings](https://github.com/convex/convex-backend/blob/33f49647086f0030f6713dc36f69512cb4245dc6/crates/common/src/knobs.rs#L2228-L2258).
A self-hosted server can change them.

**Limits and figures**

| Figure | Source | Kind |
|---|---|---|
| **200,000 concurrent sessions** on class D2048; 100,000 on D1024, 10,000 on S256, 1,000 on S16 | [Limits](https://docs.convex.dev/production/state/limits), read 2026-12-30 | A hosted plan's limit, not a benchmark. No hardware, change rate or latency |
| From about 50 to more than 20,000 queries per second when one customer moved over | [Postmortem](https://news.convex.dev/how-convex-took-down-t3-chat-june-1-2025-postmortem/), 2025-06 | Vendor, production incident |
| 64 connections: update p99 108 ms. At 512, 307 to 408 connections were lost | [Pull request](https://github.com/bunvex/bunvex/pull/988), run 2026-10-30 on a shared machine with 2 virtual CPUs | By the author of a competing system |

We found no benchmark of subscriptions by Convex, and no independent one.

## Zero

A sync engine in front of an application's own Postgres. Its client is a
TypeScript library with a local store.

- **Subscribes to:** a [named query](https://zero.rocicorp.dev/docs/queries).
  The client answers from its local store first; the server then sends what is
  missing.
- **When a row changes:** the server, zero-cache, follows the Postgres log into
  its own [SQLite copy](https://zero.rocicorp.dev/docs/self-host). Each client
  group (one browser profile of one user) has standing queries of its own, and
  [passes the change through them](https://github.com/rocicorp/mono/blob/b8f74dc9c1ca16e963eaf27a6720ffd84c925e4f/packages/zero-cache/src/services/view-syncer/view-syncer.ts#L3809-L3817).
  Postgres runs no query for it.
- **Permissions:** the application's own server
  [adds the user's filter](https://zero.rocicorp.dev/docs/auth) when a query
  starts, and zero-cache asks it again every
  [300 s](https://zero.rocicorp.dev/docs/zero-cache-config). The filter is then
  part of the standing query. Permissions on columns are on the
  [roadmap](https://zero.rocicorp.dev/docs/roadmap).
- **Client receives:** the changed rows. It computes the result itself.
- **Consistency:** "a consistent partial replica of the backend database"
  ([docs](https://zero.rocicorp.dev/docs/queries)).
- **Offline:** the only one of the five for which we found a documented store
  that survives a restart. Synced data stays readable offline, writes are
  [rejected](https://zero.rocicorp.dev/docs/connection), and long periods
  offline are not a goal.

**Why it is cheap or expensive.** The docs say that a change costs in
proportion to
[the rows changed, not the queries](https://zero.rocicorp.dev/docs/self-host),
which suits a large result with a small change, and joins are maintained the
same way. They also say that every client group has its own
pipelines, whose CPU and memory limit how many a worker serves. *Inference:*
[every connected group looks at every commit](https://github.com/rocicorp/mono/blob/b8f74dc9c1ca16e963eaf27a6720ffd84c925e4f/packages/zero-cache/src/services/view-syncer/view-syncer.ts#L929-L961),
also at one that does not concern its user, so many users cost work even when
only one of them is affected.

**Limits and figures**

| Figure | Source | Kind |
|---|---|---|
| **600 connected clients** at 100 writes per second on one sync worker: 1.11 cores for the worker, 1.31 for all of zero-cache | [Release notes 1.12](https://zero.rocicorp.dev/docs/release-notes/1.12), 2026-11, on an M5 Pro | Vendor |
| 100 clients with three queries each, 75 posts per second: 619.5 ms from write to client, p95 | [Release notes 1.13](https://zero.rocicorp.dev/docs/release-notes/1.13), 2026-12, on an M5 Pro | Vendor |
| Time to start queries: 497 ms for one client group, 7,362 ms for 16 at once | [Closed pull request](https://github.com/rocicorp/mono/pull/6438), 2026-08 | Outside contributor |
| Recommended for less than 100 GB of data | [When to use](https://zero.rocicorp.dev/docs/when-to-use) | Vendor, guidance |

We found no figure for thousands of clients. That is not evidence that it
cannot serve them.

## Hasura

A GraphQL server in front of a Postgres. This is about version 2; see the
[setup](setups/hasura/README.md) for why.

- **Subscribes to:** a GraphQL query (live query), or
  [a stream](https://hasura.io/docs/2.0/subscriptions/postgres/streaming/index/)
  of a table's rows past a cursor.
- **When a row changes:** nothing happens until the next poll. Every live query
  is [read again on a timer](https://hasura.io/docs/2.0/subscriptions/postgres/livequery/execution/),
  1 second by default, with up to 100 users in one SQL statement. The pause
  starts
  [after the poll has finished](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/server/src-lib/Hasura/GraphQL/Execute/Subscription/State.hs#L222-L244).
- **Permissions:** a
  [rule per role and table](https://hasura.io/docs/2.0/auth/authorization/permissions/row-level-permissions/),
  which may cross relationships, compiled into the SQL. A change costs nothing
  extra for them. *Inference:* the timer costs one statement per 100 different
  users per interval: about 1,000 statements per second for 100,000 users.
- **Client receives:** the whole result if it changed, or the next rows of the
  stream.
- **Consistency:** each poll is a fresh read of Postgres. *Inference:* two
  subscriptions of one client are polled separately and can show different
  moments. A stream can miss a row whose cursor value was assigned earlier but
  committed later
  ([description](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/architecture/streaming-subscriptions.md)).
- **Offline:** we found nothing documented; it is left to the GraphQL client.

**Why it is cheap or expensive.** The load follows from users and interval, not
from writes: 1,000 changes per second cost what none cost. Joins and any
permission rule work without special cases, and a write from anywhere is seen.
The vendor
[names the price](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/architecture/live-queries.md):
"latency when write-loads are small". *Inference:* a change waits half an
interval on average, about 500 ms by default, and an idle system keeps
polling.

**Limits and figures**

| Figure | Source | Kind |
|---|---|---|
| **1,000,000 live queries**, each with a change every second, average latency under 1,000 ms; Postgres with 16 CPUs and 64 GB at about 28 % | [Architecture document](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/architecture/live-queries.md) and [article](https://hasura.io/blog/1-million-active-graphql-subscriptions), 2019-05 | Vendor. Many Hasura instances |
| One instance: 5,000 with 1 CPU and 2 GB, 10,000 with 2 and 4, 20,000 with 4 and 8 (at 90 % CPU) | the same | Vendor |
| **1,000,000 streaming clients** on 100 instances with 4 CPUs and 8 GB; Postgres with 16 CPUs and 32 GB at 15 % | [Streaming description](https://github.com/hasura/graphql-engine/blob/15af404206c3243d4cd88feec1783775ed8425e5/architecture/streaming-subscriptions.md), 2022 | Vendor. No latency given; the [published configuration](https://github.com/hasura/streaming-subscriptions-benchmark) has no permission rule and documents runs of up to 20,000 |

This is the largest published figure for live queries of the five, and the only
one with a million. We found no independent benchmark.

## Supabase Realtime

Part of Supabase, which is Postgres with services around it. This is about
[Postgres Changes](https://supabase.com/docs/guides/realtime/postgres-changes)
with row-level security.

- **Subscribes to:** inserts, updates and deletes of one table, with an optional
  filter on a column. It is not a query: the client reads the first rows itself
  and applies the events.
- **When a row changes:** Realtime
  [polls the Postgres log](https://github.com/supabase/realtime/blob/c652d112df0094fe8e0ca0b500d0c8f163ff148b/lib/extensions/postgres_cdc_rls/replication_poller.ex#L200-L213):
  at once while there are changes to deliver, every 500 ms when idle.
  *Inference:* a change after a quiet time waits up to 500 ms.
- **Permissions:** Postgres policies. For each change, inside Postgres, every
  subscription of the table is filtered and
  [the policy runs once for each that remains](https://github.com/supabase/realtime/blob/c652d112df0094fe8e0ca0b500d0c8f163ff148b/lib/realtime/tenants/repo/migrations/20261207120000_fix_apply_rls_visibility_rescan.ex#L207-L254).
  The docs: one change with 100 subscribed users is
  [100 authorization checks](https://supabase.com/docs/guides/realtime/postgres-changes),
  on a single thread. Policies are
  [not applied to deletes](https://supabase.com/docs/guides/realtime/postgres-changes).
- **Client receives:** the changed row.
- **Consistency:** changes are
  [processed in order](https://supabase.com/docs/guides/realtime/postgres-changes),
  but the server
  [does not guarantee delivery](https://github.com/supabase/realtime/blob/c652d112df0094fe8e0ca0b500d0c8f163ff148b/README.md).
  *Inference:* the
  [log position is temporary](https://github.com/supabase/realtime/blob/c652d112df0094fe8e0ca0b500d0c8f163ff148b/lib/extensions/postgres_cdc_rls/replications.ex#L20),
  so changes made while Realtime is down are not sent later, and the client has
  to read again.
- **Offline:** we found nothing documented for Postgres Changes.

**Why it is cheap or expensive.** A changed row is small to send and needs no
query. The check for each subscriber is what grows: with a policy per user it
is one policy run per user per change, unless a filter removes the others
first. *Inference:* the filter is still compared for every subscriber. The
vendor says so itself and recommends
[Broadcast](https://supabase.com/docs/guides/realtime/subscribing-to-database-changes)
above about 3,000 subscribers on the same changes. Broadcast is a different
feature, in which the application chooses the topics.

**Limits and figures**

| Figure | Source | Kind |
|---|---|---|
| With row-level security: **4,000 subscribers, 5 changes per second**, p95 918 ms | [Table on the docs page](https://supabase.com/docs/guides/realtime/postgres-changes), data of 2024-01, "large" compute | Vendor, hosted; no filters |
| Without it: **200,000 subscribers, 3 changes per minute**, p95 4,581 ms; 10,000 at 5 per second, 1,253 ms | the same | Vendor |
| Broadcast, not Postgres Changes: 250,000 users, more than 800,000 messages per second, p99 508 ms; from the database, 80,000 users, 10,000 inserts per second, p99 159 ms | [Benchmarks](https://supabase.com/docs/guides/realtime/benchmarks) | Vendor, hosted cluster |
| One subscriber with a filter: p50 371 ms, p95 569 ms | [Article](https://dev.to/kubeden/neon-realtime-vs-supabase-realtime-410g), 2026-10, free plan, about 40 ms of network round trip | Third party |
| Connections: 200 on Free, 10,000 on Pro and Team | [Limits](https://supabase.com/docs/guides/realtime/limits) | Vendor, hosted |

## Where the others are ahead of `distributed` today

- **Data that many users watch.** Hasura and Convex read it once for everybody.
  With the causal protocol on, we read it once for each user.
- **Joins.** Convex, Zero and Hasura keep a query over several tables current
  without falling back to one execution per user per change.
- **Writes from anywhere.** Zero, Hasura and Supabase see a plain SQL write.
- **Small messages for large results.** Zero and Supabase send the changed rows,
  Hasura can stream them. We send the whole result.
- **One snapshot for a whole client.** Convex and Zero promise it. We do not.
- **A local store that survives a restart.** Zero has one.
- **Proven scale.** Hasura and Supabase publish runs with 200,000 to 1,000,000
  subscribers, on several servers. Our largest is 50,000 on one.

What our design should do better, by the same reasoning, is the case it was
built for: many signed-in users, each with rows of their own, and small changes.
Convex's design has that property too. The measured runs have to show both.
