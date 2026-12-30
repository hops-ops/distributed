# Live query load with row routing, at `267903ee9`

The same scenario and [harness](README.md) as the
[baseline at `13703f12`](baseline-13703f12.md), on the integration branch
after the routing engine (#584) and the memory work (#586), measured on
2026-12-30. Raw report: [`run-1.json`](engine-267903ee9/run-1.json).

## Result

- **One commit runs one result statement**, at every subscriber count on both
  backends. The baseline ran one for each subscriber.
- **Commit to screen is milliseconds, not seconds**, and does not grow with
  the subscriber count in this range: p50 0.7 to 1.7 ms on SQLite and 4.3 to
  5.6 ms on Postgres; p99 4 to 32 ms on SQLite and 27 to 60 ms on Postgres.
  At the baseline p50 was 0.5 s at 1,000 subscribers and 3 s at 10,000, and
  20,000 did not finish.
- **Every frame arrived**: 900 commits, 900 frames, each at its own
  subscriber only, the slowest after 114 ms.
- **Server memory is 22 to 28 KB per subscriber** from 5,000 up (41 KB at
  1,000 on SQLite, where fixed costs show). The baseline held 242 to 259 KB.
- **Postgres at 50,000 did not finish a repetition.** The first one was
  still running after its 240 s, and the harness records nothing of a
  repetition it stops, so this run does not say where the time went. No
  failure was reported before the stop. Subscribing is the likely place: each
  first frame is one statement, at most 8 run at once, and all subscribers had
  their first frame after 27 s at 20,000 on Postgres (68 s in one repetition
  at 10,000) and 49 s at 50,000 on SQLite. The load average passed 100 during
  this cell.

## SQLite

| Subscribers | Result SQL per commit (max) | Statements per commit | Commit to screen ms, p50 / p95 / p99 | Slowest, ms | All subscribed, s | Server KB per subscriber |
|---:|---:|---:|---|---:|---:|---:|
| 1,000 | 1 | 32 | 0.8 / 3.0 / 10.5 | 13.5 | 0.5 | 41.4 |
| 5,000 | 1 | 32 | 0.9 / 3.8 / 10.2 | 10.6 | 4.0 | 26.1 |
| 10,000 | 1 | 32 | 1.0 / 10.7 / 18.7 | 25.8 | 5.9 | 24.3 |
| 20,000 | 1 | 32 | 0.7 / 3.4 / 4.4 | 5.4 | 9.3 | 23.3 |
| 50,000 | 1 | 32 | 1.7 / 12.6 / 32.0 | 54.6 | 48.9 | 22.7 |

## Postgres 18

| Subscribers | Result SQL per commit (max) | Statements per commit | Commit to screen ms, p50 / p95 / p99 | Slowest, ms | All subscribed, s | Server KB per subscriber |
|---:|---:|---:|---|---:|---:|---:|
| 1,000 | 1 | 45 | 4.7 / 20.6 / 54.9 | 57.7 | 1.2 | 27.9 |
| 5,000 | 1 | 45 | 5.2 / 20.3 / 40.9 | 114.3 | 7.3 | 23.5 |
| 10,000 | 1 | 45 | 5.6 / 30.4 / 60.5 | 89.7 | 19.6 | 22.9 |
| 20,000 | 1 | 45 | 4.3 / 15.6 / 27.1 | 36.7 | 26.9 | 22.1 |
| 50,000 | did not finish subscribing | | | | | |

Five repetitions of 20 commits in every cell that ran. A commit with no
subscriber costs 31 statements on SQLite and 42 on Postgres, so the live read
adds 1 on SQLite and 3 on Postgres, of which 1 is the result statement.

## Read the times with care

The machine was running other builds and containers throughout: load
averages of 14 to 76 on 18 cores in the cells that ran (each repetition records its own). Postgres
ran in a container of a Linux VM on the same machine. The p99 on Postgres
is above 50 ms in two cells and below it in two, with no relation to the
subscriber count, so it measures the machine more than the engine. The
counts and the memory do not depend on load.

## Run it

```bash
LIVE_LOAD_DATABASES="sqlite,postgres://USER:PASSWORD@HOST:PORT/DB" \
LIVE_LOAD_SUBSCRIBERS=1000,5000,10000,20000,50000 \
LIVE_LOAD_REPORT=target/live-load-report.json make live-load-suite
```

The Postgres here was `postgres:18` with `max_connections=300`.
