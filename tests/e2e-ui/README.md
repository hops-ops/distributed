# e2e-ui template

A copyable Distributed service and SvelteKit UI demonstrating one modeled
projection from aggregate transition to server read model, generated GraphQL
client, optimistic replica update, and causal confirmation.

Rust · TypeScript · CQRS / ES · SvelteKit · GraphQL `@live` · Postgres ·
SQLite · celld + NATS (optional profile) · OIDC via Zitadel

Default is **one command** (`make run`). [`../e2e-celld`](../e2e-celld) runs
this same service crate on another command host: every Todo command and
`chat.post` wait-dispatch to celld cells.
Todo commands are `command!` declarations in `todo-domain`; hosts
only `.mount` them. Chat is a small cell so `@live` still coming from GraphQL
is the demo.

## Option A — local cluster + environment GitOps

This fixture declares its own disposable kind Cluster `e2e-ui` (kube context
`kind-e2e-ui`), separate from the machine Cluster that `hops local up` manages.
CI pins hops-cli v0.57.1. It runs on whichever Docker engine `DOCKER_HOST`
(or the current docker context) names; CI uses the runner's daemon. Start
the Cluster, then the Environment, in separate terminals:

```bash
cd tests/e2e-ui
hops local gitops cluster ./.gitops/local/cluster.yaml

hops local gitops environment ./.gitops/local/environment.yaml \
  --name local --context kind-e2e-ui
```

`--context` keeps hops from falling back to the kubeconfig's current context
when `kind-e2e-ui` does not exist yet. `--name local` gives the Environment the runtime name CI uses: namespace
`local` and OIDC workspace `e2e-ui-local`. Without it the name is the
checkout directory, `e2e-ui`. Do not enable it from the catalog:
`hops local env enable` serves only the machine Cluster (next section), so
the Cluster watcher does not reconcile it; its own watcher does.

A fresh Cluster also needs live Secrets that no GitOps tree holds:
`auth/zitadel-masterkey` and `default/aws-creds` before AuthStack reconciles,
the Zitadel provider credentials, and `local/e2e-ui-oidc`, all before the
Environment. The credentials come from AuthStack's PAT:

```bash
hops local zitadel --cluster-provider kind --docker-provider docker \
  --cluster-name e2e-ui --context kind-e2e-ui --source-context kind-e2e-ui \
  --source-namespace auth --domain zitadel-zitadel.auth.svc.cluster.local \
  --port 8080 --insecure --refresh
```

The `local-gitops` job in `.github/workflows/integration-e2e-ui.yaml` is the
exact sequence.

The Cluster and Environment commands watch by default; use `--once` for CI or a single diagnostic
reconcile. The cluster tree owns Crossplane, providers, AuthStack, and the
serving PSQLCluster; the environment tree owns one coherent API+UI application
deploy and the explicit test-user deploy. Change those GitOps trees rather
than applying over the watchers with `kubectl`.

Charts: `api/.gitops/local` (API + UI lifecycle) and
`ui/.gitops/test-users`. Control plane: `.gitops/local/cluster/`.

## Hops local (machine cluster)

`.gitops/local/machine.yaml` runs the same application on the machine's one
Hops Cluster (`hops local configure`: `hops`, OrbStack) and reuses what that
Cluster already runs: its AuthStack (Zitadel at `https://auth.hops.localhost`),
the Zitadel provider, and the shared Gateway. It installs no Cluster
packages. Its setup script (`scripts/hops-machine-setup.sh`) builds the
generated assets on the host and creates the Environment's `hops-local-ca`
ConfigMap and `e2e-ui-oidc` Secret from the hops CA and AuthStack's
login-client PAT. The Zitadel Project, roles, demo users and Grants live in the
Environment's namespace; instance Features stay with the Cluster's owner.

```bash
cd tests/e2e-ui
hops local env discover .
hops local env enable e2e-ui-machine   # first enable compiles in the pod: ~10 min
```

