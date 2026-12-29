### What's changed in v5.14.1

* chore(game): headlamps, white water, cliffs with their own rock, bark, ferns (#573)

  * chore(game): wind drives loose snow over the ground

  Long ribbons wander over snow, bare ground and paths when the wind is stiff,
  in gusts, and go with the drift of the clouds. After wobble-fx (MIT, (c) 2026
  dxu), whose ribbons these are; ours are drawn on the ground alone.

  Ferns under snow no longer glow green.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): white water churns where a fall comes down

  Round heads of water, from the size of an arm down to that of a fingertip,
  stand up in heaps, turn over all the time and drift out as islands. Less water
  makes less of it. After Overclock.js (MIT, (c) 2026 The engine contributors).

  The falling sheets go over into the foam instead of ending in a straight cut.
  No lilies float where the water comes down, and no cobbles lie there.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): sheets of water stand up where something falls in

  A stroke, a jump, a car or a falling stone throws up a thin sheet that opens
  like a crown, tears at its thin spots and falls back, between the droplets that
  were there. After wobble-fx (MIT, (c) 2026 dxu); here each piece flies by a
  formula, so nothing is kept from one frame to the next.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): a stroke leaves a pale edge instead of a blue disc

  How far a stroke reached was a filled fan in glowing blue, over grass, water
  and whoever stood there. Now it is a thin edge that fades while the blade
  swings, as dark as the hour.

  What a stroke, a slam and a splash need is asked for with the first picture:
  the first of each came without its marker or sheet of water.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): cliffs show their own rock instead of a smeared scan

  A scanned rock lay over every cliff, projected from above, so each of its
  texels ran down the face: granite, sandstone, slate and basalt all looked
  like fur. The scans now stay on the ground.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): slate splits, sandstone is cross-bedded, sunlit ground lights shade

  Slate was a purple blur: it now breaks off in flat sheets of uneven
  thickness, with rust where water seeps out. The thin layers in a bed of
  sandstone lie aslant, each bed its own way. Weathered basalt is lighter.

  Ground in full sun throws more of its light back, so a wall in shade is no
  longer nearly black beside it.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): less light from the ground under arches

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): scree below the cliffs

  Grass and smooth soil ran right up to the rock. Now what breaks off lies at
  its foot: splinters of three sizes from the same rock, farther out below a
  higher face, in fans, and hardly uphill. The simulation surveys it once for
  each room, so grass and fire keep off it too. That it gathers below steep
  rock is after Overclock.js (MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): bark splits along the trunk

  Oak, elm, acacia and old trees looked covered in kernels, since every plate
  of their bark had a dark joint all round. Now splits run up the trunk, part
  and meet again, the oldest are the widest, and fine ones begin between them.
  Up close the bark of all but birches shows its fibres.

  That bark splits as the trunk grows, and where, is after MapSynth; no code
  of it is used.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): quartz veins in slate

  Pale veins cross the sheets of slate, ragged, swelling and running out, and
  stand out a little where they are near. Mineral in old joints is after
  Ravine by Diffusion Studio (MIT).

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): the photo step sees into the shade

  A cliff or a courtyard in the shade came out nearly black beside sunlit
  ground. Now each large dark region gets up to 0.8 stops lighter as a whole and
  keeps its contrast, as an eye or a phone's camera does it. A small map of
  how bright the frame is, smoothed by a guided filter, tells the regions
  apart, so no halo shows at their edges.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): sunlight folds on the bed of shallow water

  The net of bright threads on the bed of ponds and brooks was drawn from the
  borders of cells and looked like cracked glass. Now six ripples bend the
  light, and it is bright where the area it falls on shrinks. The method is
  from Overclock.js (MIT), credited in the shader.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): headlamps light what is ahead of them

  A headlamp only painted a patch on the paving. Now cars, trucks, motorcycles,
  mopeds and bicycles with someone on them are among the lamps of a street: they
  light walls, people and trees, stop at the first house, mirror in wet streets
  and stand as beams in rain and fog. The light that a ray gathers in a beam is
  known without a step on it.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): ferns grow on the stems of old trees

  Clumps of ferns root in the damp side of an old stem, over everybody's head.
  They burn, wither and fall with their tree. The idea is from Ravine by
  Diffusion Studio.

  Implements [[tasks/mobpit-open-techniques]]

  * chore(game): test where beams start, right address of wobble-fx

  Implements [[tasks/mobpit-open-techniques]]

