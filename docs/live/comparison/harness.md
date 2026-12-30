# One load generator for five systems

How the [workload](workload.md) would be driven, and what is still to build.
**The generator does not exist yet.** What exists is the
[live load test](../README.md) for `distributed` alone
(`tests/graphql/graphql_live_load.rs`).

## Shape

```text
generator machine                     server machine
┌──────────────────────────┐          ┌───────────────────────────┐
│ clients: N WebSockets    │◄────────►│ system under test         │
│ writer: one at a time    │─────────►│ (containers, with limits) │
│ one monotonic clock      │          │ Postgres                  │
└──────────────────────────┘          └───────────────────────────┘
             ▲                                      │
             └──── counters: CPU, memory, SQL ──────┘
```

One Rust program with a small adapter for each system. Opening clients, picking
the row, timing, checking and reporting are shared, so that no system is timed
by other code than the rest.

An adapter does four things:

1. `connect(user)`: the URL, headers and first messages.
2. `read(message)`: whether a message completes a new state, and which rows it
   has.
3. `write(change)`: commits, and returns when the system has acknowledged it.
4. `counters()`: the system's own counters, to explain a result.

Raw WebSockets rather than the vendors' clients, because 100,000 instances of a
client library in Node.js would measure the generator. The vendors' clients run
at 100 clients, as a check that the adapter does not flatter or harm anyone.

## Adapters

### Protocol

| | WebSocket and messages | Token |
|---|---|---|
| `distributed` | `graphql-transport-ws` | ES256, checked against a fixed key set (`OidcConfig::with_static_jwks`) |
| Convex | `/api/{version}/sync`: `Connect`, `Authenticate`, `ModifyQuerySet`, then `Transition` | ES256 |
| Zero | `/sync/v51/connect`: `initConnection` in the `sec-websocket-protocol` header, then `pokeStart`, `pokePart`, `pokeEnd` | HS256, checked by the API server |
| Hasura | `graphql-transport-ws` at `/v1/graphql` | HS256 |
| Supabase | Phoenix channels at `/socket/websocket?vsn=2.0.0`: `phx_join` with the `postgres_changes` wanted, then a `system` message, then events | HS256 |

- Only `distributed` and Hasura speak a documented standard. **The protocols of
  Convex and Zero are internal**: we read them from the source of the pinned
  versions, and another version can change them.
- Zero sends binary pokes from protocol 52 on. 1.14.0 still accepts 51, which
  is JSON. Whether both cost the server the same is not known, so the check
  with the real client matters most here.
- Hasura's stream (`items_stream`) is a second mode of its adapter.
- Each server closes a connection that stays silent too long, and each protocol
  has its own ping. An adapter that forgets it loses its clients during a quiet
  cell.
- Realtime finds its tenant by the first label of the `Host` header. A client
  that dials port 4000 directly must send `Host: realtime-dev.localhost`.

### First result

| | Complete when |
|---|---|
| `distributed`, Hasura | the first `next` frame |
| Convex | the first `Transition` that holds the query |
| Zero | the `pokeEnd` after which the query is reported as received (`gotQueriesPatch`) |
| Supabase | the `system` message says "Subscribed to PostgreSQL", **and** the client has read its rows over REST. Both count as time to subscribe |

### Frame received

The time is taken as soon as the message has been read from the socket, before
it is parsed. `tests/graphql/graphql_live_load.rs` does this already, but with
the wall clock, because its commit is timed in the server's process. Here both
times are the generator's. Parsing then decides whether the frame completes the change: the writer puts a unique
marker into each title.

### Write

| | How | Acknowledged when |
|---|---|---|
| `distributed` | a projection commit in the server, asked for over HTTP | the server answers, after the commit is published |
| Convex | the mutation `writes.setTitles` | the mutation's response |
| Zero, Hasura, Supabase | `UPDATE` over one Postgres connection | `COMMIT` returns |

The three SQL systems are written to directly, because all three promise to see
such writes. This leaves out their own write paths, which are faster or slower
by what their server adds. `distributed` cannot be written to that way (that is
W9), so its write includes one HTTP request that theirs does not. Convex's
includes its own.

### Statements

`pg_stat_statements` with `track=all` in every Postgres, read before and after a
cell, as the difference in `calls` for each database and role. `track=all`
matters for Supabase, whose checks run inside a function.

| | In addition |
|---|---|
| `distributed` | `GatewayVersionStore::metrics()`, and SQLx's statement log, which is the only one on SQLite |
| Convex | function runs, from `/metrics`, which is off unless `DISABLE_METRICS_ENDPOINT=false` |
| Zero | `/statz`, and the OpenTelemetry metrics `zero_sync_*`. Work in its SQLite copy shows only as CPU |
| Hasura | `livequery-poller-log`: users, batches and database time for each poll. A run of its own, because it logs every poll |
| Supabase | its Prometheus metrics |

### CPU and memory

From the cgroup of each container (`cpu.stat`, and `memory.stat` for `anon` and
`sock`), so that all five are measured alike and page cache is left out. The
sum counts, and the report has the parts: for example Zero's API server, which
works only while clients subscribe. `distributed` needs a container image for
this; today's harness reads the resident memory of a process on the host.

## What exists and what is to build

| Piece | State |
|---|---|
| Many WebSocket clients in one process, 100 dials at once, several ports past 10,000 clients | in `graphql_live_load.rs` |
| Random row, unique marker, quiet time, lost and misdirected frames | in `graphql_live_load.rs` |
| p50, p95, p99 and JSON report | in `graphql_live_load.rs` |
| Setups of the four systems | in [`setups/`](setups/README.md), **not started yet** |
| The generator as a program of its own, not a test | to build |
| Adapters for Convex, Zero, Hasura and Supabase | to build. Hasura's is close to ours |
| A server of `distributed` with the five tables, tokens instead of `DevHeaders`, in a container | to build |
| Cases W2 to W9 | to build. Today's harness has W1 |
| Reading cgroups and `pg_stat_statements` | to build |
| The check at 100 clients with the vendors' libraries | to build, from the `watch` and `client` scripts in `setups/` |
| Supabase's Broadcast variant | to build |

Order: start each setup once by hand and fix it; Hasura's adapter, to prove the
shape on a protocol we already speak; Supabase; Convex; Zero last, because its
protocol is the hardest to imitate.

## Machines

Estimates, not measurements:

- **Three Linux machines** in one network: the server, its Postgres and the
  generator. For example 16 cores and 64 GB each, the same for every system.
  Not a laptop: today's figures suffered from what else ran on it.
- Memory is the likely limit at 100,000 clients. `distributed` would need about
  2.5 GB for its subscribers by our own figures. **No vendor publishes a figure
  per subscriber**, so 64 GB is a guess for the others.
- 100,000 connections need as many file descriptors on both sides, and four
  addresses or ports at 28,000 connections each, which is what Linux allows by
  default.
- Zero uses one thread per sync worker, so its result depends on the number of
  cores more than the others'.
- No accounts and no licences are needed. Convex's licence should be read before
  results are published.
- W1 takes about 13 minutes per cell and repetition for its 500 commits. All
  cases, counts, repetitions and both settings for one system are days, not
  hours. W1 to W4 at 1,000 and 10,000 clients is a sensible first run.