Both documents here get the same runtime name (the checkout: `e2e-ui`, or
`<worktree>-tests-e2e-ui` under `.worktrees/`), so enable by the template name
`e2e-ui-machine`, or by the file's absolute path once several checkouts are
catalogued. The namespace is the runtime name; the UI is at
`http://ui.<namespace>.gitkb.localhost` (`ui.<namespace>.<localDomain>`),
e.g. `http://ui.e2e-ui.gitkb.localhost`: plain http, as in CI, because the
SvelteKit dev server takes its origin from its own socket. Sign-in goes
through `https://auth.hops.localhost`, so the browser must trust the hops CA
(`~/.hops/local/tls/ca.crt`). Demo logins: `e2e-alice`, `e2e-bob`, `admin`,
password `Password1!` (the machine's Zitadel already has an `alice` and a
`bob`; login names are instance-unique, so run one machine Environment at a
time). The users live in the Environment's own Zitadel organization `e2e-ui`.

Browser suite (wait for `lifecycle dev: ready` in
`kubectl --context orbstack -n <namespace> logs deploy/e2e-ui-api`):

```bash
npm ci && npx playwright install chromium
E2E_UI_ORIGIN=http://ui.<namespace>.gitkb.localhost E2E_HUMAN_ALICE=e2e-alice \
  npm run test:browser
```

Stop it with `hops local env disable e2e-ui-machine`.

## Option B — lifecycle dev on the host

```bash
cd tests/e2e-ui
make up            # once: writes e2e-ui.env
distributed dev
```

The public UI is at `http://localhost:8791`; GraphQL is at
`http://localhost:8791/graphql`. The backend hosts the application gateway and
proxies UI/auth requests to internal SvelteKit on port 5180. `PUBLIC_ORIGIN`
selects the public URL and `UI_INTERNAL_ORIGIN` selects the UI upstream. Vite
does not proxy API requests back to the gateway. Set `GATEWAY_DELIVERY=all` to
opt into bounded query snapshots, coalescing and shared live delivery; the
default `none` allocates none of those coordinators. The CLI loads `e2e-ui.env` when it exists.
Demo users are `alice`, `bob`, and `admin` with password `Password1!`.

`make run` is a convenience alias for the same zero-config command. Before
starting either process, the CLI compiles and activates one coherent application
manifest plus all three clients declared in `ui/distributed.clients.json` from
the real e2e modules, surfaces, and colocated GraphQL documents. The clients are
immutable generation outputs, so a clean checkout contains no generated client
tree. Cargo metadata locates the typed application
and runtime; the conventional `ui/` directory selects SvelteKit. No lifecycle
JSON or wrapper scripts are required. Vite still handles
Svelte/CSS HMR, while application, generated-client, required WASM, and linked
framework changes trigger one coherent generation. The browser closes command
dispatch, captures its declared JSON state and confirmed replica, waits for the
affected Rust processes to become ready, then performs one controlled reload.
Compatible state is restored; incompatible replica partitions are dropped and
refetched. A failed prepare or readiness probe keeps the prior generation live.

This fixture links `../../../js` so it covers the exact framework source in this
repository. The lifecycle resolves that package, installs its own build
dependencies, compiles stale source, verifies every declared package export,
and then installs the UI dependencies. Ordinary applications resolve the same
package from npm. When an application declares a Rust/WASM pure,
`distributed build` and `distributed dev` compile it from its declaring Cargo
package before Vite starts, with `wasm-pack`. This fixture's blob pure needs
the `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`,
once). `wasm-pack` needs nothing from you: the CLI uses the one on `PATH`, or
installs its pinned version from crates.io the first time it is needed (a
minute or two) and reuses it after that.

