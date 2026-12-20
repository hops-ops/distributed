---
name: distributed-read-model
description: Build #[derive(ReadModel)] projections, ReadModelWritePlanBuilder write plans, projection! programs, and GraphQL/HTTP queries. Use when adding a query view, projector, or read-model write.
---

# Read models and projections

Scaffold a starter:

```bash
distributed generate projection Order
distributed g projection Order --dry-run
```

Queries hit SQL-shaped read models. Commands never write those tables.
See `examples/quickstart` and `tests/e2e-ui/crates/readmodels`.

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["todo_id"])]
pub struct Todos {
    #[readmodel(id)]
    pub todo_id: String,
    pub owner_id: String,
    pub title: String,
}
```

Register every model in `read_model_catalog()` so `distributed describe` and
`distributed schema` see it.

## Writes

Hand-staged plans use `ReadModelWritePlanBuilder`:

```rust
let mut plan = ReadModelWritePlanBuilder::new();
plan.upsert(&row)?;
plan.into_write_plan()?;
// projector: plan.commit(&store).await
```

`distributed generate projection` emits the modeled path:
`distributed::projection!` with `source: aggregate_snapshot`. Every generated
event carries the whole aggregate, so the newest event stands and an older one
arriving late changes nothing (unordered buses, celld Queue retries).
`distributed generate route` mounts it with `LocalProjectionMounts` and
`routes.consume_projection(...)`.

`ReadModelWritePlanBuilder` is for hand-staged writes. A naked upsert is not a
substitute for the snapshot fence: applying the same body twice is not enough
when an older event can arrive after a newer one.

## Queries

Enable `graphql` (plus `sqlite` or `postgres`). Attach row/column permissions
on the model (`AuthorizedReadModel` / `ModelPermissions`): a `user` sees
`col("owner_id").eq(claim("x-user-id"))`; `admin` sees all columns. HTTP
`POST /graphql` reads the same tables. Live queries use the change stream.

See the `distributed-graphql` skill for roles, OIDC, and generated clients.
