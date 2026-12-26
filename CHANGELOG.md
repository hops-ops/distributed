### What's changed in v5.5.0

* feat(game): restore cold cells and preserve movement through room handoffs (#513) (by @patrickleet)

  * feat(game): share the Mob Pit Babylon and Three renderers with authenticated recovery

  Extract the game adapters from #500 and keep the production host from #507. Carry forward the WebGPU build target and camera settling fixes from #503.

  Implements [[tasks/mobpit-renderer-extraction]]

  * feat(game): restore cold cells and keep motion continuous between rooms

  Port #500 grid helpers and the independent runtime changes from #503, retaining the existing presence commands and schema.

  Implements [[tasks/mobpit-world-restack]]

  * test(game): park signed-in players during slow renderer recovery

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): align room boundaries, intersect mesh ridges and check restored event progress

  Implements [[tasks/mobpit-world-restack]]

  * test(game): gate Mob Pit room handoffs on three-rs-wasm WebGPU

  Keep the twelve crossings, delayed admission and queue and drift bounds. Require the actual WebGPU backend in the doorway and signed-in smoke runs. Keep the legacy worker checks available separately.

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): keep WebGPU active on Linux through presentation and handoff

  Implements [[tasks/mobpit-world-restack]]

  * test(game): wait for Linux GPU work before measuring actual doorway movement

  Implements [[tasks/mobpit-world-restack]]

  * fix(game): keep controls responsive while software WebGPU is busy

  Limit fallback adapters to one outstanding frame and continue sending input at the network rate. Read the actual canvas queue in browser tests.

  Implements [[tasks/mobpit-world-restack]]


See full diff: [v5.4.0...v5.5.0](https://github.com/hops-ops/distributed/compare/v5.4.0...v5.5.0)
