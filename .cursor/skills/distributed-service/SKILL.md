---
name: distributed-service
description: Wire Routes::for_aggregate, command guards, Session auth, ServiceStores, and integration tests. Use when mounting commands, composing a Service, or testing a Distributed service.
---

# Services

Scaffold the route module after the aggregate (and projection) exist:

```bash
distributed generate aggregate Order
distributed generate projection Order
distributed generate route Order
distributed g route Order --dry-run
```

```rust
pub fn projections() -> LocalProjectionMounts {
    LocalProjectionMounts::builder("order", "domain-events")
        .eventual(ORDERS)
        .build()
        .expect("order projection catalog")
}

pub fn routes<St: ServiceStores>(
    stores: &St,
    projections: &LocalProjectionMounts,
) -> Routes<AggregateDependencies<St, Order>> {
    Routes::for_aggregate(stores)
        .mount(Create)
        .consume_projection(projections.projector(ORDERS))
}
```

`Routes::for_aggregate` loads and commits the aggregate through the locked
event store and gives handlers the read-model store. Product modules start
there (`examples/quickstart`, `tests/e2e-ui/crates/service/src/modules/todo.rs`).

Compose one `Service`:

```rust
Service::new()
    .named("orders")
    .routes(routes(stores))
```

`named` is the durable consumer group. Same name on every replica of one
deployment.

## Commands and guards

Prefer `#[command]` on the aggregate method (or `command!` in the domain
crate). The generated mount (`Create` for `order.create`) is what
`routes.mount` takes.

- `#[principal]` is filled from the verified session, never from the input.
- `roles = ["user"]` and `guard = guards::authenticated` refuse the command
  before the aggregate is loaded.
- `load = create` / `required` / `or_create` selects how the handler checks
  out the stream.

## Session

A `Session` is a claim map the transport hands the handler. `x-user-id` and
`x-roles` are conventions (`Session::user_id`, `Session::roles`). **The
framework does not authenticate.** Deploy behind a trusted proxy that strips
client identity headers and injects verified claims. Public GraphQL uses
`IdentityConfig::OidcBearer`. `IdentityConfig::dev_headers()` and
`Service::with_http_command_routes()` are local-only.

Transport-delivered commands carry role `transport` and user
`system:transport`. A command opts in by declaring that role.

## celld

The same `Routes` run on celld cells: one aggregate stream per cell, Queue
delivery, cell alarms for schedules. Projection programs that use
`source: aggregate_snapshot` tolerate the Queue's unordered retries.

## Tests

- Domain: unit tests on the plain aggregate (`distributed-aggregate`).
- Service: SQLite memory stores, `InMemoryBus`, `Service::run(RunOptions::until_idle())`,
  then load the read-model row. See the quickstart tests.
- Do not mock the repository in domain tests.
