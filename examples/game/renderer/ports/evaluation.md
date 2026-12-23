# Meridian tooling decisions and Mob Pit evidence

**Use one Rust world description for every client.** The server owns terrain,
colliders, combat, motion and transfers. Renderers consume the same seed,
room coordinates, local geometry and time inputs. They can discard plant
meshes, wave history or cloud buffers without changing a replay.

The [Meridian renderer at 317d9f75](https://github.com/patrickleet/meridian/blob/317d9f75e57e30e12459804243d0afbc21fbb2d2/client/src/world/renderer.ts)
selects Babylon WebGPU or WebGL. The [client manifest](https://github.com/patrickleet/meridian/blob/317d9f75e57e30e12459804243d0afbc21fbb2d2/client/package.json)
pins Babylon 9.30.0, the distributed client 5.1.5 and deterministic Rapier
compat 0.21.0. Its [simulation](https://github.com/patrickleet/meridian/blob/317d9f75e57e30e12459804243d0afbc21fbb2d2/server/sim/Cargo.toml)
uses Rapier 0.36.1 with enhanced determinism. Three.js WebGPU is a proposed
client path in this evaluation. The [playable experiment](../README.md#habitats-experiment)
runs here in Mob Pit, on Rust, WGSL and the
[three-rs-wasm pin](https://github.com/takahirox/three-rs-wasm/tree/e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e)
with a separate Babylon WebGL 2 fallback. No changes to Meridian are required
to play it. The toolkit column refers to the actual `distributed_game`,
`game_sim` and `mobpit_rooms` integration points.

## Decisions

| Item | License | Verdict | Target | Key caveat |
| --- | --- | --- | --- | --- |
| [AllWeatherJS 0.3.0](https://github.com/maxliebscher/AllWeatherJS/tree/8e715ffa6f6e8761f96f9fff88a0ad16f54db00a) | MIT | Port | three-rs-wasm | Integrate climate, sky, clouds and precipitation once per view. Keep visual forecasts separate from replicated weather. |
| [WeedsJS 0.24.1](https://github.com/maxliebscher/WeedsJS/tree/ceb06436d4314594aeea9d988ae9eb51196e37cc) | MIT | Port | three-rs-wasm | This revision has 42 habitats and 180 catalog entries. Gate reef species on depth and exposure. Bound geometry by distance. |
| [WateryJS 0.8.4](https://github.com/maxliebscher/WateryJS/tree/3218d932d4525248f0940272cbab082c363b7e18) | MIT | Port | three-rs-wasm, distributed_game_toolkit | One authoritative bed and waterline. Spectral motion, ice and wetness history remain local. |
| [FireyJS 0.2.0](https://github.com/maxliebscher/FireyJS/tree/93a4c301167d8f60d8373032b76059d18e4183ad) | MIT | Port | three-rs-wasm | Early API. Cap light count and translucent overdraw. Enable stereo audio by gesture. |
| [Shader Skills](https://github.com/gokayfem/shader-skills) | MIT | Done | Three.js WebGPU | [Meridian PR #5](https://github.com/patrickleet/meridian/pull/5) contains the skill under `.agents/skills/shader-art-coding`. It was open at review. No second vendor copy. |
| [Caldera](https://github.com/gokayfem/caldera/tree/fdb4531883a0b3e6bc83e0d16bfedba756676626) | MIT | Port | Asset Pipeline | Bake the 24 material recipes offline. An optional concept crop supplies texture detail. Ship only the chosen pack to the client on demand. |
| [Game Feel Toybox](https://gamefeel.rymajp.com/) | Browser reference, no code grant assumed | Adopt | Three.js WebGPU, three-rs-wasm | Tune visual response only. Input, prediction, replay and network clocks keep advancing. |
| [AnyWater](https://github.com/apekshik/anywater/tree/071bc0677d5ba1b7ea256d70b07f2433492bf678) | MIT original code, separate asset notices | Port | three-rs-wasm | Use shoreline equations, spectral math and hull probes. Exclude the offline scene bakes, caches and third-party assets. |
| [wasmshake 0.10.0](https://github.com/sudo-kw/wasmshake/tree/v0.10.0) | MIT | Adopt | Asset Pipeline | Adopt inspection and attribution. The measured release modules lack relocation metadata. No binary transformation is enabled. |
| [img2threejs 0.3.0](https://github.com/img2threejs/img2threejs/tree/d4a67955a83f4b8c9a2a4da02fe9443f13c560e4) | Apache-2.0 | Skip | Asset Pipeline | Its JS factories and optional external generation need a separate asset review path. The game uses original parametric geometry on known collision footprints. |
| RisingSayak ocean showcase | No repository or reuse grant supplied | Skip | Three.js WebGPU | The CPU-rendered reference gives no live frame budget or integration surface. |

## Implementation boundaries

The four Max Liebscher projects specify the same Three.js peer range,
`>=0.185.1 <0.188`. The inspected WeedsJS manifest develops on 0.187.0.
The other three develop on 0.185.1. For any JS reference comparison, pin a
single compatible Three instance across the renderer, materials and TSL.
See the [weather](https://github.com/maxliebscher/AllWeatherJS/blob/8e715ffa6f6e8761f96f9fff88a0ad16f54db00a/package.json),
[plants](https://github.com/maxliebscher/WeedsJS/blob/ceb06436d4314594aeea9d988ae9eb51196e37cc/package.json),
[water](https://github.com/maxliebscher/WateryJS/blob/3218d932d4525248f0940272cbab082c363b7e18/package.json)
and [fire](https://github.com/maxliebscher/FireyJS/blob/93a4c301167d8f60d8373032b76059d18e4183ad/package.json)
manifests. A JS material, object graph or device cannot be passed to the
Rust renderer as a native mesh. Mob Pit adds none of those npm dependencies.
Its [wgpu 26.0.1 adapter](../README.md#three-rs-wasm-caveats-for-a-later-meridian-port)
uses the stock WebGPU backend. The pinned upstream's vendored wgpu patches
are outside this build.

**Port means selected behavior with a native implementation.** Catalog
coverage, numeric parity and visible game features are different checks.
Mob Pit implements all six systems in the same playable world.
The [atlas](http://localhost:5173/) selects a room, weather and a starting
view. The shared generator takes the same path outside the chosen rooms.

| System | In the WebGPU game | Boundary of this implementation |
| --- | --- | --- |
| Botany | 180 catalog entries, 42 presets, aquatic and terrestrial placement, seasonal organ materials, trained vines, contact and wind | Native geometry differs from upstream. Harvest, gardens and colony editing are host APIs. |
| Materials | 11 regional and craft layers, 24 optional masonry finishes, wet and snowy surfaces | A crop can guide the offline bake. There is no in-game image generator. |
| Weather | Solar lighting, atmospheric scattering, moving clouds, wind, rain, snow, lightning and sound | Weather controls change the local view. Moving fronts and tornadoes have standalone solvers. |
| Hydrology | Shared terrain and waterline, wet room transfers, four spectral bands, shore memory, ice, wakes, and a survey map | Gameplay supports wading. Boats can use the probe API. Ice provides no extra collision surface. |
| Fire | Weather-responsive hearths, smoke, embers, molten cuts, vapor, glow and sound | The original fall volumes are lethal. Flames and spread add no server damage. Workshop and exhaust effects are host APIs. |
| Structures | Authored rules place towers, trees, ramps, decks, arches, temples and exposed rock on simulation footprints | Decorations use the underlying gameplay colliders. Automatic model reconstruction is outside the generator. |

The following notes link to the source inventory and fixtures for each port.

- **WeedsJS and architecture.** [Planting](weeds.md) uses deterministic roots,
  topography, wet-site checks, obstacle masks, distance tiers and wind.
  Species retain their identifiers and ecological metadata. Native mesh
  topology differs from the source. Garden tooling, colony editing and
  harvest APIs are available to hosts. [Architecture](architecture.md) builds
  regional structures and gates on gameplay footprints. Existing images
  can still go through the separate `photo-to-3d-modal` workflow. The
  [img2threejs pipeline](https://github.com/img2threejs/img2threejs/blob/d4a67955a83f4b8c9a2a4da02fe9443f13c560e4/docs/ARCHITECTURE.md)
  would add image analysis and JS output with no automatic guarantee of
  pivot, scale, collision or draw budget. Its Three 0.186.1 development
  pin is compatible with the suite. Runtime fit is the reason to skip it.
- **Caldera.** The [native baker](caldera.md) derives pigment, roughness,
  metalness, height, normals and ambient occlusion. It accepts a concept
  crop and has a fully procedural path. The CLI writes six maps or a packed
  three-plane asset. Keep base color sRGB and the remaining data linear.
  The two embedded 11-layer 64² arrays cost 480,568 bytes with mips.
  Eight plant layers add 43,680 bytes. The optional 192² finish transfers
  442,368 raw bytes. Fetching all 24 would cost 10,616,832 bytes. Preserve
  the previous selection on failure and test the URL and device remount.
- **AllWeatherJS.** [Solar and atmospheric tables](weather.md) bake on the
  build machine. [Clouds, precipitation and runoff](precipitation.md) use
  bounded GPU and particle resources. [Lightning](storm.md) and wind share
  a clock with the vegetation and water. A host can use the front and
  tornado kernels independently. They are outside the normal room cycle.
  The fallback can sample the native sky. Test storm overdraw, wet
  leaves, snowfall, reduced motion and resident memory on lower-end adapters.
- **WateryJS and AnyWater.** The [live water path](water.md) clips the
  physical bed, carries phase across signed room coordinates and caches
  49 shore histories. The WebGPU habitat view computes four 32² spectral
  cascades and maintains decaying whitecaps, capillary wetness and drainage.
  One connected draw reads the scene color and depth. CPU FFT covers a
  failed compute pipeline. WebGL 2 Habitats can sample that CPU spectrum
  at 10–20 Hz. Grid retains the simpler surface. The nine-point buoyancy
  probe is available for a boat host.
  The current avatar wades. [AnyWater's own build](https://github.com/apekshik/anywater/blob/071bc0677d5ba1b7ea256d70b07f2433492bf678/package.json)
  pins Three 0.180.0 and offline Python work. Keep the game independent of
  matched-scene wave caches.
- **FireyJS.** [Combustion](fire.md) includes spread and molten-surface
  solvers, exhaust and workshop recipes. The playable scene uses weather-
  responsive hearths with a shared 30 Hz fuel field, twelve translucent
  slices per source, four local lights and three spatial sound sources.
  Exposed lava uses a shared 7,680-byte field at up to 12 Hz with
  per-frame flow and light on the neighboring walls.
  [Audio](sound.md) runs in a separate, optional Wasm worklet. Fire spread
  that affects players needs a separate deterministic server rule. Check
  dense hearth views at a 16.7 ms frame budget and verify voice cleanup.
- **Game Feel Toybox.** Use its 18 effects as tuning vocabulary. In the
  [WebGPU shell](../../client/src/mobpit/webgpu.ts) and
  [Babylon shell](../../client/src/mobpit/main.ts) pause drawn contact for
  20–30 ms and reserve 80 ms for finishers. Keep player displacement,
  damage and knockback on the authoritative path. Check repeated hits under
  latency, reduced-motion settings, pauses and death during a handoff.
- **wasmshake.** Use `inspect` and `bloat` on the actual release artifacts.
  [Version 0.10.0](https://github.com/sudo-kw/wasmshake/releases/tag/v0.10.0)
  includes bundler support. Analysis of the JS bundle cannot prove a
  synchronous physics entry point is unused. Only consider `--gc-relocs`
  on a build that preserves verified relocation metadata, or
  `--on-cold=split` for isolated optional code with its dependencies loaded
  before a synchronous call. A missing secondary must leave a working
  unsplit path. Never turn a cold call into a trap.

## Size and frame evidence

The following local measurements use the release renderer, the generated
game pure module, the sound guest, the room worker and the installed
Meridian Rapier distribution. Gzip used `gzip -9cn`. The worker runs on the
server. The Rapier row is a comparison from Meridian. Neither belongs in
the Mob Pit renderer download.

| Artifact | Raw bytes | Gzip bytes | Delivery |
| --- | ---: | ---: | --- |
| Mob Pit renderer Wasm | 3,441,983 | 1,756,202 | WebGPU or optional native habitat geometry |
| Mob Pit pures and prediction | 177,865 | 60,774 | Gameplay queries and fallback |
| Environmental sound Wasm | 126,607 | 42,752 | Explicit audio enable |
| Room worker Wasm | 6,932,458 | 1,655,752 | Server |
| Meridian deterministic Rapier compat 0.21.0 | 3,105,893 | 1,173,111 | Standalone bytes, also embedded in the JS compat distribution |

No inspected binary contained `linking` or `reloc.*` sections. The renderer
has 1,690,478 bytes of data section content (49.11%). The retained sizes in
a bloat tree can overlap. They are not estimates of removable bytes.
Measure the final compressed JS for Rapier as well because rewriting only
the sibling Wasm file would miss the inline payload. No pruning or splitting
was applied.

The production Vite build resolves the linked Babylon package and the app
to one copy of the 9.30.0 peer. Importing only the shape builders in use
also removes other registered mesh builders. The compressed WebGL entry
fell from 577.40 to 319.73 kB and its dynamic habitat module from 52.07
to 28.17 kB. The WebGPU page loads a separate 12.36 kB compressed entry.
These are Vite's per-chunk gzip figures. Each game page also needs shared code,
styles and the appropriate Wasm above. The separate launcher uses WebP
captures from the game, with no effect on a direct room load. The WebGL browser test verifies
that meshes from the client and the linked renderer share one prototype.

A headless Chromium session on Apple silicon opened the production atlas,
entered each game through its link and returned to the atlas between
visits. The viewport was 1280×720 at device scale 1. The client recorded
240 animation-frame intervals per view after at least 1.2 seconds of warmup.
Arrival measures time to a playable client. Memory covers the renderer's
Wasm linear buffer and excludes JS, textures, WebGPU allocations and server
memory.

| Starting room | Arrival (ms) | Median / p95 interval (ms) | Longest interval (ms) | Renderer memory (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Meadow Ford | 348 | 8.3 / 10.0 | 12.6 | 95.7 |
| Flooded Ruins | 311 | 8.3 / 9.3 | 11.2 | 92.0 |
| Dawn Grove | 311 | 8.3 / 9.4 | 10.3 | 106.4 |
| Copper Pass | 287 | 8.3 / 9.3 | 10.5 | 103.5 |
| Molten Ravine | 295 | 8.3 / 9.3 | 11.0 | 125.1 |
| Snowline | 312 | 8.3 / 9.7 | 11.4 | 127.6 |
| Storm Islands | 388 | 8.3 / 9.4 | 11.8 | 122.7 |

All seven views used GPU FFT with nine habitat rooms loaded at the end of
each sample. The player walked from Meadow Ford through the north gate onto
dry ground in the adjacent room. These short samples describe local frame
delivery after loading. They cannot establish GPU execution time, performance
under sustained load or a 60 fps guarantee on other devices.

An earlier run facing east in `pit.-1.-2` measured 9.2 ms p95 in Grid and
9.3–9.4 ms in clear, snow and storm conditions in Habitats. A separate
storm run with Waterways open on a 180 m span gave 9.3 ms p95. Actor and
room counts vary across joins, so these measurements cannot isolate the
map's cost. Its 196-tile limit bounds raw RGBA pixels and float samples at
18.2 MiB, excluding canvas, worker and browser overhead.

## Recommended order for Meridian

1. **Baseline and input feel.** Keep the existing skill. Record Wasm size,
   compressed page transfer, first playable frame, p95 frame time and peak
   memory on a named device matrix. Check presentation-only hitstop under
   80 ms one-way latency. No extra prediction corrections, missed inputs or
   session changes during device fallback.
2. **Author materials and immutable site data.** Run the crop, periodicity,
   normal-length, color-space and deterministic bake tests for all 24 recipes.
   Validate scale, UVs and byte counts. A broken pack must roll back cleanly.
   Establish one seed and coordinate contract before populating clients.
3. **Ground, doorways and waterline.** Release server and client generation
   together. Require identical overlap samples, wadeable wet approaches,
   dry supports, valid raycasts and successful wet and dry round trips in
   both renderers. Exercise death, health, a delayed welcome, a failed
   transfer and reconnection. This gate comes before effects.
4. **Vegetation and buildings.** Exercise every preset and distance tier,
   including Coral Garden, at negative and distant addresses. Compare spawn
   clearance, hit geometry, navigation lanes and camera occlusion. Stream
   repeated circuits until room, mesh and heap counts plateau.
5. **Atmosphere, detailed water and fire.** Add each pass separately.
   Compare clear, storm, snow, sunset and many overlapping flames. Require
   p95 within 16.7 ms on each target for a 60 fps tier. Test GPU loss,
   unavailable compute, WebGL 2 and missing optional assets. Control sound
   by gesture and test mute, volume and remount with one active worklet.
6. **Optional Wasm work.** Keep transforms off unless a measured transfer
   or startup gain justifies them. Verify all exports, imports and
   initialization, full prediction and Rapier replay traces, cold and failed
   fetches, recovery and a working unsplit build before changing delivery.

[Run the checks in Mob Pit](../README.md#verify-the-generator). The extended
water survey covered 22,292 rooms and 39,704 shared edges. It compared
31,802,904 paired elevations exactly, verified 17,563 uninterrupted ten-metre
channels and checked 192,804 dry supports. The largest difference between
the moving predicted foot and the sampled floor in that sweep was 0.276 mm.
Live browser checks separately exercise network handoff and rendering.
The WebGL 2 test tracks a wake through the coordinate wrap. The WebGPU
test tracks the player across two wet gates and the room between them.
A 500 ms hold on the first welcome exercises command replay, gait, camera
continuity and depth readings during admission. Both clients also verify
the map sections through a real gate.

In an earlier 14.45 s recorded traversal through three live rooms at
1440×810, the game produced 1,735 animation-frame samples. The median
interval was 8.3 ms, p95 was 9.9 ms and the longest was 10.4 ms. The trace
recorded a 0.1 ms focus change at each gate. Those calls enqueue work
for later frames. Their duration alone excludes upload and GPU execution.
The video captured 60 frames per second. No artificial welcome delay was
applied in that run.

The updated Meadow Ford capture used the same recording format. Over 1,214
samples in 10.11 seconds the walker started dry, reached 72 cm of water,
transferred to `pit.22.-15` while wading and finished on dry terrain.
No frame reported airborne movement. At Molten Ravine the browser test
projects seven sections of the western cut onto the actual canvas. It
requires broad incandescent coverage in at least four sections, while
the player stays alive and grounded on the rim.

In a continuous southbound Snowline run, the local weather changed from
snow to clearing. The player moved from `pit.-9.-11` to `pit.-9.-12`
5.64 seconds into the recording. All 241 movement samples within one
second of the transfer were grounded, with the floor 1.19–1.20 m below
the waterline. The player stepped off a ramp on the far island after
7.79 seconds and finished on dry ground with full health.

The local restart test woke 150 rooms, persisted the state, restarted
celld and measured four players in different rooms for 60 seconds. It then
disabled proximity wake and walked a fifth player through three cold doors.
The release criterion remains **at most 1% dropped ticks per room** and
p99 lateness below 50 ms.

| Run | Stored objects | Time to join | Dropped ticks | p99 late | Cold welcome range |
| --- | ---: | ---: | ---: | ---: | ---: |
| First restart | 19,752 | 208–2,327 ms | 2.28–2.44% | 29–35 ms | 31–85 ms |
| Independent repeat | 19,866 | 172–541 ms | 0.78% | 15–19 ms | 29–149 ms |
| Restart from a copy of the second store after play | 20,525 | 10.3–11.4 s | 0.06–0.17% | 20–32 ms | 38–43 ms |
| Fresh copy of that store, rebuilt worker | 20,525 | 11.5–11.6 s | 0.28–0.39% | 23–27 ms | 35–44 ms |
| Independently aged state, rebuilt worker | 19,637 | 181–588 ms | 0.22–0.78% | 5–8 ms | 19–81 ms |

All fifteen transfers completed. The first run exceeded the tick budget
across all four rooms. The repeat ran after idle test servers had been
stopped. The timing data does not establish a cause. Some worker clocks
show no elapsed time during a synchronous turn, so a zero work percentile
cannot establish the cost of a tick.

On the rebuilt worker with 20,525 objects, four simultaneous joins started
30 seconds after the restarted local service reported healthy. The first room calls came
5.25–5.26 seconds after the requests. The rooms recorded their welcomes
33–66 ms later. Another 6.21–6.34 seconds elapsed before each client
could predict its player. A room recording its welcome does not establish
when the client received it.

A separate connection trace on another copy recorded login tickets in
4–6 ms, sockets opening at 4.0–6.4 seconds and first messages arriving
at 5.9–10.7 seconds. One client retried. The other three were ready to
predict within 0.44 s of receiving the first message. The soak now logs
socket creation, open, first message and player prediction using a single
client clock. Measure service recovery and first-message delivery under
representative host load before making a production capacity claim.

[Third-party notices](../../../../distributed_game_world/THIRD_PARTY_NOTICES.md)
travel with the browser assets. The upstream examples and their bundled
models are excluded.
