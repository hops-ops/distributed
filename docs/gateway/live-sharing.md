# Shared live GraphQL

Enable `gateway-graphql-native`, select `live_sharing` on the
GraphQL declaration, and bind `NativeDelivery::live(LiveLimits::default())`.
Snapshot caching, concurrent queries and live sharing can be selected separately
with `NativeDeliveryOptions`. The origin needs the authenticated delivery control
path and version coverage described in [snapshot-cache.md](snapshot-cache.md).
Custom embedded executor routers conservatively keep independent subscriptions;
the canonical engine and eligible remote whole-operation executors support sharing.

Every consumer is admitted by the origin, including credentials supplied through
GraphQL `connection_init`. The gateway passes these credentials to the backend's
existing validator; it does not derive a subject from cookies or unverified JWTs.
A remote client initially uses a temporary origin WebSocket for the real connection
acknowledgement. It owns no subscription and closes before operation coordination.
Thus 100 clients incur 100 admissions and handshake costs but can share one steady
upstream subscription and producer. HTTP control requests do not execute result SQL.

Sharing needs more than an answer does: the origin reads the versions of the tables
that the read depends on. When it cannot, as when it loses its connection to the
database in that moment, the consumer is not refused: it has an upstream of its own
until it subscribes again, and gets what it would get without sharing. The origin
logs the error.

Groups bind the exact document, variables, origin subject/cache scope, policy,
schema and protocol. Each consumer keeps its own transport ID, expiry, queue and
freshness requirements. Different resume cursors start independent replay. Handoff
requires the same operation plus an exact resumable, comparable cursor vector and
matching data and errors; the consumer's replay frames remain queued before future shared
frames. Unknown cursors keep independent streams. Equal data alone never proves
cursor equality. Duplicate suppression compares the whole data and protocol envelope,
so new confirmation evidence is delivered even when values are unchanged.

Cursorless `live.mode = "snapshot"` frames carry no cursor vector, so they never
prove a handoff. Consumers whose initial request matches a group with complete
retained history still join it; a consumer that starts an independent replay
of a snapshot-mode operation keeps its own upstream subscription and recovers
with a fresh query. See [live query delivery](../live-query-delivery.md) for the
wire contract.

Defaults bound a coordinator to 256 groups, 1,024 consumers per group, 16 pending
frames per consumer, 1 MiB per full frame, eight retained history frames and a
one-hour group lifetime. Native ingress bounds socket/request counts and wire
message sizes as well. Frames share immutable storage across consumer queues.
If a slow consumer cannot preserve all evidence within its queue, it receives
`LIVE_RESET_REQUIRED`; a blocked socket is closed so it must reconnect. No
latest-value replacement silently discards confirmation proof. Group deadline,
upstream loss and incomplete/invalid origin envelopes also require recovery.
An origin failure frame (an error-only live execution result) carries no evidence
and is not fanned out; the group's consumers receive `LIVE_RESET_REQUIRED`. An answer
in which a field failed has data as well: every consumer gets it with its `errors`, and
the live query goes on. It is never a snapshot or a coalesced answer to a query.

An answer above `LiveLimits::frame_bytes` is not shared. If the first answer of a
group is, the gateway gives each of its clients an upstream of its own, as it does
when it has no room for another group. If the answer grows above the limit later, the
clients receive `LIVE_RESET_REQUIRED` once, and have their own upstreams when they
subscribe again. The same happens to an answer that the Worker gateway has
[no room](worker.md#optional-coordination) for.

## Differences

A client that asked for [differences](../live-query-delivery.md#differences) shares
one upstream with those that did not: what it asked for is not part of what it
reads. The gateway asks the origin for differences whoever joins, and holds
the complete answer that they make. Per frame it sends a client

- all of the answer, if the client did not ask for differences;
- the origin's difference, if the last frame that the client was sent is the one
  before it in this shared read;
- all of the answer otherwise: its first frame, the first one after it moved here
  from a replay of its own, and one that the origin itself sent complete, as it does
  an answer with errors and the one after it.

The gateway finds no differences itself, and skips no frame: a client whose queue
is full is reset, as above, and starts with a complete frame when it subscribes
again.

A frame is written as JSON once, complete and as a difference, for all clients.
Two things in it are a client's own: the `id` of its operation, and, if it asked
for differences, the frame's number, which counts what this client was sent.
Everything else, the cursors and the cache scope among it, is the same for all who
may share the read. One changed row of 50 is 187 to 614 bytes instead of 9 to
18 KB.

If a difference does not fit the answer that the gateway holds, or says anything
besides what changed, no client sees it: the gateway opens the upstream again, which
then starts with a complete frame. When that happens twice without one that fits in
between, it asks this upstream for complete frames from then on. If its frames do not
follow each other then either, or it does not even start with a complete one, its
clients receive `LIVE_RESET_REQUIRED`.

What an upstream that was opened again says first is no news to a client that holds
it already, and is not sent.

## Quiet and lost connections

A quiet group stays open however long it is quiet. The gateway pings each client
and the origin of each shared upstream three times in `ProxyLimits::idle_timeout`
(60s), as the origin pings the gateway in its `WebsocketLimits::idle_timeout`, and
gives up a peer that left all three unanswered. So a vanished client leaves its
group, and an upstream that went silent ends like one that disconnected. Pings
are counted, not the time since a peer was heard: a process that was itself
suspended does not blame its peers for it.

What a consumer is told when its shared read ends:

| The upstream | The consumer gets | It should |
|---|---|---|
| disconnects, is reset, goes silent, closes or sends an error frame | `error` `LIVE_RESET_REQUIRED` | subscribe again |
| completes | `complete` | stop: the read is over |
| cannot be reached when the consumer subscribes | `error` `LIVE_RESET_REQUIRED` | subscribe again |
| refuses the operation | the origin's answer, then `complete` | show the refusal |

A refusal is an answer below status 500 with GraphQL `errors`. Any other, such as the
502 page of a load balancer, means that the origin cannot be reached.

The gateway opens an upstream again by itself only after a difference that does not
fit, as above, and when the credential that it was opened with expires. An upstream
that fails, or cannot be opened, ends its clients, and it is they who pause: the
replica waits 1s, doubling to at most 30s, until a frame arrives. Clients that
subscribe again together open one upstream, not one each.

Dropping a consumer releases only its lease. Last leave aborts the actual upstream
stream, socket and origin change-feed receiver, including a pending origin SQL
read. An expired credential cannot continue receiving shared frames or own other
consumers' upstream: the remaining valid consumer reconnects with its own origin
credential and the last proven resume cursor. Normal GraphQL completion drains
queued frames; unexpected transport loss requires reset. Reconnect authenticates
again. Shared outbound sockets do not hibernate for free.

These rules live once, in the sans-IO `delivery::LiveCoordinator` (and
`FlightTable` for query coalescing). Native and Worker adapters supply only
channels, tasks, timers and locks; both speak GraphQL-WS through one codec,
`graphql::ws`.

`NativeDelivery::live_counts()` reports active groups, consumers, cumulative source
attempts, resets, upstream frames, exact duplicate frames and safe handoffs. Source
attempts include credential reconnects; they are not a count of active producers.
`GraphqlEngine::live_subscriber_count()` reports live subscriptions reaching the
origin and `live_producer_count()` its producers
(one per distinct origin live read; see [live query delivery](../live-query-delivery.md#shared-execution-at-the-origin)). No credentials or subject identifiers appear in these counters.

Disable `live_sharing` and remove the live delivery resource to keep independent
subscriptions. Client resume/reset and response sealing are the same either way;
live coordination needs no migration or credential of its own.
