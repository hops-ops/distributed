# Live query scale on one Mac

How many signed-in subscribers one server process holds, each with five rows
of its own under the row policy, and what a commit costs then. The scenario,
the [harness](README.md) and the fields are those of the other reports.
Measured on 2026-12-30 at `1f51c5603` unless a table says otherwise, on a Mac
with an M5 Max (18 cores) and 128 GB, macOS 26.4.1. Other programs used it all
the time: see [Read the times with care](#read-the-times-with-care). The raw
reports are in [`scale-mac/`](scale-mac/).

Every number says how the subscribers reached the server
([README](README.md#how-subscribers-reach-the-server)): over **TCP**, over
**Unix**-domain sockets, or **in-process**, without sockets.

## Result

- **1,000,000 subscribers, in-process**, fit in one server on both backends:
  14.8 GB, no CPU while nothing is committed, and one result statement for
  each one-row commit.
- **200,000 real connections** to one server, over Unix sockets, is close to
  the 207,000 that this Mac has files for. All five runs were clean, three on
  SQLite and two on Postgres. Commit to screen at p50 was 2 to 3 ms on SQLite
  and 14 to 25 ms on Postgres. Their pings took 11 to 19 % of one core.
- **Over TCP, 50,000 is the most that always worked** (three of three).
  60,000 worked in one run of two, 70,000 lost a third of its connections, and
  six runs never reached 100,000. macOS's loopback is what fails: it does the
  same to a C program without the framework.
- **The p99 target of 50 ms was not shown.** On SQLite p99 was 13 to 183 ms
  at 200,000 over Unix. At 1,000,000 in-process it was 20 and 23 ms in the last
  two runs, and 61 and 77 ms in the two before. On Postgres it was 279 to
  423 ms and 251 ms. The delays come in clusters that also hit runs with 10,000
  subscribers, so this machine cannot settle it.
- **1,000,000 real connections were not measured.** What they need is
  [below](#what-1000000-real-connections-need).

## 1,000,000 subscribers, in-process

| | SQLite | SQLite | SQLite | Postgres 18 |
|---|---:|---:|---:|---:|
| Measured at | `1f51c5603` | `5eefb6b41` | `4bd01f2e1` | `6cdc915cf` |
| Result statements per commit, most | 1 | 1 | 1 | 1 |
| Statements per commit, the commit's own included | 32 | 32 | 32 | 45 |
| Commit to screen ms, p50 / p95 / p99 / max | 4.6 / 47.9 / 77.4 / 97.3 | 2.0 / 13.6 / 22.5 / 30.5 | 2.3 / 12.4 / 19.7 / 28.3 | 21.6 / 153.4 / 251.4 / 372.7 |
| All subscribed, s | 376 | 776 | 419 | 309 |
| Server CPU to subscribe them, s | 1,397 | 1,251 | 1,172 | 249 |
| Server memory, GB | 13.9 | 13.8 | 14.8 | 13.9 |
| Memory per subscriber, KB | 13.9 | 13.8 | 14.8 | 13.8 |
| Server CPU while idle for 60 s | 0 | 0 | 0 | 0 |
| Everything runs again: until done, s | 508 | 655 | 427 | 615 |
| ... commit to screen meanwhile ms, p50 / max | 3.9 / 256 | 1.0 / 10.0 | 75 / 169 | 123 / 394 |

One repetition of 100 commits, and of 10 more while every live read ran again.
An earlier SQLite run at `0e6af4858`, whose database had 256 MB of page cache
per connection instead of SQLite's 2 MB, gave 1.4 / 28.7 / 61.1 / 83.1 ms and
15.6 GB.

- **`5eefb6b41`** has the fixes of a review, and its database was filled anew.
  That it took twice as long until everyone was subscribed is not the fixes'
  doing: the commit from before them, `b4edbec1e`, took 647 s and 1,619 s of
  CPU with that database.
- **`4bd01f2e1`** is merged with `feat/incremental-live`, whose routing by row
  brings the extra memory: at 100,000 subscribers that branch takes 1.0 KB more
  for each than its commit `91320f3fa`, and with this work 0.3 KB more again.
  The raw report names the checkout, `c41e09326`, which adds tests and
  documents.
- **Postgres** was not run again at this size after the fixes and the merge,
  only at [100,000](#what-was-slow-before-and-after).

The load average was 42 to 75.

## Real connections

| Over | Database | Subscribers | Commit to screen ms, p50 / p95 / p99 | Slowest, ms | All subscribed, s | Server KB each | Kernel KB each | Idle CPU, % of a core |
|---|---|---:|---|---:|---:|---:|---:|---:|
| Unix | SQLite | 100,000 | 1.3 / 3.8 / 12.0 | 45.8 | 42 | 22.9 | 2.7 | 7 |
| Unix | SQLite | 200,000 | 1.7 / 9.3 / 12.7 | 14.6 | 106 | 22.7 | 3.0 | 11 |
| Unix | SQLite | 200,000 | 2.0 / 84.3 / 182.9 | 254.9 | 134 | 22.7 | 3.2 | 17 |
| Unix | SQLite | 200,000 | 3.0 / 24.6 / 33.7 | 44.8 | 151 | 22.6 | 3.2 | 18 |
| Unix | Postgres | 200,000 | 13.7 / 138.3 / 278.8 | 1,140.3 | 66 | 22.5 | 2.9 | 11 |
| Unix | Postgres | 200,000 | 25.4 / 141.8 / 423.0 | 829.0 | 172 | 22.2 | 3.5 | 19 |
| TCP | SQLite | 50,000 | 3.1 / 28.1 / 45.2 | 45.2 | 25 | 23.4 | 12.0 | 9 |
| TCP | SQLite | 50,000 | 9.9 / 38.5 / 62.7 | 62.7 | 42 | 23.4 | 11.9 | 9 |
| TCP | SQLite | 50,000 | 10.5 / 48.0 / 78.8 | 78.8 | 80 | 23.4 | 11.5 | 8 |
| TCP | SQLite | 60,000 | 12.7 / 70.1 / 136.7 | 136.7 | 61 | 23.3 | 11.8 | 10 |
| TCP | SQLite | 60,000 | stopped at 48,015: a dial timed out | | | | | |
| TCP | SQLite | 70,000 | all subscribed, then connections were lost | | | | | |

One row for each repetition. Every commit ran 1 result statement and reached
one subscriber, its own. The kernel's memory is that of both ends, and the
whole machine's kernel is measured, so it is an estimate. The idle CPU is the
pings: one every 20 seconds for each connection. The first two rows and the
Postgres rows ran a server built at `6cdc915cf`, also where the raw report names
`1f51c5603`, which was checked out by then.

macOS has 491,520 files for all programs together. Both ends of a connection
are files, other programs held about 47,000, and the harness leaves them
30,000 more: that makes 207,000 connections.

## Why TCP stops near 60,000 connections

At 100,000 the first runs ended with `ResetWithoutClosingHandshake`. With
logging added to the server, 654 connections had been closed by the server
itself because it had heard nothing for its idle timeout of 60 seconds, and in
31 of 31 that were looked at, nothing the client had sent was waiting to be
read. The client had answered; the answer never came. The server closes such
a connection without a close frame, which the client sees as a reset.

The framework is not needed to see this. A C program that opens loopback
connections and pings each every 20 seconds shows it too. With 18 threads at
each end and 81,000 connections open:

- 72,512 of them had waited for more than 5 seconds for a pong. All of those
  had retransmitted, with timeouts of up to 64 seconds, and 35,883 had pings
  the other end never acknowledged.
- The interface's own counters missed only about 650 packets, in another run
  of the same size.
- When a dial timed out, dialling again from another local port worked at once,
  eight times of eight. From the same port it failed again five times of eight.
- With one thread at each end no ping waited for more than 5 seconds, at
  78,000 connections. The harness with one thread for each process still
  failed near 66,000.

So the loopback stops delivering for some pairs of ports while others work.
Why it does needs a look into the kernel, which takes administrator rights
that this work did not have. The machine's load may be part of it.

## What was slow, before and after

100,000 subscribers in-process, before and after, one run after the other. The
server commits 5 rows more while every live read runs again.

| Database | Before | After | All subscribed, s | CPU for it, s | Everything ran again after, s | Slowest changed row meanwhile, s |
|---|---|---|---:|---:|---:|---:|
| SQLite | `d2fde358d` | | 70, 61, 65 | 148, 133, 187 | 63, 61, 52 | 37, 48, 37 |
| SQLite | | `4bd01f2e1` | 40, 33, 38 | 85, 90, 137 | 37, 34, 36 | 0.002, 0.002, 0.001 |
| Postgres | `d2fde358d` | | 248, 259 | 67, 65 | 124, 171 | 58, 161 |
| Postgres | | `4bd01f2e1` | 31, 33 | 26, 27 | 33, 23 | 0.07, 0.04 |

Before is `feat/incremental-live`, after is this work merged with it. The load
average was 45 to 62 before and 31 to 55 after. Earlier runs, all against
`91320f3fa`:

| Database, after at | | All subscribed, s | CPU for it, s | Everything ran again after, s | Slowest changed row meanwhile, s |
|---|---|---:|---:|---:|---:|
| SQLite, `5eefb6b41` | before | 59, 54, 67 | 194, 211, 255 | 74, 65, 81 | 54, 34, 43 |
| SQLite, `5eefb6b41` | after | 35, 47, 50 | 104, 165, 140 | 46, 53, 53 | 0.001, 0.001, 0.003 |
| SQLite, `1f51c5603` | before | 186, 211, 406 | 167, 176, 161 | 203, 135, 343 | 97, 98, 236 |
| SQLite, `1f51c5603` | after | 107, 98, 62 | 95, 88, 83 | 100, 89, 56 | 0.5, 0.002, 0.002 |
| Postgres, `1f51c5603` | before | 218, 286 | 76, 76 | 410, 389 | 225, 287 |
| Postgres, `1f51c5603` | after | 82, 102 | 34, 33 | 135, 79 | 0.6, 0.4 |

**How much sooner everyone is subscribed depends on what else the machine
does**: 1.1 to 6.6 times on SQLite and 2.7 to 8.0 times on Postgres. What holds
in every pair is that a changed row no longer waits for the others. In eight
more runs of `5eefb6b41` the slowest took 0.2 s.

Both versions run one result statement for each one-row commit.

**Reads that wait run together.** Each first read and each re-run was a
statement in a transaction of its own, 3 statements in all, and at most 8 ran
at once. Now up to 32 waiting reads with the same SQL run as one statement. A
read that failed or took more than half a second runs alone the next time.

**A changed row does not wait behind re-runs.** When a receiver lagged, the
engine knows only that anything may have changed, and every live read runs
again. A row that changed meanwhile waited its turn among all of them. Reads
that a change singled out now go first.

**Re-runs take turns.** At 1,000,000 the signal woke 1,000,000 tasks at once.
Statements that had finished waited behind them for longer than their timeout
of 5 seconds, and 9 subscribers were ended with it (SQLite, in-process, at
`e13babaae`). Now 4,096 are on their way at a time, the longest waiting first,
and the same run is clean. A change that no claim singles out, such as one to a
table without a row policy, wakes its reads in turns too.

## What 1,000,000 real connections need

Calculated from the measurements, not measured:

| | For each connection | For 1,000,000 |
|---|---:|---:|
| Server | 22.7 KB | 22.7 GB |
| Kernel, both ends, Linux 7.3 loopback | 7.1 to 7.4 KB | 7.4 GB |
| The harness's clients | 8.7 KB | 8.7 GB |
| Open files | 2 | 2,000,000 |
| Pings | 0.05 a second | 50,000 a second |

- **This Mac itself** cannot: it has a quarter of the files, and changing that
  takes administrator rights.
- **The Linux VM of OrbStack on this Mac** allows the files and the ports, but
  has 16 GB, of which 2 GB were free. With both ends in it, it needs about
  48 GB: 39 GB from the table, and room for Postgres or SQLite's cache.
- **A machine of its own for the server** needs 32 GB, with the clients on
  another one. A client machine opens at most 64,000 connections from one
  address to one server port, so the server listens on more ports, as the
  harness does, or the clients have more addresses.

## What is left

- **p99 below 50 ms** needs a run on a machine with nothing else on it.
- **SQLite plans each read again.** SQLite makes a new plan at every execution
  when a bound value could change it, which sqlx's `clear_bindings` always
  triggers. That was 40 % of the CPU while 1,000,000 subscribed. In a small
  test, `SQLITE_DBCONFIG_ENABLE_QPSG` halved the CPU of a read, from 18 to 21 µs
  to 7.5 to 9.6 µs. It is set for each connection where the pool is made.
- **Slow reads that join hold SQLite longer.** 32 reads of about 0.2 s each ran
  one after another on one core; alone they ran on eight. Without WAL, the
  slowest commit then waited 3.8 to 4.2 s, and 0.7 to 1.6 s before. Half as many
  run together the next time, unless most statements are that slow.

## Read the times with care

The load average was 17 to 140 on 18 cores during the runs here, from other
programs, and Postgres ran in a Linux VM that was short of memory. Delays come
and go within one run: on SQLite at 1,000,000 the first 31 commits took 1 ms at
p50, and the later ones up to 97 ms. On Postgres at 200,000, the median of 25
commits in a row went from 7 to 69 ms in one run, and at 10,000 from 5 to
58 ms. Counts and memory do not depend on load.

Commit-to-screen times compare the wall clock at both ends. One commit in the
SQLite run at 1,000,000 has -7 ms, probably because the clock was set back meanwhile.

## Run it

The databases were filled with 1,000,000 users before, so that every run
reads tables of 5,000,000 rows.

```bash
RUN="cargo test --release --no-default-features \
  --features gateway-graphql-native,sqlite,postgres --test graphql \
  graphql_live_load::fan_out -- --ignored --exact --nocapture"
export LIVE_LOAD_REPETITIONS=1 LIVE_LOAD_COMMITS=100 LIVE_LOAD_LAG_COMMITS=10 \
  LIVE_LOAD_IDLE_SECONDS=60 LIVE_LOAD_CELL_SECONDS=10800

# 1,000,000 in-process. Uses 15 GB, and takes 20 minutes.
LIVE_LOAD_OVER=in-process LIVE_LOAD_SUBSCRIBERS=1000000 \
LIVE_LOAD_DATABASES="sqlite:/path/to/users.db?mode=rwc" $RUN
LIVE_LOAD_OVER=in-process LIVE_LOAD_SUBSCRIBERS=1000000 \
LIVE_LOAD_DATABASES="postgres://USER:PASSWORD@HOST:PORT/DB?options[search_path]=scale" $RUN

# 200,000 connections over Unix-domain sockets, 50,000 over TCP.
LIVE_LOAD_OVER=unix LIVE_LOAD_SUBSCRIBERS=200000 \
LIVE_LOAD_DATABASES="sqlite:/path/to/users.db?mode=rwc" $RUN
LIVE_LOAD_OVER=tcp LIVE_LOAD_SUBSCRIBERS=50000 \
LIVE_LOAD_DATABASES="sqlite:/path/to/users.db?mode=rwc" $RUN
```

The harness fills a database that has fewer users than subscribers, one
projection commit for 1,000 users. These were filled with SQL instead.
