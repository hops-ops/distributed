### What's changed in v5.14.0

* chore(game): footprints, standing rain, waterfalls and pines (#567)

  * chore(game): needles of a pine in brushes at the ends of its twigs

  From some metres away it had the broad leaves of a spruce shoot drawn
  large.

  Implements [[tasks/mobpit-materials]]

  * chore(game): ragged plates on the bark of pines

  They had all been of one size, with an even dark line around each.

  Implements [[tasks/mobpit-materials]]

  * chore(game): clear dark ice with cracks that go down into it

  It was bright blue, without light or shadow on it.

  Implements [[tasks/mobpit-materials]]

  * chore(game): ivy with stems and leaves around columns

  It was a row of green rectangles.

  Implements [[tasks/mobpit-materials]]

  * chore(game): no snow on burning logs and no seam in the clouds

  Snow does not lie on what burns, the noise of the clouds before the
  mountains goes all the way around, and loose stones on a riverbed keep
  their colour. Found in the review of #563.

  Implements [[tasks/mobpit-materials]]

  * chore(game): let snow slide off the ledges of stone walls in places

  Implements [[tasks/mobpit-materials]]

  * chore(game): let waterfalls fall over bedded rock and freeze to icicles

  The rock behind a fall is built of level beds split by joints, in the
  room's own stone, and is wet where the water keeps it so. The water is
  white strands at the speed of a free fall, with gaps to the rock. In frost
  it hangs in clusters of milky icicles over a mound of frozen spray.

  Implements [[tasks/mobpit-materials]]

  * chore(ci): give up git downloads that crawl

  A checkout of 49 MB took more than nine minutes at about 88 kB a second,
  and the job ran into its limit. The bound of 1000 bytes a second only
  caught a full stop. Below 500 kB a second for 30 seconds git now gives up
  and the checkout starts over.

  Implements [[incidents/ci-stalled-git-download]]

  * chore(game): press footprints into sand, snow and wet earth

  A print was a dark smudge. It now has the outline of a boot, a bare foot,
  a hoof or a paw, is seen into with its tread at the bottom, throws the
  shadow of its edge into itself and lies in a crumbled rim. Prints also stay
  in earth that rain has soaked. Falling snow and rain fill them in faster.

  Implements [[tasks/mobpit-materials]]

  * chore(game): let rain stand on paths and earth

  Wet ground was only darker. Rain now runs together where the ground has
  settled: between the slabs of a path, over the edge of a low one, in the
  hollows of bare earth and in footprints. It is murky on earth, shows the sky
  and the outline of a house, and rings run over it. Pebbles and the higher
  stones stand out of it.

  The sun and the moon no longer glint on wet ground from behind closed clouds.

  Implements [[tasks/mobpit-materials]]

  * chore(game): right and left feet, and whole brushes of needles

  What the review of the pull request found:
  - the arch of a footprint lay on the outer side of the foot
  - a step into an old print kept the age of the old one
  - ice seen from below mirrored fully from every angle
  - the spray of waterfalls was not warmed up as it is drawn
  - brushes of pine needles were cut off along straight lines

  Needles keep their hard rims. Soft ones fill the gaps between them, which are
  two pixels wide, and a crown looks like clumps cut out of paper.

  Implements [[tasks/mobpit-materials]]

  * chore(game): take test pictures after the arrival screen

  It fades for half a second over a world that is already complete, and the
  first picture of a test could show it. The test of regional materials then saw
  a difference of 4 to 16 between two equal places. It is 1.1 to 1.2 now.

  Implements [[tasks/mobpit-materials]]

* chore(game): leaves, moss and snow up close, cloud shadows, bloom (#568)

  * chore(game): close the corners of pointed roofs

  The two boards on each corner of a well, a watchtower or a granary were 5 cm
  apart: they were laid where the bare slopes meet, and lie on shingles, over
  which the slopes meet further out. One edge now laps over the other.

  Implements [[tasks/mobpit-materials]]

  * chore(game): fire bowls of old iron

  They were smooth and grey up close. The iron of fire bowls and of the works in
  a foundry now has the dents of a hammer, dull scale, rust where rain stands and
  runs down, and soot with some ash where the fire is.

  Implements [[tasks/mobpit-materials]]

  * chore(game): snow in one piece over the ridges of roofs

  The snow broke into splinters along the ridges of pointed roofs. Each cell of
  it went on with its own slope up to the next one, and over a ridge two of those
  miss each other by some centimetres, which it took for the end of a roof.

  It now tells a ridge and a valley from a step, all cells around a corner agree
  on one height and one direction there, and it runs on over steep strips that
  are narrower than a cell. A castle takes 8.6 ms, 7 before.

  Implements [[tasks/mobpit-materials]]

  * chore(game): let springs come out from under a rock

  The water began in the air behind three stacks of stone, and ran over the gaps
  between them at its sides. It comes from a slot under a rock now, runs over one
  wide ledge and falls free of the beds below, which stand back. Icicles hang from
  the edge. The rock over the slot is solid for people too.

  Implements [[tasks/mobpit-materials]]

  * chore(game): look at prints from above their rims, and keep needles whole

  The search for a footprint began at .6, and a crumbled rim can stand up to .85
  high. One needle of each brush of a pine had two lengths, where the angle around
  the twig starts over.

  Implements [[tasks/mobpit-materials]]

  * chore(game): snow with drifts, grain and glints

  Snow in the sun was a flat white, and on paving a flat grey with black joints.
  All snow that lies has one surface now: wind draws it out in drifts, it is of
  clods and grains, some of its crystals mirror the sun into the eye and keep their
  place, it is brighter toward the sun, and it fills the joints of paths. It is
  exposed so that its texture shows. After the snow of wobble-fx (MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): a ring around the winter sun, and flakes that flash

  Over lying snow the ice in the air draws the ring of 22 degrees around the sun,
  with a bright spot at each side. Falling snow is brighter against the sun, and
  some flakes flash as they turn. After wobble-fx (MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): a glow around what is brighter than white

  Lanterns, fires, the sun on water and glints on snow spill light into the frame,
  as they do in a lens. It is the five-level bloom that the engine has, before the
  highlights roll off. Snow in the sun stays just under the level that glows. Taken
  from Overclock.js (MIT), which does the same.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): widen the highlights of fine relief

  Relief finer than a pixel faces many ways, so what it mirrors gets as wide as all
  of them (Tokuyoshi and Kaplanyan 2019, as in Overclock.js, MIT). Wet moss beside
  a waterfall has fewer white specks.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): fade the grit of rock by pixels, not by distance

  The relief of rock was finer than the pixels that its slope is taken from, and
  broke into blocks of two by one. Each size of grit now leaves the relief once a
  grain is about three pixels wide, and the colour later. MapSynth
  (https://github.com/xirtus/Mapsynth) fades its layers this way; no code is from it.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): sun through falling water, and a bow in its mist

  Each facet of a falling sheet was either in the sun or not, so that hard blue
  triangles stood in the white. Light goes through water: both sides have the sun
  now. The mist is bright against the sun, and shows a rainbow away from it. The
  bow is from Overclock.js (MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): water that runs down wet rock, and dark veins in lit leaves

  Wet rock shone all over like plastic. It is dark now where it is damp, and
  glints only where water runs down it in a skin with ripples. Leaves against the
  sun show their veins dark. Both after Ravine
  (https://github.com/diffusionstudio/procedural-webgpu-vegitation, MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): take the slope of rock grit from the noise itself

  It came from the difference between two pixels, so that the light on fine grit
  fell in blocks of four. The noise knows its slope from the same corners that it
  reads anyway, and the grit can stay up to a pixel or two per grain.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): no more squares in the grit of rock and the bubbles of ice

  The cells of the finest noise lay along the faces of the blocks and showed as
  squares. They lie askew now. Icicles take their slopes from the noise as well,
  and their rings are as faint as on real ones. Snow keeps to the facets of a
  rock and does not settle on its grit.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): clear green water in some regions

  All ponds and brooks were brown with peat. In parts of the world, a few rooms
  wide, water comes out of bare rock now: one sees the pebbles through metres of
  it. The numbers are from Ravine
  (https://github.com/diffusionstudio/procedural-webgpu-vegitation, MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): moss in cushions on natural rock

  It was a colour. Now it stands two centimetres off the rock, round towards its
  rim, as in Overclock.js (https://github.com/Cookiebubba/Overclock.js, MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): smooth sand and rock in the distance

  The surface maps had one size only, so ground some metres away was a pattern
  of short dashes that crawled as one walked. Keep the smaller copies that the
  baker makes anyway, down to 64 pixels, and pick them by the size of a pixel on
  the ground. Relief too fine to see becomes roughness. The pack grows by a
  third; frame time stays the same.

  The idea is from MapSynth (https://github.com/xirtus/Mapsynth), no code.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): shadows of clouds on the ground

  A cloud before the sun changed nothing on the ground. Now its shadow moves
  over rooms, trees, water and the plain up to the horizon. A small compute pass
  looks from each place along the light into the picture of the sky that is
  there already, so what one sees before the sun and the shade agree.

  That clouds should do so, and in a map of their own, is from Overclock.js
  (https://github.com/Cookiebubba/Overclock.js), no code.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): a floor of leaves in the woods

  A scan of bare earth covered four fifths of the leaves and moss that were
  drawn there, and where it gave way to one of rock black patches stood out. It
  is left out in a wood now, and fades where two scans meet.

  The leaves lie upon each other, shade what is under them, and lean and curl.
  Twigs lie among them. Autumn lays bright ones over the moss. At the edge of a
  path there are fewer, not fainter ones.

  That every piece comes to rest on those before it, and looks as old as it has
  lain, is from MapSynth (https://github.com/xirtus/Mapsynth); its code is not
  used.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): ferns keep their leaflets from afar

  A fern became a solid outline as soon as a leaflet was smaller than a dozen
  pixels, for the width of a frond was counted five times too large. Now one
  pair of leaflets stands for two or four, as the leaves of a crown do. Their
  shadows have leaflets too.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): moss is made of shoots

  Up close moss was a smudge of two greens. Now it shows stars of small leaves,
  on the ground of a wood and on rock, and its clumps have relief. Twigs have
  kinks instead of waves.

  That a cushion is worth drawing shoot by shoot near the eye is from Ravine
  (https://github.com/diffusionstudio/procedural-webgpu-vegitation, MIT), which
  builds them of triangles; here they are drawn, and none of its code is used.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): lamps glow in rain and fog

  The air around the lamps and lit windows of a town was as dark in fog as on a
  clear night. Now drops throw some of their light toward the eye. What a ray
  gathers of a lamp has a closed form, so there are no steps along it.

  What the pass shares with the mist of the woods is in `wood::veil` and
  `wood::air_program`.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): ivy and lianas on old trees

  Half of the old trees, and some oaks and elms, bear ivy now: woody stems that
  wind up the bark, leaves that hang over one another like tiles, strands from
  the lower limbs and lianas between them. It is a plant of its own on the root
  of its tree, so that it stays green in autumn and burns with the rest.

  The idea is from Ravine (MIT, (c) 2026 Diffusion Studio Inc.), whose trees
  carry climbers and hanging roots; the way of growing it is ours.

  Snow lies on ferns too.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): side shoots of twigs, and shadows of clouds from any height

  Found in review of #568:
  - Side shoots of twigs were shaded by the main one and came out black.
  - The shadow of a cloud moved with the height of the camera until the next
    picture of the sky.
  - What lies on the floor of a wood ended at once at 26 m in wet weather.
  - Snow still roughened earth that a blast had laid bare.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): shadows of clouds stay in place in a long game

  The drift of the air has a vertical part that grows with time. It has nothing
  to do with how high the clouds were over the eye when a picture of the sky was
  begun.

  Implements [[tasks/mobpit-open-techniques]]

