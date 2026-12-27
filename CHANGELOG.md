### What's changed in v5.9.1

* perf(game): reuse the masonry solver buffers and fuse residual updates (#541) (by @patrickleet)

  Evaluate each spring on its six fixed axes. Reuse one force vector as the scaled residual and accumulate both norms in piece and axis order. Keep convergence, the joint budget per tick and fracture order unchanged.

  [[tasks/mobpit-webgpu-frame-time]]


See full diff: [v5.9.0...v5.9.1](https://github.com/hops-ops/distributed/compare/v5.9.0...v5.9.1)
