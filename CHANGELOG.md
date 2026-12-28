### What's changed in v5.13.5

* perf(game): pace Mob Pit neighbor replication and drain input backlog (#566) (by @patrickleet)

  Coalesce distant observer snapshots while preserving entity update phases and player acknowledgments. Reuse immutable Wasm room layouts and scale input pacing with sustained queue depth. Include a reproducible observer traffic replay.

  [[tasks/optimize-mob-pit-neighbor-replication-and-input-pacing]]


See full diff: [v5.13.4...v5.13.5](https://github.com/hops-ops/distributed/compare/v5.13.4...v5.13.5)
