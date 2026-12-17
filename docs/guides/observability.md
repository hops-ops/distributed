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
