# Live query load at `13703f12`

What the engine does before live queries become incremental, measured with
[this harness](README.md) on 2026-12-29.

## Result

- **Every commit re-runs the SQL of every subscriber.** With N subscribers,
  each on its own rows, one changed row costs N result executions on both
  backends, and all but one return what they returned before.
- **Delivery is already exact.** One frame of about 2.3 KB goes to the one
  subscriber whose row changed, at every count.
- **The changed row therefore waits in a queue as long as the subscriber
  count.** Commit to screen grows from about 0.5 s (p50) at 1,000 subscribers
  to about 7 s at 20,000. The fastest commit of each cell kept the server
  busy for 0.35 to 0.63 ms per subscriber (1.4 ms in Postgres run 2). At most
  5 reads run at once, the size of the stores' default connection pool.
- **20,000 subscribers is the first count over the time limit, on both
  backends**: SQLite made 25 of 100 commits in the cell's 600 s, Postgres 28.
  Nothing failed: no connection was refused or lost, no query returned an
  error, and every changed row arrived, and only at its own subscriber.
- Server memory is 242 to 259 KB per subscriber.

## Read the times with care

The machine was running other builds, browsers and containers the whole time:
load averages of 19 to 102 on 18 cores. The times are what this engine did on
that machine, not what it can do on an idle one, and they rise and fall with
that load from one repetition to the next. The counts, bytes and memory do not
depend on it. Compare another revision by running both again, one after the
other.

It also decided two of the stops. In run 1 a cell stopped the backend when
its *worst* repetition made fewer than half of its commits, so one slow
repetition ended Postgres at 5,000 (4 of 20 commits; three others made all
20) and SQLite at 10,000 (3 of 20; two others made 16 and 17). The harness now counts the commits of all
repetitions of the cell. Run 2 continued from 10,000 with that rule, and
Postgres made only 13 of 100 commits at 10,000 with the load average at up to
83. Run 3 repeated that on a quieter machine: 52 of 100, and then 28 of 100
at 20,000. Every cell of the three runs is below, none was dropped.

## SQLite

Per commit. "All SQL" includes the commit's own statements, 31 on SQLite and
42 on Postgres.

| Subscribers | Run | Commits | Result SQL | All SQL | Frames, receivers | Frame bytes |
|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 1 | 100 | 1,000 | 3,029 | 1, 1 | 2,338 |
| 2,000 | 1 | 100 | 2,000 | 6,029 | 1, 1 | 2,338, max 2,344 |
| 5,000 | 1 | 100 | 5,000 | 15,029 | 1, 1 | 2,344 |
| 10,000 | 1 | 47 | 10,000 | 30,029 | 1, 1 | 2,344 |
| 10,000 | 2 | 67 | 10,000 | 30,029 | 1, 1 | 2,344 |
| 20,000 | 2 | 25 | 20,000 | 60,029 | 1, 1 | 2,350 |

Times are p50 / p95 / p99 over the commits. "Server busy" is until the
server's last read of the table, "Fastest" is the shortest of those. The only
frame is the changed row's, so the time until all frames are delivered is the
commit-to-screen time. With fewer than 100 commits, p99 is the slowest one.

| Subscribers | Run | Commit to screen, s | Server busy, s | Fastest, s | Load average |
|---:|---:|---|---|---:|---:|
| 1,000 | 1 | 0.53 / 1.23 / 1.68 | 0.97 / 1.77 / 2.03 | 0.63 | 38–54 |
| 2,000 | 1 | 0.60 / 1.49 / 1.62 | 1.27 / 2.58 / 3.12 | 1.05 | 30–52 |
| 5,000 | 1 | 1.34 / 3.04 / 3.87 | 2.79 / 4.22 / 5.13 | 2.20 | 21–30 |
| 10,000 | 1 | 3.33 / 14.21 / 27.00 | 5.68 / 23.16 / 41.21 | 4.82 | 30–102 |
| 10,000 | 2 | 3.25 / 5.66 / 10.21 | 6.10 / 12.06 / 15.24 | 4.57 | 32–42 |
| 20,000 | 2 | 7.36 / 20.26 / 61.56 | 13.36 / 28.78 / 66.68 | 9.85 | 32–69 |

Connecting, 100 clients at once, and memory: the median of the repetitions,
with the range of "all subscribed".

| Subscribers | Run | `connection_ack`, ms | First frame, ms | All subscribed, s | Server memory | Per subscriber |
|---:|---:|---|---|---|---:|---:|
| 1,000 | 1 | 1 / 20 / 23 | 99 / 205 / 226 | 1.1 (0.8–3.1) | 283 MB | 259 KB |
| 2,000 | 1 | 0 / 3 / 4 | 54 / 63 / 65 | 1.1 (1.1–2.9) | 526 MB | 251 KB |
| 5,000 | 1 | 0 / 2 / 4 | 54 / 65 / 71 | 2.7 (2.5–3.6) | 1,251 MB | 245 KB |
| 10,000 | 1 | 1 / 6 / 18 | 57 / 133 / 230 | 6.8 (5.4–20.0) | 2,460 MB | 244 KB |
| 10,000 | 2 | 0 / 3 / 11 | 57 / 101 / 161 | 6.5 (5.2–11.7) | 2,460 MB | 244 KB |
| 20,000 | 2 | 1 / 6 / 13 | 68 / 160 / 224 | 16.1 (9.8–52.5) | 4,879 MB | 243 KB |

