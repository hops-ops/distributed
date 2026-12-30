# One workload for five systems

What to run on `distributed`, Convex, Zero, Hasura and Supabase Realtime, so
that the results can be compared. How each works is in the
[README](README.md), and how to drive them in [`harness.md`](harness.md).

**Our own case is not neutral.** W1 is what `distributed` was built for, and
what [our harness](../README.md) already measures. So the others follow, each
chosen because another design should do well at it. A report shows all of them,
in this order, whatever the results are.

## Data

The same rows in every system, whatever the number of clients, so that a cell
with more clients differs only in clients.

| Table | Rows | Columns |
|---|---|---|
| `items` | 5 for each user | `id`, `owner_id`, `title` |
| `feed_items` | 50, all in the feed `public` | `id`, `feed_id`, `title` |
| `project_members` | 1 for each user, 10 users to a project | `project_id`, `user_id` |
| `tasks` | 5 for each project | `id`, `project_id`, `title` |
| `ranked_items` | 100 for each of the first 10,000 users | `id`, `owner_id`, `priority`, `title` |

There are 100,000 users, `user-0` to `user-99999`, or as many as the largest
cell has clients. A title is 100 bytes. The SQL is in
[`setups/schema.sql`](setups/schema.sql) and
[`setups/seed.sql`](setups/seed.sql); Convex has the same in
[`schema.ts`](setups/convex/convex/schema.ts) and
[`writes.ts`](setups/convex/convex/writes.ts).

## Permission rules

Each client signs in as a user of its own. The server takes the user from a
signed token, never from the query.

| | Own rows (`items`, `ranked_items`) | Tasks of my projects | Where the rule is |
|---|---|---|---|
| `distributed` | row policy `owner_id = claim x-user-id` | policy through the relationship to `project_members` | model permissions per role (to write) |
| Convex | index range `ownerId = identity.subject` | the user's memberships, then the tasks of each | [`reads.ts`](setups/convex/convex/reads.ts) |
| Zero | `.where("ownerID", ctx.userID)` | `.whereExists("members", …)` | [`queries.ts`](setups/zero/api/queries.ts) |
| Hasura | `{owner_id: {_eq: "X-Hasura-User-Id"}}` | `{members: {user_id: {_eq: "X-Hasura-User-Id"}}}` | [`metadata.json`](setups/hasura/metadata.json) |
| Supabase | policy `owner_id =` the token's `sub` | policy with `exists (select from project_members …)` | [`permissions.sql`](setups/supabase/permissions.sql) |

`feed_items` is open to every signed-in user.

Every run checks the rule: a client that receives a row it may not see fails
the run. Without this check a system could win by not doing the work.

## Cases

One subscription per client, except where a case says otherwise. "Favours" is
what we expect from the designs. It is not a result.

| Case | Clients watch | Writer does | Favours | Hard for |
|---|---|---|---|---|
| **W1** own rows | their 5 `items` | changes 1 row, then waits 1 to 2 s | `distributed`, Convex: only the affected read runs | Hasura and Supabase, which wait for a timer; Zero, where every client's queries see the commit |
| **W2** steady writes | the same | 50 one-row commits per second, random owners | Hasura: its load does not depend on writes | Zero and Supabase: work for each client and each commit |
| **W3** shared feed | the same 50 `feed_items` | changes 1 row, then waits 1 to 2 s | Hasura, which reads once for everybody; Convex, whose cached result serves everybody | **`distributed`: one read for each user** when the causal protocol is on. Supabase: a check for each client. Convex: its random delay. All send a message to each client |
| **W4** join | `tasks` of their projects | (a) changes 1 task, seen by 10 users; (b) adds a user to a project | Zero, Convex, Hasura | **`distributed`: every client's read runs again.** Supabase has no such subscription |
| **W5** first ten | their 10 `ranked_items` of highest priority | (a) changes a title in the ten; (b) one outside it; (c) moves a row into it | Zero, Convex | Hasura for (b), read again for nothing. Supabase has no such subscription |
| **W6** burst | their 5 `items` | (a) one transaction that changes 1 row of each of 1,000 users; (b) 1,000 one-row commits, each as soon as the last is acknowledged | Hasura, Zero for (a) | `distributed` and Convex: 1,000 reads |
| **W7** large result | all their 100 `ranked_items` | changes 1 title | Zero, Supabase, Hasura's streams: they send one row | `distributed`, Convex, Hasura's live queries: they send 100 |
| **W8** reconnect | their 5 `items` | nothing; all connections are cut at once | Zero, which resumes from what a client has | `distributed`, Convex, Supabase: every client reads again |
| **W9** foreign write | their 5 `items` | changes 1 row with `psql` | Hasura, Zero, Supabase | **`distributed`, which does not see it by itself.** Convex has no SQL writes |

