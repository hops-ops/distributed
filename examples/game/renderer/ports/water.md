# WateryJS and AnyWater ports

Source revisions

- [WateryJS 0.8.4 at `3218d932d4525248f0940272cbab082c363b7e18`](https://github.com/maxliebscher/WateryJS/tree/3218d932d4525248f0940272cbab082c363b7e18)
- [AnyWater at `071bc0677d5ba1b7ea256d70b07f2433492bf678`](https://github.com/apekshik/anywater/tree/071bc0677d5ba1b7ea256d70b07f2433492bf678)

Both projects are MIT-licensed. AnyWater identifies Ultra Water and Hash without Sine as influences on its vendored ocean implementation. The third-party notices in the world crate preserve the upstream attributions. The port uses procedural fields, numerical techniques and original Mob Pit geometry and materials. The upstream standalone scenes, prerecorded caches, orca model, films and Blender/Unreal tooling remain separate.

## Runtime architecture

`distributed_game_world::water` is renderer-independent Rust. The Mob Pit adapter is `src/hydrology.rs` and `src/render/water.rs`. The server and prediction share `water::Basin` and `Inlet` through the room drainage survey. A physical, walkable channel is carved into the authoritative terrain, with a low water datum at −0.48 m, a continuous regional water field from rain and meltwater, and a surveyed reef floor extending to −3.6 m. Supports, ramps, platforms and trench lips preserve their clearance. Inlets meet across room cuts. The renderer clips that same surveyed triangle grid against the free surface, with a thin extra margin for WebGPU swash and retained water. The resident water tiles form one connected draw so reflections and refraction read a single pre-water color/depth capture. The Babylon WebGL 2 fallback clips the same visible triangles at the same water level, with simplified water shading.

The streamed WebGPU sheet sends five floats per vertex. They encode horizontal position, signed depth, sea exposure and flow. The vertex shader reconstructs the phase from the bounded batch origin, so the wave field stays fixed when the player crosses a room boundary. The shared draw uses the continuous room-corner water field, with matching boundary samples on adjacent rooms.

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

`water::shore` ports the priority-flood drainage survey, the separate capillary-supported wet film, retained depressions, porous sand stores, and the foam transfer/supply/rinse equations. The live four controls are amount left behind, lifetime, wash-off and absorption. A loaded room owns a 40 × 40 cell shore history. The bounded cache keeps up to 49 histories, with a persistent room-phase lookup. Weather and moving swash fronts flood the cells, deposit foam during retreat, drain surface water, fill and drain pore water, and preserve a wet film after the retreat. Room registration builds the depression survey only once per cached room. The first observation of an exposed bank samples the current, six-second-old and eighteen-second-old catchment stages, analytically restoring recent wetting and stranded foam in one pass without additional stepping frames. Ground and water shaders sample the same history, including across the room cut. Retained pool depth is bounded by the surveyed spill height, so connected banks drain below the nominal datum and the full high-water envelope wets and dries correctly. Exposed unfrozen soil shows patchy stranded foam that fades with the independently stored wet film. The water shading blends the downhill derivative across the same 3.2 m handoff apron used by the gameplay contact. The active front footprint and sampled room temperatures also feed the water ripple and bank wetness shading. Static manual weather controls optical wetting while the shared catchment field continues updating the actual level.

`IceColumn` advances water temperature, thermal resistance, snow insulation, thickness and melt film. Cold weather freezes quiet shallows preferentially, channels resist freezing, and player impacts fracture thin ice. The same shoreline state drives optical ice cover, cracks and snowfall. The excavated bed is the walkable gameplay surface beneath the visual water and ice.

### Interaction and optics

`water::interaction` provides a fixed-size world-anchored impact ring, sediment transport, a Kelvin wake envelope, potential flow/lee vortices around a stone, and the hull probes. The Mob Pit controller feeds descending/walking foot positions and impact events to the water. Splash origins and wet-foot contact tests use the current room water level. The shader uses moving ring packets for surface displacement and slope, drifting sediment and rain-driven ripple slopes. `water/splash.rs` draws a bounded pool of contact sheets and airborne droplets for walking, jumping and impacts, and respects the reduced-motion control. The connected water pass uses depth-aware refraction into the visible floor, Beer–Lambert absorption, caustic focusing and screen-space reflection tracing against the captured scene with atmospheric panorama fallback. The focused caustics, light shafts and direct glints respond to the cloud-attenuated direct solar beam. Spectral normals, Fresnel reflectance, roughness, whitecaps and sediment complete the surface shading. Foam near the bank is a narrow moving lace pattern modulated by deposited coverage, and dark wet sand remains after the water retracts.

`water::optics` exposes Lagoon, River, Pond, Ocean, Moor and Glacier presets with the upstream pigment and parameter values, Snell/Fresnel interface queries, Beer–Lambert water-column color, and inverse ray transit to a bed receiver with the caustic magnification Jacobian.

### Submerged cameras and working skiffs

The underwater pass is enabled by the camera's actual position relative to the local water field and surveyed bed. A late WebGPU material captures the current scene colour and depth, then reconstructs each view ray and clips its optical path at the visible geometry or free surface. Colour-dependent absorption, scattered light, a small depth-checked refractive distortion, projected caustics on the reconstructed surfaces and analytically integrated sunlight shafts respond to clarity, temperature, camera depth, clouds and daylight. The same frame supplies a bounded batch of 384 suspended plankton and rising bubbles. Their world-periodic positions remain stable through room rebases. Reduced motion freezes their clock and disables the moving distortion.

The `water::boats::vessel_pose` model fits a waterline to nine probes of the actual surface and bed, producing heave, pitch, roll and submerged fraction. The WebGPU adapter uses the same spectral clock and periodic phase as the water surface and incorporates nearby breaking crest support at each hull probe. A common detailed clinker skiff mesh has individual strakes, a curved keel and bow, gunwale, open interior, ribs, floorboards, benches, stowed oars, metal oarlocks and mooring hardware. The avatar's seated rowing motion follows the waterline. At most ten nearby vessels are detailed. Each moving boat emits short world-anchored wake rings at its wetted stern using `water::boats::Wake`. They retain their emission position and spread laterally after a turn or stop. Their vertices follow the same live catchment stage and spectral cascade lookup as the connected surface. A sixteen-sector wet-footprint survey fades the strips over dry shores and ice. Wakes fade over six seconds, and individual stern contacts also enter the existing impact and splash field.

### Breaking waves and run-up

`water::breaker::Breaker` uses the surveyed depth, bed grade, sea exposure and sea-state spectrum to determine the depth-limited crest height, shoreward travel, period, curl and foam. The continuous cubic material profile folds over itself during the plunging phase. The streamed renderer surveys the nearby loaded shoreline, selects up to twelve spaced crest sites and renders their curved surfaces from one resident GPU batch. The actual bed and current regional water field position each wave, and intact ice suppresses crests. A second batch draws wind-blown ballistic spindrift. On each detected collapse a water contact enters the existing splash field. Up to four local 10 × 14 `SwashGrid` patches receive water and momentum from the collapse and advect their run-up and foam over the surveyed bed. The patch integrates at a bounded cadence and renders the excess wet sheet independently of the shared ocean surface.

### Falling water and plunge pools

The waterfall follows its surveyed spring lip, discharge and tailwater height. The liquid curtain narrows at low supply and advects nested irregular ribbons along the acceleration chart. Broad folds become finer turbulent, aerated water toward the plunge. Broken foam islands and outward tongues blend into the pool at impact. Small ballistic droplets and expanding vapour parcels share the authoritative discharge, freeze fraction and calving impulse. Each parcel's vertex trajectory and fragment lifetime use the same seeded card values. Solar reflection, cloud-filtered diffuse light and cool moonlight shade the liquid and mist. The remaining liquid lanes withdraw as the frozen curtain grows.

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
| W03/R04, lagoon/snell/optics, `transit.js`, `optics.js`, `lagoon/caustics.js` | Physical interface/refraction/extinction, bed entry and inverse focusing, analytic sky reflection, caustic and sediment field | Above- and below-water cameras, depth-aware visible floor, refraction, extinction, caustics and submerged shafts |
| W04/falls, `plunge.js`, `ice/cascade.js` | Metric weir/ballistic sheet contraction, plunge energy, frozen cascade growth/thaw | Live surveyed spring outlets, animated aerated curtains, plunge foam and mist, and frozen cascade geometry |
| W05/wind/rain, `weather.js`, `impacts.js`, `sediment.js` | Weather spectrum energy and rate, rain rings, world-anchored impacts and sediment | Live surface, airborne spray, foot contacts and weather |
| W06/freeze and ice-contact, `ice/thermal.js`, `ice/fracture.js`, `ice/floes.js` | Column heat balance and hysteresis, thickness-squared load thresholds, seeded Voronoi floe partition, load release/drift/reconnect | Live thermal cover and impact fracture mask. Solid floe instances are available as numerical host data |
| W08/breaking wave, W09/surf, `breaker.js`, `swash/solver.js`, `column.js` | Folded breaker column intersection and conservative nonlinear shallow-water solver with hydraulic reconstruction, foam advection, drag and infiltration | Live depth-limited 3D crest meshes, plunging tubes, wind-driven spindrift and bounded surveyed `SwashGrid` run-up domains |
| W10/ford, `footprints.js`, `interaction.js`, `sediment.js`, AnyWater impact prototype | Bounded contact history, surface packets and sediment advection | Live response to footsteps and game impacts |
| W11/network, `network.js` | Reservoir volume, free/drowned weirs, fractional delayed packets and order-independent donor limiting | Host API. Mob Pit uses seeded physical drainage and shared inlets. Dynamic reservoirs are available through the independent network API |
| R01/R02/skiff/swell, `buoyancy.js`, `offshore/probes.js`, `skiff/wake.js` and AnyWater virtual hull | Probe-based position and hull tilt, Kelvin wake | Nine-probe live skiff pose, seated rider and world-anchored dissipating wake rings |
| Icicles, `ice/icicles.js` | Growth driven by temperature and collected drips, root/tip and falling-drop trajectory | Host API |
| Glacier and pack, `ice/calving.js`, `ice/pack.js`, `ice/front.js` | Deterministic ballistic calving with exact impact time, Archimedean floating pose, pack partitions and leads | Host API for authored ice domains |

The numerical solvers use independent Rust data structures. Mob Pit integrates the shared excavated terrain, a connected surface, both camera media, shoreline memory, optical ice, contact spray, surveyed breaking waves, local run-up and playable skiffs. The procedural environment retains the authoritative character movement and room topology.

## Verification and budget

Reference-style Rust tests cover the source drainage-diagonal fixture (`test/drainage.test.mjs`), the Fourier sum against direct evaluation (`offshore/spectrum.js`), loop periodicity and nonzero variance in all four bands, shallow dispersion and pressure, AnyWater foam retention/rinse controls on the same sequence, finite film/pore stores after retreat, thermal freeze/fracture/melt, exact Fresnel and Snell cone, bed-receiver entry, conservative swash and delayed-water volume, folded water intervals, interaction wrap and expiry, hull probe and stone flow, ice partition area and release, calving entry, thawing icicles and preset optical values. Additional tests cover depth-limited folding breakers with one collapse crossing per cycle, actual-datum nine-probe hull poses and persistent wake spread and decay. These are independent numerical and source-equation fixtures.

```bash
cargo test -p distributed_game_world --lib water::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib hydrology
```

The simulation tests alternate player inputs across three active authorities and compare each result with the single-player prediction cache. They also cover jumping from below the water table, dashing uphill, a blocked ledge and thin obstacles. The renderer tests cover distant signed-coordinate seams, contiguous sea occurrence, flooded room samples, clipped bank extensions, trench exclusion and preserved rebased depth/phase. The browser tests `mobpit-habitats-browser.mjs`, `mobpit-fallback-water-browser.mjs` and `mobpit-habitat-controls-browser.mjs` exercise waterway authority handoffs and local wave controls. The GPU wave state is bounded by four 32² cascades. The shore atlas retains up to 49 room histories with 40×40 cells per room. Resident shore updates target 10 Hz with a deterministic per-room phase. The invariant ice survey is cached at registration and its seasonal cover refreshes independently every four seconds; changed cracks and level headers are uploaded immediately. Wave transforms target up to 30 Hz. The render batch and detail follow streamed room visibility.

The [passage survey](../../client/src/mobpit/map-passage.ts) traces the same half-metre triangles through each opening and across its banks. Both clients distinguish a submerged route from mixed ground, a dry route and a missing section of bed. A map measurement excludes animated wave crests. At the default meadow's eastern opening, depth increases from 56 cm at the boundary to as much as 71 cm along the route, with dry shoulders on either side.