## Postgres

| Subscribers | Run | Commits | Result SQL | All SQL | Frames, receivers | Frame bytes |
|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 1 | 100 | 1,000 | 5,040 | 1, 1 | 2,338 |
| 2,000 | 1 | 100 | 2,000 | 10,040 | 1, 1 | 2,338, max 2,344 |
| 5,000 | 1 | 75 | 5,000 | 25,040, max 25,042 | 1, 1 | 2,344 |
| 10,000 | 2 | 13 | 10,000 | 50,040 | 1, 1 | 2,344 |
| 10,000 | 3 | 52 | 10,000 | 50,040 | 1, 1 | 2,344 |
| 20,000 | 3 | 28 | 20,000 | 100,040 | 1, 1 | 2,344, max 2,350 |

| Subscribers | Run | Commit to screen, s | Server busy, s | Fastest, s | Load average |
|---:|---:|---|---|---:|---:|
| 1,000 | 1 | 0.58 / 1.74 / 2.92 | 1.00 / 2.41 / 10.89 | 0.48 | 36–76 |
| 2,000 | 1 | 1.06 / 2.84 / 3.11 | 2.06 / 3.91 / 5.14 | 0.92 | 20–36 |
| 5,000 | 1 | 1.95 / 12.07 / 20.67 | 3.47 / 16.70 / 21.98 | 2.00 | 19–51 |
| 10,000 | 2 | 15.67 / 24.45 / 24.45 | 21.32 / 41.01 / 41.01 | 14.08 | 35–83 |
| 10,000 | 3 | 3.03 / 12.62 / 17.41 | 6.72 / 16.76 / 28.40 | 3.53 | 21–45 |
| 20,000 | 3 | 7.18 / 17.85 / 20.50 | 14.83 / 23.62 / 32.02 | 8.01 | 20–46 |

| Subscribers | Run | `connection_ack`, ms | First frame, ms | All subscribed, s | Server memory | Per subscriber |
|---:|---:|---|---|---|---:|---:|
| 1,000 | 1 | 0 / 4 / 5 | 67 / 124 / 133 | 0.7 (0.7–7.4) | 268 MB | 247 KB |
| 2,000 | 1 | 1 / 3 / 4 | 125 / 213 / 242 | 2.7 (0.7–3.3) | 510 MB | 244 KB |
| 5,000 | 1 | 1 / 5 / 9 | 167 / 273 / 295 | 8.6 (2.5–33.3) | 1,234 MB | 243 KB |
| 10,000 | 2 | 1 / 10 / 29 | 211 / 788 / 2,320 | 27.6 (22.8–87.4) | 2,441 MB | 242 KB |
| 10,000 | 3 | 1 / 2 / 4 | 104 / 184 / 287 | 11.5 (4.3–15.2) | 2,442 MB | 242 KB |
| 20,000 | 3 | 0 / 2 / 5 | 83 / 170 / 194 | 18.4 (9.5–24.0) | 4,860 MB | 242 KB |

## The existing gateway load test

The [gateway load test](../gateway/metrics.md) at the same commit passed. Its
100 live subscribers are all the same user, so they share one producer:

| Mode | Live producers | Result SQL, from subscribing to after one commit |
|---|---:|---:|
| none, flights, snapshots | 1 | 101 |
| live sharing in the gateway | 1 | 2 |

Both hosts (native and workerd) gave the same counts. The recorded
[`load-report.json`](../gateway/load-report.json) is of an older revision.

## How it was measured

- Commit `13703f12ba35e656c3155e41c81ef45148256e1c`, in a worktree with only
  the harness added: `tests/graphql/graphql_live_load.rs`, its `mod` line and
  the `live-load-suite` target (`run.changedPaths` in the reports).
- A Mac with an Apple M5 Max, 18 cores, 128 GB, macOS 26.4.1, rustc 1.101.0.
  `ulimit -n` 1,048,576.
- Postgres 18.7, the `postgres:18` image with its default settings, in OrbStack
  on the same machine.
- 5 repetitions per cell, 20 commits per repetition unless the time ran out,
  600 s per cell.

```bash
# Run 1
LIVE_LOAD_DATABASES="sqlite,$POSTGRES_URL" make live-load-suite
# Run 2, with the new stop rule
LIVE_LOAD_DATABASES="sqlite,$POSTGRES_URL" LIVE_LOAD_SUBSCRIBERS=10000,20000,50000 make live-load-suite
# Run 3
LIVE_LOAD_DATABASES="$POSTGRES_URL" LIVE_LOAD_SUBSCRIBERS=10000,20000,50000 make live-load-suite
# The gateway load test
npm ci --prefix tests/gateway-worker
cargo test --no-default-features --features gateway-graphql-native,sqlite --test graphql graphql_query_protocol::load::separate_origin_and_client_savings -- --ignored --nocapture
```

Raw reports: [run 1](baseline-13703f12/run-1.json),
[run 2](baseline-13703f12/run-2.json), [run 3](baseline-13703f12/run-3.json),
[gateway](baseline-13703f12/gateway.json). A
[probe](baseline-13703f12/probe.json) before them, with 2 repetitions of 3
commits, also held 50,000 subscribers on SQLite: 50,000 result executions per
commit, 12.1 GB of server memory and a server busy for 41 to 81 s per commit.
