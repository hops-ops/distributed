---
name: distributed-usage
description: Build Distributed CQRS/event-sourced Rust services where you mostly write models and handlers while the framework and distributed supply persistence, transports, manifests, and schema. Use model-first TDD to specify plain aggregate behavior with fast unit tests before implementing models and thin handlers. Use when creating, designing, testing, writing, or modifying a Distributed service or domain model.
---

# Using the Distributed framework

**The point of Distributed: you mostly just write models and handlers.**

**The model-first advantage: specify and exhaustively test plain domain models
first, then write thin handlers around proven behavior.**

Everything else — transports, persistence, manifests, schema — is
deterministic structure the framework, macros, and `distributed` supply. Your authored surface is deliberately small: aggregate models
(`#[sourced]` event methods), command/event handler bodies, and read-model
shapes. If you find yourself hand-writing routing, replay, subscription plans or
broker topology, stop — the framework almost certainly does it, and
hand-rolled copies drift.

**Composition (logical app vs runtime):** see
[docs/application-composition.md](../../../docs/application-composition.md).
Modules list command mounts and projections; one `Service` composes them;
the host is written once against `SqlStores`, so persistence, locks, bus and
GraphQL pool pair as one runtime plane, not open-coded per dialect in `main`.
Eventual projectors may live in another process; Atomic seals stay with the
command's transaction.

**Always reach for the highest-level API first.** The macros and one-call
conveniences are the recommended surface, not sugar:

- `#[sourced]` — not a hand-written `Aggregate` impl and replay match
- `#[derive(Snapshot)]` / `#[derive(ReadModel)]` — not hand-written snapshot
  payloads or table plumbing
- `routes!` + `Service::routes(..)` — not manual handler registration
- `service.with_bus(bus).run(opts)` — not direct `listen`/`subscribe`/
  `send`/`publish` wiring (drop to the facade only for finer control)

Dropping a level means re-implementing conventions the macro layer keeps
correct for you (event enums, replay, subscription plans, outbox publication
on commit). Do it deliberately, not by default.

Distributed is a CQRS + event-sourcing framework for Rust. Domain state lives in
plain structs; `#[sourced]` command methods record replayable `EventRecord`s;
read models serve queries; published messages are created deliberately through
the outbox. Infrastructure (storage, bus, locks) is pluggable behind async
traits — production swaps are one constructor line, never a handler change.

## Workflow

1. Lay a new crate out as in **Project layout** below.
2. Write failing, colocated unit tests against the aggregate command API you
   want. Exercise the plain model directly, without a handler or infrastructure.
3. Implement the model fields, event methods, validation, and guards until the
   contract tests pass. Refactor while they stay green.
4. Implement thin handlers around the proven model behavior.
5. Start in-memory (`InMemoryRepository`, `InMemoryBus`); swap constructors for
   Postgres/a broker when deploying. Handlers do not change.

## Project layout

Scaffold modules with `distributed generate` (`distributed g`):
`aggregate`, `saga`, `projection`, `route`. `--dry-run` prints the files
without writing. Then lay the crate out as:

```text
orders/
  Cargo.toml
  src/
    lib.rs          # modules + the three exported functions
    main.rs         # read the listen address, build the service, serve
    manifest.rs     # application_manifest, read_model_catalog, service_descriptor
    service.rs      # Service + Routes, and the ServiceDescriptor
    models/         # #[sourced] aggregates, command input/output types
    handlers/       # one module per command or event
    read_models/    # #[derive(ReadModel)] structs (when the service has queries)
    query/          # GraphQL roles and permissions (see distributed-graphql)
```

`Cargo.toml` tells `distributed build`, `dev`, `describe` and `schema` where to
look. Enable only the features the executable needs (`http`, one of
`sqlite`/`postgres`, `graphql`, a bus):

```toml
[package.metadata.distributed.application]
entrypoint = "application_manifest"

[package.metadata.distributed.runtime]
binary = "orders"

[dependencies]
distributed = { version = "<same version as the CLI>", features = ["http", "postgres"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["macros", "net", "rt-multi-thread"] }
```

`lib.rs` re-exports the entrypoints the CLI calls:

```rust
pub use manifest::{application_manifest, read_model_catalog, service_descriptor};
```

`service.rs` is the one place routes are wired:

