### What's changed in v5.21.0

* feat(game): add adaptive WebGPU rendering, temporal upscaling and replay tools (#621) (by @patrickleet)

  * Inspect WebGPU passes and replay captured Mob Pit frames locally [[tasks/distributed-render-pipeline]]

  * Plan view dependencies, transient storage and adaptive budgets in Rust [[tasks/distributed-render-pipeline]]

  * Accumulate temporal samples using camera, object and rig motion [[tasks/distributed-render-pipeline]]

  * Batch motion draws, reuse palette bindings and follow loose joints [[tasks/distributed-render-pipeline]]

  * Share the temporal depth sampling offset with post passes [[tasks/distributed-render-pipeline]]

  * feat(game): run a typed film graph with transient target reuse and world-space light probes [[tasks/distributed-render-pipeline]]

  * fix(game): account for overlapping Metal pass timings and delayed avatars [[tasks/distributed-render-pipeline]]

  * feat(three): trace wet reflections and bounce with shadowed air before temporal reconstruction [[tasks/distributed-render-pipeline]]

  * Cluster local lights across Mob Pit surfaces and mist

  Share bounded Rust projection, deterministic WebGPU assignment and the surface response across materials. Keep a full-light reference, forceable overflow, CPU occupancy and isolated scene test for verification.

  [[tasks/distributed-render-pipeline]]

  * Add spatial bounds, watertight terrain meshlets and budgeted page residency [[tasks/distributed-render-pipeline]]

  * Compact WebGPU instance draws against conservative depth and expose forecast budgets [[tasks/distributed-render-pipeline]]

  * Measure terrain LOD error at crossing edges as well as posts [[tasks/distributed-render-pipeline]]

  * Retain stable screen-space LOD under camera jitter and document rendering contracts [[tasks/distributed-render-pipeline]]

  * Select Kestrel batches on GPU, stream mountain meshlets and prefetch Mob Pit terrain [[tasks/distributed-render-pipeline]]

  * Reuse unchanged Kestrel draws and verify camera turns and Grid detail [[tasks/distributed-render-pipeline]]

  * feat(mobpit): light offscreen surfaces and adapt render budgets from frame telemetry [[tasks/distributed-render-pipeline]]

  * Accumulate contact shading with its matching depth sample [[tasks/distributed-render-pipeline]]

  * Keep Kestrel playable if device validation rejects occlusion [[tasks/distributed-render-pipeline]]

  * Restart temporal history on scene source changes [[tasks/distributed-render-pipeline]]

  * Respect reduced motion when illuminating combat effects

  Cover toggling the light of an active blast and the GPU data layout for all supported emitters. Explain local light and hearth behavior in the renderer guide.

  [[tasks/distributed-render-pipeline]]

  * feat(game): track WebGPU allocations, shader creation and transfers on profiled devices [[tasks/distributed-render-pipeline]]

  * Exercise temporal handoffs, prediction and skinned vectors on WebGPU [[tasks/distributed-render-pipeline]]

  * Reject newly revealed background using presented object coverage [[tasks/distributed-render-pipeline]]

  * refactor(game): share visibility and temporal state outside the Three adapter [[tasks/distributed-render-pipeline]]

  * Pack local light indices and fit the Coppercross night scene

  Use two 16-bit indices per storage word. A 512-light list fits the 345 candidates measured on the market camera while keeping device storage near 4 MiB. Exercise both regular and forced-overflow paths in the browser.

  [[tasks/distributed-render-pipeline]]

  * refactor(game): share light selection and cluster data with non-WebGPU clients [[tasks/distributed-render-pipeline]]

  * Scale window illumination with the power of each source

  Bound direct reach between 10 and 16 metres, preserve the full eight metres of wet air and keep the regression warmup inexpensive on software WebGPU.

  [[tasks/distributed-render-pipeline]]

  * Check uncovered geometry in the temporal browser replay [[tasks/distributed-render-pipeline]]

  * Skip empty mountain draws and check indexed batches at each LOD [[tasks/distributed-render-pipeline]]

  * test(game): add repeatable breach, doorway, flight and close portrait views [[tasks/distributed-render-pipeline]]

  * perf(game): bound probe staging and reuse roof and atmosphere surveys [[tasks/distributed-render-pipeline]]

  * Restore resolved detail while softening newly exposed pixels [[tasks/distributed-render-pipeline]]

  * Measure frozen foliage, pan detail and pose residue on WebGPU [[tasks/distributed-render-pipeline]]

  * fix(game): retire frame targets, handle unsupported effects and shade sheltered rooms [[tasks/distributed-render-pipeline]]

  * feat(game): compare matched draws and inspect live recordings and GPU pass output [[tasks/distributed-render-pipeline]]

  * Exercise wet streets with the renderer rain preset

  Use SkyCycle mode 1 so the Coppercross test evaluates the wet material response, the airborne lamp glow and the reduced-motion gate in rain.

  [[tasks/distributed-render-pipeline]]

  * test(game): alternate matched views and publish a local comparison of frames and timings [[tasks/distributed-render-pipeline]]

  * docs(game): explain the Rust render core, adapter lifecycle and replay controls [[tasks/distributed-render-pipeline]]

  * Cull local lights by sub-slice before fetching fragment records

  Pack conservative tile-cone depth exclusions into the four spare bits of each local light index. Surface and wet highlights skip unreachable sub-slices. Fog checks the ray length against the first possible light depth. Direct and overflow lists remain exhaustive.

  Exercise near-eye contacts, edge tangencies, shifted and extreme lenses, and distant points in the final slice with the actual GPU assignment and query shaders.

  [[tasks/distributed-render-pipeline]]

  * fix(game): preserve display and camera changes in replays and respect device budgets [[tasks/distributed-render-pipeline]]

  * perf(game): pack identical motion morphs and narrow mesh indices [[tasks/distributed-render-pipeline]]

  * test(game): isolate subpixel face motion on a frozen rig [[tasks/distributed-render-pipeline]]

  * fix(game): carry motion across compact shading and refresh roof and inlet edits [[tasks/distributed-render-pipeline]]

  * test(game): verify replay cameras, capture compact materials and report matched build costs [[tasks/distributed-render-pipeline]]

  * Shorten dense light loops using spare space in each grid cell

  Build four depth-specific lists in the tail of a cell while the broad list fits. Keep the original entries, order and tags so long rays and overflowing lists use the existing checks. No storage, budget or binding changes.

  Test short list packing, order, empty cells, odd tails, both overflow boundaries, and long rays with actual WebGPU dispatch.

  [[tasks/distributed-render-pipeline]]

  * feat(game): expose replay lighting, history and visibility counters on demand [[tasks/distributed-render-pipeline]]

  * feat(game): measure submitted indirect triangles without another GPU fence [[tasks/distributed-render-pipeline]]

  * fix(three): conserve probe light and shade wet receivers under surviving roofs [[tasks/distributed-render-pipeline]]

  * perf(game): retain static detail and reject exposed color with rotating HDR history [[tasks/distributed-render-pipeline]]

  * feat(game): compare paired GPU blocks and inspect individual frames offline [[tasks/distributed-render-pipeline]]

  * Fuse four conservative depth levels for Kestrel [[tasks/distributed-render-pipeline]]

  Reduce aligned 16×16 tiles in one workgroup. Keep the general overlapping kernel for odd dimensions, unknown view sizes and the rest of a full pyramid. The optional level bound skips expensive coarse mips while leaving boxes visible whenever four cells cannot prove occlusion.

  On Apple Metal, the 512×288 kernel median fell from 29.58 to 4.58 microseconds across 768 samples per variant. On the 1280×720 flight replay, eight paired rounds brought mean moving-frame depth from 0.2580 to 0.0445 ms. The tests check individual mip texels, openings, large boxes, unchanged frames and a camera turn.

  * fix(game): preserve replay pixels across monitors and retire interrupted mounts [[tasks/distributed-render-pipeline]]

  * fix(game): replay authoritative terrain before impacts and validate view inputs [[tasks/distributed-render-pipeline]]

  * feat(three): demonstrate temporal motion and film in a second game client [[tasks/distributed-render-pipeline]]

  * Face heightfield and wedge surfaces outward and verify the lit floor in the 3Rs sample [[tasks/distributed-render-pipeline]]

  * Reset pressure after hidden views and exercise four live budget changes in Wasm [[tasks/distributed-render-pipeline]]

  * Measure full-size replay differences, show paired pass times and account for indirect triangles [[tasks/distributed-render-pipeline]]

  * perf(three): filter five bloom bands in one submission [[tasks/distributed-render-pipeline]]

  Preserve the pinned extraction and full Gaussian profile for Legacy and Ultra. Medium and High filter before each reduction, then reconstruct the tight band with phase-aware interpolation. Release the pyramid when bloom is disabled.

  * Block probe paths at standing walls and decks and invalidate history on streamed masonry swaps [[tasks/distributed-render-pipeline]]

  * Replay companion detail changes on the same pose update as the live worker [[tasks/distributed-render-pipeline]]

  * Explain highlight filtering, memory and reference weights [[tasks/distributed-render-pipeline]]

  * Use current target dimensions and motion vectors during film inspection [[tasks/distributed-render-pipeline]]

  * Reuse temporal history storage when the HDR input changes [[tasks/distributed-render-pipeline]]

  * Compare CPU and live queue timing without WebGPU instrumentation [[tasks/distributed-render-pipeline]]

  * Document the presentation boundary for Distributed Game and reusable 3Rs consumers [[tasks/distributed-render-pipeline]]

  * Link exact reference frames and rebuild the timeline when seeking through edits [[tasks/distributed-render-pipeline]]

  * perf(game): trim forest geometry and simplify leaf shadows [[tasks/distributed-render-pipeline]]

  Keep complete roots together in the resident index buffer. Clip the camera and the two shadow maps without new plots, preserving offscreen casters, wind displacement, snow releases and rebuilt canopy spans. Skip redundant leaf rotations and lobe calculations for shadow silhouettes.

  * Pool matching replay rounds and show latency tails with per-round evidence [[tasks/distributed-render-pipeline]]

  * Inspect actual wet surfaces and refresh probe paths on visible wall replacements [[tasks/distributed-render-pipeline]]

  * Compare temporal sampling on synchronized crops through position corrections

  [[tasks/distributed-render-pipeline]]

  * Select visible lights before projecting their tile bounds [[tasks/distributed-render-pipeline]]

  Reject whole axes only when no tile can pass and fall back to the exact intervals for ambiguous cases. Partition compact scores in bounded batches, retain tied lamps in source order, and pack complete records for the selected lights.

  * Benchmark captured gameplay at a selected frame with stateful warmup [[tasks/distributed-render-pipeline]]

  * Cull covered city soil and keep closed walls opaque [[tasks/distributed-render-pipeline]]

  Use the street slab only when it covers the whole camera-visible bed. Keep snow, excavations, fades and near-plane intersections on the ordinary terrain path.

  Partition static city walls into at most seven material groups in source order. Reuse the resident index and vertex buffers and keep every caster in both shadow passes.

  * Exercise city depth in the render suite and record matched light selection costs [[tasks/distributed-render-pipeline]]

  * Keep completion pressure, light edits and timing samples faithful on paused or busy views [[tasks/distributed-render-pipeline]]

  * Replay accepted worker grids on the original room handoff and document city trade-offs [[tasks/distributed-render-pipeline]]

  * fix(game): clip headlights against the visible city after streaming [[tasks/distributed-render-pipeline]]

  * Exercise the live grenade volume in the Guild Hall comparison [[tasks/distributed-render-pipeline]]

  * Launch offline replays directly and keep the full pass list beside the controls [[tasks/distributed-render-pipeline]]

  * Reject unpaired reports and changes of sampling settings between trials [[tasks/distributed-render-pipeline]]

  * Measure live replay fidelity, grass detail, sampling and visibility in release builds [[tasks/distributed-render-pipeline]]

  * Skip light limits that would leave every source active [[tasks/distributed-render-pipeline]]

  * Tighten light and fog bounds and reject one-sided emission without losing wet reflections [[tasks/distributed-render-pipeline]]

  * fix(game): retain occupied vehicles that can light the view [[tasks/distributed-render-pipeline]]

  * Clear temporal lighting on explicit sun jumps while keeping continuous time smooth [[tasks/distributed-render-pipeline]]

  * Reject temporal history through newly opened walls [[tasks/distributed-render-pipeline]]

  * Use received soil for vehicle handoffs before the next mesh upload [[tasks/distributed-render-pipeline]]

  * Track only moving door leaves and street fixtures [[tasks/distributed-render-pipeline]]

  * Pin renderer fixtures to one candidate and record paired lighting costs [[tasks/distributed-render-pipeline]]

  * Preserve motion of the hull and each oar while boarding and rowing [[tasks/distributed-render-pipeline]]

  * Export synchronized PNG sequences without including readbacks in frame timings [[tasks/distributed-render-pipeline]]

  * Prepare replay wardrobes during GPU setup and retain recorded arrival times [[tasks/distributed-render-pipeline]]

  * Bookmark pictures and timing samples in local renderer comparisons [[tasks/distributed-render-pipeline]]

  * Bound Kestrel tree occlusion with a dry mesh below the surveyed land [[tasks/distributed-render-pipeline]]

  * Validate unsaved comparisons and preserve sequence settings through camera settling [[tasks/distributed-render-pipeline]]

  * Keep terrain eviction order and paused destinations across replay remounts [[tasks/distributed-render-pipeline]]

  * Keep live GPU diagnostics clear of Habitats controls and capture a full comparison window [[tasks/distributed-render-pipeline]]

  * Trace removed fire bowls through clustered light and the probe field [[tasks/distributed-render-pipeline]]

  * Compare motion and fine detail to matched double-resolution spatial renders [[tasks/distributed-render-pipeline]]

  * Reconstruct jittered samples and retain thin details during camera pans [[tasks/distributed-render-pipeline]]

  * Document offline recovery of adaptive tiers and occupied car light visibility [[tasks/distributed-render-pipeline]]

  * Carry watched collisions into the first predicted input after a room handoff [[tasks/distributed-render-pipeline]]

  * Follow the skinned joints of falling stone after a guardian disappears [[tasks/distributed-render-pipeline]]

  * Clip occupied headlights against rooms along each beam across handoffs [[tasks/distributed-render-pipeline]]

  * Switch a cottage hearth and its baked light together while retaining lit glass [[tasks/distributed-render-pipeline]]

  * Reject stale shadow and lamp history and refresh paused headlight spill [[tasks/distributed-render-pipeline]]

  * Load the Vesper rig for the paused headlight regression [[tasks/distributed-render-pipeline]]

  * Reproject wing flex and wipers from the submitted flight poses [[tasks/distributed-render-pipeline]]

  * Send each PNG as one Playwright argument in material regressions [[tasks/distributed-render-pipeline]]

  * Exercise temporal flight cuts, flex and wipers on a real device [[tasks/distributed-render-pipeline]]

  * Record matched WebGPU, live replay and software checks [[tasks/distributed-render-pipeline]]

  * Switch and remember graphics quality from World controls [[tasks/distributed-render-pipeline]]

  * Keep the Mob Pit replay viewer responsive during WebGPU uploads [[tasks/distributed-render-pipeline]]

  Render interactive replays on a dedicated worker with a transferred canvas. Share the presentation code with the page fallback and benchmark, preserve recorded resolution and avatar timing, and hold the submitted frame across pauses and exports.

  * test(js): run GPU profiler fixtures on Node 20 [[tasks/distributed-render-pipeline]]

  * fix(game): preserve compact WebGPU, moving pools and flight rendering after rebase

  Keep the earlier integration of Kestrel, foliage and hearth lighting when replaying the renderer commits. Build the compact exposure path without a pyramid, track stacked excavations and carry independent water reports through vehicle prediction, recording and playback. Retain support for recordings made before pools were added.

  [[tasks/distributed-render-pipeline]]

  * fix(game): retain the lighting controls and avatar environment across main's renderer update [[tasks/distributed-render-pipeline]]

  * Reuse per-fragment local light material and view terms [[tasks/distributed-render-pipeline]]

  * Hoist film sampling and pair exposure taps [[tasks/distributed-render-pipeline]]

  * Gather contact weights across four texels [[tasks/distributed-render-pipeline]]

  * Reuse fixed ray calculations in transport passes [[tasks/distributed-render-pipeline]]

  * perf(game): avoid hidden city surface shading

  Draw nearer city fronts before pavement and shop interiors, and evaluate street patterns only where they contribute. [[tasks/distributed-render-pipeline]]

  * perf(game): reject soil behind pavement and skip faded grain

  Order the continuous street before the ground even when conservatively keeping terrain at the room boundary. Skip generation of fine details when their existing antialias fade is exactly zero. [[tasks/distributed-render-pipeline]]

  * perf(game): reuse soil material inputs and skip invisible grain

  Reuse the gravel texture samples and shoreline weight in the terrain surface-lighting hook, and avoid procedural fine dirt and sand noise when the existing footprint fade is zero. [[tasks/distributed-render-pipeline]]

  * perf(game): sample underlying stone only for mossy walls

  The pavement and other crafts never blend in the underlying regional stone. Compute the UV derivatives in the shared path, and sample the substrate with them only on the mossy wall branch. [[tasks/distributed-render-pipeline]]

  * fix(game): account for filtered rays in adaptive quality and temporal replay [[tasks/distributed-render-pipeline]]

  * perf(game): compact collapsed grass rows before indirect draws [[tasks/distributed-render-pipeline]]

  * perf(game): target sustained forward lighting pressure in Auto [[tasks/distributed-render-pipeline]]

  * perf(game): simplify analytic town lighting on wet streets and mist [[tasks/distributed-render-pipeline]]

  * perf(game): search both ends of avatar hair roots and fix renderer lint [[tasks/distributed-render-pipeline]]

  * perf(game): skip night shadow filtering and project rays once [[tasks/distributed-render-pipeline]]

  * fix(game): use the shared Vesper gameplay pose for temporal motion [[tasks/distributed-render-pipeline]]

  * perf(game): prepare window lights once per building and reuse wet-sky samples [[tasks/distributed-render-pipeline]]


See full diff: [v5.20.2...v5.21.0](https://github.com/hops-ops/distributed/compare/v5.20.2...v5.21.0)
