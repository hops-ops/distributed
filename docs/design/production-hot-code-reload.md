# Production hot code reload

A release should reach an open tab without losing a draft or submitting a
command twice. The build identifies the client. The deployment chooses when
to activate it. A browser never holds up a deployment.

## Keep the edit loop short

The same change should cost only the work its consumers need.

| Edit | Development work |
|---|---|
| Stylesheet, font, image or media in a discovered UI tree | Native Vite handling. No application or client generation, unless separately declared as an input. |
| Query, binding or potentially relevant source | Regenerate the client step. Keep the running API. |
| Rust service or surface | Rebuild the affected application and clients, then restart affected processes under the existing readiness gate. |
| Watched Rust game input | One generation from Vite's watch hook. Coalesce overlapping edits. Reload only for changed generated browser bytes. |
| Game content supported by the zone protocol | Use the game's content update mechanism. |

The [game generator](../../js/src/vite/game-generator.ts) owns the change
notification. Vite can await its watcher before calling the hot update hook.
Running generation from both could consume a change twice and miss the only
useful reload. A new WASM build stamp alone has no effect on the running tab.

Production hashing runs once after the UI build. Development skips it. There
is no serialized game world, native library swap or new process per frame.

## Build identity and activation

The [CLI seal](../../distributed_cli/src/lifecycle/program.rs) hashes public
asset paths and SHA-256 digests in byte order, together with the application,
descriptor format and generated contract identity. The latter includes the
application manifest and generated client outputs across the application's
surfaces. This deliberately errs toward incompatibility. The server digest
binds the packaged adapter code separately. Changing only the server does
not navigate a compatible tab. A packaging step that rebuilds the UI must
seal the final output again.

The [Node host](../../js/src/sveltekit/program-server.ts) checks the package
before serving a stamp. Each document names its own build. The active pointer
uses an increasing sequence, including for rollback. Publish assets, route
new HTML, verify API and worker readiness, then advance the pointer. All
replicas serving the same cohort must agree on the pointer. A single process
can own it or the deployment platform can provide the same three read-only
routes. Keep old content-addressed assets accessible through the rollout and
rollback window.

A server-sent event is only a hint. [The browser](../../js/src/sveltekit/program-updates.ts)
checks the small current pointer on startup, reconnect, resume, returning
online and a jittered timer. A changed program triggers download of the full
descriptor and verification of every asset, including lazy chunks and WASM.
The browser hashes cached responses too. If a digest differs, it bypasses
the HTTP cache once for that file and verifies the replacement. Both reads
count toward the staging byte limit. A second mismatch stops the update.
The browser rechecks the target before switching. Serve content-addressed
files with long-lived immutable caching and keep them available after eviction.
This provides no offline install guarantee and takes no ownership of a service
worker.

## One transaction per tab

For matching contracts the old tab can continue working during staging.
Changed or unverifiable contracts close command dispatch. The runtime checks
again after queue waits, credential renewal and retries. A configured GraphQL
engine refuses mismatched mutations before execution, even from a browser
that missed every hint. Normal authorization still applies.

The application can defer downloads and navigation until a safe point. The
[reload lifecycle](../../js/src/sveltekit/lifecycle.ts) closes dispatch before
capture. A bounded session-storage capsule transfers declared JSON partitions,
the safe location, and IDs of commands that might have reached the server.
Restoration checks the actual program, active sequence, application, route,
surface, fresh authority and partition fingerprint. A changed account drops
the old state. The new document loads its own data and reconnects its queries.
Merging an old list over fresh SSR could hide a command committed while its
response was in flight. Only development carries a replica snapshot.

An attempted activation survives navigation. Stale HTML, corrupt bytes or
failed storage stop automatic switching to that activation. The app can
offer retry. Command recovery queries authorized status by ID and reports
unknown outcomes without replay.

## Verification

The [production scenario](../../tests/e2e-ui/scripts/production-reload.mjs)
runs two adapter-node builds in headless Chromium. It exercises a UI-only
edit, a corrupt asset, two tabs, a missed hint, separate drafts and rollback.
It counts requests at the server to check that the second tab reuses the
immutable files verified by the first.
The [command scenario](../../tests/e2e-ui/scripts/production-command.mjs)
uses the suite's signed local identity and SQLite service. It holds back a
committed response and checks recovery after navigation. A signed-in chat tab
also restores its draft and reconnects to the live lobby. See the
[deployment guide](../guides/cli.md#production-client-updates).

Test each deployment through its own gateway. For multiplayer games, include
match handoff and rejoin. Each deployment controls rollout, asset retention
and safe game checkpoints.