```rust
pub fn build(repo: ServiceRepo) -> Arc<Service> {
    let service = Service::new()
        .named("orders")
        // Under `distributed dev`, only the active generation may write.
        .with_lifecycle(distributed::microsvc::LifecycleGate::from_env())
        .with_http_command_routes()
        .routes(
            Routes::new()
                .with_repo(AggregateRepository::<_, Order>::new(repo.clone()))
                .typed_command(handlers::order_place::command())
                .handle(handlers::order_place::handle),
        )
        .routes(distributed::routes!(
            Routes::new().with_dependencies(repo.clone()),
            event handlers::order_placed,
        ));
    Arc::new(service)
}
```

`main.rs` stays a few lines: read `BIND` (default `127.0.0.1:3000`), call
`service::build`, then `distributed::microsvc::serve(service, &addr).await`.

From an event-storming board: aggregates → `models/`, commands → one handler
module each, events and policies → event handlers, query views →
`read_models/`. Deployment is covered by the `distributed-deploy` skill.

## Model-first TDD

Treat an aggregate's public command methods as the domain API. Define and prove
that API before implementing handlers or services:

1. Write the behavior you want as a failing test.
2. Instantiate the plain model and call its command methods directly. Do not use
   a repository, bus, handler `Context`, async runtime, database, or mocks.
3. Assert the complete observable contract: returned result and resulting
   state/snapshot; decode the generated event enum for its name and payload, and
   assert the record version, sequence, and event count separately.
4. Cover every valid transition, validation failure/domain rejection, guard or
   no-op, repeated call, invariant, and boundary case. An explicit rejection or
   intentional guard/no-op must not mutate state or add a pending event.
5. Implement the smallest model behavior that makes the test pass, then
   refactor. Repeat until the model modules have 100% coverage.
6. Only then add handlers. A handler should decode input, load or create the
   aggregate, invoke an already-proven command method, then commit. Add an
   outbox message only when a fact must be published outside the aggregate.

Use the generated event enum and `TryFrom<&EventRecord>` to assert business
facts; do not couple domain tests to encoded payload bytes. `Entity::events()`
is the aggregate's complete in-memory history, while `Entity::new_events()` is
the set added since it was loaded or committed.

A `#[event(..., when = condition)]` command returns `Ok(())` when its condition
is false: this is a successful no-op, not a domain error. If the API should
reject instead, test for `Err`, unchanged state, and no new event, then validate
in a public command method before calling a private recorded event applier. An
error returned from a fallible recorded event body does not roll back the event
that was already recorded, so do not use that as the rejection boundary.

Run `cargo llvm-cov --lib --summary-only` in the bounded-context crate to check
model coverage. Coverage confirms execution; the result, state, invariant, and
event assertions above define the actual contract.

## Aggregates

An aggregate is a plain struct embedding `distributed::Entity`. `#[sourced]` on
its impl block turns `#[event("...")]` methods into recorded events and
generates the typed event enum + `Aggregate` impl.

```rust
#[derive(Clone, Serialize, DomainState)]
#[domain_state(version = 1)]
struct TodoState {
    id: String,
    task: String,
    completed: bool,
}

#[derive(Default, Snapshot)]
struct Todo {
    entity: Entity,
    task: String,
    completed: bool,
}

impl From<&Todo> for TodoState {
    fn from(todo: &Todo) -> Self {
        Self {
            id: todo.entity.id().to_string(),
            task: todo.task.clone(),
            completed: todo.completed,
        }
    }
}

#[sourced(entity, aggregate_type = "todo", domain_state = TodoState)]
impl Todo {
    #[event("todo.initialized", version = 1, domain)]
    fn initialize(&mut self, id: String, task: String) {
        self.entity.set_id(&id);
        self.task = task;
    }

    #[event("todo.completed", version = 1, when = !self.completed, domain)]
    fn complete(&mut self) {
        self.completed = true;
    }
}
```

Rules that prevent real bugs:

- **Always set an explicit `aggregate_type`** — the default is the Rust type
  name, which silently changes the durable stream identity if the type is
  renamed.
- **Event methods become fallible.** An `#[event]` method declares no return
  type and may not use `?` or `return`; the macro makes it return
  `SourcedResult`, so call it with `?`. Validate in the public method that
  calls it.
- Event names are lowercase past-tense facts (`"initialized"`, `"completed"`).
  Use `when = <expr>` for intentional idempotent/no-op transitions so they
  record nothing; use explicit validation when the API promises a rejection.
