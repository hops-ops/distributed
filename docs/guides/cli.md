# The `distributed` CLI

## Service CLI (`distributed`)

The [`distributed_cli`](../../distributed_cli/) crate ships `distributed` — tooling to build and run an
application, inspect a service's logical application artifact, and render physical
read-model schema artifacts.

The CLI exists to keep the generated and handwritten parts of a back-end service
separate. A Distributed service should usually reduce to a small custom surface:
aggregate models, command/event handlers, read models, and the occasional
handwritten integration. The framework, macros, application artifacts, and CLI generate the
repeatable wiring around that surface.

That boundary matters for AI-assisted development. AI generation is
probabilistic, so Distributed tries to make the AI-authored surface small and
make the surrounding structure deterministic. Event storming produces commands,
past-tense events, aggregates, policies, and read models. Those names map
directly onto Distributed conventions, so an AI assistant can generate or revise
a smaller target: model fields, event methods, handler bodies, and projection
shapes. Manifest discovery, client generation and schema output stay deterministic.

For an existing typed `Service`, derive the logical application from its command
inventory and the same full GraphQL `Surface` used by the runtime:

```rust,ignore
let surface = distributed::application::SurfaceSpec::from_surface("catalog", &full_surface)?;
let application = service.application("catalog", surface)?;
let manifest = application.manifest();
```

