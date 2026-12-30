# distributed_cli (`distributed`)

Service tooling for [Distributed](https://crates.io/crates/distributed): a `distributed`
binary — and a library — that builds and runs applications, inspects a service's
logical ApplicationManifest, and renders physical read-model schema artifacts
(SQL or an Atlas Operator resource).

The CLI, the `distributed` crate and the `@hops-ops/distributed` npm package
release together, and an application must use one version of all three.
From a checkout of this repository, run the CLI through Cargo:

```bash
cargo run -p distributed_cli --bin distributed -- <command>
```

Once a matching release is published, `cargo install distributed_cli
--version <x.y.z>` installs the `distributed` binary.

## `distributed package inspect [directory]`

Read a domain's `distributed.toml` and print its native member names, version,
exports and GraphQL operations as JSON. The directory defaults to the current
directory. Inspection does not invoke a package manager, install dependencies,
run hooks or change the host.

```toml
schema_version = 1
name = "notifications"

[rust]
path = "backend"

[client]
path = "web"
exports = [".", "./components", "./styles.css", "./graphql/*.graphql"]

[operations]
MyNotifications = "graphql/MyNotifications.graphql"
```

For a Rust-only domain omit `[client]` and `[operations]`. The crate's
`package.version` can be explicit or inherited from a workspace inside the
domain. The client must have the same version and declare each selected
subpath in its npm export map. Inspection checks the map even before compiled
outputs exist. Each operation names one file containing a single matching
named operation. Paths are relative to the domain root, with no parent
traversal or symlinks. Export targets are relative to the client directory.

### Domain command documents

The `[commands]` table in `distributed.toml` maps a named mutation in
`[operations]` to the typed service command that generates it. A query must
have no such binding. A mutation requires one. The host mounts and authorizes
the service command explicitly. Selecting a command document asserts that the authorized host manifest already contains that exact operation. The compiler generates the binding from the host manifest.

## Building trusted domains offline

Use the native package commands on a trusted checkout with a prepared Cargo
source, a locked workspace and the declared JS tools available to the staging
directory. These commands run the package's build code. Use `package inspect`
for read-only validation of untrusted metadata. Pass `--verbose` to build,
check, test, pack or preview to see native tool stderr. Treat that output
as private because build scripts can print credentials or payloads.

```sh
distributed package build ./notifications --out ./built
distributed package check ./notifications
distributed package pack ./notifications --out ./release
distributed package verify ./release --expect "$INVENTORY_DIGEST"
```

For a package with operations add its reference manifest example to
`distributed.toml`. The example must be runnable with the `graphql` feature.

```toml
[reference]
example = "notifications_manifest"
surface = "notifications"
role = "user"
```

Build stages the native members and writes the client distribution and
reference compiler output to a fresh directory. Check runs Rust tests and the
reference compilation without promoting output. Pack writes only the native
archives and `inventory.json` once all checks pass. The inventory records a
content-based source revision, native requirements, archive digests and file
digests. Capture its printed SHA-256 digest separately for later verification.
Repeating a pack with identical inputs verifies the existing release. Use a
new directory for changed inputs. No command publishes or installs packages.

For a paired package, prepare the JS member's dependencies and the matching
`@hops-ops/distributed-domain-sdk` before building. The CLI resolves native
tools from the JS member, independently of the output directory. Rust-only
packages skip this step.

## Testing and previewing a package

Use `distributed package test .` from a trusted package checkout after
installing its declared prerequisites. It runs Rust and npm tests, compiles
the reference operations, runs the npm member's `test:preview` script if
present, then packs and verifies local archives. Add `--quick` to run those
checks in place with the existing build cache and skip archive production.

Run `distributed package preview .` for packages with an npm member and
the domain SDK and esbuild installed. It serves authored component stories
or the package's GraphQL contract at a local URL. Rust-only packages expose
their manifest through `distributed package inspect .`.

`distributed package workbench` opens the Storybook-style shell for the
same preview. From this repository, with no path, it loads
`examples/domain-inbox`. The sample host seeds fixture data, executes
commands, and can switch to the live `inbox-preview` runtime.

## `distributed add <directory>`

Preview a local dependency from the host root. Use `--host` to point at a
different host and `--ui` to choose its UI directory. The default selection
adds only the Rust member. No client files are required for that selection.

```sh
distributed add ../notifications --dry-run
distributed add ../notifications --ui web --operation MyNotifications --dry-run
distributed add ../notifications --ui web --client-only --views --dry-run
```

Repeat the chosen command with `--apply` in place of `--dry-run`. Pass
`--expect <digest>` with `--apply` to require the exact reviewed edit plan.
Existing conflicting dependencies or operations stop the edit. Reapplying a
matching dependency leaves its manifest untouched. Concurrent `add --apply`
runs lock the directories being edited through rollback. Changes by editors
that ignore these advisory locks are detected on a best-effort basis.

After applying a local client dependency, run `npm install --install-links`
in the selected UI before generating its client. This npm option installs
a copy of the package inside `node_modules`. Build the package's public
files first and rerun the install when those files change.

If the UI also uses linked dependencies, pass `--client-archive <package.tgz>`
to `distributed add` and use the UI's normal npm install. The CLI checks
the archive's manifest and documents against the selected package and
writes a direct tarball dependency.

- Repeat `--operation` to select documents. The client package must export
  them under `./graphql/`. The command adds a local npm file dependency
  and only the selected installed document paths to an existing
  `distributed.clients.json` module. Choose the module with `--client`
  (default `$distributed`).
- Use `--views` for the client with its `./components` export. Combine with
  `--client-only` to use an existing backend.
- Native installation, building the domain, updating lockfiles and compiling
  the host client are separate steps. The host still owns typed service
  mounts, permissions, session variables, command bindings and menu placement.

## `distributed build` — one coherent application generation

```bash
cd my-application
distributed build

# Equivalent from another directory:
distributed build path/to/my-application
```

Application authors write Rust crates and, optionally, a conventional `ui/`
SvelteKit project. They do not write a lifecycle catalog, executor list, or
process-supervisor JSON.

The CLI asks Cargo for the workspace model, locates the crate that exports the
typed `ApplicationManifest`, locates the runtime binary, and detects
`ui/package.json`. A single-crate service names the two Rust targets in Cargo
package metadata (`[package.metadata.distributed.application]` and `.runtime`). Existing workspaces with one conventional `*-service` library
and one runtime binary need no metadata at all.

The typed application export is the semantic boundary. It is composed from the
authored crates and preserves the framework's separation of responsibility:

- domain code contributes command APIs and their RBAC;
- read models contribute query/subscription GraphQL surfaces and their RBAC;
- projections map domain events to read-model mutations used by the server and
  browser optimism;
- Rust/WASM pure functions cover optimistic transitions that cannot be
  predicted from command inputs alone; once declared, they are required build
  artifacts compiled by `distributed build` and `distributed dev` before Vite
  with `wasm-pack` and the `wasm32-unknown-unknown` target. The CLI uses the
  `wasm-pack` on `PATH` when there is one; otherwise it installs its pinned
  version from crates.io (`cargo install --locked`) into
  `$XDG_CACHE_HOME/distributed/tools` (default `~/.cache`) the first time a
  pure is built, which takes a minute or two, and reuses it after that. The
  build log names the one it used;
- SvelteKit `+page.graphql` documents add page-level `@load` loaders and `@live`
  subscriptions, generated against the read-model query surface and hydrated
  into the browser replica.

`distributed build` compiles the Rust runtime, then builds the typed application
manifest and every client declared by `ui/distributed.clients.json` as one
dependency-ordered lifecycle generation. The generated clients and SvelteKit
boundary plans live in that immutable generation rather than being published
into the source tree. Vite builds against the candidate client tree, and the CLI
only activates it after the UI build succeeds. An invalid manifest, GraphQL
document, boundary binding, or UI build therefore leaves the prior generation
active.
Lifecycle receipts, the application manifest, and generated client trees are
tool-owned state under `.distributed/lifecycle/`.
During `distributed dev`, each process launch has a supervisor-owned identity.
Client-only generations can retain an unchanged API process: the active cohort
explicitly admits that instance, and its GraphQL responses advertise the current
generation. Preparing, replaced and retired instances cannot dispatch mutations.
Rollback launches receive new identities; schema compatibility alone never
authorizes an old process. Upgrade the CLI and runtime together and restart dev
after an upgrade so every member receives the matching lifecycle contract.
Rust binaries remain in Cargo's target directory and SvelteKit output remains
in its adapter-selected output directory.

The discovered lifecycle also carries the absolute executable that initiated the
CLI through its trusted compiler and UI child processes. Generated client
commands therefore use that exact binary even when another `distributed`
executable appears earlier on `PATH`, regardless of a project-local command
override. Standalone Vite integrations retain their documented command setting
and fallback behavior.

Use `--output json` for a machine-readable lifecycle report.

## `distributed dev` — coherent local supervision

```bash
cd my-application
distributed dev
```

`distributed dev` generates the manifest and clients, compiles the native API,
and starts the API and UI dev server. It prints their URLs after both pass
readiness. Vite handles Svelte and CSS edits. GraphQL and binding edits keep
the Rust process running.

On a Rust edit, the current API keeps serving throughout compilation. A failed
build leaves it running. Once the replacement is ready to launch, the browser
saves state and the supervisor switches executables on the same port. Allow
for a brief disconnect while the listener changes hands. If readiness or
activation fails, the supervisor restarts the saved executable. The browser
switches `$distributed` imports only after activation. Ctrl-C stops the
supervised processes and their descendants.

Shell environment variables win. The CLI then loads `<project-name>.env` and
`.env` when present, without displaying their values. `BIND` selects the API
address; `UI_HOST` and `UI_PORT` select the UI URL. Infrastructure setup is
still project-specific—for example, the e2e UI's `make up` creates its local
Zitadel/Postgres environment—but starting the application no longer needs a
lifecycle shell script.

### The UI and the addresses, in workspace metadata

A SvelteKit project in `ui/` that uses npm needs no configuration. Anything
else about the UI, and the addresses `dev` uses, is declared in the Cargo
workspace's metadata; there is no other configuration file. Every key is
optional, and an unknown key is an error:

```toml
[workspace.metadata.distributed.runtime]
bind = "127.0.0.1:8791"            # API address; `BIND` overrides it

[workspace.metadata.distributed.ui]
path = "ui"                        # the UI directory, relative to the workspace
package_manager = "npm"            # the program every command below is given to
install = ["ci"]                   # default: `ci` beside package-lock.json, else `install`
check = ["run", "check", "--if-present"]   # `distributed build`; [] skips the step
build = ["run", "build"]
dev = ["run", "dev", "--", "--host", "{host}", "--port", "{port}"]
host = "localhost"                 # `UI_HOST` overrides it
port = 5180                        # `UI_PORT` overrides it

# Environment of the UI dev server, beyond what the CLI itself provides
# (`DISTRIBUTED_API_ORIGIN`). `{api_url}` and `{ui_url}` are this session's
# URLs. A value without a placeholder is the project's development default:
# the shell or an `.env` file overrides it.
[workspace.metadata.distributed.ui.env]
AUTH_URL = "{ui_url}"
```

The CLI names no application variable and holds no secret: a project that needs
a local-only secret for its dev server declares it here, as `tests/e2e-ui` does.

The lifecycle CLI contract has black-box Bats coverage. It builds and starts a
generated Rust application plus conventional SvelteKit project with no lifecycle
configuration, and drives a small Cargo project
(`tests/fixtures/lifecycle-project`) through atomic activation, drift checks,
selective restarts, readiness, cancellation, and descendant cleanup:

```bash
# Requires Bats; CI installs the pinned version used by the project.
make test-cli-lifecycle
```

## `distributed skills init` — extract agent skills into a project

```bash
distributed skills init                    # writes ./.distributed/skills/ and wires harnesses
distributed skills list                    # names + descriptions of the embedded skills
```

Materializes the **agent skills** embedded in the binary — markdown guidance
for coding agents on using Distributed (`distributed-usage`, `distributed-deploy`,
`distributed-schema`) — into `.distributed/skills/<name>/SKILL.md` (override
the container with `--path <dir>`, which yields `<dir>/skills/...`). No network
and no repo checkout: the binary carries the guidance that matches its
own version.

`--agents <list>` wires the skills for native discovery by agent harnesses.
The canonical files live under the container; each harness location gets a
**per-skill symlink** to the canonical folder (a real copy on platforms
without reliable symlinks), anchored at the container's parent directory —
one on-disk copy, and your own skills coexist next to the links:

| value | effect |
|------|--------|
| `auto` (default) | wire every harness with evidence in the project root (`.claude/` → claude; `AGENTS.md`/`.agents/`/`.gemini/`/`.pi/` → agents); a fresh project wires both |
| `claude` | link each skill at `.claude/skills/<name>` (Claude Code) |
| `codex`, `grok`, `openai`, `gemini`, `pi`, `agents` | link each skill at `.agents/skills/<name>` (Codex, Grok Build, Gemini CLI, Pi) and maintain a sentinel-delimited managed block in `AGENTS.md` (created if absent); user content outside the sentinels is preserved |
| `none` | canonical `.distributed/skills/` files only |

Re-runs are safe and idempotent — per file: absent → `created`, identical →
`unchanged`, locally edited → skipped with a warning (`--force` to overwrite,
printed as `updated`). A harness path that is not a link to the canonical
folder (a stale link, or a directory from an older copy-based layout) is
likewise skipped unless `--force` replaces it. Files you add under the skills
directories are never touched. After a CLI upgrade, re-run with `--force` to
refresh existing skill files to the binary's embedded content; without
`--force`, differing files are treated as local edits and skipped.

## The artifact entrypoints

`describe` compiles your service crate and calls the explicit logical
application-manifest entrypoint — by default `<crate>::application_manifest`.
`schema` calls the separate physical read-model catalog entrypoint — by default
`<crate>::read_model_catalog`. Keep those owners separate:

```rust
use distributed::read_model::ReadModel;
use distributed::table::ReadModelCatalog;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("orders")]
pub struct OrderView {
    #[id("order_id")]
    pub order_id: String,
    pub status: String,
}

pub fn read_model_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new("orders").read_model::<OrderView>()
}
```

Point at a different function with `--entrypoint <path>`. Application-manifest
exports compile with the dependencies already resolved by the target crate.
Schema generation also invokes framework schema helpers directly, so those
commands need the local `distributed` crate to be resolvable — found
automatically from the workspace, or pass `--distributed-path` / set
`DISTRIBUTED_PATH`.

## `distributed client-manifest` — authorized client surface

```bash
distributed client-manifest > target/distributed-client.json
```

Compiles the service's `distributed_client_surface` export into the versioned,
role/application-selected manifest used by the operation compiler. The export
already contains one concrete role or named application surface; it is not an
admin catalog that downstream tools filter themselves.

The client-manifest harness uses the framework type already resolved by the
target service. A published service therefore does not need a local
`distributed` checkout or `--distributed-path` for client generation.

## `distributed client` — typed query, live, and command artifacts

```bash
distributed client \
  --manifest target/distributed-client.json \
  --role user \
  --documents 'src/**/*.graphql' \
  --out src/generated/distributed

# CI: parse, validate, and compare without writing
distributed client \
  --manifest target/distributed-client.json \
  --role user \
  --documents 'src/**/*.graphql' \
  --out src/generated/distributed \
  --check
```

The requested `--role` or `--surface` must exactly match the manifest's
authorized identity. Generation validates the GraphQL documents, injects only
authorized wire-only identity metadata, derives an exact live companion for
`@live`, and emits framework-neutral TypeScript replica artifacts alongside the
manifest-owned command and protocol operations. Operation IDs hash the exact
full document sent over GraphQL; they do not imply an APQ/persisted-operation
registry.

Each operation artifact also contains the closed variable/input codec compiled
from that selected surface. The runtime applies GraphQL singleton-list coercion,
canonical scalar encoding, unknown-field rejection, and deterministic deep
freezing before variables can identify a cache entry or reach the network.
Manifest v7 and variable codec v2 carry the selected service's exact
`max_depth`, `max_bool_width`, and `max_in_list` contract, and its `max_rows`
budget ([query cost](../docs/graphql-query-cost.md)): an operation whose
literal or default page sizes already exceed it fails to compile. Static literal and
mixed-variable filters are rejected during generation when their known shape
exceeds those limits; runtime variables carry per-use `filterBaseDepth` and
`maxItems` constraints. Reused variables receive the most restrictive
intersection across every root, relationship selection, and aggregate use.
The current query surface supports complete and offset-window roots; cursor
artifacts are not certified and therefore fail closed to revalidation.

`@load` and `@live` compile into framework-neutral island metadata. Rendering
adapters own placement: the SvelteKit adapter discovers route documents and
sibling component documents, promotes them to page/layout boundaries, and
supports typed explicit boundary registration when static discovery cannot
prove ownership. Unsupported or unprovable selections fail at build time with
their source location; the compiler does not emit a partial normalization plan
or an adapter-specific route registry.

## `distributed game-manifest` / `game-client` / `game-wasm` — typed game clients

For [`distributed_game`](../distributed_game/README.md#generated-clients)
zones. The zone's authoring derives (`#[derive(Replicated)]`,
`#[derive(GameInput)]`, `#[derive(GameEvent)]`, `#[predict]`,
`#[game_pure]`) describe a versioned `GameSurface` (schema v3): kinds with
fields, wire types, priorities and client correction defaults, the input
layout with its sanitize rules, events and the records they mention, the
zone's client-predicted step, pure functions compiled to WebAssembly,
constants and standalone record codecs. It is deliberately separate from
the GraphQL client manifest above.

```bash
# Build and run the crate's surface export through the manifest harness
# (default entrypoint `<crate>::game_surface`).
distributed game-manifest --manifest-path game/Cargo.toml \
  --entrypoint my_game::arena::game_surface --out target/arena.surface.json

# Generate TypeScript (imports only `@hops-ops/distributed/game`).
distributed game-client --manifest target/arena.surface.json --out web/src/generated/arena

# CI: compare without writing (also catches surface drift via surface.json)
distributed game-client --manifest target/arena.surface.json --out web/src/generated/arena --check

# Compile the zone's `#[predict]` step and `#[game_pure]` functions to
# web/src/generated/arena/wasm/arena.wasm
# (skipped when the stamp says the sources are unchanged; --check verifies only).
distributed game-wasm --manifest target/arena.surface.json --manifest-path game/Cargo.toml \
  --out web/src/generated/arena
```

`game-manifest` accepts the same `--path` / `--manifest-path` /
`--package` / `--features` / `--no-default-features` options as `describe`
and validates the JSON it prints (or writes with `--out`). `game-client`
owns its `--out` directory: it writes `schema.ts` (kind ids, typed field
interfaces and accessors, wire types, correction defaults), `input.ts`
(input interface, bit maps, encoder/decoder/sanitize), `events.ts` (record
and event types, codecs, `onEvent`), `client.ts` (`create<Name>Client`, a
`GameClient` with the encoder and corrections wired in and typed `on`),
`index.ts` and `surface.json`, removes stale files it generated earlier,
and refuses to delete files it did not. Output is deterministic.
`--import-extension ts|js|none` picks the specifier style between the
generated files (default `ts`, for Vite and Node type stripping). A surface
with a predicted step also gets `predict.ts` (state and context layouts,
`PREDICT_WASM_URL`, `create<Name>Prediction`), and `create<Name>Client`
predicts with the compiled step by default. Pure functions add `pures.ts`
(`create<Name>Pures`, one typed synchronous wrapper per function over the
same module), constants add `constants.ts` (typed literals; floats are the
exact binary32 values, and each value is validated against its type), and
record codecs add `encode<Record>` / `decode<Record>` to `events.ts`.

`game-wasm` builds the Cargo package the surface names as the declarer of
its step and pure functions (one package per surface; `cargo rustc
--release --target wasm32-unknown-unknown --crate-type cdylib`; install the
target with `rustup target add wasm32-unknown-unknown`), checks the module
is self-contained (no imports) and exports the ABI (`memory`,
`dg_predict_abi`, `dg_predict_buffer`, `dg_predict_<step>`, every
`dg_pure_<fn>`), and writes `<out>/wasm/<surface>.wasm` plus a stamp (the
source fingerprint of the package and its local dependencies — the same
one browser WASM pures use — the `rustc` identity, the required exports
and the module hash). A surface with neither a step nor pure functions is
an error. The module is a build output:
keep `wasm/` out of version control and run `game-wasm` before bundling.
Unlike browser WASM pures it needs no wasm-pack, wasm-bindgen glue or JSON
bridge; the SDK instantiates the module directly over a binary ABI.

## `distributed describe` — manifest as JSON

```bash
distributed describe                       # current directory
distributed describe --manifest-path path/to/Cargo.toml --package orders-service
```

Prints the versioned manifest envelope (schemas, services, transports) as JSON —
a stable contract for other tooling.

## `distributed schema` — schema artifacts

Renders the **desired-state** schema for the manifest's read models and
operational tables. Output goes to stdout by default (or `--out <file>`).

### SQL (default)

```bash
distributed schema --dialect postgres      # or --dialect sqlite
```

### Atlas Operator resource (`--format atlas`)

Wraps the desired-state SQL into an `AtlasSchema` (`db.atlasgo.io/v1alpha1`) for
the [ariga atlas-operator](https://github.com/ariga/atlas-operator), so the
operator diffs the live database against it and applies the migration in-cluster.

The resource is written to **stdout** — `distributed` deliberately does not pick a
location for it. Redirect it wherever you keep schema manifests: a file in the
service repo, or a separate GitOps/schema repo.

```bash
distributed schema --format atlas \
  --name orders \
  --namespace data \
  --db-secret orders-db \
  --db-secret-key url \
  > orders.schema.yaml
```

| flag | maps to |
|------|---------|
| `--name` | `metadata.name` (required; RFC-1123 label) |
| `--namespace` | `metadata.namespace` (optional) |
| `--db-secret` / `--db-secret-key` | `spec.urlFrom.secretKeyRef` — the GitOps-friendly choice, no credentials in the manifest (`--db-secret-key` defaults to `url`) |
| `--db-url` | inline `spec.url` — convenient for dev; avoid committing real credentials |
| `--dev-url` | `spec.devURL` — a scratch database Atlas uses to plan changes |
| `--dialect` | SQL dialect of the wrapped schema (`postgres` default) |

Provide a database reference via **either** `--db-secret` or `--db-url` (not
both). Example output:

```yaml
apiVersion: db.atlasgo.io/v1alpha1
kind: AtlasSchema
metadata:
  name: orders
  namespace: data
spec:
  urlFrom:
    secretKeyRef:
      name: orders-db
      key: url
  schema:
    sql: |
      CREATE TABLE IF NOT EXISTS "orders" (
        ...
      );
```

Names are validated as RFC-1123 labels (lowercase letters, digits, hyphens; no
leading/trailing hyphen) so generation fails with a clear message rather than
emitting YAML the API server would reject.
