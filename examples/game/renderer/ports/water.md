# WateryJS and AnyWater ports

Source revisions

- [WateryJS 0.8.4 at `3218d932d4525248f0940272cbab082c363b7e18`](https://github.com/maxliebscher/WateryJS/tree/3218d932d4525248f0940272cbab082c363b7e18)
- [AnyWater at `071bc0677d5ba1b7ea256d70b07f2433492bf678`](https://github.com/apekshik/anywater/tree/071bc0677d5ba1b7ea256d70b07f2433492bf678)

Both projects are MIT-licensed. AnyWater identifies Ultra Water and Hash without Sine as influences on its vendored ocean implementation. The third-party notices in the world crate preserve the upstream attributions. The port uses procedural fields, numerical techniques and original Mob Pit geometry and materials. The upstream standalone scenes, prerecorded caches, orca model, films and Blender/Unreal tooling remain separate.

## Runtime architecture

`distributed_game_world::water` is renderer-independent Rust. The Mob Pit adapter is `src/hydrology.rs` and `src/render/water.rs`. The server and prediction share `water::Basin` and `Inlet` through the room drainage survey. A physical, walkable channel is carved into the authoritative terrain, with a level free surface at −0.48 m and maximum bed depth 0.72 m below it. Supports, ramps, platforms and trench lips preserve their clearance. Inlets meet across room cuts. The renderer clips that same surveyed triangle grid against the free surface, with a thin extra margin for WebGPU swash and retained water. The resident water tiles form one connected draw so reflections and refraction read a single pre-water color/depth capture. The Babylon WebGL 2 fallback clips the same visible triangles at the same water level, with simplified water shading.

The streamed WebGPU sheet sends five floats per vertex. They encode horizontal position, signed depth, sea exposure and flow. The vertex shader reconstructs the phase from the bounded batch origin, so the wave field stays fixed when the player crosses a room boundary. The shared draw uses one free-surface elevation. Separate room-local climate samples cannot raise a step at the seam.

The WebGPU grid and Babylon WebGL 2 views use a lighter shader. Both maintain up to twelve ripple packets for the local player. Contacts use room coordinates on the same periodic lattice as the surface, so a step stays anchored when the player crosses a boundary or the view rebases. Reduced motion clears the wake. In the WebGPU habitat view, the local footfall also drives optional [stereo splash synthesis](sound.md). Dry steps and idle frames produce no water contact.

### Ocean

`water::spectral` uses four directional JONSWAP Fourier bands (80, 20, 5 and 1.25 m tiles) with finite-depth gravity/capillary dispersion. Long swell and wind sea have independent peaks and random complex coefficients. High-frequency slope detail has an independently seeded spectrum. The periods divide the 1280 m room-phase period, so sampling survives room boundaries, negative coordinates and floating-origin changes. The traveling Fourier modes have a 300 s repeat period. A small-world amplitude scale keeps the waves wadeable.

Eight fields share four complex inverse transforms. The transforms derive height, horizontal displacement, slopes and deformation derivatives. The Jacobian seeds a transported, decaying whitecap field. A CPU inverse reference and bounded 192-mode probe can sample heights synchronously. A nine-point hull probe computes heave, pitch, roll and submergence. Depth-dependent shoaling and dynamic pressure estimates are available to host simulations. Harbor, Windsea and Squall preview profiles vary swell, chop, rate, foam and wind energy. The renderer uses the active weather and frost when a profile is selected.

WebGPU evolves the same coefficient stream in `render/water/fft_rows.wgsl` and `fft_columns.wgsl`. Radix-2 butterflies use workgroup shared memory and then assemble displacement and slope fields. `fft_foam.wgsl` advects the previous history into a ping-pong reservoir. Three compute dispatches advance the wave and foam histories without GPU readback. The CPU FFT provides a fallback if the device rejects the compute pipeline. The renderer deforms its clipped water mesh from the lower cascades and uses all four cascades for shading.

The WebGL 2 habitat client can also consume the native CPU spectrum.
It interpolates two 34×136 RGBA8 frames, each with wrapped borders on
four 32² bands. Together these textures use 36,992 bytes. The CPU update
rate drops from 20 to 10 Hz after three consecutive updates over 2.5 ms.
The grid view and clients without the native module keep simple waves.

### Shorelines and weather

`water::shore` ports the priority-flood drainage survey, the separate capillary-supported wet film, retained depressions, porous sand stores, and the foam transfer/supply/rinse equations. The live four controls are amount left behind, lifetime, wash-off and absorption. A loaded room owns a 40 × 40 cell shore history. The bounded cache keeps up to 49 histories, with a persistent room-phase lookup. Weather and moving swash fronts flood the cells, deposit foam during retreat, drain surface water, fill and drain pore water, and preserve a wet film after the retreat. Room registration builds the depression survey only once per cached room. Ground and water shaders sample the same history, including across the room cut.

`IceColumn` advances water temperature, thermal resistance, snow insulation, thickness and melt film. Cold weather freezes quiet shallows preferentially, channels resist freezing, and player impacts fracture thin ice. The same shoreline state drives optical ice cover, cracks and snowfall. The excavated bed is the walkable gameplay surface beneath the visual water and ice.

### Interaction and optics

`water::interaction` provides a fixed-size world-anchored impact ring, sediment transport, a Kelvin wake envelope, potential flow/lee vortices around a stone, and the hull probes. The Mob Pit controller feeds descending/walking foot positions and impact events to the water. The shader uses moving ring packets for surface displacement and slope, drifting sediment and rain-driven ripple slopes. `water/splash.rs` draws a bounded pool of contact sheets and airborne droplets for walking, jumping and impacts, and respects the reduced-motion control. The connected water pass uses depth-aware refraction into the visible floor, Beer–Lambert absorption, caustic focusing and screen-space reflection tracing against the captured scene with atmospheric panorama fallback. Spectral normals, Fresnel reflectance, roughness, whitecaps and sediment complete the surface shading. Foam near the bank is a narrow moving lace pattern modulated by deposited coverage, and dark wet sand remains after the water retracts.

`water::optics` exposes Lagoon, River, Pond, Ocean, Moor and Glacier presets with the upstream pigment and parameter values, Snell/Fresnel interface queries, Beer–Lambert water-column color, and inverse ray transit to a bed receiver with the caustic magnification Jacobian.

### Playable crossings

The [shared terrain and transition rules](../README.md#how-a-water-crossing-works)
apply across the generated lattice. A wet approach on each bank cuts a
single channel through the gateway. The two authorities share the surveyed
bed in the passage. Both pages draw that bed and advance the avatar's
in-flight step during the transfer. The retained WebGPU sheet keeps its
phase, shore history and local walker identity. The WebGL 2 walker measures
travel in adjacent room coordinates, so wrapping local position at a gate
does not create a second impact. The map reads the same floor triangles.
Waves can change the visible shoreline around the still waterline.

## Catalog coverage

| Upstream study or system | Rust implementation | Mob Pit usage |
| --- | --- | --- |
| AnyWater Harbor/Windsea/Squall and WateryJS W07/open sea, `wind-spectrum.js`, `offshore/spectrum.js`, `web/vendor/sea.js` | Four disjoint directional bands, deterministic traveling coefficients, CPU/GPU FFT, choppy map inverse, foam history, profiles | Live room water, weather and selectable profiles |
| W01/rapids and mangrove current, `stone-current.js`, `stone-head.js`, `reach.js` | Stone potential flow, alternating lee wake and continuous regional current | Flow-driven ripples and regional drainage valleys, with the stone solver available as an independent host API |
| W02/wet shore, R03, `shore-memory.js`, `drainage.js`, AnyWater `shoreline/drainage.py` and `retention.js` | Priority flood, film timing, retained hollows, skin/pore drainage, deposit/rinse/wash controls | Live shore cache, bank material and water shading |
| W03/R04, lagoon/snell/optics, `transit.js`, `optics.js`, `lagoon/caustics.js` | Physical interface/refraction/extinction, bed entry and inverse focusing, analytic sky reflection, caustic and sediment field | Above-water camera, depth-aware visible floor and screen-space reflections |
| W04/falls, `plunge.js`, `ice/cascade.js` | Metric weir/ballistic sheet contraction, plunge energy, frozen cascade growth/thaw | Reusable falling-sheet and frozen-curtain APIs for authored scenes |
| W05/wind/rain, `weather.js`, `impacts.js`, `sediment.js` | Weather spectrum energy and rate, rain rings, world-anchored impacts and sediment | Live surface, airborne spray, foot contacts and weather |
| W06/freeze and ice-contact, `ice/thermal.js`, `ice/fracture.js`, `ice/floes.js` | Column heat balance and hysteresis, thickness-squared load thresholds, seeded Voronoi floe partition, load release/drift/reconnect | Live thermal cover and impact fracture mask. Solid floe instances are available as numerical host data |
| W08/breaking wave, W09/surf, `breaker.js`, `swash/solver.js`, `column.js` | Folded breaker column intersection and conservative nonlinear shallow-water solver with hydraulic reconstruction, foam advection, drag and infiltration | Lightweight grouped runup drives the shore memory. The reusable solver is for an explicitly simulated swash domain |
| W10/ford, `footprints.js`, `interaction.js`, `sediment.js`, AnyWater impact prototype | Bounded contact history, surface packets and sediment advection | Live response to footsteps and game impacts |
| W11/network, `network.js` | Reservoir volume, free/drowned weirs, fractional delayed packets and order-independent donor limiting | Host API. Mob Pit uses seeded physical drainage and shared inlets. Dynamic reservoirs are available through the independent network API |
| R01/R02/skiff/swell, `buoyancy.js`, `offshore/probes.js`, `skiff/wake.js` and AnyWater virtual hull | Probe-based position and hull tilt, Kelvin wake | Host API, including buoyancy diagnostics |
| Icicles, `ice/icicles.js` | Growth driven by temperature and collected drips, root/tip and falling-drop trajectory | Host API |
| Glacier and pack, `ice/calving.js`, `ice/pack.js`, `ice/front.js` | Deterministic ballistic calving with exact impact time, Archimedean floating pose, pack partitions and leads | Host API for authored ice domains |

The numerical solvers use independent Rust data structures. Mob Pit integrates an above-water camera, the shared excavated terrain, a connected surface, shoreline memory, optical ice and contact spray. Separate underwater postprocessing, full breaking-wave tube meshes, authored waterfalls, hull models and bow-spray scenes, reef studies, glacier scenes and dynamic reservoir networks remain independently authored host applications. The procedural environment retains the authoritative character movement and room topology.

## Verification and budget

Reference-style Rust tests cover the source drainage-diagonal fixture (`test/drainage.test.mjs`), the Fourier sum against direct evaluation (`offshore/spectrum.js`), loop periodicity and nonzero variance in all four bands, shallow dispersion and pressure, AnyWater foam retention/rinse controls on the same sequence, finite film/pore stores after retreat, thermal freeze/fracture/melt, exact Fresnel and Snell cone, bed-receiver entry, conservative swash and delayed-water volume, folded water intervals, interaction wrap and expiry, hull probe and stone flow, ice partition area and release, calving entry, thawing icicles and preset optical values. These are independent numerical and source-equation fixtures.

```bash
cargo test -p distributed_game_world --lib water::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib hydrology
```

The simulation tests alternate player inputs across three active authorities and compare each result with the single-player prediction cache. They also cover jumping from below the water table, dashing uphill, a blocked ledge and thin obstacles. The renderer tests cover distant signed-coordinate seams, contiguous sea occurrence, flooded room samples, clipped bank extensions, trench exclusion and preserved rebased depth/phase. The browser tests `mobpit-habitats-browser.mjs`, `mobpit-fallback-water-browser.mjs` and `mobpit-habitat-controls-browser.mjs` exercise waterway authority handoffs and local wave controls. The GPU wave state is bounded by four 32² cascades. The shore atlas retains up to 49 room histories with 40×40 cells per room. Shore updates target 10 Hz and wave transforms up to 30 Hz. The render batch and detail follow streamed room visibility.

The [passage survey](../../client/src/mobpit/map-passage.ts) traces the same half-metre triangles through each opening and across its banks. Both clients distinguish a submerged route from mixed ground, a dry route and a missing section of bed. A map measurement excludes animated wave crests. At the default meadow's eastern opening, depth increases from 56 cm at the boundary to as much as 71 cm along the route, with dry shoulders on either side.
