# WateryJS and AnyWater ports

Source revisions

- [WateryJS 0.8.4 at `3218d932d4525248f0940272cbab082c363b7e18`](https://github.com/maxliebscher/WateryJS/tree/3218d932d4525248f0940272cbab082c363b7e18)
- [AnyWater at `071bc0677d5ba1b7ea256d70b07f2433492bf678`](https://github.com/apekshik/anywater/tree/071bc0677d5ba1b7ea256d70b07f2433492bf678)

Both projects are MIT-licensed. AnyWater identifies Ultra Water and Hash without Sine as influences on its vendored ocean implementation. The third-party notices in the world crate preserve the upstream attributions. The port uses procedural fields, numerical techniques and original Mob Pit geometry and materials. The upstream standalone scenes, prerecorded caches, orca model, films and Blender/Unreal tooling remain separate.

In WebGPU Habitats, open **World** to select Harbor, Windsea or Squall and tune shoreline foam. **Waterways** (M) shows surveyed depth, passage profiles and load-bearing ice. Use the field guide to locate a dive or waterfall site. For the default seed, `pit.6.8` facing north leads into the deep channel toward `pit.6.9`, and `pit.-9.-16` has a cold spring (`find=fall`). These sites are exercised by the living-world browser tests.

## Runtime architecture

`distributed_game_world::water` is renderer-independent Rust. The Mob Pit adapter is `src/hydrology.rs` and `src/render/water.rs`. The server and prediction share `water::Basin` and `Inlet` through the room drainage survey. A physical, walkable channel is carved into the authoritative terrain, with a low water datum at −0.48 m, a continuous regional water field from rain and meltwater, and a surveyed reef floor extending to −3.6 m. Supports, ramps, platforms and trench lips preserve their clearance. Inlets meet across room cuts. The WebGPU habitat renderer clips that same surveyed triangle grid against the high-water envelope, including the extra 12 cm allowance for swash and the maximum routed rise. The resident water tiles form one connected draw so reflections and refraction read a single pre-water color/depth capture. The Babylon WebGL 2 fallback clips the same visible triangles at the nominal low-water datum and uses simplified water shading.

The streamed WebGPU sheet sends five floats per vertex. They encode horizontal position, signed depth, sea exposure and flow. The vertex shader reconstructs the phase from the bounded batch origin, so the wave field stays fixed when the player crosses a room boundary. The shared draw uses the continuous room-corner water field, with matching boundary samples on adjacent rooms.

The WebGPU grid and Babylon WebGL 2 views use a lighter shader. Both maintain up to twelve ripple packets for the local player. Contacts use room coordinates on the same periodic lattice as the surface, so a step stays anchored when the player crosses a boundary or the view rebases. Reduced motion clears the wake. In the WebGPU habitat view, the local footfall also drives optional [stereo splash synthesis](sound.md). Dry steps and idle frames produce no water contact.

### Ocean

`water::spectral` uses four directional JONSWAP Fourier bands (80, 20, 5 and 1.25 m tiles) with finite-depth gravity/capillary dispersion. Long swell and wind sea have independent peaks and random complex coefficients. High-frequency slope detail has an independently seeded spectrum. The periods divide the 1280 m room-phase period, so sampling survives room boundaries, negative coordinates and floating-origin changes. The traveling Fourier modes have a 300 s repeat period. An amplitude scale fits the waves to the metre-scale world. The authoritative water level and bed determine travel support, and the spectral crests provide moving surface and hull detail.

Eight fields share four complex inverse transforms. The transforms derive height, horizontal displacement, slopes and deformation derivatives. The Jacobian seeds a transported, decaying whitecap field. The shared library exposes a CPU FFT reference and a bounded 192-mode direct probe for host sampling. The live renderer resolves the last uploaded displacement grid through a separate geometry-only inverse FFT, lazily prepared once per wave update when a camera, hull, oar or splash needs it. Its three bands use the same weights, choppy displacement and depth/ice attenuation as the vertex shader. The CPU ocean fallback samples its existing FFT cells. Both use the held upload phase, including frames between the 30 Hz updates. Nine hull probes compute heave, pitch, roll and submergence. Depth-dependent shoaling and dynamic pressure estimates are available to host simulations. Harbor, Windsea and Squall preview profiles vary swell, chop, rate, foam and wind energy. The renderer uses the active weather and frost when a profile is selected.

WebGPU evolves the same coefficient stream in `render/water/fft_rows.wgsl` and `fft_columns.wgsl`. Radix-2 butterflies use workgroup shared memory and then assemble displacement and slope fields. `fft_foam.wgsl` advects the previous history into a ping-pong reservoir. Three compute dispatches advance the wave and foam histories without GPU readback. The CPU FFT provides a fallback if the device rejects the compute pipeline. The renderer deforms its clipped water mesh from the lower cascades and uses all four cascades for shading.

The WebGL 2 habitat client can also consume the native CPU spectrum.
It interpolates two 34×136 RGBA8 frames, each with wrapped borders on
four 32² bands. Together these textures use 36,992 bytes. The CPU update
rate drops from 20 to 10 Hz after three consecutive updates over 2.5 ms.
The grid view and clients without the native module keep simple waves. The Babylon fallback's ripple and survey depths use its nominal displayed level. Automatic swimming and ice support still come from the shared movement simulation, while the interactive skiff, dive controls, surface fractures, waterfall animations, surf and submerged optics described below are features of WebGPU Habitats.

### Routed rain and meltwater

The local runoff hydrograph in `distributed_game_world::ecology::runoff` uses the
native `water::hydraulics::WaterNetwork` solver. Three linked reservoirs stand for
an upland tarn, lake and outlet, with free and drowned weirs and delayed transfers.
Eight cached rainfall profiles integrate the source equations at half-second
intervals over the 192-second weather cycle. Cumulative rain tables permit
bounded queries over any part of a storm.

The [snow budget](../../../../distributed_game_world/src/ecology/runoff/snow.rs)
splits each deposit by the temperature at the source when it fell. Surface
snow becomes opaque after 24 seconds of full precipitation. At 36 seconds
the exposed layer is full and further deposits compact into permanent ice.
A cold catchment retains its snow through subsequent storms. Warmer intervals
can release only the water actually stored. The most recent 96 seconds use
sixteen six-second intervals. Older snow is reconstructed in 16-second
steps over at most eight additional weather cycles. The solver stops earlier
when an empty or saturated pack makes older deposits irrelevant.

Thaw combines those releases with the reservoir network's measured response
to delayed melt. This is a bounded approximation of a changing discharge,
with a nonlinear solver for the reference rain and melt responses. It
requires no continuously ticking upstream room. The live surface shader
interpolates snow and wetness on a rolling 21 × 21 grid at ten-metre spacing.
It shares the same weather samples as fire and the catchment. The packed
field uses 1,792 uniform bytes and prefetches eight samples per frame.

`ecology::Catchment` routes the liquid hydrographs across the regional altitude
survey. Contributions divide among lower neighboring nodes by positive slope and
travel at 5 m/s for up to four 40 m hops. The arrival at an outlet samples weather
at the upstream source and its departure time. This supplies rain-driven rises
and upland meltwater to downstream rooms, including when an upstream authority is
sleeping. The server and predictor use a bounded pure-result cache of these
surveys and interpolate the four shared corner stages. The low-water datum is
−0.48 m with a routed change bounded from −0.04 to +0.26 m. Downhill velocity is
blended across the 3.2 m handoff apron. The current follows the channel contour
inland and includes wind leeway in open water. A packed 9 × 9 current-vector
grid per resident room supplies the surface shader with continuous bilinear
flow. Moving highlight and foam patterns use two overlapping 3.2-second
advection windows so changes in current remain smooth. Wakes and detached ice
follow the live current and water level across cuts. The World panel's live
water forecast plots the next three minutes at four-second intervals for local rain, snow, melt,
overflow and stage. Changing the local weather or solar preview leaves the
authoritative clock and catchment active.

### Shorelines and weather

`water::shore` ports the priority-flood drainage survey, the separate capillary-supported wet film, retained depressions, porous sand stores, and the foam transfer/supply/rinse equations. The live four controls are amount left behind, lifetime, wash-off and absorption. A loaded room owns a 40 × 40 cell shore history. The bounded cache keeps up to 49 histories, with a persistent room-phase lookup. Weather and moving swash fronts flood the cells, deposit foam during retreat, drain surface water, fill and drain pore water, and preserve a wet film after the retreat. Room registration builds the depression survey only once per cached room. An exposed bank observed for the first time or after a gap over 24 seconds samples the current, six-second-old and eighteen-second-old catchment stages. It reconstructs recent wetting and stranded foam analytically in one pass. Ground and water shaders sample the same history, including across the room cut. Retained pool depth is bounded by the surveyed spill height, so connected banks drain below the nominal datum and the full high-water envelope wets and dries correctly. Exposed unfrozen soil shows patchy stranded foam that fades with the independently stored wet film. The active front footprint and sampled room temperatures feed the water ripple and bank wetness shading. Static manual weather controls optical wetting while the shared catchment field continues updating the actual level.

### Marine coasts and reefs

`water::coast` shapes a gentle continental foreshore from marine exposure and
extends its sand deposition continuously across room cuts with a two-sample halo.
Coastal rooms open stretches of their prop layout where the marine shelf meets
dry land, preserving the reserved rocks and landmarks. Inland rivers and
retained pools keep riparian soils. Mesh colors and the WebGPU soil shader use
the same exposure survey. Fine shell sand, a weathered tidemark, damp reflective
fringes and stranded foam follow the routed shoreline. Seeded driftwood and
shells rest on gentle intertidal sand, with up to 40 sampled wrack sites in each
near or middle-detail room. Exposed barriers use the weathered coastal rock
recipes described in [architecture.md](architecture.md).

Open water is a terrain rule. Before placing dry foundations, the host checks
marine exposure at the centre and eight positions up to 16 m away. When
all nine reach 0.8 in an ordinary room without trenches, the room has no
raised hills, dry obstacle pads, ramps or platforms. A mixed coast keeps dry
headlands and clears entirely submerged prop footprints. The shared boundary
samples five positions on each side, three metres inland. If all ten are
marine, an eligible edge opens across its width. Entrances, bosses and
trench-end restrictions continue to apply. At isolated corners a weathered
rock stack makes the remaining 1.6 m collision height visible.

Row north from [Open Channel](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.6.8&weather=clear&hour=14.8&sea=windsea&toward=north)
into 6, 9 and 6, 10. A test also parks a player eight metres off centre in
the handoff apron and rejoins after the host has hibernated.

The outer reef descends to −3.6 m through a graded, continuous bed. The habitat
renderer roots overlapping reef outcrops, branching corals, fluted cups,
broad-leaved algae and kelp in that terrain. Warm marine sites draw tang,
butterflyfish, wrasse or anthias, cold marine sites draw cod and inland pools
draw trout. Up to four schools per room stay within surveyed submerged discs.
Near garden geometry builds in bounded batches as the player approaches, with
39,000 triangles per room at full detail and 10,000 in the far garden. The
complete far mesh remains visible until the near mesh is ready.

### Seasonal ice and fractured leads

The shared `IceSite` evaluates altitude, seasonal snowline, exposure and flow.
Intact ice at sufficient concentration supports walking and skating 1.8 cm
above the current still-water level. Creatures wade, float or stand on intact
ice according to the shared support calculation, and combat uses their actual
vertical position. Quiet highland pools freeze preferentially, and marginal
lochs thaw seasonally. The shoreline tile also uses `IceColumn` to model thermal
resistance, insulation, melt film and optical cover. The authority's contact
grid has 8 × 8 five-metre cells per room. Player loads and dash impacts use the
thickness-dependent fracture model, opening the supporting cell. Fracture state
survives room sleep until its recorded 44-second expiry. Adjoining authorities
share the same contact plates through seam notices and the handoff payload.

The WebGPU ice mesh clips a seeded world-aligned Voronoi partition to the
surveyed cold water and intact contact cells. Visible plates have translucent
tops, faceted fracture edges and small movements toward open water. A fringe of
seeded brash fragments floats just inside fractured rims, with larger and finer
pieces animated by individual bob phases. The middle of the open lead remains
clear for swimming. The water shader uses the same fracture mask to remove
optical ice promptly and reduce wave motion under intact cover.

### Interaction and optics

`water::interaction` provides a fixed-size world-anchored impact ring of sixteen events, sediment transport, a Kelvin wake envelope, potential flow and lee vortices around a stone, and the hull probes. The Mob Pit controller feeds descending/walking foot positions and impact events to the water. Wet-foot contact uses the physical water stage and bed, while rendered splash origins follow the last uploaded wave and shoreline fields. The shader uses moving, elongated ring packets with analytic slopes, drifting sediment and rain-driven ripple slopes. `water/splash.rs` draws a pool of up to 256 contact sheets and airborne droplets for walking, jumping and impacts, and respects the reduced-motion control. The connected water pass uses depth-aware refraction into the visible floor, Beer–Lambert absorption, caustic focusing and screen-space reflection tracing against the captured scene with atmospheric panorama fallback. The focused caustics, light shafts and direct glints respond to the cloud-attenuated direct solar beam. Spectral normals, Fresnel reflectance, roughness, whitecaps and sediment complete the surface shading. Foam near the bank is a narrow moving lace pattern modulated by deposited coverage, and dark wet sand remains after the water retracts.

`water::optics` exposes Lagoon, River, Pond, Ocean, Moor and Glacier presets with the upstream pigment and parameter values, Snell/Fresnel interface queries, Beer–Lambert water-column color, and inverse ray transit to a bed receiver with the caustic magnification Jacobian.

### Submerged cameras and working skiffs

The WebGPU movement controls share the authoritative travel modes. Wading gives
way to swimming when liquid depth exceeds 1.04 m. Press F to board a skiff in
liquid at least 0.42 m deep with space for its hull and F again to leave it.
Boats have a moving centre draft of 0.24 m. The swept 1.52 m clearance radius
tests wall posts, jambs and solids on both sides of an open edge. A separate
24-point underside survey tests the turning keel, including raised decks,
ramps and shoals, before launch or movement. Boarding can seat the craft a
short distance toward deeper water within the player footprint. Glancing
contact attempts a bank-parallel slide and deeper head-on contact stops the
boat. Hold X in water deeper than 1.69 m to dive
toward the surveyed floor and release it to surface. Swimming transitions back
to grounded movement along shelves. V switches between first and third person.
Dash with E on thin ice to fracture the support and enter an open lead.
The same depth, current and fracture state drive native movement and client
prediction through adjacent authorities.

The underwater pass is enabled by the camera's position relative to the sampled drawn surface and shared terrain/deck support. The third-person dive camera follows the body below the surface, with its boom constrained by the authoritative water column and nearby surveyed terrain. A late WebGPU material captures the current scene colour and depth, then reconstructs each view ray and clips its optical path at the visible geometry or free surface. Colour-dependent absorption, scattered light, a small depth-checked refractive distortion, projected caustics on the reconstructed surfaces and analytically integrated sunlight shafts respond to clarity, temperature, camera depth, clouds and daylight. The same frame supplies a bounded batch of 384 suspended plankton and rising bubbles. Their world-periodic positions remain stable through room rebases. Reduced motion freezes their clock and disables the moving distortion.

The `water::boats::vessel_pose` model fits a waterline to nine probes of the actual surface and bed, producing heave, pitch, roll and submerged fraction. The WebGPU adapter samples the same uploaded wave grid, packed bilinear shoreline stage, retained pools, ice, run-up and contact rings used for the water surface. Each hull and oar probe also samples the supporting ridge of nearby folding breakers. Hull pressure is excluded from these buoyancy samples to avoid self-feedback. The separate breaker and local run-up meshes remain visual effects. The camera medium tracks the principal connected sheet, with grid-interpolated probe heights approximating the finely triangulated drawn surface.

The clinker hull has individual strakes, ribs, floorboards, benches,
gunwales, bronze rowlocks and two feathering oars. Grip targets are shared
by the articulated arm solver and the oars. Each blade samples wave and
breaker height at its tip. A small hysteresis band keeps a single catch
from making repeated splashes. The sword hand releases its handle for a
swing. The complete tilted craft including the deployed blades fits the
same 1.52 m swept radius used for boarding, collision and handoffs.

The renderer details up to ten vessels. Relative speed through the water
controls rowing effort, spray and bow compression. The compact
`HullDisplacement` field exchanges volume between the bow wave and an
outer trough. Its analytic gradient bends the normals, foam gathers at
the shoulders and a tapered internal mask keeps the open boat dry. The
water shader reads a header and three vectors per hull, 496 bytes at
full capacity. This short-range displacement affects the drawn surface.
The long-range water level and current remain authoritative.

Each moving boat deposits world-anchored `water::boats::DriftingWake` samples at
its wetted stern. Broken foam fans out in two arms, moves with the sampled
current, remains behind after a turn and dissipates over six seconds. The vertices follow the live
catchment stage and spectral cascades. A sixteen-sector wet-footprint
survey fades the strips over dry shores and ice. The wake pool holds
112 samples. Stern and blade contacts also enter the splash field.

### Breaking waves and run-up

`water::breaker::Breaker` uses the surveyed depth, bed grade, sea exposure and sea-state spectrum to determine the depth-limited crest height, shoreward travel, period, curl and foam. The continuous cubic material profile folds over itself during the plunging phase. The streamed renderer surveys the nearby loaded shoreline, selects up to twelve spaced crest sites and renders their curved surfaces from one resident GPU batch. The seeded incoming swell front keeps the crests in the same traveling phase as sites stream in. Thirteen cross-shore transects with four bed samples each constrain every wave to its actual bed and the current regional stage. Intact ice suppresses crests. A second batch draws up to 84 wind-blown ballistic particles per crest. On each detected collapse a water contact enters the existing splash field. Up to four local 10 × 14 `SwashGrid` patches receive water and momentum from the collapse and advect their run-up and foam over the surveyed bed. The patch integrates at up to 14 Hz and renders the excess wet sheet and its foam independently of the shared ocean surface.

### Falling water and plunge pools

The shared spring collision survey reserves its rock lip and side crags alongside a traversable plunge pool. The waterfall follows its routed catchment discharge and tailwater height. The liquid curtain narrows at low supply and advects nested irregular ribbons along the acceleration chart. Broad folds become finer turbulent, aerated water toward the plunge. Broken foam islands and outward tongues blend into the pool at impact. Small ballistic droplets and expanding vapour parcels follow the routed discharge, seasonal freeze fraction and local calving impulse. Each parcel's vertex trajectory and fragment lifetime use the same seeded card values. Solar reflection, cloud-filtered diffuse light and cool moonlight shade the liquid and mist. The remaining liquid lanes withdraw as the frozen curtain grows. The seasonal cascade uses the native icicle growth model for its hanging tapered columns. During freeze and subsequent thaw, seeded pieces calve from the cliff and follow ballistic trajectories into the plunge pool. The calving model determines entry time, floating pose and decaying impact spray. Detached pieces follow water-relative motion across resident room cuts, stop at shallow banks or intact ice and melt away within 17 seconds of release. The floating fragments are presentation geometry. Authoritative ice collision follows the contact plates.

### Playable crossings

The [shared terrain and transition rules](../README.md#water-crossings-and-surface-interaction)
apply across the generated lattice. A wet approach on each bank cuts a
single channel through the gateway. The two authorities share the surveyed
bed in the passage. Both pages draw that bed and advance the avatar's
in-flight step during the transfer. The retained WebGPU sheet keeps its
phase, shore history and local walker identity. The WebGL 2 walker measures
travel in adjacent room coordinates, so wrapping local position at a gate
preserves its contact history. Both maps read the same floor triangles and
the WebGPU map displays the live routed stage and ice support. Waves can
change the visible shoreline around the still waterline.

## Catalog coverage

| Upstream study or system | Rust implementation | Mob Pit usage |
| --- | --- | --- |
| AnyWater Harbor/Windsea/Squall and WateryJS W07/open sea, `wind-spectrum.js`, `offshore/spectrum.js`, `web/vendor/sea.js` | Four disjoint directional bands, deterministic traveling coefficients, CPU/GPU FFT, choppy map inverse, foam history, profiles | Live room water, weather and selectable profiles |
| W01/rapids and mangrove current, `stone-current.js`, `stone-head.js`, `reach.js` | Stone potential flow, alternating lee wake and continuous regional current | Channel-guided currents, moving river ripples and foam, with the stone solver available as an independent host API |
| W02/wet shore, R03, `shore-memory.js`, `drainage.js`, AnyWater `shoreline/drainage.py` and `retention.js` | Priority flood, film timing, retained hollows, skin/pore drainage, deposit/rinse/wash controls | Live shore cache, capillary films, retained pools, stranded foam, wet marine sand and water shading |
| W03/R04, lagoon/snell/optics, `transit.js`, `optics.js`, `lagoon/caustics.js` | Physical interface/refraction/extinction, bed entry and inverse focusing, analytic sky reflection, caustic and sediment field | Above- and below-water cameras, depth-aware visible floor, refraction, extinction, caustics and submerged shafts |
| W04/falls, `plunge.js`, `ice/cascade.js` | Metric weir/ballistic sheet contraction, plunge energy, frozen cascade growth/thaw | Live surveyed spring outlets, animated aerated curtains, plunge foam and mist, and frozen cascade geometry |
| W05/wind/rain, `weather.js`, `impacts.js`, `sediment.js` | Weather spectrum energy and rate, rain rings, world-anchored impacts and sediment | Live surface, airborne spray, foot contacts and weather |
| W06/freeze and ice-contact, `ice/thermal.js`, `ice/fracture.js`, `ice/floes.js` | Column heat balance and hysteresis, thickness-squared load thresholds, seeded Voronoi floe partition, load release/drift/reconnect | Live load-bearing ice, persisted fractures, continuous floating plates, brash and surface optics |
| W08/breaking wave, W09/surf, `breaker.js`, `swash/solver.js`, `column.js` | Folded breaker column intersection and conservative nonlinear shallow-water solver with hydraulic reconstruction, foam advection, drag and infiltration | Live depth-limited 3D crest meshes, plunging tubes, wind-driven spindrift and bounded surveyed `SwashGrid` run-up domains |
| W10/ford, `footprints.js`, `interaction.js`, `sediment.js`, AnyWater impact prototype | Bounded contact history, surface packets and sediment advection | Live response to footsteps and game impacts |
| W11/network, `network.js` | Reservoir volume, free/drowned weirs, fractional delayed packets and order-independent donor limiting | Live cached tarn, lake and outlet hydrographs route rain and melt through shared catchments into room stages, currents and spring discharge |
| R01/R02/skiff/swell, `buoyancy.js`, `offshore/probes.js`, `skiff/wake.js` and AnyWater virtual hull | Probe-based position and hull tilt, free-surface displacement, Kelvin wake | Nine-probe skiff pose, paired oars with two-bone arm motion, swept keel clearance, bow wave, interior mask and current-driven wakes |
| Icicles, `ice/icicles.js` | Growth driven by temperature and collected drips, root/tip and falling-drop trajectory | Live hanging icicles in frozen spring curtains, with growth following seasonal chill |
| Glacier and pack, `ice/calving.js`, `ice/pack.js`, `ice/front.js` | Deterministic ballistic calving with exact impact time, Archimedean floating pose, pack partitions and leads | Live spring calving and drifting fragments, shared plate outlines and brash around fractured leads. Independent glacier front and pack authoring APIs remain available |

The integrated systems share excavated terrain, routed water and ice state, spring sites, a connected surface, both camera media, shoreline memory, surveyed breaking waves and local run-up. The authority owns the player travel modes, fractures and room topology.

## Verification and budget

Reference-style Rust tests cover the source drainage-diagonal fixture (`test/drainage.test.mjs`), the Fourier sum against direct evaluation (`offshore/spectrum.js`), loop periodicity and nonzero variance in all four bands, shallow dispersion and pressure, AnyWater foam retention/rinse controls on the same sequence, finite film/pore stores after retreat, thermal freeze/fracture/melt, exact Fresnel and Snell cone, bed-receiver entry, conservative swash and delayed-water volume, folded water intervals, interaction wrap and expiry, hull probe and stone flow, ice partition area and release, calving entry, thawing icicles and preset optical values. Additional tests cover depth-limited folding breakers with one collapse crossing per cycle, actual-datum nine-probe hull poses, wake spread/decay and current advection, coast exposure across signed seams and rooted intertidal wrack. The geometry-only FFT matches the native displacement cells for three sea states, including shallow or icy water and wrapped coordinates. Packed shoreline samples and 9 × 9 current grids have signed-seam contracts. Routed catchment fixtures verify delayed upstream melt reaching a dry valley, watershed divides and identical forecasts across room cuts. These are independent numerical and source-equation fixtures.

```bash
cargo test -p distributed_game_world --lib water::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib hydrology
```

The simulation tests alternate player inputs across three active authorities and compare each result with the single-player prediction cache. They also cover jumping from below the water table, dashing uphill, a blocked ledge, thin obstacles, skiff and dive support through a deep gateway, and ice fractures carried through overlapping and sleeping authorities. Skiff tests also exercise keel and raised support, bank-parallel steering, jamb and neighbouring-solid clearance, and launch rejection at shallow shoals. Renderer tests cover distant signed-coordinate seams, contiguous sea occurrence, flooded room samples, clipped bank extensions, trench exclusion, rebased depth and phase, seasonal spring sites, continuous ice outlines, wet-shore clipping and clear fracture lanes. The browser tests `mobpit-habitats-browser.mjs`, `mobpit-fallback-water-browser.mjs` and `mobpit-habitat-controls-browser.mjs` exercise waterway authority handoffs, survey profiles, forecast and wave controls. `mobpit-living-browser.mjs` exercises skiff travel, dives, surfacing, a flooded room transfer, and skating followed by a dash fracture. Its delayed-admission skiff fixture samples the rider, hull and oar pose on both sides of the transfer, verifies pull/return blade contact and bow displacement, checks a dry hull interior, and observes uninterrupted wake history. The GPU wave state is bounded by four 32² cascades. The shore atlas retains up to 49 room histories with 40×40 cells per room. Resident shore updates target 10 Hz with a deterministic per-room phase. The invariant ice survey is cached at registration and its seasonal cover refreshes independently every four seconds. Changed cracks and level headers are uploaded immediately. Floating ice geometry has its own staggered one-second sampling cadence and updates on changed fractures, seasonal phase, water height or fragment motion. Wave transforms target up to 30 Hz. The render batch and detail follow streamed room visibility.

The [passage survey](../../client/src/mobpit/map-passage.ts) traces the same half-metre triangles through each opening and across its banks. Both clients distinguish a submerged route from mixed ground, a dry route and a missing section of bed. The live WebGPU chart also labels supported ice. A map measurement uses the still-water level and surveyed bed, including on a route with a raised deck. In the nominal-datum Babylon fixture the default meadow's eastern opening is 56 cm deep at the boundary and reaches 71 cm along the route, with dry shoulders on either side.
