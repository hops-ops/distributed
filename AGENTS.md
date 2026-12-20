# Working in this repository

How to build, test and check changes here. What the framework is and why it
is shaped this way is in [README.md](README.md); the reference is in
[docs/guides/](docs/guides/).

This project tracks its work in GitKB; see `.kb/AGENTS.md` for that workflow.

## Layout

| Path | What it is |
|---|---|
| `src/` | The `distributed` crate. `src/lib.rs` includes `README.md` as crate docs, so README Rust blocks are doctests. |
| `distributed_macros/` | Proc macros, re-exported by `distributed`. Generated code names `distributed::…` paths, so it only works from another crate. |
| `distributed_cli/` | The `distributed` CLI (`build`, `dev`, `generate`, `describe`, `schema`, …) and its library. |
| `distributed_game/`, `distributed_game_macros/` | The multiplayer zone runtime. |
| `distributed_game_three/` | Reusable `three-rs-wasm` client renderer (scene, camera, mesh, WebGPU loop). |
| `distributed_game_babylon/` | `@hops-ops/distributed-game-babylon`, the Babylon.js client renderer. |
| `distributed_game_toolkit/` | Server-side game-service aggregates shared by multiple games. |
| `distributed_leaderboard/` | Leaderboards as a projection target. |
| `distributed_mcp/` | MCP server: curated command, query and read-model tools with permission-scoped discovery. |
| `domains/assets/rust/` | Content-addressed asset and asset-pack registry. |
| `domains/identity/rust/` | OIDC helpers, users, machine users, API keys, orgs, entitlements. |
| `distributed_toolkit/` | Feature flags, webhooks, moderation, notifications, billing, search, community, courses, gamification, nurture, and the agenda scheduler. |
| `tests/common/` | Shared test support: fixtures (the Todo aggregate, ids, service guard) and the conformance suites every backend instantiates (repository, bus, lock, lease, schedule, GraphQL dialects). |
| `tests/{core,gateway,graphql,observability,read_models,repositories,services,transports}/` | The eight integration test binaries of the `distributed` crate (`cargo test --test <name>`). |
| `examples/quickstart/` | The no-Docker quickstart crate (workspace member). |
| `js/ui/` | `@hops-ops/distributed-ui`, client-only Svelte 5 community and game HUD components. |
| `domains/` | Rust crates, GraphQL operations and optional Svelte views. Run `npm ci --prefix domains`, `npm ci --prefix domains/commerce/js` and `make -C domains check`. See [the domain guide](domains/README.md). |
| `js/` | `@hops-ops/distributed`, the JS/TS client. Shared UI primitives live in `js/ui/`. |
| `tests/e2e-ui/` | The full-stack playground and template. Its own Cargo workspace and `Cargo.lock`. |
| `tests/e2e-celld/` | The same application on celld cells. |
| `examples/game/` | Game demos and the Mob Pit app. Its own workspace. |
| `migrations/` | SQLite and Postgres migrations, applied by the stores. |
| `docs/` | Guides (`docs/guides/`), contracts (`docs/*.md`), design notes (`docs/design/`), review snapshots (`docs/reviews/`). |
| `scripts/` | CI and local helpers: OIDC stacks, celld, the wasm32 check, the docs path check. |

## Rust

From the repository root:

```bash
cargo check --workspace --all-features
cargo test -p distributed --lib                  # unit tests, no services
cargo test -p distributed --doc --all-features   # doctests, including README.md
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all --check
```

Tests that need a broker or Postgres return early when their URL is unset,
unless `DISTRIBUTED_REQUIRE_SERVICES` names it, in which case they fail.

### Where a test goes