Command namespaces such as `orders.submit` supply module names; there is no
second module list to maintain. Assembly rejects commands missing from the
Surface or exposed by the Surface without a Service owner. Role-selected client
exports remain authorization views of that full contract. A complete
application manifest, including all surfaces and module inventories, is
bounded at 16 MiB (the CLI's manifest ingress budget); each opaque JSON
contract inside it is bounded at 1 MiB. A generated Surface contract uses the
complete-manifest budget rather than the opaque-value cap; its typed contents
are still checked against the collection, string and nesting limits.

An event-driven policy that emits through another aggregate can explicitly carry
the incoming command's causal identity before recording its events:

```rust,ignore
ctx.inherit_causation(&mut downstream)?;
downstream.record(observation)?;
```

This requires an incoming causation ID and does not manufacture one for external
events. NATS preserves the message's payload content type and keeps reserved
transport headers out of user metadata across delivery.

The crates and the npm package ship as one release: the CLI, the
`distributed` crate and `@hops-ops/distributed` must be the exact same version.
Once published, `cargo install distributed_cli` installs a matching
`distributed`; it cannot serve a source checkout, whose versions only match the
CLI built from that checkout. From a checkout, run the CLI with
`cargo run -p distributed_cli --bin distributed -- <cmd>`; application
checkouts such as [`tests/e2e-ui`](../../tests/e2e-ui/) wrap this as `make run`.
`distributed generate` (`distributed g`) scaffolds an aggregate, saga,
projection, route, or SvelteKit component (`--dry-run` to preview). The
component pilot validates the selected client surface and registers its query
glob in `distributed.clients.json`. `distributed skills init`
installs agent skills that describe the service layout; see `distributed-usage`,
`distributed-aggregate`, `distributed-saga`, `distributed-read-model`, and
`distributed-service`. First-party copies of the new skills also live in
`.cursor/skills/`.

```bash
cd orders
cargo test
distributed describe                  # print the ApplicationManifest as JSON
distributed schema --dialect postgres # render migration SQL from read models
```

The serialized manifest stores module declarations and selected Surface
contracts without repeating top-level `commands`, `events`, `models`, or
`projections`; the Rust `ApplicationManifest` decoder reconstructs those
inventories and validates their ownership.

Modeled projection contracts [share repeated operations and selector schemas](../compact-projection-contracts.md)
when smaller, preserving every current and retained event selector within the
same manifest budget.

For a full application, run `distributed build` or `distributed dev` from its
Cargo workspace root. The CLI discovers the typed application, runtime binary,
conventional `ui/` SvelteKit app, and `@hops-ops/distributed` dependency. A
published app must use the same exact Distributed version in Cargo, the CLI,
and npm because those artifacts ship as one release; a mismatch fails before
the build and names all three resolved versions.

A UI may instead use a local dependency such as
`"@hops-ops/distributed": "file:../../../js"`. When Rust, CLI, and JS resolve
from the same checkout, the lifecycle installs that package's build
dependencies, rebuilds stale source, verifies its exported files, and records a
receipt under the application `.distributed/` directory. `distributed dev`
keeps the linked package compiled while Vite handles application HMR. Changed
framework outputs are built in isolation and published content-by-content, so
unchanged files do not create a Vite reload storm. The framework receipt is a
declared application input, so a real framework change still activates a new
coherent generation. There is no separate JS preparation command for
application authors.

Build and dev use the same plan. The CLI exports the typed application once,
including preparation of required browser WASM. When `ui/distributed.clients.json`
is present, the client compiler uses it and `ui/distributed.config.js` to
generate client trees alongside that manifest. The two steps publish one
immutable generation. A failed client compile leaves the prior one active.
`distributed build --check` regenerates in isolation to detect drift.

The v5 Rust CLI library replaces the generic catalog, graph and executor map
with `LifecycleProjectPlan`. Use `discover_lifecycle_project` to obtain a plan
with a required `manifest` step and optional `clients` step. Each step carries
its inputs, outputs and executor. Build requests now select `incremental`
instead of naming a subset of nodes. Rebuild once with the matching CLI and JS
package before sealing an existing checkout. The plan identity has changed.

### Production client updates

Run `distributed build .` in the application root. For adapter-node the CLI
seals the final server and public files in `ui/build/distributed-program.json`.
Ship that directory intact. If packaging runs the UI build again, use
`distributed seal . --build ui/build` on the final tree. A plain Vite game
can use `distributed seal --assets dist --application my-game --contract-id "$CONTRACT_ID"`.
Supply the 64 lowercase hex digits of a SHA-256 digest covering its complete
client/server protocol. Keep gameplay content updates on the game protocol.

1. Open the sealed directory once with `openProgramHost(root, sequence)` from
   `@hops-ops/distributed/updates/server`. Use a new nonnegative integer for
   each activation, including rollback. Verify all assets and the API before
   directing traffic to a candidate.
2. Add the host's `meta` string inside the head of each document it renders.
   Use the host belonging to that document. For static Vite, stamp the HTML
   at serving time. The public asset list excludes HTML.
   Disable HTML caching, serve public assets at the origin root and retain
   previous immutable URLs. Use HTTPS or loopback for Web Crypto.
3. Route `/__distributed/program`, `/__distributed/program/assets` and
   `/__distributed/program/events` to one active host per cohort. Call
   `host.respond(request)` before the generic gateway proxy and pass through
   when it returns undefined. Disable response buffering. The native proxy
   reserves half its concurrency for ordinary traffic. Overflow tabs poll.
   With a stable update host, call
   `host.activate(candidate.release)` once the new deployment is ready.
   Replacing a single instance also works through reconnect and polling.
4. Configure the GraphQL engine builder's `client_contract` with the same
   descriptor's `contractId`. Stamped generated clients attach it on mutations.
   Other HTTP callers need the `x-distributed-contract` header. Direct engine
   and WebSocket callers set `extensions.distributedContract`. A stale request
   gets `CLIENT_UPDATE_REQUIRED`. Status reads keep their usual authorization.
   Custom async command transports must call `onWire?.('waiting')` before
   waiting and `onWire?.('sending')` immediately before sending.

The [example host](../../tests/e2e-ui/ui/src/hooks.server.ts) uses
`DISTRIBUTED_PROGRAM_SEQUENCE` and an optional `DISTRIBUTED_PROGRAM_ROOT`
(default `build`). Its [API](../../tests/e2e-ui/crates/service/src/modules/graphql.rs)
reads `DISTRIBUTED_CLIENT_CONTRACT`. Leave these unset during development.
Existing tabs need one visit to a stamped version before updates can reach them.

Generated clients use the shared lifecycle automatically. Declare only safe,
versioned JSON in `reload.state`. A standalone game can use the same hooks
from its browser entry point.

```ts
import { registerDistributedReloadState } from '@hops-ops/distributed/updates';

const unregister = registerDistributedReloadState({
  key: 'match',
  ready: () => game.atSafeRejoinPoint(),
  scopeKey: () => session.currentPartition(),
  state: [{
    key: 'lobby', fingerprint: 'v1',
    capture: () => game.selectedLobby(),
    restore: lobby => game.restoreLobby(lobby)
  }]
});
```

Return a non-secret stable partition covering the current user, tenant and
permissions. Return undefined until fresh authority exists. Unregister on
teardown. The tab checks readiness both before downloading and before
navigation. A changed contract blocks writes even while deferred. On
`distributed:update-failed`, show a retry action that calls
`distributedReloadLifecycle().retryUpdate?.()`. Listen for
`distributed:command-outcomes` to surface unresolved actions. The framework
never resends them. See the [design and limitations](../design/production-hot-code-reload.md).

### Coherent development reloads

During a running `distributed dev` session, the supervisor checks content
changes against the last active generation. It copies reusable outputs into
an isolated stage and checks their hashes before the compiler sees them.

| Edit | Work performed |
|---|---|
| Identical bytes | None |
| Stylesheet, font or media in the discovered UI trees | Vite handles the update. Explicit inputs remain watched. |
| Svelte component | Vite handles markup. The compiler checks boundary ownership across clients. Unchanged generated files keep the current document. |
| GraphQL document | Regenerate the clients that select that path and check all boundaries. Globs conservatively cover their static directory prefix. |
| Binding sidecar | Check boundaries without running the Rust client compiler. |
| Rust application or shared client configuration | Recheck the affected application and client exports. Independent Rust entrypoints can change even when the main manifest is identical. |

Each export has its own small Cargo binary. The generated harness starts from a
copy of the workspace lockfile and refreshes it when the app's lockfile changes.
It shares the application's target directory outside Cargo build scripts, so
alternating between client surfaces reuses compiled dependencies.
Production builds and checks run the full generation plan.

During development, Cargo builds the replacement API while the current API
still accepts commands. The supervisor launches a private copy of Cargo's
native executable directly. It keeps the previous copy until activation so
rollback can run even with broken source files. A failed or superseded build
leaves the serving process in place. Client-only edits keep that same copy.
The handoff uses one listening address, so connections can drop between the
old process stopping and the new process binding. Custom Cargo runners are
outside this native launch path.

Vite watches assets compiled into game WASM through Cargo's dependency
information, including files read by `include_bytes!` and `include_str!`.
The source fingerprint visits nested Cargo packages only when they belong
to the local dependency graph. Adding an unrelated app under a workspace
therefore leaves the game module current.
Game plugins generate once per watched edit and skip full reloads when only
the compiler stamp changes. Vite enables Cargo incremental compilation for
optimized game WASM in development. Set `CARGO_PROFILE_RELEASE_INCREMENTAL=false`
to opt out. The plugin respects both that environment variable and
`CARGO_INCREMENTAL`. Switching compilation modes invalidates the WASM stamp.

A change to Rust, generated clients, workers, required WASM or linked
framework code that needs the whole application follows one bounded transaction.

```mermaid
sequenceDiagram
    participant Edit as Source edit
    participant Dev as distributed dev
    participant Browser as SvelteKit browser
    participant API as API / workers

    Edit->>Dev: declared input changes
    Dev->>Dev: Stage manifest and generated clients
    opt Rust API changed
        Dev->>Dev: Compile and save replacement while old API serves
    end
    Dev-->>Browser: preparing(from, to, compatibility)
    Browser->>Browser: close command gate; capture declared state + confirmed replica
    Browser-->>Dev: bounded prepare acknowledgement
    Dev->>API: restart affected processes with pending IDs
    Dev->>Dev: readiness probes; atomically activate
    Dev-->>Browser: active generation
    Browser->>Browser: one controlled document reload
    Browser->>Browser: restore compatible partitions; revalidate the rest
```

The browser capsule is size/depth/deadline bounded. It contains only explicitly
declared JSON state, confirmed replica data, and pending command IDs—never auth
credentials or command inputs. Browser commands close before optimism and
transport, while API mutations and worker/service message dispatch fail closed
until the process generation is active. A failed prepare, process readiness
probe, or activation leaves the prior generation active and continues watching
for the next edit.

Use the event-storming board as the input:

- Aggregates become `#[sourced]` models.
- Commands become typed command handlers, one module each.
- Events and policy/projection subscriptions become event handlers.
- Query views become `#[derive(ReadModel)]` structs registered in
  `read_model_catalog()`.

The `metrics` feature adds `GET /metrics` to an HTTP service.
Bus-only and worker services can expose the same registry on a side port with
`distributed::metrics::serve_http("0.0.0.0:9100", Some("orders-worker")).await?`,
or compose `distributed::metrics::http_router_for_service("orders-worker")` into
an existing Axum app. Scrape `GET /metrics` (Prometheus text). Keep `/metrics` on
a **private** listener — unauthenticated by design.

**Label policy (closed set):** `service`, `version` (service info only),
`message_kind`, `message`, `status`, `transport`, `outcome`, `failure_class`,
`action`, histogram `le`, plus GraphQL `root_field` when applicable. Do **not** label metrics with `user_id`, `tenant_id`, free-form paths,
or raw command input (unknown commands bucket as `message=unknown`).

`describe`/`schema` compile your crate and call explicit artifact entrypoints
(override with `--entrypoint`). `describe` reads the logical
`application_manifest()` owner; `schema` reads the separate
`read_model_catalog()` owner that registers the [read models](projections-and-read-models.md#read-models) and
tables defining physical schema:

```rust,ignore
pub fn read_model_catalog() -> distributed::table::ReadModelCatalog {
    distributed::table::ReadModelCatalog::new("orders").read_model::<OrderView>()
}
```

### Apply schema in-cluster with Atlas

`distributed schema --format atlas` wraps the desired-state SQL into an `AtlasSchema`
(`db.atlasgo.io/v1alpha1`) for the [ariga atlas-operator](https://github.com/ariga/atlas-operator),
so migrations apply declaratively in-cluster. The resource is written to
**stdout** — redirect it wherever you keep schema manifests (a file, or a separate
GitOps repo); `distributed` does not choose a location for it.

```bash
distributed schema --format atlas --name orders --db-secret orders-db > orders.schema.yaml
```

Use `--db-secret`/`--db-secret-key` for a Secret reference (GitOps-friendly) or
`--db-url` for an inline dev URL; `--namespace` and `--dev-url` are optional. Full
reference: [`distributed_cli/README.md`](../../distributed_cli/README.md).
