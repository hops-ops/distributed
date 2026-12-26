### What's changed in v5.7.0

* feat(game): connect the living world to signed-in Mob Pit (#515) (by @patrickleet)

  * feat(game): share the Mob Pit Babylon and Three renderers with authenticated recovery

  Extract the game adapters from #500 and keep the production host from #507. Carry forward the WebGPU build target and camera settling fixes from #503.

  Implements [[tasks/mobpit-renderer-extraction]]

  * feat(game): restore cold cells and keep motion continuous between rooms

  Port #500 grid helpers and the independent runtime changes from #503, retaining the existing presence commands and schema.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): isolate seeded world generation in a private Rust library

  Extract the world library and upstream notices from #503 without enabling the new simulation in Mob Pit.

  Implements [[tasks/mobpit-world-restack]]

  * feat(game): connect Mob Pit habitats and ecology to the authenticated host

  Implements [[tasks/mobpit-world-restack]]

  * test(game): park signed-in players during slow renderer recovery

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): align room boundaries, intersect mesh ridges and check restored event progress

  Implements [[tasks/mobpit-world-restack]]

  * test(game): gate Mob Pit room handoffs on three-rs-wasm WebGPU

  Keep the twelve crossings, delayed admission and queue and drift bounds. Require the actual WebGPU backend in the doorway and signed-in smoke runs. Keep the legacy worker checks available separately.

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): select precipitation sizes without a redundant closure

  Implements [[tasks/mobpit-world-restack]]

  * docs(game): identify the WebGPU meadow and the environment for browser reruns

  Implements [[tasks/mobpit-world-restack]]

  * fix(world): preserve fire progress and prevent reservoir flow overshoot

  Implements [[tasks/mobpit-world-restack]]

  * test(game): wait for each independent leaderboard update before rebuilding

  Implements [[tasks/mobpit-world-restack]]


See full diff: [v5.6.0...v5.7.0](https://github.com/hops-ops/distributed/compare/v5.6.0...v5.7.0)