For [production updates](../../docs/guides/cli.md#production-client-updates),
run `make application-build test-browser-install test-production-reload`
from this directory. The test uses two sealed builds, headless Chromium,
SQLite and the suite's signed local identity. It needs no dev server or Docker.
It checks separate drafts, live lobby reconnection, a missed update, a corrupt
chunk, retry, rollback and a committed command whose response was lost.

CI runs `npm run test:lifecycle-reload` against the real `distributed dev`
process. It proves a source-only application edit, a linked framework edit, and
an incompatible command-contract edit, including one document reload per
transition, browser rejection before GraphQL dispatch, direct API rejection
while generations disagree, URL/app-state retention, compatible replica
restoration, and incompatible replica revalidation.

The same proof changes a Svelte placeholder and checks that the original
browser document stays alive. It then edits the public chat query twice while
an authenticated Todo page is open. Both transitions retain the API process.
After each transition it submits a real Todo command, checks the command receipt
and active generation, waits for the exact persisted row through GraphQL, then
reloads the page and checks its rendered data independently of browser optimism.
Todo creation is Eventual: its receipt is not a projection-completion barrier.
Because the Todos query is `@load`, not `@live`, an immediate reload can capture
pre-projection data that will not update by itself. The test therefore waits on
authoritative data, not a fixed sleep or a longer DOM timeout.

This is the **default one-process playground**. Optional celld:

```bash
cd tests/e2e-ui && make up && make up-celld-nats
cd ../e2e-celld && make run
```

`make up-celld-nats` starts celld (version pinned in `/.celld-version`) with its persistent local store, the Queue
relay, and NATS (`celld-nats-profile/`). `make test-celld-nats` only validates
an already-running profile (it runs the ignored live smoke with `--ignored`). Neither command is `make run`. GraphQL wait-dispatches
Todo create/complete and `chat.post` to cells (one SQLite shard per todo or
message). GraphQL `@live`, Eventual projectors, Blob, and identity stay in
the GraphQL process.

## The developer experience

### GraphQL islands: page, layout, and component ownership

The UI deliberately exercises all three SvelteKit ownership levels. `@load`
is not limited to `+page.graphql`:

- [`routes/todos/+page.graphql`](ui/src/routes/todos/+page.graphql) is
  page-owned SSR data.
- [`routes/chat/+layout.graphql`](ui/src/routes/chat/+layout.graphql) owns the
  `@load @live @window` lobby across `/chat` and `/chat/about`; navigation
  retains one normalized replica and live subscription. Its `limit` lives as a
  GraphQL default, so SSR and `ChatMessages.useWindow()`'s live head share the
  same canonical variables without application-level boundary constants;
  `fetchMore()` adds older keyset pages to the same ordered `rows`.
- [`routes/chat/+layout.public.graphql`](ui/src/routes/chat/+layout.public.graphql)
  is the authorization-specific anonymous copy. Surface-qualified route
  documents are still discovered as layout-owned islands.
- [`SelectedBlobGame.graphql`](ui/src/lib/components/blob/SelectedBlobGame.graphql)
  is imported through [`SelectedBlobGame.svelte`](ui/src/lib/components/blob/SelectedBlobGame.svelte).
  The compiler discovers the reusable component island, promotes it to the
  nearest static route boundary, and binds the optional `[[gameId]]` parameter.

Generated boundary plans are the shared contract for SSR, hydration,
navigation, prefetch, and component reads. The root user/public layouts and the
nested admin layout each install only their generated surface; no page owns a
hand-written GraphQL loader or variable switch.

The page code stays ordinary:

```ts
const todos = Todos.use();
const chat = ChatMessages.use();
const games = BlobGames.use();
const commands = useCommands();

await commands.todo.complete({ todo_id });
```

The Rust side declares what happened and how it changes query models:

```rust
#[event("todo.completed", version = 1, domain)]
fn record_completed(&mut self) {
    self.status = TodoStatus::Completed;
}

// 1) Mutation (event-free, GraphQL-looking syntax-only — not a public GQL field)
// src/mutations/save_todo.mutation.graphql:
//   mutation SaveTodo { upsert_todos(object: $input.todo) }
pub fn SaveTodo() -> Mutation<()> {
    mutation_file!("src/mutations/save_todo.mutation.graphql")
}
pub fn DeleteTodo() -> Mutation<()> {
    mutation_file!("src/mutations/delete_todo.mutation.graphql")
}

// 2) Projections: on { events, mutation, input } (event-first)
projection! {
    pub const TODOS: ProjectionDescriptor<EventualOnly> = {
        name: "project_todos",
        version: 1,
        model: Todos,
        // Each event carries the whole todo: the newest one stands.
        source: aggregate_snapshot,
        on {
            events: [
                TodoCreatedDomainEvent,
                TodoCompletedDomainEvent, /* … */
            ],
            mutation: SaveTodo,
            input: { todo: body },
        },
        on {
            events: [TodoPurgedDomainEvent],
            mutation: DeleteTodo,
            input: { todo_id: aggregate_id },
        },
    };
}
```

Command registration binds a **domain transition** (emit set) and lets the
framework auto-derive client cache previews from input + defaults + claims
(not a separate hand-built mapping):

```rust
.mount(todo_domain::commands::complete())
```

The compiler specializes `TODOS` into safe client operations: apply the same
mutation IR to the cache with known fields only; unknown fields use narrow
recovery or revalidation. Actual emitted occurrences—not the declaration—mint
exact obligations for the active projector binding. A no-op command therefore
emits zero occurrences, mints zero obligations, and completes as `Succeeded`.

Todo commands are `command!` declarations
(`crates/todo-domain/src/commands/complete.rs`). The macro loads the
aggregate, calls the domain method with the session principal, commits, and
returns the payload; the projector applies the mutation later (`Eventual`):

```rust
command! {
    name: "todo.complete",
    transition: domain_commands::Complete,
    aggregate: Todo,
    input: TodoCompleteInput,
    outcome: Eventual<TodoStatusPayload>,
    shard: |input| input.todo_id.clone(),
    load: required,
    roles: ["user", "admin"],
    field: "todos_complete",
    invoke: |todo, _input, principal| todo.complete(principal),
    payload: |todo, _principal| TodoStatusPayload::from_todo(&**todo),
}
```

Blob uses a **handler-owned Atomic** commit
(`crates/service/src/modules/blob.rs`): the handler materializes the
row from the same mutation the event bindings use, stages it, and seals
`Atomic`:

```rust
let repo = ctx.repo();
let mut game = repo
    .get(&input.game_id)
    .await?
    .ok_or_else(|| HandlerError::NotFound(input.game_id.clone()))?;
game.move_dir(&owner, direction).map_err(rejected)?;
let row = sealed_row(&*game)?; // SaveBlobGame().from_state(&BlobGameState::from(game))
repo.readmodel(row).publish_events().commit(game)?.atomic()
```

A hand-written handler returning `PreparedCommand<Eventual<T>>` ends with
`repo.publish_events().commit(aggregate)?.eventual(payload)` instead.

`Atomic<BlobGames>` means aggregate history, command ledger, read-model row,
and response evidence commit atomically. Its deliberately narrow eligibility
is one complete row upsert; patches, deletes, multi-row programs, and stateful
relationship work remain eventual.

### Ship contract: same IR, two response proofs (agents)

There is **one** portable mutation program (e.g. `SaveBlobGame` /
`SaveTodo`). Placement chooses *where* it runs. The **command response**
differs on purpose — do **not** collapse them into “always send a causal delta.”

| Contract | Apply site | Mutation response (ship) | Client seal |
|---|---|---|---|
| **`Eventual<T>`** + Eventual | Event handler after commit | Payload + **projection-delta** + `expects` | Auto-optimism preview; retire on obligations |
| **`Atomic<M>`** + Direct | Command handler, same tx | **Typed row `M`** + direct **`records[]`**. No eventual modeled metadata, empty `expects` | Auto-optimism when input known; **`confirmDirectProjection(row, records)`** before `await` settles |

Handler for Atomic — this *is* returning atomic read-model updates:

```rust
let row = sealed_row(&*game)?;
repo.readmodel(row).publish_events().commit(game)?.atomic()
// GraphQL returns BlobGames; extensions.records from same-tx evidence.
```

Server enforces the split: same-transaction commands **do not** persist eventual
modeled projection metadata (`routes.rs`). The typed row + records *are* the
atomic proof — not a re-encoded causal delta.

Do **not**:

- reimplement domain rules in the UI (“board-sim”) for Atomic commands;
- require a causal projection-delta on Atomic responses (client bug / wrong API);
- treat Direct as “no client program” — Direct may export preview IR for `.applies`
  (`is_preview_eligible`) without becoming Eventual;
- conflate `is_causally_eligible` (Eventual-only obligations) with preview eligibility.

## Vocabulary

- An **aggregate event** is write-side history used to replay the aggregate.
- A **domain event** is an outward fact other components may react to.
- `#[event(..., domain)]` is shorthand for the common case where the aggregate
  event name is suitable outwardly and its post-transition `DomainState` is
  the useful body.
- A **DomainState** is a versioned public post-transition DTO. It may omit
  secrets, internal counters, and replay-only details.
- A **snapshot** is a private aggregate rehydration optimization. It is not
  automatically an integration contract.
- A **read model** is query-shaped storage such as `Todos`, `ChatMessages`, or
  `BlobGames`.

When state transfer is unsuitable, use an explicit sparse domain-event DTO.
`mutation!` supports upsert, patch, delete, link, unlink, model or relationship
invalidation; projections bind events to mutation inputs.

## Portable mutations and modeled projectors

`mutation!` is the public, event-independent authoring path for read-model
writes. Portable/modeled event handlers bind domain occurrences to mutation
programs; the same IR lowers on the server and for role-safe client cache
optimism. Multi-model atomicity is expressed as multi-op mutation programs, not
a public projector ORM workspace.

Application commands use `command_transition` so the emit set comes from the
domain (`domain_commands::*`); client cache previews are auto-derived from
input, defaults, and row-policy claims. Both Eventual and Direct surfaces may
export those previews from the portable program. Eventual commands do not stage
rows in the handler (the event handler applies the mutation later). Blob stages
the mutation-derived row with `readmodel(row)…commit(game)?.atomic()` so the
GraphQL response carries the authoritative row — possible only because apply
happens in the command handler, not in a later event handler.

Query relationships are declared once on the referencing read model, without a
second projection ORM. This fixture adds `Todos.owner`, `BlobGames.owner`, and
`ChatMessages.author`, each referencing `AuthUsers`. The foreign-key side is
the single relationship declaration; `AuthUsers` does not need reverse
collections for every model that references it.

Read RBAC is attached to those same query models through
`impl AuthorizedReadModel for Todos`, `BlobGames`, and their peers.
`e2e_readmodels::read_models()` lists each model once; schema bootstrap, the
runtime GraphQL engine and generated application surfaces all read that list,
so the service crate neither recreates the grants nor repeats the models.

## Outcomes

| Outcome | Guarantee |
|---|---|
| `Succeeded<T>` | Command transaction succeeded; no projection wait is promised. |
| `Eventual<T>` | Actual emitted occurrences created durable obligations for the exact active causal projector bindings. Zero actual occurrences complete immediately as succeeded. |
| `Atomic<T>` | Eligible canonical read-model row committed in the command transaction **and returned on the response** (handler-owned apply). Client normalizes that row before the call settles. |

`Accepted` is reserved for genuine fire-and-forget transport acceptance, not
the normal GraphQL command result.

## Code index

| Path | Purpose |
|---|---|
| `crates/*-domain/` | Aggregates, replay events, and outward domain-state contracts. |
| `crates/readmodels/` | Query shapes, relationships, and model-owned read RBAC. |
| `crates/projections/` | Todo, Chat, and Blob event-to-read-model programs. |
| `crates/*-domain/src/commands/` | `command!` handlers: repository → get/create → domain operation → fluent commit. Blob's Atomic commands seal `BlobGames` rows, so they live in `crates/service/src/modules/blob.rs` and `blob-domain` does not depend on the read models. |
| `crates/service/src/application.rs` | Composition root: application name and client surfaces (declared once). |
| `crates/service/src/modules/` | One module per bounded context (`todo`, `chat`, `blob`, `identity`) mounting its typed commands and projections; `compose.rs` lists them, and the application manifest is derived from that Service. |
| `crates/service/src/host.rs` | Infrastructure: one host for SQLite and Postgres (`SqlStores`), OIDC, serving. |
| `ui/src/routes/*/+page.graphql` | Co-located SSR/live reads. |
| `ui/src/routes/*/+page.svelte` | `*.use()` and ordinary typed command calls. |
| `.distributed/lifecycle/generations/<id>/ui/src/lib/generated/` | Immutable lifecycle-owned user/admin/public clients. |

Todo and Chat mount catalog-pinned local causal executors with
`consume_projection(projections.projector(TODOS))`: the runtime applies the
shared plan without repeating its mapping — that is why the waiting client only
has `.applies` previews until obligations complete. Blob has a catalog-pinned
direct owner and no asynchronous event route or second writer: the command
handler applies the same mutation IR and returns the row. The Zitadel provider
ingestor remains an integration adapter, while its provider-event-to-`AuthUsers`
mapping also lives in `e2e-projections` and is consumed the same way.

## Application composition

e2e-ui is the reference for
[docs/application-composition.md](../../docs/application-composition.md):

- **Logical:** command mounts and projection mounts per module
  (`modules/`), one `Service` (`modules/compose.rs`), client surfaces
  (`application.rs`)
- **Runtime:** stores, locks, bus, consumer and GraphQL from one database,
  written once against `SqlStores` (`host.rs`)

Atomic commands stay collocated with their write path; Eventual projectors
may run in another process on the same crates.

## Generation and tests

```bash
distributed build
make test
make test-browser
```

`distributed build` owns manifest generation, all generated clients, Svelte
type-checking, the production UI build, and activation. Generated client trees
live only in the active immutable lifecycle generation and are not committed to
`ui/src/lib`.

### Optimism regression gates

Client optimism is proven in two layers:

1. **Offline artifacts** (`ui/tests/optimism-artifacts.test.mjs`, run via `make ui-test` /
   UI `npm test`): every demo write command must export non-empty
   `projection.preview.operations`; Atomic also needs `directProjection`.
2. **Browser optimism** (Playwright product journeys):
   - Chat (`e2e/helpers/optimism.ts`, `expectOptimisticPaint`) holds the
     mutation **before** it reaches the server and requires the UI to paint
     first: paint before the wire.
   - Blob holds the first move before `route.fetch()` (inline in
     `blob.user.spec.ts`), so the board must move before the server sees it.
   - Todo holds only the **response** (`route.fetch()` first, then a delay),
     so it proves paint before the response, not before the wire.
   
   Each journey then proves authoritative convergence and continuity.

```bash
# offline
cd ui && npm test -- tests/optimism-artifacts.test.mjs

# browser (stack up: make up && make run)
npx playwright test e2e/chat.user.spec.ts e2e/todos.user.spec.ts \
  e2e/blob.user.spec.ts --project=chromium-user
```

Browser tests need the local Postgres/Zitadel stack, UI/API processes, and a
checked-in Playwright runtime. The always-on offline path uses SQLite plus
`DevHeaders`; the root GraphQL identity and live provider suites own detailed
`OidcBearer` isolation/spoof/401 coverage.

After changing a model, command, projection, grant, or `+page.graphql`, run the
supported generator and commit its deterministic output. Never repair
generated files by hand.

## Security and deployment

Owner/author values come from `ctx.user_id()`, never free-form client input.
GraphQL row grants enforce `owner_id = claim("x-user-id")`; the admin mutation
tree is a separate generated application surface. Disable GraphiQL outside
local development.

See [PROJECTION_ROLLOUT.md](PROJECTION_ROLLOUT.md) for how to change a
projection: additive columns, breaking changes and a stopped projector.