W1 and W2 belong together: W1 alone flatters systems that react to changes, and
W2 alone those that poll. The same holds for W1, W3 and W4 with `distributed`.

W3 runs on `distributed` with the causal protocol on, as its generated client
uses it, and once more without it, where users with the same query share one
read.

W5 and W7 stop at 10,000 clients, because only that many users have ranked
rows. In W4 (b), the new member must get the tasks of the project without
asking again.

The time between two commits of W1 and W3 is random between 1 and 2 s. A fixed
pause could fall in step with a timer, Hasura's 1 s or Supabase's 500 ms, and
make it look faster or slower than it is.

## Client counts

100; 1,000; 10,000; 100,000; then doubling until a system fails, on one server.

- One client is one connection, one user and one subscription. In Zero it also
  has a client group of its own, as each user's browser has.
- A cell **fails** when a client is refused or loses its connection, when a
  change does not arrive within 30 s, when a client gets a row it may not see,
  or when the clients are not all subscribed after 10 minutes. After a failure
  the larger cells are not run.
- 500 commits per cell in W1 and W3, so that p99 rests on five samples. Three
  repetitions, each with a fresh server.

## What is measured

| Measure | How |
|---|---|
| **Commit to screen**, p50, p95, p99, max | From sending the write, and again from its acknowledgement, until the row is on screen. Both, because Convex may show a change before its writer is told of the commit |
| **Time to subscribe** N clients | From the first dial until every client has its first complete result. 100 dials at once |
| **Server CPU** | CPU seconds of all the system's containers per commit, less what they use when idle. The idle use is reported too |
| **Server memory per subscriber** | Memory of all the system's containers with N clients, less that with none, divided by N |
| **Database statements per commit** | From `pg_stat_statements`, less the idle rate. **Statements per second when idle** are reported beside it, or a poller would look free |
| **Bytes per client per change** | WebSocket payload |
| **Lost, repeated or wrong frames** | Compared with what the writer wrote |

Statements are not the same work in every system. Zero answers from its SQLite
copy, so Postgres shows almost nothing, and Convex runs functions that
Postgres sees as reads of its own log and indexes. **CPU seconds per commit is
the measure that covers all five.** Statements explain it.

### "On screen"

The moment the client has read the WebSocket message that completes the new
state, and has the changed row in it. Drawing is not included.

| | The message that counts |
|---|---|
| `distributed` | the `next` frame with the changed title |
| Convex | the `Transition` with the changed result (the last `TransitionChunk` of a large one) |
| Zero | the `pokeEnd` of the poke with the row |
| Hasura | the `next` frame with the changed title |
| Supabase | the `postgres_changes` event, merged into the rows by its key |

Zero and Supabase then have work to do that the other clients do not: they
compute the result from the change. At 100 clients the same cases run with each
vendor's own client library as well. If the two differ by more than 5 ms, the
report shows both.

### Clocks

The writer and the client that waits for its change are in one process and read
one monotonic clock, so no two clocks are compared. If one machine cannot hold
all clients, each machine has a writer of its own that writes only rows of the
clients there. For W3, only the clients on the writer's machine are timed.

## Settings

Each system runs twice, and both results are shown:

1. **As shipped**, changing only what is needed to connect the clients at all
   (file descriptors, connection limits). Each change is listed.
2. **Tuned**, with whatever its own documentation offers for this case: a
   shorter interval in Hasura, no random delay in Convex, more sync workers in
   Zero, filters in Supabase. The same time is spent on each system, and
   `distributed` gets no more than the others.

Supabase runs a third time with Broadcast from the database, which the vendor
recommends for this scale. It is labelled as another feature.

The vendors get the setups and the results before publication, with time to
answer. What they correct is applied to all runs.

## When a system cannot run a case

The cell is never left empty and the case is never dropped. It says one of:

| Entry | Meaning |
|---|---|
| *runs* | as defined |
| *runs differently* | with a workaround, which is described. Its cost is part of the result |
| *not expressible* | no documented way |
| *stopped at N* | which limit, whose, and whether it can be raised |
| *failed* | what happened, with the log |

Expected before the first run:

| Case | Expected |
|---|---|
| W4 | Supabase *runs differently*: the client filters by its projects and reads again when its memberships change |
| W5 | Supabase *runs differently*: the client follows all 100 rows and picks the ten |
| W9 | Convex *not expressible*. `distributed` *failed*, unless something forwards the change, and then *runs differently*: every read of the table runs |

## What a report must say

- Versions, settings, hardware, date, and the load of the machines during the
  run.
- That we wrote it, that `distributed` is ours, and that the workload began
  with our own case.
- The cases that `distributed` loses, in the summary and not only in a table.
- The raw samples and the exact commands, so that others can repeat it.
- No figure from a vendor's page next to a measured one.
