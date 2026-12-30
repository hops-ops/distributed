### What's changed in v5.18.1

* chore(game): walls between rooms that one can break through (#612) (by @patrickleet)

  * chore(game): walls between rooms that one can break through

  The walls of field stones and of cut blocks between two rooms were the largest
  things that nothing could break. Each room now has the half of a wall that
  stands on its own ground as pieces. A side with such a wall is an open side with
  stones standing in it, so whoever opens a hole walks through it into the next
  room. A blow that reaches the other half is passed on to the room that owns it,
  and each room tells its neighbours what is left, also those that sleep.

  Damage to the neighbour's half is saved by side, everything else by the number
  of a seat as before. Cliffs, cities, caves and the airfield keep their walls.

  Grass grows up to these walls. What flies out of a blast is a solid that tumbles
  and no longer a flat flake. The browser tests close sockets that a proxy left
  open, and the cost test of prediction counts short groups of calls at their
  fastest, so that a busy machine does not fail it.

  Implements [[tasks/mobpit-room-walls]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  * chore(game): walls have the colour of stone on both plain pages

  Refs [[tasks/mobpit-room-walls]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  ---------

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* perf(game): trim software canopy work and track player delivery through retries (#618) (by @patrickleet)

  * test(game): follow player delivery across soak reconnects

  [[tasks/mobpit-deep-water]]

  * perf(game): simplify software canopy meshes and foliage cutouts

  Experimental checkpoint. The mesh test passes. A software WebGPU visual and timing comparison is still pending.

  [[tasks/mobpit-deep-water]]

  * fix(game): preserve rain interception and stable ivy silhouettes on software WebGPU

  [[tasks/mobpit-deep-water]]

  * fix(game): stagger near-camera foliage along each software-rendered shoot

  [[tasks/mobpit-deep-water]]


See full diff: [v5.18.0...v5.18.1](https://github.com/hops-ops/distributed/compare/v5.18.0...v5.18.1)
