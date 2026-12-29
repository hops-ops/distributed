### What's changed in v5.15.1

* chore(game): show the real land in the distance (#579) (by @patrickleet)

  * chore(game): show the real land, its trees and its buildings in the distance

  Beyond the rooms that are loaded there was only plain green. Now the ground
  shows the real ponds, rivers, woods, paths and walls of the next 16 rooms to
  each side, and their trees, castles, temples and houses stand on it, each
  painted from the real one while the game starts.

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  * chore(game): far buildings close their walls and fall with the real ones

  A building that lost more than half of its stones is not shown from
  afar. The shapes reach as far as the stones do, with an empty rim, so
  that no wall stays open, and they blend in instead of being dotted.

  * chore(game): show whole towns from far away, and bare trees in winter

  A block of a town is drawn from afar with its walls, windows, roofs, streets
  and pavements, by the same rules as the block itself, and loses what is shot
  out of it. Its windows are lit at night. Far trees keep their twigs in winter.

  * chore(game): show a loaded room as it really is, however far away

  A room fades in when it has been built and out before it is dropped, and the
  far version stands in only where no room is. Before, both faded with distance,
  and the far version covered buildings that were already there.

  The far castle has battlements, a gate one sees through and soot on its
  stones, and the far sea is blue like the near one.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): rock patterns run on from room to room

  Cracks, rust, lichen and veins used a noise that repeats along x and z only
  with its axes swapped, so they jumped where two rooms meet.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): test when a room comes into sight

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): ripples light the bed, and ice breaks up at its edge

  The crest of a ripple gathers the sun on the bed below it, after Overclock.js.
  A sheet of ice no longer ends in a smooth curve: its edge is ragged, and floes
  drift beside it.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): test the view beyond the rim of the world

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): fade with less shader code, and fix the review findings

  What fades into the land far off took in all of the code that draws that
  land, up to five times in each material. With a software renderer the
  start room took more than three times as long to appear, and the game
  suite ran into its time limit. Only what shows the land itself brings
  `country.wgsl` now; the rest goes over into the colour of the room there.

  From the review:
  - far trees stand at the height where the room grows them
  - simple materials get their haze again, and none gets it twice
  - a ragged edge of ice never leaves open water where one can stand
  - a building brought down stays down however far one walks
  - shadows of far buildings are no darker where two parts overlap
  - the old far trees go when the seed changes
  - a room in sight does not fade in again when it is refreshed

  Implements [[tasks/mobpit-open-techniques]]

  ---------

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* :  (by @patrickleet)


See full diff: [v5.15.0...v5.15.1](https://github.com/hops-ops/distributed/compare/v5.15.0...v5.15.1)