* perf(game): smooth Mob Pit WebGPU play on high-density displays (#569)

  * perf(game): adapt Mob Pit to missed refreshes and pace hidden draws

  Count distinct GPU queue stalls on high-refresh displays. Let the initial shader wait draw at a lower rate under the cover while inputs continue. Add a reproducible 2x camera orbit to perf:webgpu.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): reuse unchanged indoor lighting on the GPU

  Update the moving climate spans around the indoor lighting records. Keep the uniform layout intact and avoid an extra shop allocation and unused ruin search.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): index terrain horizon samples and reuse stationary views

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): start predicted movement on keydown using one saved idle step

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): avoid invalidating HUD styles before the WebGPU canvas read

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): skip sky and terrain shading outside their visible bands

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): skip offscreen resident meshes outside the shadow footprint

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): compress Vesper vertex deltas and verify the Wasm round trip

  [[tasks/mobpit-sustained-frame-time-1]]

  * fix(game): ignore covered frames in quality recovery and keep camera easing on time

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): give WGSL material switches one return on Metal

  Chromium 159 on the M5 Max spent most of the frame in the buildings and foliage passes. Moving the exits outside the switch keeps the same materials and cuts the measured stationary frame time from 72.5 to 8.4 ms at 1318 by 786.

  [[tasks/mobpit-sustained-frame-time-1]]

  * test(game): allow the full Retina run on slow Metal paths

  At 9.3 FPS on the unchanged host the 1,080-frame sweep takes longer than the time allotted for a 360-frame sample. Give each route the same allowance per frame.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): reuse wall and plant detail when the orbit camera turns back

  Keep immutable geometry alive across detail changes with a shared budget for each kind. Invalidate all variants on damage, growth, excavation and replanting. A repeated Coppercross sweep allocated 3.7 MB of new buffers instead of 22.7 MB.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(world): index local masonry and test each wall piece once per ray

  Cache piece bounds and visit each stone in the first bucket it shares with a query. Use a bounded flat grid for compact buildings and a sparse index for spread-out plans. Verify both with rotated and empty plans.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): carve guardian meshes while WebGPU starts

  Share the compiled renderer with a short-lived worker, transfer the vertex streams once and upload on the page. Fall back to local carving when workers are blocked or fail during device recovery.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): let walls and vegetation share one geometry budget

  Keep typed lookups on the owners. Let either scene use the full 48 MiB of retained mesh data when the other would leave most of its allocation unused.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): leave unchanged close-up plants on the GPU

  Rank candidates first and compare their order and requested detail. When the same room still needs the same crowns, retain the mesh and rain sites while continuing to write the visibility mask. Excavation and new catalogues start a fresh selection.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): spread resident skin bounds across city frames

  Draw new residents immediately. Enable per-part culling as the renderer can afford to evaluate their first pose. Reuse existing bounds through outfit changes. A shared vertex allowance still lets one oversized garment progress.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): skip empty roof samples when streaming buildings and trees

  Restrict the roof grid to cell centers reachable by the barycentric test, including its edge tolerance. The revised coverage matched the original on 210,000 triangles.

  [[tasks/mobpit-sustained-frame-time-1]]

  * docs(game): explain local prediction, renderer caches and resident culling

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): speed up daylight ray traversal and local smoothing

  Select the crossing axis before indexing the grid. Reuse the same 32 ray directions, restrict smoothing to adjacent samples and skip unlit lamp passes. Preserve corner order and grid summation order.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): share city wall geometry between lighting and shadows

  Use the spare tangent for static facade data and recover the level from the local vertex height. Keep the pattern seed exact. With the same layout in both passes the renderer only packs the building and its indices once.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): share flat face normals during city construction

  A flat face repeats one normal for each corner. Skip both the temporary allocation and the degenerate first triangle when finding its winding.

  [[tasks/mobpit-sustained-frame-time-1]]

  * fix(game): retain joint data on moving grid masonry

  Select the shared tangent layout only when building solid city fronts. Grid materials have vertex colors disabled too. Preserve their joint data and verify a loose stone visibly moves and returns to its original position.

  [[tasks/mobpit-sustained-frame-time-1]]

  * fix(game): fall back when guardian preparation stalls

  Bound a silent worker to ten seconds and let the renderer carve the meshes locally. Exercise successful transfer, a blocked constructor and termination of a stalled worker across remounts.

  [[tasks/mobpit-sustained-frame-time-1]]

  * test(game): wait for local weather before checking precipitation

  Live sleet can satisfy the rain threshold before the first keyboard override takes effect. Observe each phase on the HUD as well as the original renderer measurements.

  [[tasks/mobpit-sustained-frame-time-1]]

  * test(game): board the channel skiff after the first playable frame

  The boat prompt can appear under the loading screen while the client is sending idle commands. Wait for the same arrival condition as other skiff tests before pressing F. Keep all route and wake checks.

  [[tasks/mobpit-sustained-frame-time-1]]

  * fix(game): refresh the renderer pair together after SvelteKit deploys

  Chrome reused old Wasm and JS on return and normal reload. Hash the two public assets together at build time. Pass the matching URL to wasm-bindgen and share it with preloads and workers. Assert a single revision in signed-in play.

  [[tasks/mobpit-sustained-frame-time-1]]

  * perf(game): share tree and masonry buffers across shadow passes

  Use the existing tangent attribute for pigment on these non-instanced meshes so shadow and color draws hit the same three-rs-wasm geometry entry. Preserve derivative normal mapping for stone finishes, drop the unused tree finish pass and warm the matching layouts.

  Across 64 Metal views the prototype allocated 15.2% fewer buffer bytes with unchanged triangle counts. A separate 18-crossing allocation trace fell from 793 MB to 631 MB.

  [[tasks/mobpit-sustained-frame-time-1]]

  * fix(game): retain sustained GPU pressure over long frame windows

  Measure inactivity from the last visible completion to the next submission. Twelve consecutive software frames can span the timeout without any idle time. Keep the existing reset after covered frames or a real pause.

  Implements [[tasks/mobpit-sustained-frame-time-1]]

  * fix(game): keep the first movement tap fast under input backpressure

  Collapsing duplicate idle inputs cleared the state used to spend a saved command on keydown. Preserve a single step as the queue grows and check the actual prediction both after joining and with room replies held for three seconds.

  Implements [[tasks/mobpit-sustained-frame-time-1]]

  * test(game): delay the player connection during the doorway queue check

  An observer reconnecting to the target could consume the one-shot delay. Use the same player filter as the driving benchmark so the 500 ms wait and the Welcome assertion exercise the intended handoff.

  Verifies [[tasks/mobpit-sustained-frame-time-1]]

  * fix(game): expire frame samples when a tab pauses with a pending draw

  Use the last submission, completion or blocked render attempt to distinguish a paused tab from slow software rendering. Reproduce an identical 13 second wait with a stopped and running loop.

  Implements [[tasks/mobpit-sustained-frame-time-1]]


See full diff: [v5.14.0...v5.14.1](https://github.com/hops-ops/distributed/compare/v5.14.0...v5.14.1)