- Evolving an event's payload? Do not edit stored data — add an upcaster:
  `#[sourced(entity, aggregate_type = "todo", upcasters(("initialized", 1 => 2, V1 => V2, upcast_fn)))]`
  and mark new-format methods `#[event("initialized", version = 2)]`.

## Command handlers

Every command is typed, authorized by its declared roles, and recorded in the
command ledger under its command ID, whichever ingress delivers it:

- declare `.typed_command(typed_command::<Input, Succeeded<Payload> | Eventual<Payload> | Atomic<Model>>(...))`
  on the executable route;
- implement the handler with `CausalCommandContext` and return a
  `PreparedCommand<_>` so the framework owns commit, ledger, outbox, and
  projection atomicity;
- for a browser-facing GraphQL service, bind that exact `Service` through
  `GraphqlEngineBuilder::service` and configure public OIDC. HTTP command
  routes stay off; browser writes use only the GraphQL command proxy. Expose
  one command for an intentional non-GraphQL ingress with
  `.with_http_command(command, edge)` (the edge authenticates the request);
  call `.with_http_command_routes()` only behind a trusted proxy;
- generate the strictly typed client with `distributed client`.

Use the `distributed-graphql` skill for the complete route, consistency,
authorization, and client-generation contract.

One module per command, exporting `COMMAND`, a `command()` declaration, and an
async `handle`:

```rust
pub const COMMAND: &str = "todo.initialize";

pub fn command() -> TypedCommand<CreateTodo, Succeeded<TodoCreated>> {
    typed_command::<CreateTodo, Succeeded<TodoCreated>>(COMMAND).roles(["user"])
}

pub async fn handle(
    ctx: &CausalCommandContext<'_, Todo>,
    input: CreateTodo,
) -> Result<PreparedCommand<Succeeded<TodoCreated>>, HandlerError> {
    let mut todo = ctx.repo().create();
    todo.initialize(input.id.clone(), input.task)?;
    ctx.repo()
        .publish_events()
        .commit(todo)?
        .succeeded(TodoCreated { id: input.id })
}
```

`CreateTodo` derives `Deserialize` + `distributed::command::CommandInput`; `TodoCreated`
derives `Serialize` + `distributed::command::CommandOutput`. Register on the route
bundle and serve — the same handlers work over in-process dispatch
(`Service::dispatch_causal`), HTTP (`microsvc::serve`, feature `http`; body
`{ "commandId", "input" }`), gRPC (feature `grpc`), and the bus (the command
declares `TRANSPORT_ROLE` and the message carries an id):

```rust
let routes = Routes::new()
    .with_repo(repo.queued().aggregate::<Todo>())
    .typed_command(handlers::todo_create::command())
    .handle(handlers::todo_create::handle)
    .typed_command(handlers::todo_complete::command())
    .handle(handlers::todo_complete::handle);
let service = Service::new()
    .named("todo-api")
    .with_http_command_routes() // required for POST /{command}; GraphQL stays off by default
    .routes(routes);
service.with_bus(bus).run(RunOptions::default()).await?; // until the process ends
```

Event handlers export `EVENT`/`EVENTS`, a `guard`, and an async
`handle(ctx: &Context<'_, D>) -> Result<Value, HandlerError>`, and register
with `distributed::routes!(routes, event handlers::todo_projection)`.

## Publication is explicit (outbox)

An `EventRecord` is write-side replay history, **not** automatically a domain
event other services see. A domain-marked transition captures its separate
canonical outward occurrence. Publish that occurrence and the aggregate in one
transaction:

```rust
repo.publish_events().commit(&mut todo).await?;
```

With a bus attached (`service.with_bus(bus)`), commit publishes immediately;
without one, rows stay pending for an `OutboxDispatcher` worker. Snapshots are
private hydration caches and are never published implicitly. Use
`OutboxMessage::encode_for_entity(id, name, &payload, &entity)` for custom
payloads and automatic correlation/causation metadata propagation.

## Read models

`#[derive(ReadModel)]` declares a query-optimized relational projection:

```rust
#[derive(Clone, Debug, Serialize, Deserialize, ReadModel)]
#[table("todo_views")]
pub struct TodoView {
    #[id]
    pub id: String,
    pub task: String,
    #[jsonb]
    pub metadata: serde_json::Value,
}
```

Two update modes — pick deliberately:

