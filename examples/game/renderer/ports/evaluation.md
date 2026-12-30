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
client path in this evaluation. The [playable experiment](../README.md#habitats)
runs here in Mob Pit, on Rust, WGSL and the
[three-rs-wasm pin](https://github.com/takahirox/three-rs-wasm/tree/e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e)
with a separate Babylon WebGL 2 fallback. No changes to Meridian are required
to play it. The toolkit column refers to the actual `distributed_game`,
`game_sim` and `mobpit_rooms` integration points.

## Decisions

| Item | License | Verdict | Target | Key caveat |
| --- | --- | --- | --- | --- |
| [RaySynapse 00c8069](https://github.com/georgevibing/raysynapse/tree/00c8069d915d7b508938173d96b9b3f4bd13d932) | MIT | Adopt | Rust and three-rs-wasm | [Plan each view and inspect the result](render-pipeline.md). Keep motion, visibility and local light on the presentation side of a handoff. |
| [AllWeatherJS 0.3.0](https://github.com/maxliebscher/AllWeatherJS/tree/8e715ffa6f6e8761f96f9fff88a0ad16f54db00a) | MIT | Port | three-rs-wasm | Integrate climate, sky, clouds and precipitation once per view. Use the shared clock for travelling rain, lightning and vortices. Keep authored previews local. |
| [WeedsJS 0.24.1](https://github.com/maxliebscher/WeedsJS/tree/ceb06436d4314594aeea9d988ae9eb51196e37cc) | MIT | Port | three-rs-wasm | This revision has 42 habitats and 180 catalog entries. Gate reef species on depth and exposure. Bound geometry by distance. |
| [WateryJS 0.8.4](https://github.com/maxliebscher/WateryJS/tree/3218d932d4525248f0940272cbab082c363b7e18) | MIT | Port | three-rs-wasm, distributed_game_toolkit | One authoritative bed and waterline. Authority and prediction agree on currents, support and ice fractures. Spectral detail is local. |
| [FireyJS 0.2.0](https://github.com/maxliebscher/FireyJS/tree/93a4c301167d8f60d8373032b76059d18e4183ad) | MIT | Port | three-rs-wasm | Early API. Cap light count and translucent overdraw. Enable stereo audio by gesture. |
| [Shader Skills](https://github.com/gokayfem/shader-skills) | MIT | Done | Three.js WebGPU | [Meridian PR #5](https://github.com/patrickleet/meridian/pull/5) contains the skill under `.agents/skills/shader-art-coding`. It was open at review. No second vendor copy. |
| [Caldera](https://github.com/gokayfem/caldera/tree/fdb4531883a0b3e6bc83e0d16bfedba756676626) | MIT | Port | Asset Pipeline | Bake the 24 material recipes offline. An optional concept crop supplies texture detail. Fetch one pack on demand or generate one locally from a crop. |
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
Its [wgpu 26.0.1 adapter](../README.md#pinned-renderer-caveats)
uses the stock WebGPU backend. The pinned upstream's vendored wgpu patches
are outside this build.

**Port means selected behavior with a native implementation.** Catalog
coverage, numeric parity and visible game features are different checks.
Mob Pit implements all six systems in the same playable world.
The [atlas](http://localhost:5173/) selects a room, weather and a starting
view. The shared generator takes the same path outside the chosen rooms.
The [field guide](living-world.md) links each activity to its controls,
implementation and checks in the running game.

| System | In the WebGPU game | Boundary of this implementation |
| --- | --- | --- |
| Botany | 180 catalog entries, 42 habitats, rooted vines, hedges, moss, cultivated plots, harvestable trees, seasonal crowns, regrowth and scars | Organ geometry is native. Harvest and damage are tracked at managed sites and in fire cells, without a network object for every blade. |
| Materials | 11 regional and craft layers, 24 bake recipes, wetness and snow, local image sampling for masonry and facades | A reference supplies color, relief and visible architectural cues. Other faces follow the building grammar. |
| Weather | Solar scattering, spatial showers, wind, travelling fronts, tornadoes, debris, storm lookouts, cloud formations, directed lightning and sound | Local preview controls cannot override server hazards. Procedural weather uses bounded space and time samples. |
| Hydrology | Downhill catchments, snowmelt, filling and draining basins, wet transfers, falls, ice support, fractures and calving, surf, reefs, diving and rowing | Routed stages are analytical. Shape and current drive gameplay. Wave crests, local displacement, shore history and floating debris are visual. |
| Fire | Lightning or laser ignition, burning vegetation, wet fuel, consumption, ember transfer, quenching, damage, recovery, molten cuts, ash, a working smithy and exhaust | Ember transfer and dormant history are bounded. The replicated fire grid has lower resolution than the local effects. |
| Structures | Regional sites, roads, gardens, towers, homes, ramps, decks, temples, authored facades and local GLB export | Gameplay retains surveyed collision footprints. Single-image facades do not recover hidden geometry or produce enterable interiors. |

The following notes link to the source inventory and fixtures for each port.

- **WeedsJS and architecture.** [Planting](weeds.md) uses deterministic roots,
  topography, wet-site checks, obstacle masks, distance tiers and wind.
  Species retain their identifiers and ecological metadata. Native mesh
  topology differs from the source. Farm and orchard actions consume ripe
  crops on the authority and persist regrowth through sleep and handoff.
  [Architecture](architecture.md) surveys water, local plants, slope and
  regional materials before placing roads and buildings. A reference photo
  can guide a native, editable procedural facade. Existing images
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
  [Landscape imports](caldera.md#landscape-materials-from-an-image)
  add twelve 64² layers to each resident array. The pair totals 1,004,824
  bytes. A full local palette and layer packet is 524,275 bytes.
  Eight plant layers add 43,680 bytes. The optional 192² finish transfers
  442,368 raw bytes. Fetching all 24 would cost 10,616,832 bytes. Preserve
  the previous selection on failure and test the URL and device remount.
- **AllWeatherJS.** [Solar and atmospheric tables](weather.md) bake on the
  build machine. [Clouds, precipitation and runoff](precipitation.md) use
  bounded GPU and particle resources. [Lightning](storm.md) and wind share
  a clock with vegetation and water. The live forecast uses the same moving
  fronts as regional snow storage, ignition, wet fuel and vortex hazards.
  The atlas searches signed coordinates for a view of an approaching storm.
  The fallback can sample the native sky. Test storm overdraw, wet
  leaves, snowfall, reduced motion and resident memory on lower-end adapters.
- **WateryJS and AnyWater.** The [live water path](water.md) clips the
  physical bed, carries phase across signed room coordinates and caches
  49 shore histories. The WebGPU habitat view computes four 32² spectral
  cascades and maintains decaying whitecaps, capillary wetness and drainage.
  One connected draw reads the scene color and depth. CPU FFT covers a
  failed compute pipeline. WebGL 2 Habitats can sample that CPU spectrum
  at 10–20 Hz. Grid retains the simpler surface. The authoritative skiff
  checks draft and clearance through each doorway. Nine probes orient its
  hull, oars and passenger on the detailed surface. Players can wade, swim,
  dive, cross ice or fracture it and fall through. [AnyWater's own build](https://github.com/apekshik/anywater/blob/071bc0677d5ba1b7ea256d70b07f2433492bf678/package.json)
  pins Three 0.180.0 and offline Python work. Keep the game independent of
  matched-scene wave caches.
- **FireyJS.** [Combustion](fire.md) includes spread and molten-surface
  solvers, exhaust and workshop recipes. The playable scene uses weather-
  responsive hearths with a shared 30 Hz fuel field, twelve translucent
  slices per source, four native point lights, clustered lighting for
  additional sources and three spatial sound sources.
  Exposed lava uses a shared 7,680-byte field at up to 12 Hz with
  per-frame flow and light on the neighboring walls.
  [Audio](sound.md) runs in a separate, optional Wasm worklet. A separate
  authoritative fire field applies damage and sends bounded downwind
  [embers](seams.md) across active and dormant rooms. Check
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
| Mob Pit renderer Wasm | 5,080,065 | 2,368,440 | WebGPU or optional native habitat geometry |
| Mob Pit pures and prediction | 370,303 | 123,252 | Gameplay queries and fallback |
| Environmental sound Wasm | 162,064 | 55,281 | Explicit audio enable |
| Room worker Wasm | 7,500,887 | 1,830,235 | Server |
| Meridian deterministic Rapier compat 0.21.0 | 3,105,893 | 1,173,111 | Standalone bytes, also embedded in the JS compat distribution |

No inspected binary contained `linking` or `reloc.*` sections. The renderer
has 2,039,686 bytes of data section content (40.15%). The retained sizes in
a bloat tree can overlap. They are not estimates of removable bytes.
Measure the final compressed JS for Rapier as well because rewriting only
the sibling Wasm file would miss the inline payload. No pruning or splitting
was applied.

The production Vite build resolves the linked Babylon package and the app
to one copy of the 9.30.0 peer. Importing only the shape builders in use
also removes other registered mesh builders. The compressed WebGL entry
in the combined build is 319.31 kB and its dynamic habitat module is
28.23 kB. The WebGPU page loads a separate 26.14 kB compressed entry.
These are Vite's per-chunk gzip figures. Each game page also needs shared code,
styles and the appropriate Wasm above. The separate launcher uses WebP
captures from the game. The field guide uses those same images. Its own
HTML, CSS and JavaScript are 1.08, 2.03 and 4.12 kB compressed respectively.
Neither launcher is part of a direct room load. The WebGL browser test verifies
that meshes from the client and the linked renderer share one prototype.

The WebGPU measurements below used headless Chromium on an Apple M5 Max
at 1440×810, device scale 1, with the release Wasm and local development
server. Sampling began at least 790 ms after the client reported playable
and a habitat was resident. Each row covers five seconds of animation-frame
timestamps (600–601 intervals). The skiff row spans a live transfer from
`pit.6.8` into `pit.6.9`. Renderer memory is its Wasm linear buffer at the
end of the sample, excluding JS, textures, GPU allocations and the server.

| View | Rooms at end | Median / p95 interval (ms) | Longest interval (ms) | Renderer memory (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Market Street | 9 | 8.3 / 9.9 | 10.4 | 150.9 |
| Open Channel before boarding | 9 | 8.3 / 9.7 | 10.3 | 147.4 |
| Rowing north with a wake | 9 | 8.3 / 9.7 | 16.8 | 167.7 |
| Reef Garden dive | 9 | 8.3 / 9.7 | 10.4 | 148.8 |
| Storm Road with an anvil front | 8 | 8.3 / 10.0 | 10.4 | 160.1 |
| Ice Crossing under clear skies | 8 | 8.3 / 9.9 | 10.4 | 148.1 |
| Ember Foundry melting steel | 9 | 8.3 / 10.0 | 10.4 | 141.0 |
| Wild Orchard under live weather | 9 | 8.2 / 9.9 | 10.4 | 161.3 |
| Ice Crossing under live weather | 8 | 8.3 / 9.8 | 10.3 | 147.7 |

The moving skiff ended with 791,483 drawn triangles and one interval over
16.7 ms. Earlier short runs included a 191 ms outlier on the water and a
118 ms storm interval. The longer delays did not recur consistently. These
intervals describe local frame delivery, without isolating GPU cost or
establishing sustained 60 fps on other devices.

[The channel test](../../client/tests/mobpit-webgpu-channel.mjs) drives the
boat from `pit.6.8` through `pit.6.9` to `pit.6.10` and back three times,
crossing twelve gates. On the same machine it recorded 10,947 intervals,
8.3 ms median, 9.8 ms p95, 10.2 ms p99 and 16.7 ms maximum. The peak was
960,277 triangles and the renderer held 192.31 MiB at the last turn.
Before splitting dense submerged plants into small patches, an earlier
circuit ended at 252.31 MiB with a 33.2 ms maximum. Other work ran on the
host during that earlier measurement, so a direct timing comparison would
overstate the evidence.

A separate endurance run extended that route to 12 round trips and 48
live transfers. At turn six the Wasm buffer had grown from 179.63 MiB to
193.44 MiB. All 18 subsequent turns measured 193.44 MiB with seven resident
plant rooms and a healthy rider. The 44,172 intervals had a 9.8 ms p95
and 17.3 ms maximum, including the frames around transfers. These are
linear memory capacities. The test does not track GPU memory or establish
a ceiling for other routes.

With `MOBPIT_CHANNEL_TRIPS=12` a second run recorded full health and seven
plant rooms at all 24 turns. It held 195.19 MiB from the fourth turn.
The 44,281 intervals had a 9.7 ms p95 and 26.1 ms maximum. Five exceeded
17.5 ms. The host was also running builds and browser checks during this run.
A final isolated three-trip check on the build with the guide produced
11,235 intervals, 9.1 ms p95, 9.3 ms p99 and 17.3 ms maximum. It ended at
189.25 MiB with all 100 health points and seven resident plant rooms.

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
   dry supports, valid raycasts, skiff and swimmer transitions,
   load-bearing and broken ice, and wet and dry round trips on WebGPU. Exercise death, health, a delayed welcome, a failed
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

[Run the checks in Mob Pit](../README.md#verification). The extended
water survey covered 22,292 rooms and 39,704 shared edges. It compared
31,802,904 paired elevations exactly, verified 17,564 uninterrupted ten-metre
channels, 19,935 flooded door centres, 49,538,254 grades on wet walkable
cells and 170,395 dry obstacle pads. Of 4,096 handoffs, 853 involved
swimming. The sweep also checked 20,849 obstacle raycasts and 22,004 floor
queries. Maximum flotation error over 53,719 swim frames was 0.244 mm.
The largest difference between the moving predicted foot and sampled
floor was 0.276 mm.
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

An earlier Meadow Ford capture used the same recording format. Over 1,214
samples in 10.11 seconds the walker started dry, reached 72 cm of water,
transferred to `pit.22.-15` while wading and finished on dry terrain.
No frame reported airborne movement. At Molten Ravine the browser test
projects seven sections of the western cut onto the actual canvas. It
requires broad incandescent coverage in at least four sections, while
the player stays alive and grounded on the rim.

In a pre-expansion southbound Snowline run, the local weather changed from
snow to clearing. The player moved from `pit.-9.-11` to `pit.-9.-12`
5.64 seconds into the recording. All 241 movement samples within one
second of the transfer were grounded. The floor was 1.19–1.20 m below
the room datum and the waterline was 0.48 m below it, so the crossing
was 71–72 cm deep. The player stepped off a ramp on the far island after
7.79 seconds and finished on dry ground with full health.

### Local restart results

The [aged-store test](../../client/tests/mobpit-soak-headless.test.mjs)
wakes 150 rooms, writes snapshots under load, kills and restarts local
`celld dev` 0.6.2 and measures four players in different rooms for 60
seconds. It then disables proximity wake and walks a fifth player through
three cold doors. The release criterion remains **at most 1% dropped ticks
per room** and **p99 lateness at most 50 ms**. A room recording its welcome
does not establish when the client received it.

| Fresh restart | Stored objects | Join to prediction | Dropped ticks | p99 late | Cold welcome range |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 20,245 | 203–556 ms | 0–0.89% | 20–22 ms | 18–63 ms |
| B | 18,839 | 339–771 ms | 3.00% | 26–31 ms | 88–1,723 ms |
| C | 19,754 | 153–699 ms | 1.28–1.50% | 21–31 ms | 30–58 ms |
| D, with socket tracing | 18,843 | 255–1,556 ms | 0.72% | 13–17 ms | 32–46 ms |
| E | 19,831 | 226–599 ms | 0.89–1.17% | 13–21 ms | 19–77 ms |
| F, eight concurrent activations | 19,216 | 193–394 ms | 25.66–26.55% | 68–88 ms | 41–122 ms |

Every cold transfer completed. B, C, E and F exceeded the dropped-tick budget.
The slowest cold admission in B required replaying 52 inputs. In D the
first player sockets showed simultaneous pauses, including a 472 ms
interval. A burst of host CPU use near the first minute overlapped only
some of the pauses. In E a connection went 482 ms without a message even
though all four original sockets stayed open.

Two diagnostic replays started with copies of D's SQLite store, without
the original runtime cache. A replay with the default 60-second wake timer
recorded no dropped ticks and up to 544 ms without a player socket message.
With the timer at 74 seconds another replay dropped 1.22–1.33% and recorded
a 711 ms interval. Neither reproduced the original minute-one CPU burst.
The timer change was diagnostic only. These results do not isolate a cause.

Limiting concurrent activations to eight in a separate replay of D
kept dropped ticks to 0.11–0.56%. A fresh run using the same limit (F)
missed both thresholds. All four clients saw 14.1–14.5 second gaps starting
about 33 seconds into play. One original socket closed. The analytics
forwarder also reported a locked SQLite database. The evidence does not
establish which operation blocked play. Keep the default settings.

One development-host cost can be reproduced separately. The pinned
[celld SQLite store](https://github.com/denoland/celld/blob/90b43017241f81189453d326d05948f388b34652/crates/celld/local_store.rs#L111-L132)
reads metadata for the entire bucket before [filtering keys by prefix](https://github.com/denoland/celld/blob/90b43017241f81189453d326d05948f388b34652/crates/celld/local_store.rs#L297-L317).
A copy of D at shutdown held 18,847 objects, including 15,186 under
`cells/PitRoom:` and 158 under `cells/RoomEcologyCell:`. A read-only
SQLite probe ran the metadata query, counted the 339 `wake/` keys and
totalled their 25,768 payload bytes. Adding
`WHERE key >= 'wake/' AND key < 'wake0'` before `ORDER BY key` produced
the same result. Median step time fell from 31.05 to 0.19 ms over 16
alternating warm runs per query. These are local SQL timings, excluding
host decoding, concurrent writes, network traffic and game logic.
Investigate prefix filtering in the host before increasing snapshot
frequency. No change to celld or its database is required to play.

The test reports the initial player socket separately from neighbour
watches, measuring silence at the client over the play window. This
includes client scheduling and message delivery. A zero tick-work percentile
can mean the synchronous worker clock did not advance. Measure restart and
handoff latency on the intended fleet before claiming production capacity.

[Third-party notices](../../../../distributed_game_world/THIRD_PARTY_NOTICES.md)
travel with the browser assets. The upstream examples and their bundled
models are excluded.
