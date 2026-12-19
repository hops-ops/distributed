# Product analytics

Enable the `analytics` feature for `distributed::analytics`. Capture is
opt-in: a service records nothing until you start an
[`AnalyticsClient`](../../src/analytics/client.rs) and attach it with
`Service::with_analytics`. Domain crates that compile to wasm32 keep the
default feature set and do not link this module.

## What is recorded

Each typed command that reaches `Service::dispatch_causal` becomes one
event. HTTP command routes, GraphQL, gRPC, the bus and in-process callers
share that path, so attaching the client is enough.

| Field | Source |
|---|---|
| `event_name` | `command.<command>`, for example `command.todo.create` |
| `distinct_id` | `Session` user id (`x-user-id`), else `"anonymous"` |
| `group_id` / `org_id` | Session org claim (`x-org-id`, `org_id`, …) when present |
| `timestamp` | Capture time, RFC 3339 UTC |
| `properties.aggregate_type` | First segment of the command name |
| `properties.aggregate_id` | Input `id`, `aggregate_id` or `{aggregate}_id` |
| `properties.outcome` | `"ok"` or `"error"` |
| `properties.error_kind` | Stable dispatch code on error |
| `properties.latency_ms` | Dispatch duration |
| `properties.correlation_id` | Session / metadata correlation id when present |
| `source` | `command` or `domain_event` |

Command input is **not** copied by default. Set `capture_payload` to include
a redacted `properties.payload`. Custom fields are copied only when listed
in `custom_property_allowlist`. Names that collide with the framework
schema (`outcome`, `command_id`, `latency_ms`, `source`, …) are skipped so
payload fields cannot overwrite those values.

## Redaction and filters

Built-in redaction replaces values whose keys match (case-insensitive, or
contain) `password`, `token`, `secret`, `api_key`, `authorization`, `email`,
`ssn` and `credit_card`. Extend `AnalyticsConfig::redact_keys` for
deployment-specific names.

`include_commands` / `exclude_commands` and `include_events` /
`exclude_events` skip noisy or internal names. A trailing `*` is a prefix
match. Exclude wins over include.

## Attach to a service

```rust,ignore
use std::sync::Arc;
use distributed::analytics::{AnalyticsClient, AnalyticsConfig, InMemoryAnalyticsSink};
use distributed::microsvc::Service;

let sink = Arc::new(InMemoryAnalyticsSink::new());
let client = AnalyticsClient::start(AnalyticsConfig::default(), sink);
let service = Service::new()
    .named("todos")
    .with_analytics(client)
    .routes(routes);
```

Use `PostHogSink::new(host, project_api_key)` or
`WebhookAnalyticsSink::new(url).with_bearer(token)` in production.

## Domain events

`AnalyticsBusForwarder` is a `MessageRouter`. Brokers subscribe by concrete
event name, so pass one mapping per event (for example
`service.event_names()`). An empty mapping list is rejected: RabbitMQ and
the other transports skip subscribe when the plan lists no events. Prefix
filters such as `todo.*` belong on `AnalyticsConfig::include_events`; they
narrow the mapping list at subscribe time.

```rust,ignore
use distributed::analytics::{AnalyticsBusForwarder, EventMapping};
use distributed::bus::RunOptions;

let forwarder = AnalyticsBusForwarder::new(
    client.clone(),
    vec![EventMapping::new("todo.created").properties(["title"])],
);
bus.subscribe(std::sync::Arc::new(forwarder), RunOptions::default()).await?;
```

The forwarder decodes a canonical `DomainEventOccurrence` when the bus
payload is one: it maps and redacts the decoded body, and records the
occurrence id as `idempotency_key`. A payload that looks like an occurrence
but fails validation is dropped. Any other JSON is treated as a raw
integration event. Mapped payload fields are copied after redaction. When
`custom_property_allowlist` is set, a mapped key is copied only if it is
also on that allowlist. A mapping with no requested properties copies the
allowlist, or no custom fields when the allowlist is unset. Command capture
sets `replayed` when the ledger returns an earlier receipt, and uses the
command id as `idempotency_key`. PostHog batches copy that key to
`$insert_id`.

Forwarder dispatch always succeeds. A full analytics queue drops the
analytics copy; the bus delivery is still acknowledged.

`tests/e2e-ui` attaches this capture on the application host with an
in-process sink and `custom_property_allowlist = ["status"]`. The suite
covers an authenticated create, a repeated command id, a denied complete,
and a redelivered `todo.created` occurrence. Only `status` is copied as a
custom property; `title` stays off the sink. A failed sink still leaves the
command, the projection, and a later read successful.

Mob Pit attaches the same capture on the native Crawler cell host and
forwards `crawler.mob_killed` from the projection bus. The allowlist is
`xp` and `kills`; the crawler `name` stays off the sink. A failed sink or a
full queue still leaves `record_kill`, the projection, and a reopened read
successful. celld wasm cells do not link the `analytics` feature.

## Never blocks a command

The client owns a bounded queue (`max_queue_size`, default 10_000) and a
background batcher (`batch_size`, `flush_interval`). `record` uses
`try_send`. A full queue or a stopped worker increments
`AnalyticsClient::dropped` and logs a warning on target
`distributed.analytics`. A sink error increments `failed` and drops that
batch. Command results are unchanged.

Call `flush` in tests after dispatch. Dropping the last `AnalyticsClient`
handle closes the queue; the worker flushes the last partial batch and
exits. Call `shutdown` when you need to wait for that flush.
