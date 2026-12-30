# Live query load

What live queries cost when every subscriber has rows of its own, measured
with one harness on any revision. The contract being measured is
[live query delivery](../live-query-delivery.md).

- [Baseline at `13703f12`](baseline-13703f12.md), before live queries become
  incremental: every live read runs its whole SQL statement again when its
  table changes.
- [With row routing, at `267903ee9`](engine-267903ee9.md): a commit runs the
  SQL of the reads its rows can alter, and no others.
- [Memory per live subscriber](memory.md): what it is made of and what would
  make it smaller.
- [Application check at `91320f3fa`](e2e-check.md): the JS client and the
  `e2e-ui` application, unmodified, on the incremental live queries.
- [Comparison with four other systems](comparison/README.md): how Convex, Zero,
  Hasura and Supabase Realtime keep data live, and one workload for all five.
  Prepared, not measured yet.

## The scenario

A table of rows, five per user, with the row policy "a user sees the rows it
owns". Every subscriber is a WebSocket client (`graphql-transport-ws`) signed
in as its own user and subscribed to its own rows. One projection commit then
changes one row of one user, and the next commit waits until the server and
the clients are quiet. So exactly one subscriber has something new to show,
and everything else a commit causes is overhead.

The server is a process of its own: the stores and pool sizes the framework
connects with by default, the causal protocol on, the row changed by a causal
projector. Identity is `DevHeaders`, so verifying tokens is not measured.

## Run it

```bash
make live-load-suite
```

It is a release build of the ignored test `graphql_live_load::fan_out`
(`tests/graphql/graphql_live_load.rs`). Without settings it measures SQLite
in a temporary file. Settings are environment variables:

| Variable | Default | Meaning |
|---|---|---|
| `LIVE_LOAD_DATABASES` | `sqlite` | Comma-separated: `sqlite`, or a Postgres URL (a temporary schema is created in it) |
| `LIVE_LOAD_SUBSCRIBERS` | `1000,2000,5000,10000,20000,50000` | One cell for each count, in order |
| `LIVE_LOAD_REPETITIONS` | `5` | Repetitions per cell, each with a new server process |
| `LIVE_LOAD_COMMITS` | `20` | Commits per repetition |
| `LIVE_LOAD_CELL_SECONDS` | `600` | Time limit of a cell, shared equally by its repetitions |
| `LIVE_LOAD_REPORT` | `target/live-load-report.json` | Where the report goes |

A repetition stops committing when the next commit would not fit in its share
of the time limit. A cell **stops the backend's run** when a subscriber fails
(a refused or lost connection, a GraphQL error, a changed row that has not
arrived after 30 seconds or arrives at someone else) or when its repetitions together made
fewer than half of their commits in time; the report then says why. Seeding rows happens
between cells and is outside the limit. On Postgres it takes minutes.

Each subscriber needs a file descriptor in both processes: check `ulimit -n`.

### On another revision

The harness uses only the public API and the wire protocol. A revision that
does not have it needs three things copied from this one: the test file, its
`mod` line in `tests/graphql/main.rs`, and the `live-load-suite` target.

Latencies depend on the machine and on what else it is doing (the report has
the load averages), so compare two revisions by running both on one machine,
one after the other. The counts and bytes do not depend on it.

## Read the report

`run` describes the run. Each entry of `cells` has a `summary` (p50, p95, p99
and max over every commit of every repetition) and the raw `repetitions`.

| Field | Meaning |
|---|---|
| `resultExecutions` | Result SQL per commit, from `GatewayVersionStore::metrics()`, the counter the [gateway report](../gateway/metrics.md) uses |
| `modelReads` | `SELECT`s of the subscribed table per commit, counted in SQLx's statement log. It counts every read, also one that bypasses the counter above, and includes the commit's own two |
| `statements` | All statements SQLx logged per commit, including transaction control and the commit's own (`commitWithNoSubscriber`) |
| `screenMs` | From the commit until the subscriber whose row changed had the new row |
| `deliveredMs` | From the commit until the last frame it caused arrived |
| `settledMs` | From the commit until the server's last read of the table finished: how long the server was busy with it |
| `frames`, `receivers`, `frameBytes` | Frames the commit caused, subscribers that got one, and their payload bytes (without WebSocket framing) |
| `connectMs`, `firstFrameMs` | From the dial until `connection_ack`, and until the first frame, with 100 clients opening at once |
| `allSubscribedMs` | Until every subscriber had its first frame |
| `serverBytesPerSubscriber` | Growth of the server's resident memory from no subscriber to all of them, divided by their number |

Times are wall-clock times of two processes on one machine.
