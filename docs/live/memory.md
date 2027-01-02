# Memory per live subscriber

What the server keeps for one subscriber that is connected, has its first
frame and waits. The scenario is the one of the [load test](README.md): one
connection, one live query, five rows of about 100 bytes under a row policy.

Resident memory of the server for each subscriber, by the load test on macOS:

| Database | Subscribers | Before, bytes | Now, bytes |
|---|---:|---:|---:|
| SQLite | 5,000 | 176,521 | 26,234 |
| SQLite | 20,000 | 173,687 | 23,322 |
| Postgres | 5,000 | 173,847 | 23,511 |
| Postgres | 20,000 | 172,969 | 22,636 |

`tests/graphql/live_memory.rs` holds the figure: it counts the live heap of an
idle subscriber over real sockets and fails when it grows past its bound.

## What it is made of

Heap blocks by the code that allocated them, 1,000 subscribers, release build,
macOS. Except for the read buffer they are `malloc_history`'s sizes, which are
rounded up: the second column adds 6 % more than the heap really holds.

| Owner | Before, bytes | Now, bytes | One for each |
|---|---:|---:|---|
| WebSocket read buffer | 131,072 | 512 | connection |
| async-graphql: two boxed streams, parsed document, request data | 8,300 | 7,900 | live query |
| Protocol state: response envelope, token scope, frame queue | 9,000 | 1,900 | live query |
| Last frame: rows as values, and their evidence | 6,300 | 0 | row held |
| Connection and producer tasks, WebSocket session | 6,700 | 4,000 | connection, distinct read |
| WebSocket write buffer | 2,600 | 2,600 | connection, as large as its largest frame |
| Registry entry, frame channel, live engine index | 2,800 | 1,600 | distinct read, row held |
| Session: the 12 headers of the upgrade request | 2,600 | 1,500 | connection |
| Compiled plan | 1,700 | 1,200 | distinct read |
| Socket and its I/O registration | 1,200 | 1,200 | connection |
| Timers and channels | 400 | 400 | connection |

Since then a distinct read has grown by 1,300 bytes: the scans that route commits
to it, with their policy and claims, and what finds it for a changed row.

Measured as the test does, with short rows: one more row held costs 80 bytes
(553 before), one more live query on the same connection 12 KB (23 KB before).
A list with an `offset` also holds the keys of the rows before its page, each read
for itself: about 50 bytes for each, at most 4,096 of them.

A subscriber that asks for [differences](../live-query-delivery.md#differences)
holds 20,155 bytes in the test, one that does not 19,964. The 191 bytes are the
outline of its five rows, which grows with the result: 16 bytes for a row that
has no evidence; 24 for one that has, and 8 for each of its columns; 16 for each
list. A read of 50 rows with ten columns and evidence keeps 5.2 KB. Each
subscriber that asks has its own, of what it was sent last, also when several
share a read.

Subscribers with one read between them hold less: its plan, its task and its
place in the registry are there once, whoever they are. The test opens 5,000 in
its own process, without connections: 9,236 bytes each, against 12,734 when
each signed-in user had a read of their own.

Resident memory is a little more than the heap: the allocator adds 3 to 4 %,
thread stacks are 1 MB for the whole process, and what SQLite and the pools
allocate once is spread over the subscribers. The kernel's socket buffers are
in neither.

## What keeps it small

- **A read buffer the size of what clients send.** tungstenite allocates
  128 KiB for each connection unless told otherwise. A longer message still
  arrives: its buffer grows to its length.
- **No frame is kept once every subscriber took it.** The producer keeps which
  rows it showed, not the rows, and what finds differences a hash of each value.
- **A future holds nothing twice.** An `async fn` keeps the arguments it was
  given beside the locals it moves them to, for as long as it runs.
- **What an operation rarely has is boxed, and its session is shared** by the
  connection and all its operations.

## What would make it smaller

In the order of what they are worth here:

1. **tungstenite.** The write buffer never shrinks, so a connection keeps the
   size of its largest frame. Freeing it once written is a change there.
2. **async-graphql.** Its stream for a subscription keeps room for the request
   preparation that finished before the first frame. That future is 1.9 KB of
   the stream's 2.5 KB; boxing it is a change there.
3. **One task per live query** besides the connection's: about 0.9 KB.

## What an idle connection costs over time

Two tasks (the connection and the producer of its read) and two timers: the
ping and the connection's maximum lifetime. A credential that expires adds a
third. Nothing polls. The server pings every `idle_timeout / 3`, 20 seconds by
default, so a million connections are 50,000 pings written and 50,000 pongs
read each second. A longer `WebsocketLimits::idle_timeout` lowers that, and
notices a vanished client later. A gateway that shares live reads does the same
for its clients, every `ProxyLimits::idle_timeout / 3`.
