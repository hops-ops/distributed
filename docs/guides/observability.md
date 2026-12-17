# Service telemetry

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