* feat(game): polish Mob Pit's WebGPU firearms, sound and training grounds (#571)

  * perf(game): cull hidden firearm geometry and bound the WebGPU focus pass

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): articulate procedural glove joints and follow the bolt and magazine

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): light firearms from the scene and shade each discharge in WebGPU

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): time weapon sounds to their travel and shape impacts and stereo cues

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): make Warden searches fair and tune pressure across practice tiers

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): simplify small foreground details on software WebGPU

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): skip unused practice terrain and wait for the first software picture

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): add sunlit range markers and target shadows and fix grazing wall clips

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): keep the sight and control hints clear on small screens

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): shade timber, stone and folded cargo steel with baked ground contact

  Implements [[tasks/mobpit-fps-polish]]

  * refactor(game): group triangle arrays and align sign brackets to their panels

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): keep recoil, scope sway and shot directions on the gameplay clock

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): share training pipelines and streamline software WebGPU player materials

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): replicate Fathom Yard opponents across the full firing lane

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): build an articulated Warden with synchronized steps and visible warnings

  Implements [[tasks/mobpit-fps-polish]]

  * docs(game): explain practice cues, rendering choices and open source references

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): skip character downloads for procedural first-person practice

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): carry pellet exits and cover damage across practice reports

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): align the shotgun reticle and pellet spread with room commands

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): reuse one lit character pipeline for the grid on software WebGPU

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): preview fitted ranges and keep the workbench in sync through swaps

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): keep the firing line clear and responsive as other players arrive

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): respect the effects level on the first shot and preserve quiet transients

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): cull back faces on procedural firearms and validate winding including the flash

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): shade the scope objective and eyepiece and improve reflex dot contrast

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): keep spectator controls live when another player queues for a duel

  Implements [[tasks/mobpit-fps-polish]]

  * feat(game): carry surface-specific debris and grenade plumes through WebGPU

  Implements [[tasks/mobpit-fps-polish]]

  * refactor(game): use typed training triangles and name the terrain sheet key

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): prepare scope and impact pipelines before live fire on the range and yard

  Implements [[tasks/mobpit-fps-polish]]

  * perf(game): share detailed wardrobe materials on software WebGPU

  Implements [[tasks/mobpit-fps-polish]]

  * fix(game): preserve firearm levels on high sample rate devices

  Implements [[tasks/mobpit-fps-polish]]

  * refactor(game): keep the optional wardrobe preload and download in sync

  Implements [[tasks/mobpit-fps-polish]]

  * test(game): wait for WebGPU camera frames before sampling the fissure

  Implements [[tasks/mobpit-fps-polish]]


See full diff: [v5.13.5...v5.14.0](https://github.com/hops-ops/distributed/compare/v5.13.5...v5.14.0)
