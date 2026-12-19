# WebSocket and SSE broadcast

`distributed::broadcast` fans events out to browser and service clients over
WebSocket and Server-Sent Events. It sits on the existing
[`Session`](../../src/microsvc/session.rs) header identity and the event
[`Bus`](bus-and-outbox.md): no second broker, no second auth stack.

Requires the `broadcast` feature (implies `http` and Axum WebSocket).

```toml
distributed = { version = "0.1", features = ["broadcast"] }
```

## Hub, channels, authorization

[`BroadcastHub`](../../src/broadcast/hub.rs) keeps one in-process broadcast
buffer per channel. [`ChannelAuthorizer`](../../src/broadcast/authorizer.rs)
receives the request [`Session`](../../src/microsvc/session.rs) and the
channel name on every subscribe.

| Name | Kind | Default rule |
|---|---|---|
| `public:…` | public | anyone, including anonymous |
| `user:{id}` | private | [`Session::user_id`](../../src/microsvc/session.rs) equals `{id}` |
| `org:{id}` | private | session claim `x-org-id` equals `{id}` |
| `private:…` | private | any authenticated session |
| `presence:…` | presence | authenticated; join/leave events |
| other | custom | denied unless a custom authorizer admits it |

Helpers: `is_authenticated`, `is_own_user_channel`, `is_own_org_channel`,
`require_authenticated`.

```rust,ignore
use std::sync::Arc;
use distributed::broadcast::{router, BroadcastHub};

let hub = Arc::new(
    BroadcastHub::builder()
        .route("todo.created", "public:todos")
        .route("todo.created", "user:{owner_id}")
        .build(),
);
let app = router(Arc::clone(&hub));
```

`{field}` templates are filled from the JSON event payload. A missing field
skips that rule. A framework domain event is decoded as a
`DomainEventOccurrence` first, so templates see the typed body rather than
the envelope. Raw integration-event JSON is still accepted. The hub keeps
the occurrence id on each delivered frame and drops a broker retry of the
same occurrence on the same channel. The SSE `id` remains a local cursor.

Each process that pushes to its own sockets needs its own bus consumer
group (the hub generates one). Run it like any other subscriber:

```rust,ignore
bus.subscribe(hub, RunOptions::default()).await?;
```

## Wire protocol

WebSocket (`GET /broadcast/ws`) is bidirectional JSON:

```json
{ "type": "subscribe", "channel": "public:news" }
{ "type": "unsubscribe", "channel": "public:news" }
{ "type": "ping" }
```

Server frames: `subscribed`, `unsubscribed`, `error`, `pong`, `event`,
`lagged`, `history_gap`. An `event` carries `channel`, `event`, `payload`,
`id`, `seq`, `timestamp`, and `occurrence_id` when the event came from the
bus. A WebSocket `subscribe` may include `last_event_id`.

SSE (`GET /broadcast/sse?channel=public:news`) is unidirectional. The
`data` line is the same event object, including `occurrence_id` when
present. The hub assigns `seq` under the history lock and each connection
takes one cut of its channel queues under that same lock, then releases
the lock before writing to the socket. Delivery follows `seq`, so
`Last-Event-ID` is a stream-wide high-water mark: every subscribed channel
replays buffered events whose sequence is after that cursor. Several
channels: `?channels=public:a,public:b`. Disconnecting the SSE response
drops the subscriptions, including presence membership.

## History expiry

Hub history is a short catch-up buffer. Sourced aggregates and authorized
read models remain the durable view. If a reconnect cursor is no longer in
retained history, the transport emits `history_gap` with that cursor. The
client then reloads its view from the authorized read models and continues
from live events. It must not treat an empty replay as proof that nothing
changed.

The hub retains at most [`DEFAULT_MAX_CHANNELS`](../../src/broadcast/hub.rs)
channels and evicts idle ones under that cap. One connection may hold
[`DEFAULT_MAX_SUBSCRIPTIONS`](../../src/broadcast/hub.rs) channels.

Identity is taken from request headers, the same trust boundary as the
microsvc HTTP transport: a proxy must strip client-supplied identity
headers and inject authenticated ones.

## Slow consumers

Each channel buffer is bounded (default 64). A receiver that falls behind
observes lag; the transports emit a `lagged` frame and continue. Publish
never waits on a slow socket, so one stalled client cannot stall the hub
or other subscribers.

## Tests

Unit tests live beside the module in `src/broadcast/tests.rs`. The HTTP
trust boundary (WebSocket round-trip, SSE, Session denial) is
`tests/services/broadcast.rs`. The playground mounts the same hub on the
application bus: `tests/e2e-ui` suite case
`todo_create_broadcasts_over_sse_and_websocket`. Room isolation and
reconnect for a Mob Pit-style notice live in
`tests/services/broadcast.rs`.
