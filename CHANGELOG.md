### What's changed in v5.4.0

* feat(game): extract Mob Pit renderers and preserve signed-in recovery (#512) (by @patrickleet)

  * feat(game): share the Mob Pit Babylon and Three renderers with authenticated recovery

  Extract the game adapters from #500 and keep the production host from #507. Carry forward the WebGPU build target and camera settling fixes from #503.

  Implements [[tasks/mobpit-renderer-extraction]]

  * test(game): park signed-in players during slow renderer recovery

  Implements [[tasks/mobpit-world-restack]]


See full diff: [v5.3.2...v5.4.0](https://github.com/hops-ops/distributed/compare/v5.3.2...v5.4.0)
