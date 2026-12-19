# Service telemetry

Product analytics (command outcomes, PostHog, webhooks) is a separate
opt-in feature. See the [analytics guide](analytics.md).

Enable `metrics` for Prometheus text and `otel` for spans. Install a tracing
subscriber and exporter in the application when exporting traces. With
`http` and `metrics`, framework routers expose an unauthenticated
`GET /metrics`. Restrict access at the listener or ingress. Workers can
serve the metrics router separately with `distributed::metrics::serve_http`.
Use a stable service name. The registry covers the whole process.

## HTTP

Compare `distributed_http_server_requests_total` with
`distributed_microsvc_dispatch_total` to distinguish ingress rejections from
handler failures. The HTTP series includes health, scrapes, command routes,
GraphQL, Knative and unmatched requests. A scrape sees its own completion on
the next scrape. The histogram `distributed_http_server_request_duration_seconds`
measures time until the router returns a response, excluding body streaming
and WebSocket lifetime.

Labels are service, normalized method, route template and status code.
Concrete command edges share `/{command}`. Unrecognized methods use
`_OTHER`. Server spans use the same method and route, preserve an active
local parent and otherwise accept incoming W3C trace context. No request URI,
query string, credentials or payload is recorded by the HTTP middleware.

## Direct producers

Built-in buses record `distributed_transport_publish_total` and
`distributed_transport_publish_duration_seconds` for each direct send or
publish, including validation failures. Group by transport, message kind and
outcome. For errors, `distributed_transport_publish_failures_total` distinguishes
retryable and permanent failures. These buses have no service identity, so use
the scrape target to identify the process. The `distributed.transport.publish`
producer span records the transport and operation.

`BusPublisher` and the service's outbox worker use the outbox-specific methods
on `Bus`. This keeps outbox attempts out of the direct counts. A custom bus
that wraps a built-in bus should delegate both outbox methods to the wrapped
bus's corresponding methods. Their defaults preserve the ordinary send and
publish behavior for existing implementations.

## Outbox and consumer timing

Use the histogram count to count operations. These families use existing
calls and require no broker administration or additional database reads.

| Histogram | What one observation means |
|---|---|
| `distributed_outbox_claim_duration_seconds` | One claim by explicit IDs, background batch or outbox source, including empty and failed claims. The `distributed.outbox.claim` span includes requested and returned row counts on success. |
| `distributed_outbox_publish_duration_seconds` | One actual publish attempt, before settlement. A row held behind an earlier stream failure contributes no attempt. |
| `distributed_outbox_message_age_seconds` | Time from creation to the start of each publish attempt. A creation time in the future yields no sample. |
| `distributed_transport_receive_duration_seconds` | One completed receive call. This includes broker wait inside the call and excludes the separate wait for readiness. |
| `distributed_transport_in_flight_duration_seconds` | Time the runner holds one delivery, including lane queueing, ordered retry backoff and settlement, until completion or cancellation. |

The last two outbox series and the in-flight series group attempts into
`1`, `2`, `3`, `4-10`, `11+` and `unknown` (zero). Sources without a delivery
counter report the trait default of one. Compare publish attempts with
`distributed_outbox_messages_total`, which counts settled rows. A successful
publish followed by a failed settlement can lead to redelivery. The pending
count and oldest pending age remain activity-driven gauges.

## Structured failures

Enable `failure-logs` and subscribe to the tracing target `distributed.failure`.
Each version 1 event has `schema_version`, `component`, `operation`, `category`,
`action` and `error_kind` (retryable or permanent). Service, status and attempt
are included when available. Delivery events retain consumer, subscriber and
retry backoff. For example, an outbox publish can report a retryable error
with action `release`. The action reflects the store's decision.

Dispatch logs a returned handler error once. HTTP, gRPC and Knative also log
explicit decoding failures before dispatch. Axum extractor rejections are
visible in HTTP metrics. A transport policy decision or failed settlement is
a separate operation. Filter by operation when counting failures.

These events omit error text, payloads, request metadata and message IDs.
The feature changes the failed-delivery fields described in the
[bus guide](bus-and-outbox.md). It leaves the client's response, retry policy,
dead-letter storage and other tracing targets unchanged. Existing spans,
other logs and stored dead letters can contain sensitive details.

## Private diagnostics

The `diagnostics` feature enables `http` and `failure-logs`. No endpoint is
mounted automatically. Create `microsvc::Diagnostics::new(service.clone())`
to start collecting classified failures on that service. Optionally call
`.with_outbox(store)` with its outbox store. Call `.snapshot().await` in
process or serve `.router(authorize)` on a separate private listener.
The application supplies a function that checks the headers for operator
access on **every** request. Use verified credentials. A private network alone
does not establish operator identity.

`GET /_distributed/diagnostics` returns 401 on denial. Both denial and success
use `Cache-Control: no-store`. The server reuses a snapshot for one second.
Schema version 1 reports generation time and age in milliseconds, service
inventory, compiled telemetry features, health, whether mutations are open,
and the optional pending count. A slow or failed store read sets `partial`.
A degraded projection can coexist with an open mutation gate.

Only the most recent 16 service failures are kept, newest first, with an
eviction count. The history excludes bus worker and outbox logs. The snapshot
lists at most 32 commands and 32 events, omitting names longer than 96 bytes.
Keep registration names free of secrets. No raw projection failure details,
credentials or command payloads are included.
