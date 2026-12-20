### What's changed in v5.1.5

* ci: defer heavy PR checks to the merge queue with optional early runs (#494) (by @patrickleet)

  * ci: defer heavy PR checks to the merge queue with optional early runs

  Implements [[tasks/ci-queue-heavy-checks]]

  * ci: preserve the required gate on label changes and skip docs-only and CI-only releases

  Refs [[tasks/ci-queue-heavy-checks]]

* ci: summarize passed, deferred and reused checks in the required gate (#495) (by @patrickleet)

  Refs [[tasks/ci-queue-heavy-checks]]

* fix(game): preserve movement across room handoffs and track playable arrivals (#497) (by @patrickleet)

  * feat(game): measure playable arrivals separately from transport handoffs

  Record attempt-scoped readiness and require a completed frame. Exercise the initial join and a real room change in Mob Pit with its Chromium smoke checks.

  Meridian GitKB [[tasks/sdk-arrival]]

  * feat(game): prepare typed jobs on workers and cache verified pure results

  Share exact in-flight work, reserve capacity for foreground requests and discard stale predictions. Cache bounded, versioned records defensively. Prepare and claim room strips in Mob Pit with reload, worker denial and mesh parity checks.

  Meridian GitKB [[tasks/sdk-preparation]]

  * fix(mobpit): resume on WebGL after WebGPU startup or device failure

  Observe the live device, close the failed renderer once, and preserve the player and room when switching clients. Verify recovery with real device loss, runtime errors and normal teardown. Provide a local streaming check for both renderers.

  Meridian GitKB [[tasks/sdk-recovery]] [[tasks/sdk-game-integration]]

  * fix(game): preserve earned movement time through repeated handoffs

  Carry fractions across host tick boundaries. Fund queued replay commands during a delayed Welcome from server time, with bounded bursts, session replacement and split packet delivery. Verify the moving server ghost over twelve rendered Mob Pit doorways.

  Meridian GitKB [[tasks/doorway-input-drift]] [[specs/world/distributed-streaming/index]]

  * test(game): measure ghost drift across matching doorway routes

  Compare moving visits on each socket path before and after the delayed Welcome. Check idle depth back in the original room, hold alignment keys until sampled, and require movement across at least three rendered samples within a bounded window.

  Meridian GitKB [[tasks/doorway-input-drift]] [[specs/world/distributed-streaming/index]]

  * fix(game): discard old replay funding when a new connection takes over

  Keep the funded tail tied to the original input queue. Serialize its balance on a signed transfer, and discard it when a replacement client clears the queue. Install the shared Chromium runtime before the first smoke suite.

  Meridian GitKB [[tasks/doorway-input-drift]] [[specs/world/distributed-streaming/index]]

  * test(game): measure idle backlog at identical points in the doorway walk

  The CPU-rendered queue run measured four inputs during startup and ten or eleven on every visit. Report startup separately and compare the three return trips on either side of the delayed Welcome. Keep the two-command and 0.45 m growth limits and per-visit movement checks.

  Meridian GitKB [[tasks/doorway-input-drift]]


See full diff: [v5.1.4...v5.1.5](https://github.com/hops-ops/distributed/compare/v5.1.4...v5.1.5)
