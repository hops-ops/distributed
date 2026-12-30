### What's changed in v5.16.1

* chore(game): only big bombs fell stone, snow lies in banks (#588)

  * chore(game): let thin ice wait for a player who comes in

  The first picture of a room can take longer than thin ice bears somebody
  who stands still, so a slow page ended up in the water before its player
  saw anything. The ice below them now waits for their first step.

  The browser test starts on a lake that is frozen all year.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): let conifers drop their snow

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): heap snow against walls, posts and stems

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): march storm fronts in finer steps

  Few long steps left the offset of each ray to be seen as a weave.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): lay snow anew only where a bank is dug into

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): drop the scanned ground textures

  The ground that is drawn looks better, so nothing loaded them any more.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): let only large bombs bring down stone buildings

  A shotgun took out a column of the temple with one shot. Every pellet hit
  as hard as a laser, a blow on a joint ignored what weighs on it, and when
  a stone broke, a splinter took over all of its load. Now each round hits
  as hard as it hurts, weight holds a stone in place and keeps a crack
  shut, and the parts of a stone share its load. Shift + Z sets off a
  demolition charge.

  Implements [[tasks/mobpit-materials]]

  * chore(game): keep the cloud of a blast while a building falls

  The dust of falling stones took the place of the cloud of the charge that
  felled them within a quarter of a second. Now only the smallest clouds
  make room. A charge that goes off at a wall raises pale dust, not soil.

  Implements [[tasks/mobpit-materials]]

  * chore(game): break ice over deep water in its test

  The lake is 60 cm deep where a player comes in, so whoever broke the ice
  stood on its bed and never swam.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): slide a skiff off a bank instead of holding it

  A hull that touched a shoal could only slide exactly along the contour of
  the bank. Where the bank bends towards the boat every such step touches
  again, so the skiff stood still beside open water until a trough let it
  down and put its rider in the river. The slide now leans out over the
  falling bed, and a hull that a trough set down shoves off when clear water
  is within reach.

  In a year of launches from the landing in pit.6.8, 2 % ran aground at
  once and 20 % after five idle seconds. Now none do.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): keep half-shoved stones, and hit each part near a bomb

  Found by the review of #588:

  - A stone that blows have shoved half out of its place was whole again
    after its room slept.
  - Where a floor meets a wall a bomb hit the floor twice and the wall not
    at all. It takes the doors and lamps around it as well now.
  - A bomb that was called off turned the next charge of a game pad into one.
  - Snow banks stayed where they were when a second charge deepened a hole.
  - A thin curtain of rain between two samples of a storm front was skipped.

  Implements [[tasks/mobpit-materials]]

* chore(game): real fish, seaweed, shores and floes, corn and breakers (#590)

  * chore(game): draw a field's earth with the ground's own material

  The soil of a field had the material of leaves, so its rim glowed green and a weave ran over it. Crops near the eye were drawn at the detail of far ones.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): count from the last step sent in the first-tap test

  Steps from before the place was playable could be all that was answered, and then none was left to spend at once.

  * chore(game): grow corn as thin stalks with husked ears

  Wheat, rye and barley were tufts of broad blades with a few balls on a
  stick. A plant is a sheaf of thin stalks now, each with narrow leaves and
  an ear of overlapping husks and bristles at its true size, and a field has
  five times as many of them. It is green in spring, golden in summer, and
  stubble under snow or after a fire.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): give figs, their leaves and spruce bark their real shapes

  - Figs hung on stalks as long as a hand and were faceted and magenta.
    They are drops of 7 cm now, close under their twigs.
  - A fig leaf has five round lobes. Veins of all leaves are thin and pale
    instead of broad dark stripes.
  - The bark of a spruce is made of ragged scales that lie over one another,
    no longer a mosaic.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): make breaking waves of the same water as the sea

  They looked like tubes of glass laid on it. They take the color of the
  water from its depth as the sea does, carry its small waves, run out
  gradually to both ends, and break into torn foam.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): cut seaweed out of sheets, in its real shape and size

  Kelp was lime green paper, peacock's tail orange cups as high as a knee.
  Six kinds are sheets now that a shader cuts and colors, like the leaves
  on land: ruffled blades of kelp with floats, banded fans, quills, jointed
  cactus alga, narrow sea grass. The bed of a room gets 120,000 triangles
  instead of 39,000, so that plants near the eye show their form.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): no flash where a wave breaks behind a stone

  On the outline of something nearer than the wave the water behind it had
  a depth below zero. It then brightened the light a thousandfold instead
  of absorbing it, and the glow of that pixel reddened the whole view.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): real cobbles and driftwood on the shore and in streams

  The boulders by the sea wore a plant texture and looked like carved wood.
  They, the pebbles on the banks and the cobbles in streams are one recipe
  now, drawn by the shader of the cliffs: granite, sandstone, slate and
  basalt that water has rolled, half of the small ones from elsewhere.
  Driftwood was two crossed recipes with a knitted skin. It is one, bent
  and bleached, with grain that runs around knots.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): floes that lie flat in the water, and bubbles in the ice

  Broken ice looked like slabs of white foam that stood on edge. A floe is
  now a plate that lies a tenth above the water, worn round on top and
  undercut at the waterline, with layers of clear and milky ice and snow on
  some of it. No two overlap. The clear sheet has veils and strings of
  bubbles in place of smooth dark lobes, and its snow has a rougher edge.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): fish with scales, gills and rays, and trout in the ponds

  A fish was a smooth shape with flat grey fins and no light on it. Each of
  the six kinds now has the outline and the markings of the real one, scales,
  a gill cover, a mouth, eyes that bulge, and fins of forked rays that light
  shines through. Ponds are 0.72 m deep at most and a school asked for
  0.95 m, so no trout ever swam anywhere. They keep to one level now, and
  fit.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): keep the pattern of a floe on it while it bobs

  Implements [[tasks/mobpit-open-techniques]]

* perf(game): measure gameplay latency and adapt close-up shadows (#593)

  Implements [[mobpit-frame-telemetry-1]]


See full diff: [v5.16.0...v5.16.1](https://github.com/hops-ops/distributed/compare/v5.16.0...v5.16.1)
