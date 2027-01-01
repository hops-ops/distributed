### What's changed in v5.23.0

* chore(game): give some Mob Pit houses a second storey (#669) (by @patrickleet)

  * chore(game): give some Mob Pit houses a second storey

  Two thirds of the houses without a wing get stairs, two bedrooms and a
  bathroom. All of it is made of joists, studs, sheets and boards that carry
  each other, and comes down when the walls below go.

  Light is kept apart for each storey. It also began inside of the back wall
  of every house, which therefore counted as one large window. Mirrors and
  polished floors end at inner walls now.

  Implements [[tasks/mobpit-two-storey-houses]]

  * chore(game): let an eye in a Mob Pit house adapt only once

  The light in houses is already what an eye sees that is used to it. The
  cinematic exposure came on top, and white walls burnt out. Beside an open
  door it is a little less bright too.

  A wall behind a wardrobe took its light from inside of it and was black.
  Places in cupboards and chimneys have the light of the air around now.

  Implements [[tasks/mobpit-two-storey-houses]]

  * chore(game): measure turned pieces of Mob Pit in slices

  The test compared a short baluster with what one slice through the middle
  of each voxel holds, which is a third off where it is turned. It now
  takes eight.

  Implements [[tasks/mobpit-two-storey-houses]]

* chore(game): build some Mob Pit houses of bricks (#671) (by @patrickleet)

  Implements [[tasks/mobpit-brick-houses]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): give some Mob Pit houses a room in front (#672) (by @patrickleet)

  Implements [[tasks/mobpit-l-shaped-houses]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): hang gutters on Mob Pit houses and keep far shingles on (#673) (by @patrickleet)

  * chore(game): hang gutters on Mob Pit houses and keep far shingles on

  Gutters of bent sheet metal along all eaves, with a pipe beside each
  corner that leads the rain down to a slab of concrete. They hang in
  clips, break off, and have streaks where the rain ran over.

  A shingle now holds as well as four nails and tar hold one. The big
  bomb takes those within about 8 m, not every one on the roof.

  Implements [[tasks/mobpit-gutters]]
  Implements [[tasks/mobpit-breaks]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  * chore(game): keep the tests of Mob Pit houses within their time

  Two of them took longer than the five minutes a test may take where
  coverage is measured: 300 s and more, and 284 s in the last run that
  passed. Every closure counts itself there, and the search for the
  balance was made of tiny ones. It is plain arithmetic now, in the same
  order, so what comes out is the same. Nothing is built twice, and houses
  with two storeys have tests of their own.

  [[tasks/mobpit-gutters]]

  Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>

  ---------

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): let Mob Pit mobs follow people into houses (#674) (by @patrickleet)

  Mobs stand on stones, steps and floors as players do. Where something is
  in their way they go along the footsteps of whom they are after, and they
  take their own way back. One that gets nowhere gives up for a while, a
  small one that the others hold back slips past bigger ones, and a wall is
  between them and whoever is behind it. A sleeping room remembers who was
  upstairs.

  Implements [[tasks/mobpit-mobs-follow]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* chore(game): build Mob Pit houses with a room in front of bricks too (#676) (by @patrickleet)

  Courses of the house and of that room take turns in going through in the
  corner between them, as they do at the others. Three houses near the start
  get such a shape.

  Implements [[tasks/mobpit-l-shaped-houses]]

  Co-authored-by: Claude Opus 5.6 <noreply@anthropic.com>

* feat(game): bring seasonal sunlight, wind and ground contact to WebGPU Mob Pit (#675) (by @patrickleet)

  * feat(game): tie Mob Pit sunlight, motion and ground contact to the living world

  Project the seasonal sun through moving and damaged geometry. Sample indoor light in the film passes, ground the rig and wheel contacts, and use local wind, moisture and the animated footfalls for vegetation and trails.

  [[tasks/mobpit-sunlit-streets]]

  * fix(game): keep sun-bleached grass distinct under diffuse skylight

  Balance the reflectance of dry stems and tips against the cooler sky. The high ridge and damp hollow now keep different colour at blade range and beyond it.

  [[tasks/mobpit-sunlit-streets]]

  * fix(game): keep wet streets readable under lamps and headlights

  Use the local air extinction and the angular distribution of scattered light for the cinematic pass. Retain direct illumination, wet reflections and the ungraded response. Check both dark and bright coverage in the rainy Coppercross fixture.

  [[tasks/mobpit-sunlit-streets]]

  * fix(game): leave the airfield without racing the Play page reload

  Use the same document navigation as other hosted Play links. Cover the outgoing request in the signed-in room test so the discarded data fetch is detected even when it happens to finish before the reload.

  [[tasks/mobpit-sunlit-streets]]

  * test(game): measure light paths across adjoining rooms on WebGPU

  Covers [[tasks/mobpit-sunlit-streets]]

  * fix(game): use the local ground wind once as a weather front passes

  Keep drift, vegetation, particles and the listener in step with the shared forecast. The authored tour still provides a storm amplitude. Covers [[tasks/mobpit-sunlit-streets]].

  * test(game): make the starting stride and tyre clearance explicit

  Set the initial gait phase directly and express the lower road surface as 30 cm below the normal contact. Keep the same thresholds in both tests. Covers [[tasks/mobpit-sunlit-streets]].


See full diff: [v5.22.0...v5.23.0](https://github.com/hops-ops/distributed/compare/v5.22.0...v5.23.0)