- **Atomic** (same service, response must reflect the write): declare the
  command `Atomic<Model>`; its `projection!` program writes the row in the
  command's transaction. Handlers never stage raw read-model rows.
- **Eventual** (cross-service): a projector subscribes to published messages
  and commits through `ctx.read_model_store().workspace()`, which marks the
  message processed in the same transaction for idempotency.

## Choosing infrastructure

| Concern | Dev/test | Production |
|---|---|---|
| Storage | `InMemoryRepository` | `PostgresRepository::connect_and_migrate(url)` (feature `postgres`); `SqliteRepository` for single-node |
| Bus | `InMemoryBus` | `NatsBus`, `RabbitBus`, `KafkaBus`, `PostgresBus`/`SqliteBus` (same DB, no broker), `KnativeBus` |
| Locking | `InMemoryLockManager` (via `.queued()`) | `PostgresLockManager` via `.queued_with(locks)` for cross-process serialization |

Gotchas:

- Application crates depend on `distributed` only — the macros are re-exported;
  never add `distributed_macros` directly.
- Keep the shared bounded-context crate feature-light; enable `postgres`/
  `http`/`nats`/... only in executable service crates.
- `Service::named(..)` is the durable consumer group — same name for every
  replica of one deployment. `namespace(..)` scopes broker topology per
  app/environment. Names are validated: portable IDs only (`A-Za-z0-9_-`,
  `.` also allowed in namespaces, max 128 bytes).
- Generic `microsvc` command routes do **not** authenticate themselves. Protect
  intentional non-GraphQL routes at a trusted edge. Public GraphQL services
  instead wire `OidcBearer` validation; generic command POST routes stay off;
  never trust client-supplied identity headers.
- `connect_and_migrate` applies migrations; plain `connect` does not create
  tables.

## Multi-crate single-service layout (and later microservices)

Copy the **e2e-ui** fixture under `tests/e2e-ui/` (README; see `tests/e2e-ui/README.md`):

```text
crates/
  todo-domain/     # personal todos (owner-scoped)
  chat-domain/     # lobby chat (shared room)
  readmodels/      # projections + read_model_catalog
  service/         # thin command handlers + event projectors + GraphQL
  runner/          # store + bus + bind
  suite/           # HTTP/GraphQL behavioral cases
ui/                # SvelteKit: todos + chat with GraphQL subscriptions
```

Rules the fixture demonstrates:

- **Domain unit tests first** (`cargo test -p todo-domain`) — no repository
- **Owner from session**, never from untrusted create body
- **One mutation IR, two apply sites:** Eventual projectors (event handlers)
  write todos/chat; Blob stages the same IR in the command handler and seals
  `Atomic` so the response can carry the row (impossible on an event handler)
- GraphQL row filter: `owner_id = claim(x-user-id)` for role `user`
- **Typed GraphQL commands** (`Eventual` / `Atomic`) via the OIDC command
  proxy; generic direct command POST routes are disabled
- **Generated client**: `distributed client` produces the typed replica/query/command
  artifacts consumed by the SvelteKit app
- **Subscriptions**: wire `SqliteRepository::read_model_changes()` into
  `GraphqlEngineBuilder::change_stream`; clients use WebSocket `/graphql/ws`

Run the full app: `cd tests/e2e-ui && make`. Suite: `make test`.

### e2e-ui cluster-dev dogfood (agents)

Namespace = hops `--name`. Fix the live pods, not a host `make run`. After
source changes: rebuild through `distributed build`, restart, **wait until API
logs `listening` and Vite is ready**, then curl the FQDNs. Schema/pure errors usually mean
stale build, not a roles redesign. Full checklist: hops skill
`references/local-workbench.md` § Dogfood.

## Manifest entrypoint

Every service should export `read_model_catalog()` registering its read
models — `distributed describe` and `distributed schema` compile the crate and call it:

```rust
pub fn read_model_catalog() -> distributed::table::ReadModelCatalog {
    distributed::table::ReadModelCatalog::new("todos").read_model::<TodoView>()
}
```

Keep it updated when adding read models or tables; see the
`distributed-schema` skill for rendering schema artifacts from it.

## References

- Framework guide: the `distributed` crate README (https://crates.io/crates/distributed)
- Read models: `README § Read Models`; transports: `README § Event Bus / transports`;
  repositories: `README § Repositories` in the Distributed repo
- Deployment: the `distributed-deploy` skill
- Schema and manifest tooling: the `distributed-schema` skill