Each behaviour has one owning layer; add a case there, not a test at every
layer. Pure logic: a unit test beside the code. A contract with several
backends: a case in its conformance suite (`tests/common`), never a test on
one backend. Components wired together: a scenario module in
`tests/<area>/`. What only a deployed app shows: `tests/e2e-ui`. Inputs that
differ only in data are one table-driven test. A test needing a service
`make test-local` cannot start is `#[ignore = "<what it needs>"]`. The table
of layers and examples is in
[docs/guides/testing.md](docs/guides/testing.md#where-does-my-test-go).

### Root Makefile

| Target | What it does |
|---|---|
| `make test` (alias of `make test-local`) | Starts `compose.yaml`, recreates the test databases, and runs `cargo nextest run --workspace --all-features --all-targets` (one process per test, `.config/nextest.toml`) and then `cargo test --workspace --all-features --doc` against real services with `DISTRIBUTED_REQUIRE_SERVICES` set. The compose stack is torn down afterwards; `KEEP_COMPOSE=1` keeps it. CI uses the instrumented variant below. Needs `cargo-nextest`. |
| `make coverage-local` | `make test-local`'s nextest run under `cargo-llvm-cov`: line coverage of production code per crate and TOTAL, plus `target/coverage/lcov.info` (see `docs/guides/testing.md`, Coverage Reporting). The same service session also runs doctests. CI uses `NEXTEST_PROFILE=ci`. Needs `cargo-llvm-cov` and `llvm-tools-preview`. |
| `make test-cargo` | The same cargo commands without starting compose; set the service URLs yourself. |
| `make test-cli-lifecycle` | Builds the CLI and runs the bats lifecycle suite (`distributed_cli/tests/bats/lifecycle.bats`). |
| `make compose-up` / `make compose-down` | Start or stop the services alone. |

`compose.yaml` runs Postgres, RabbitMQ, Kafka, NATS and Redis on their
default ports. The service URLs are the variables at the top of the
`Makefile` (`DATABASE_URL`, `AMQP_URL`, `KAFKA_BROKERS`, `NATS_URL`,
`REDIS_URL`); export them to run one test binary by hand after
`make compose-up`, for example `cargo test --all-features --test transports`.

## JavaScript client

```bash
cd js
npm ci
npm run quality   # typecheck, generated-file check, tests, pack smoke test, publint
cd ui
npm ci
npm run quality   # typecheck, Svelte compile, SSR/client tests, pack smoke, publint
```

## Babylon.js game renderer

```bash
cd distributed_game_babylon
npm ci
npm run quality   # tsc --noEmit and unit tests
```

## The e2e-ui application

```bash
cd tests/e2e-ui
make test          # offline: build through Distributed, domain + suite tests, UI build and checks
make ci-offline    # what CI runs offline (pass DISTRIBUTED=<path to a built CLI> to skip the cargo run)
make up            # Docker: Postgres + Zitadel + OIDC bootstrap, writes e2e-ui.env
make run           # build and supervise API + UI on http://localhost:8791
make test-browser-install && make test-browser   # Playwright, against a running `make run`
make down          # stop the Docker stack
```

`make run` runs this checkout's CLI through Cargo, so the crate, CLI and JS
package versions always match. Open `http://localhost:8791` (not
`127.0.0.1`): the login cookie is set for `localhost`. Demo logins: `alice`,
`bob`, `admin`, password `Password1!`.

The celld variant: `make up && make up-celld-nats` in `tests/e2e-ui`, then
`make run` in `tests/e2e-celld`. See [tests/e2e-celld/README.md](tests/e2e-celld/README.md).

`tests/e2e-ui/Cargo.lock` is tracked: the application is its own workspace,
and its lockfile pins what CI and every checkout resolve. Commit lockfile
changes with the change that caused them.

## The no-Docker quickstart

```bash
cargo run -p distributed-quickstart
```

See the README's quick start for the curl calls. It is a workspace member, so
`cargo test --workspace` builds it.

## Docs

```bash
python3 scripts/check-doc-paths.py
```

It fails when README.md, AGENTS.md or a file under `docs/` (except
`docs/reviews/`) links to a missing file or heading, or names a backticked
repo path that does not exist. The PR and main workflows run it in their
`plan` jobs. README Rust snippets are
doctests; mark a fragment that cannot compile on its own `rust,ignore`.

## CI

The `ok-to-test` label starts fast checks for any PR, including drafts and
bot updates. Removing it cancels PR runs. Add `test:coverage`, `test:gateway`,
`test:game`, `test:celld`, `test:oidc` or `test:e2e` for early integrations.
`test:all` requests all groups matching the PR's paths. Regenerate the six
optional workflows with `python3 scripts/ci_pr_workflows.py` after changing
their path filters or label policy. The merge queue uses `scripts/ci_plan.py`
to require affected checks on the cumulative diff regardless of optional
labels. Main skips docs-only and workflow-only pushes, including the listed
CI planner scripts. Code and deployment changes still trigger validation.
The release workflow reuses verified results for the same tree and
runs remaining checks before tagging, including workspace coverage and
doctests. The kind deployment runs on main, v5 and manual dispatch.
See the [workflow guide](.github/workflows/README.md).

Run the matching local command above before pushing a change in that area.
