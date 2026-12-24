# Distributed shared GitHub Actions workflows

Reusable workflows **for Distributed consumers** (domain crates, services that
depend on the framework). This monorepo’s own PR/main gates stay on the
existing unbounded-tech quality provider plus the integration/* jobs below —
`quality.yaml` is **not** wired into `on-pr-quality` / `on-push-main` here.

## Framework PRs and releases

Apply **`ok-to-test`** to start fast checks on any PR, including drafts and
bot updates. The core workflow checks docs, tests the planner and runs the
affected Rust quality, feature, wasm, CLI and observability jobs. Native
`pull_request.paths` triggers handle [JS](on-pr-js.yaml) and
[workflow lint](on-pr-workflows.yaml).

### Run integrations before entering the queue

Add any of these labels alongside `ok-to-test`. GitHub applies native path
filters first. For example, a UI change can request `test:e2e` without
starting the game demos. A docs-only change starts no heavy suites.

| Optional label | What runs on matching paths |
| --- | --- |
| `test:coverage` | [Instrumented workspace tests and doctests](on-pr-coverage.yaml) |
| `test:gateway` | [All six gateway checks](on-pr-gateway.yaml) |
| `test:game` | [Game demos and leaderboard checks](on-pr-game-demos.yaml) |
| `test:celld` | [Cell fixtures, storage and live NATS](on-pr-celld.yaml) |
| `test:oidc` | [GraphQL identity and three live OIDC providers](on-pr-oidc.yaml) |
| `test:e2e` | [UI offline and live browser suites](on-pr-e2e-ui.yaml) |
| `test:all` | All six groups whose paths match |

New pushes rerun requested checks. Adding or removing a label changes only
the groups it enables or disables. Keeping either the group label or
`test:all` keeps that group enabled. Removing `ok-to-test` cancels PR runs.
Changing draft status does nothing. On approved PRs, label changes use a
small gate job to verify the latest fast run for this head. GitHub checks
the latest workflow run, so this keeps the verdict current without
restarting tests. An unfinished run must finish successfully first.

The required check is **`gate / CI gate`**. Without approval the caller
skips `gate` before any runner starts. A previous result can remain on an
unchanged commit, so the queue confirms the incoming PR still has
`ok-to-test` before running suites. If approval cannot be verified, queue
validation fails.

### Reading the gate summary

Open the Actions run summary to see what passed in the gate, what the
queue must verify and which earlier runs supplied reusable results. Gateway
checks are listed individually. Independent PR workflows report their own
results. On a label update, the gate links to the original fast run. A
failed gate lists unexpected results and missing jobs.

### Merge and release

Optional PR results can save time. They never determine which checks are
required. [The planner](../../scripts/ci_plan.py) checks both sides of renames
and selects gateway checks individually. [Cargo selection](../../scripts/ci_rust.py)
uses both lockfile graphs and Cargo metadata. Unknown changes get the full
set of fast PR checks and broad queue validation. Manual dispatch and pushes
to v5 run the full suite, including kind.

The merge queue runs **gate / CI gate** on the cumulative diff from the queue base.
This includes independent path-filtered suites. The queue can reuse a
successful PR workflow when its test merge has the identical Git tree.
The [main trigger](on-push-main-version-and-tag.yaml) skips pushes made up
only of docs, READMEs, the root changelog and agent instructions, workflow
files or the listed CI planner scripts. Mixed pushes, deployment inputs,
embedded CLI skills and unknown paths keep the full release gate. README
doctests still run when selected in the queue.

For release pushes, the planner accepts successful PR or queue results from the
last 24 hours and runs outstanding checks. Only the combined instrumented
workspace tests and doctests satisfy the services requirement. The original
run holds the coverage artifact. The external quality provider and kind
deployment run on main before tagging.

Missing evidence, forks, stale results, API errors and changed trees
cause fresh checks. Re-run all jobs for fresh validation. Main keeps one
active release workflow and the newest pending push. Active tagging runs
to completion.

Edit [the generator](../../scripts/ci_pr_workflows.py) for optional label
and path changes, then run `python3 scripts/ci_pr_workflows.py`. When adding
checks, update the planner, gate and release requirements together. Test with `python3 -m unittest discover -s scripts
-p test_ci_plan.py` (Python 3.11+) and `actionlint -shellcheck=`.

## Catalog

| Workflow | `workflow_call` | Audience |
|----------|-----------------|----------|
| [`quality.yaml`](./quality.yaml) | yes | **Consumers:** fmt → clippy → build → test + coverage (sticky PR comment) |
| [`test-all-features.yaml`](./test-all-features.yaml) | yes | **This repo:** `cargo hack --each-feature` compile check |
| [`integration-gateway.yaml`](./integration-gateway.yaml) | yes | **This repo:** application gateway contracts, native and Worker adapters |
| [`integration-game-demos.yaml`](./integration-game-demos.yaml) | yes | **This repo:** `examples/game` smoke |
| [`integration-*.yaml`](./) | yes | **This repo:** CLI / observability / GraphQL identity+OIDC |
| [`integration-e2e-ui.yaml`](./integration-e2e-ui.yaml) | yes | **This repo:** `tests/e2e-ui` offline suite, compose Playwright e2e, and kind local-GitOps Playwright e2e |
| [`integration-celld.yaml`](./integration-celld.yaml) | yes | **This repo:** `tests/e2e-celld` workspace tests, celld storage and cell-alarm proofs (`celld dev`), live celld+NATS |
| [`integration-wasm32-domains.yaml`](./integration-wasm32-domains.yaml) | yes | **This repo:** every domain crate builds for `wasm32-unknown-unknown` (`scripts/check-wasm32-domains.sh`), and a native-only fixture must fail |
| [`integration-js.yaml`](./integration-js.yaml) | yes | **This repo:** install, typecheck, test, build, and packed-consumer smoke test for `js/` and `js/ui/` |
| [`coverage.yaml`](./coverage.yaml) | yes | **This repo:** `make coverage-local` (the services suite under cargo-llvm-cov): production line coverage per crate and TOTAL in the job summary, `lcov.info` artifact. Includes doctests and gates tagging |
| [`on-pr-quality.yaml`](./on-pr-quality.yaml) | entry | **This repo** PR gate (not the consumer quality contract) |
| [`on-push-main-version-and-tag.yaml`](./on-push-main-version-and-tag.yaml) | entry | **This repo** main → **vnext** tag |
| [`on-v-tag-publish.yaml`](./on-v-tag-publish.yaml) | entry | **This repo** crates.io, npm, GitHub Packages and `distributed` binary release |
| [`rebuild-cli.yaml`](./rebuild-cli.yaml) | manual | Rebuild the CLI archives and checksums from an existing tag. Run from `main` with `gh workflow run rebuild-cli.yaml --ref main -f tag=v5.0.0`. Verify the Actions artifacts before attaching them to the matching release. |

**Version tagging (anywhere):** `unbounded-tech/workflow-vnext-tag`  
**GitHub Release only (domain crates):** `unbounded-tech/workflow-simple-release`

## Domain crate recipe (private libs)

```yaml
# .github/workflows/on-pr-quality.yaml
name: Rust Quality Pipeline for PRs
on:
  pull_request:
    branches: [main]
permissions:
  contents: read
  pull-requests: write
jobs:
  quality:
    permissions:
      contents: read
      pull-requests: write  # coverage sticky comment on PRs
    uses: hops-ops/distributed/.github/workflows/quality.yaml@main  # or @feat/shared-workflows while landing
    with:
      cargo_build_args: "--verbose --locked"
      cargo_test_args: "--verbose --locked"
```

```yaml
# .github/workflows/on-push-main-version-and-tag.yaml
name: On Push to Main, Version and Tag For Release
on:
  push:
    branches: [main]
permissions:
  contents: write
  packages: write
  pull-requests: write
jobs:
  quality:
    permissions:
      contents: read
      pull-requests: write
    uses: hops-ops/distributed/.github/workflows/quality.yaml@main
    with:
      cargo_build_args: "--verbose --locked"
      cargo_test_args: "--verbose --locked"
  version-and-tag:
    needs: [quality]
    uses: unbounded-tech/workflow-vnext-tag/.github/workflows/workflow.yaml@v1.21.5
    secrets:
      DEPLOY_KEY: ${{ secrets.DEPLOY_KEY }}
    with:
      useDeployKey: true
      rust: true
```

```yaml
# .github/workflows/on-v-tag-release.yaml
name: On Version Tagged, Create GitHub Release
on:
  push:
    tags: ["v*.*.*"]
permissions:
  contents: write
jobs:
  release:
    uses: unbounded-tech/workflow-simple-release/.github/workflows/workflow.yaml@v2.1.3
    with:
      tag: ${{ github.ref_name }}
      name: ${{ github.ref_name }}
```

**Secrets:** write `DEPLOY_KEY` via `vnext generate-deploy-key --owner … --name …`.

**Pinning:** prefer a released tag once cut (`@vX.Y.Z` or git SHA). During development of quality, `@feat/shared-workflows` is fine.

## npm release setup

Version tags publish `@hops-ops/distributed` from [`js/`](../../js/) to npm and
GitHub Packages. The workflow uses `X.Y.Z` from the `vX.Y.Z` tag for both
`js/package.json` and `js/package-lock.json`, runs the same package quality gate
used on pull requests, and publishes the same tarball to both registries.

Configure an npm **Trusted Publisher** for `@hops-ops/distributed` with these
exact GitHub Actions coordinates:

- Organization or user: `hops-ops`
- Repository: `distributed`
- Workflow filename: `on-v-tag-publish.yaml`
- Environment: `npm`
- Allowed action: `npm publish`

Trusted Publisher configuration is available only after the npm package exists.
One-time bootstrap (already completed for this repo):

1. Publish a throwaway non-release version such as `0.0.0` for
   `@hops-ops/distributed` on the public npm registry.
2. Configure the npm Trusted Publisher using the exact coordinates above
   (`npm trust github @hops-ops/distributed --file on-v-tag-publish.yaml
   --repo hops-ops/distributed --env npm --allow-publish`).
3. Create the GitHub `npm` deployment environment (optional protection rules:
   tag pattern `v*`, required reviewers).

Release preflight validates the tag form and that `@hops-ops/distributed`
exists on the public registry before publication begins. The npm job publishes
with provenance using GitHub Actions OIDC, job-scoped `id-token: write` and
npm 11.5.1 or newer.

The `publish-js-github` job runs after npm succeeds and uses the built-in
`GITHUB_TOKEN` with `packages: write`. If this job fails, rerun failed jobs to
reuse the uploaded tarball. GitHub Packages defaults to private on first
publish. An administrator can change the package visibility in GitHub's package
settings. [GitHub Packages npm registry documentation](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-npm-registry#publishing-a-package)

## Speed rules for this repo's pipeline

The organization is on GitHub's free plan: 20 hosted jobs run at once, across
every pull request. A run that starts more jobs than that waits on itself, so
the pipeline is shaped by runner slots and by compile time.

- **Caches are written by the base branch and read by pull requests.** A cache
  saved on a pull request's merge ref is readable by that pull request alone,
  and the repository holds 10 GB in total. Every `Swatinem/rust-cache` step
  therefore sets `save-if: ${{ github.event_name != 'pull_request' }}` (or
  `false` when a sibling job with the same `shared-key` builds the superset and
  writes it). `on-pr-quality` also runs on push to `v5`; that run writes the
  caches. A pull request that changes `Cargo.lock` compiles its changed
  dependencies once per run until it merges.
- **Jobs that build the same thing share a `shared-key`**, with the same
  `workspaces` list. One job per key writes it.
- **A new Rust job needs a `rust-cache` step and a `timeout-minutes`.** The
  timeout is the job's budget: set it from the job's measured p95 on a cold
  cache, and lower it when the job gets faster. Do not raise one to get a run
  green.
- **No `needs:` between test jobs.** A job that waits on another job also
  waits on that job's queue time.
- **Small checks share a runner** (`integration-observability`, the gateway
  `fixtures` job). Each check step carries `if: ${{ !cancelled() }}` so one
  run lists every failure.
- **Tools come prebuilt** (`taiki-e/install-action`) or from the cache
  (`cargo install` is a no-op when `~/.cargo/bin` was restored).
- `CARGO_PROFILE_DEV_DEBUG=line-tables-only` in every reusable workflow:
  backtraces keep file and line; link time and cache size drop.

## Why this monorepo doesn’t call `quality.yaml`

The framework workspace needs a different gate: default-features tests via
unbounded quality (or similar), plus **all-features**, Postgres/NATS/Kafka/…
integrations, CLI/observability, and GraphQL identity/OIDC jobs. Consumer
domain crates are single packages (or small libs) and only need the reusable
quality contract.

## Out of scope (for now)

- crates.io publish reusable (framework still uses `unbounded-tech` publish helpers in `on-v-tag-publish.yaml`)
- image build and GitOps promotion
