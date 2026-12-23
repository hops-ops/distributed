# Mob Pit WebGPU renderer

A Mob Pit page on [`distributed_game_three`](../../../distributed_game_three),
the shared `three-rs-wasm` client renderer. The default grid view matches
the Babylon.js page at `/mobpit/`. [Habitats](#habitats-experiment) adds
a procedural WebGPU presentation to the same multiplayer world. This crate is a separate workspace
(`examples/game/renderer`), excluded from the framework workspace and from
`examples/game/server`, because it is a wasm-pack cdylib and
`three-rs-wasm` is edition 2024 and pins Rust 1.100
(`rust-toolchain.toml` here). Scene, camera, mesh, lighting, material,
input and the WebGPU frame loop come from `distributed_game_three`; this
crate keeps `pit_step`, `pit_room` / `terrain` meshes and the JS bindings.

## What runs where

| Work | Where |
|---|---|
| Zone watches, doorway handoffs, `handoffFrame`, `InputPacer` | `client/src/mobpit/client.ts` (target floor during handoff, rollback on failure) |
| Predicted `pit_step` | This crate, `step_components`, called from the page's `predict` hook. The step bypasses the generated scratch buffer. |
| Room meshes (`pit_room`, `terrain`) | This crate, in Rust, for the 5×5 around the authority room. GPU upload goes through `distributed_game_three`. |
| Proximity wake (`roomsInReach`), floor queries (`floorPatch`) and bow path (`laserPath`) | Still the generated pure module inside `client.ts` |
| Scene meshes, fog, lights, camera, HUD projection and combat effects | This crate, in Rust and WebGPU |
| Canvas, keys, network statistics and effects events | `client/src/mobpit/webgpu.ts` |
| Minimap, durable facts, XP, leaderboard, world events and admin UI | `client/src/mobpit/panels.ts`, shared with Babylon |
| Weather palette and biome light tint | `client/src/mobpit/presentation.ts`, shared with Babylon |

The step crossing is a flat `f64` slice (`x y vx vy dash cd z vz air buf held`,
then `mx my buttons yaw pitch shot delayMs`), not the 64 KiB `dg_predict_*`
scratch buffer.

## Pin

[`takahirox/three-rs-wasm`](https://github.com/takahirox/three-rs-wasm)
commit `e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e` (2026-11-06, "Collapse the
specializer's nested ifs for clippy"). Not published on crates.io. The
`basisu` feature is off.

## Run

From `examples/game/renderer` (Rust 1.100.1, the `wasm32-unknown-unknown`
target, and `wasm-pack`):

```sh
./build.sh
```

This builds the WebGPU Wasm module, the sound worklet and the offline
material packs into the ignored client and SvelteKit static directories.
The authoring example runs natively on the build machine. To start the demo,
run the following commands from the renderer directory.

```sh
cd ..
./run.sh mobpit
# Babylon:  http://localhost:5173/mobpit/
# WebGPU:   http://localhost:5173/mobpit/webgpu/
```

Or, with the services already up, `npm run dev` in `examples/game/client`.
The WebGPU page is served in dev from disk; it is not a Rollup input unless
`WEBGPU=1` (so a missing wasm artifact does not fail `vite build` or CI).

```sh
cd examples/game/client
WEBGPU=1 npx vite build   # after ./build.sh
```

Native checks, no GPU:

```sh
cd examples/game/renderer
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown --all-targets -- -D warnings
```

This renderer requires WebGPU. On startup failure, a render exception,
an uncaptured GPU error or device loss, Mob Pit closes its session and
replaces the page with the same-origin Babylon WebGL client. The browser's
stored guest and current room carry over. A normal exit stops the renderer
without triggering recovery.

A GPU process that cannot create a WebGPU swapchain shared image leaves
the canvas blank even while the HUD frame counter advances. Headless
Chrome on Linux presented this page with `--use-gl=angle
--use-angle=swiftshader --enable-unsafe-webgpu`. The same Chrome with
`--use-angle=swiftshader-webgl` logged `WebGPUSwapBufferProvider` /
`Unable to create shared image` and showed a white canvas.

## three-rs-wasm caveats (for a later Meridian port)

These showed up while wiring Mob Pit. They are properties of the pinned
commit, not of this demo.

- **Cargo ignores `[patch]` inside a git dependency.** `three-rs-wasm`
  vendors wgpu 26.0.1 (`vendor/wgpu/PATCH.md`) to forward
  `RenderPassColorAttachment.depthSlice`, map `Features::SUBGROUP`, and add
  WebXR GPU helpers. This crate depends on stock wgpu `=26.0.1` from
  crates.io. A basic canvas does not need the patch. Layered 3D slice
  attachments, subgroups, and WebXR do. Vendoring that patch is a follow-up,
  not this slice. `info()` on the page says the patch is not applied.
- **`Renderer::new` creates its own device.** The canvas surface is a second
  `wgpu::Instance` with `Backends::BROWSER_WEBGPU`, matching the gallery
  (`gallery/src/browser.rs`). The instance is dropped after
  `create_surface`; the `Surface` is `'static`.
- **WebGPU only.** Mob Pit handles recovery in the browser page.
- **`Light::Sun` is not a roaming sun.** Its direction is
  `world_position().normalize()` (relative to the world origin) and it
  builds a fixed 2-cascade `SunCascade`. A pit that walks away from the
  origin would aim that light at zero. This scene uses a hemisphere plus one
  directional light whose direction is `(position - target)`.
- **Shadows.** The grid keeps shadows off. Habitats sets up one 2048²
  directional shadow map. Stone and actors use a matching rigid depth
  program. A custom WGSL caster without a shadow program fails the frame.
- **No `CylinderGeometry`.** The renderer builds cylinders, cones and capsules
  from indexed `BufferGeometry`, with distance-based detail for props and
  round mobs. `BufferGeometry` also covers terrain, ramp wedges and draped
  slam warnings.
- **Tone mapping is `None`.** For Mob Pit's Babylon StandardMaterial look,
  the WebGPU scene uses the authored palette components directly on an unorm
  target. Light intensity compensates the normalized Phong lobe and a shared
  output shader corrects three-rs's axial smoothstep fog to radial linear fog.
  Texture, transparency and the presentation blit use the same color space.
- **Coordinates.** The game plane is x, y with height z. three-rs is Y-up:
  three x = game x, three y = height, three z = -game y. Room meshes are
  mirrored in Z and positioned relative to the authority room (floating
  origin). Entity yaw uses `Quaternion::from_rotation_y(face)` so yaw 0
  looks along +game x and camera-relative movement agrees with Babylon.
- **`Object3D` is `Copy`.** Handles are cheap. Canvas listeners live in a
  `CanvasListeners` guard from `distributed_game_three`; `PitRenderer.dispose`
  drops them so a remount sees one orbit response per gesture.
- **Not used here, present in the crate:** glTF, WebP, skinning, TSL, and
  rapier3d 0.36. Authority and prediction both use `RoomMovement::step`.
  The `three-rs-wasm` dependency brings in Rapier, which this game leaves idle.

## Presentation

By default both pages show biome-tinted grid floors and walls, round props, tier-specific
mobs and player capsules, health bars, names and doors, predicted and
confirmed laser paths, impact marks, swings and terrain-draped slam warnings.
Weather and boss proximity affect fog and lighting. The camera supports orbit
and first person, with camera-relative controls, 20–30 ms visual contact pauses and an 80 ms
finisher pause. Input and simulation advance during a pause.

The WebGPU page renders the replicated entities and the predicted local
player in Rust. It matches the Babylon palette, grid spacing, radial fog,
light intensity, and inertial orbit/zoom. Both pages trim their drawn terrain
to the room boundary, and each room draws half of its doorway strip. Wall
segments stop at the adjoining corner posts so the top faces never overlap
at a four-room junction. The physics still samples the two-metre passages
beyond the boundary. Both grid views draw the clipped water surface over
the same lowered floor. Wake ripples stay in place across room boundaries.
The WebGPU server ghost appears when the authoritative and predicted poses
differ visibly. Beam segments, impact discs and shot markers reuse scene
nodes and share their fade materials. Proximity wake and the laser query still go
through the generated scratch-buffer pure module.

## Habitats experiment

Open the [world atlas](http://localhost:5173/) after building the WebGPU
renderer. The seven starting points use ordinary generated rooms. Select
[Meadow Ford](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.22.-16&weather=clear&hour=16.4&toward=north)
and hold **W**. From each of the six spawn positions the path descends
from dry grass into the river, continues under the arch and climbs the
opposite bank in the next room. Open **M** and choose **Passage** to
inspect the bed, water depth and boundaries along the approach.

For surface detail, try [Dawn Grove](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.6.-3&weather=clearing&hour=8&toward=east).
Look at the masonry, roof glaze and foliage as the light changes. In
[Molten Ravine](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-6.0&weather=clear&hour=18.8&toward=west),
walk west, stop at the rim and tilt down. The original trench is lethal.
Try snow in the [highlands](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-9.-11&weather=snow&hour=11.8&toward=south)
and rain in the [islands](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-11.6&weather=storm&hour=15&toward=south).
Use **B** to compare plantings, masonry, waves and weather in place or
to enable sound. The atlas images are captures from the playable client.
They load on the launcher page only.

[Wade north into the forest](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.1.0&weather=clear&hour=12&toward=north)
or [follow the channel east at sunset](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-6.-9&weather=clear&hour=17.3&toward=east).
These links choose a starting room and aim the camera once. Hold **W** through
the opening. The routes use ordinary generated rooms on the default seed.
Both renderers accept `toward=east`, `west`, `north` or `south`. If WebGPU
fails before the first pose, WebGL 2 applies the requested bearing. Once you
have arrived, turning the camera remains under your control.

For a longer route, start in [the flooded ruins](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-11.-12&weather=clear&hour=16.4&toward=north).
Aim straight north again as you pass under the first arch. The channel runs
through the whole next room and under a second arch into the meadow.

For a close look at the banks, head east from [the meadow](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-1.-2&weather=clear&hour=16.4&toward=east).
Open **M** and tap the eastern opening. On the default seed the gate is 56 cm
deep and the path stays 56–71 cm underwater for the full ten metres.
Compare [the same opening in WebGL 2](http://localhost:5173/mobpit/?world=habitats&zone=pit.-1.-2&weather=clear&toward=east)
and [a dry approach that slopes into the river](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.2.-2&weather=clear&hour=16.4&toward=east).
The latter is dry at the gate and reaches 33 cm on the other side.

Try [the same forest approach in WebGL 2](http://localhost:5173/mobpit/?world=habitats&zone=pit.1.0&weather=clear&toward=north)
or [inspect the cut in the grid](http://localhost:5173/mobpit/webgpu/?zone=pit.-3.-1).
Both presentations can play together.

| Keys | Action |
| --- | --- |
| WASD / E / Q | Move, dash, jump |
| Space / R | Strike or fire |
| V / H / O | Switch view, hide the interface, show diagnostics |
| B / T / Y | Open world controls, cycle weather, change solar hour |
| M or tap minimap | Open Waterways. Use + or − to zoom. M or Escape closes it. |

The WebGPU world panel controls sun, clock rate, season, planting, masonry,
weather, waves, shoreline foam, drainage, fire, lightning flashes and sound.
Sound loads on an explicit gesture. With no override, weather follows the
borough. The local choices change presentation for the current player.
The floor, doors, combat, boss state and room ownership stay authoritative.

### How a water crossing works

The shared [basin and bank functions](../../../distributed_game_world/src/water.rs)
work in metres. [Mob Pit drainage](../server/sim/src/mobpit/drainage.rs)
samples regional drainage, ocean exposure and local depressions. The water
table sits **0.48 m below the plain**. Excavation cuts the walkable bed up
to a further **0.72 m**. The simulation keeps ramps, hazard lips and foundations
dry. The surface slope stays walkable along the banks. A dry room can still
border a wet one.

Each side evaluates both approaches to the same opening. When at least three
of nine sites on each side signal water, both owners cut the same inlet.
A surrounding band of samples lets the grade limit cross room boundaries
without generating or messaging a neighbour. [Terrain collision](../../../distributed_game/src/collide.rs)
uses the visible triangle diagonal. The two-metre simulation overlap agrees
in either direction. The drawn rooms end at the cut.

A room prepares its immutable movement surface once per activation and
reuses it for all players. The local predictor caches its current room.
Both use the same collision step. When a dash rises more than a walking
step, smaller sweeps follow the grade of a continuous walkable bank.
A ledge, platform, hole or wall still uses the ordinary collision rules.

[Room handoff](../server/rooms/src/zone.rs) carries the player's pose and
combat state. [Prediction](../client/src/mobpit/client.ts) switches to the
destination floor for the carried pose and restores the source if the handoff
fails. Both clients enable the [SDK's interpolated handoff](../../../js/README.md).
The next connection gets the simulated endpoint in its own coordinates.
The player, camera and wake follow the current visual step on its original
clock, including while the connection is opening. In both habitat views
the orbit target follows the player 75 cm above their feet, so it drops
with the bed and climbs the opposite bank.

The [WebGPU room window](src/room_window.rs) keeps adjacent terrain resident.
At a gate the new outer row starts 80 m away. Habitats builds one of
those rooms per frame after sampling the player. A reversal drops unneeded
work. A new seed, a distant warp or a missing nearby room loads immediately.
In the band from 54 m to 49 m, surface and structure uploads take separate
slots in the streaming budget. The nearer region can load both immediately.
A vegetation upgrade keeps the previous cover visible until its replacement
is ready.

Ranged prediction locates each mob's hit volume on the collision floor.
Melee fans and mob warnings sample the ground, rise to the waterline where
submerged and leave holes open. The [WebGPU swing](src/strike.rs) and
[Babylon swing](../client/src/mobpit/main.ts) can sample into the next room
beyond the two-metre collision overlap.

[Waterways](../client/src/mobpit/map-view.ts) shows the surveyed bed in
both renderers, including the grid view. The map faces north. Pale teal marks
the shallows and dark blue marks deeper channels. Open it with **M** or tap
the minimap. The reading starts under your player. Point for a local depth
or tap to pin a spot while you move. Use **Clear pin** to follow the player
again. A measurement uses the original bed triangles and the still waterline,
independent of waves and foam.

Tap a shared opening or choose **Passage** to inspect the nearest one.
The [two sections](../client/src/mobpit/map-passage.ts) show ten metres
along the path and across its banks at the same vertical scale. The marker
sits on the room boundary. The depth range covers the path, sampled at
every half-metre vertex. Only a path with a submerged bed for its full
length reads **Flooded passage**. Gaps in the bed interrupt both fills.
A bridge or platform above the bed is a separate gameplay surface.

[Map tiles](../client/src/mobpit/map-tiles.ts) are generated in the
background. A 196-tile limit bounds the cache at maximum zoom out. Previewing
a room on the map does not wake it or subscribe to its players.

Water is wadeable. The player stands on the bed. Ice, waves, droplets, foam
and wakes are local effects. In the WebGPU habitat view, **B → Sound**
enables stereo splashes that respond to foot speed and depth.
Swimming, server-side currents, ice support
and fire damage would require new gameplay rules.

### What runs in the world

The [shared Rust crate](../../../distributed_game_world) accepts the world
seed, signed coordinates and host-supplied terrain or site data. The room
adapter uses a floating origin and a 5×5 window. Expensive visual batches
stream within that window, with one non-urgent admission per frame. The
simulation builds the world crate without its presentation feature. Neither
cell workers nor the prediction step need a browser, GPU or image decoder.

| System | Playable implementation and reference notes |
| --- | --- |
| [Vegetation](ports/weeds.md) | Native recipes for 180 catalog entries and 42 planting presets. Climate, depth, slope, travel lanes and foundations select sites. Eight organ maps, wind, player contact and wall-trained climbers add local detail. |
| [Architecture](ports/architecture.md) | Regional towers, trees, arches, stone decks, altars and ruins grow from collision footprints. Cutaways keep the controlled player visible. |
| [Materials](ports/caldera.md) | Eleven default surface types use two texture arrays. Choose from 24 optional masonry finishes. A selection fetches one 192² pack. A failed fetch keeps the last successful material. |
| [Sky](ports/weather.md), [clouds and precipitation](ports/precipitation.md), [lightning](ports/storm.md) | Solar atmosphere, distant terrain, cloud evolution, rain, runoff, snow and storm lighting use a common clock and weather state. |
| [Water](ports/water.md) | Clipped triangles, four spectral bands, refraction, screen-space reflections, ice, contact spray and a bounded history of shore wetness and foam. GPU FFT has a CPU fallback. |
| [Fire](ports/fire.md) and [sound](ports/sound.md) | Streamed hearths share a combustion field. Volcanic trenches have flowing basalt and vapor. Local wind and rain affect flame, smoke and embers. The optional Rust stereo mixer runs in an AudioWorklet. |

The Babylon route clips the same floor triangles at the same water level.
In Habitats it can use the Rust meshes for scenery and actors with simpler
lighting, flame and water shaders. If the renderer module is missing, grid
geometry and water remain playable. With the native module, the WebGL 2
habitat view uses the CPU spectrum and a sampled sky. GPU wave compute,
refraction, screen-space reflections, the full weather system, volcanic
effects and the optional procedural audio worklet use WebGPU Habitats.

See the [Meridian evaluation and rollout](ports/evaluation.md) for upstream
revision pins, coverage limits, performance measurements and the remaining
integration gates. Preserve the [third-party notices](../../../distributed_game_world/THIRD_PARTY_NOTICES.md)
when distributing the generated files.

### Verify the generator

After generating the client, run these commands from the repository root.

```sh
cargo test -p distributed_game_world --all-features --all-targets
cargo test --manifest-path examples/game/server/Cargo.toml -p game_sim -p mobpit_rooms
cargo test --manifest-path examples/game/renderer/Cargo.toml --workspace
cd examples/game/client
npm test
npm run test:water
npm run test:water -- --sweep
```

The extended sweep compares adjacent samples bit for bit, checks the shared
ten-metre channel and clearance at wet doors, walks through from both sides,
and checks foundation levels, obstacle raycasts and collision versus visible
floor height. It includes negative coordinates and distant seeds. The live
browser suite below crosses a flooded doorway on WebGL 2, checking that
an existing ripple ages in place across the phase wrap. WebGPU follows
one wader through two entrances and the full room between them. The first
welcome is held for 500 ms. The checks require forward motion and wet
footfalls before admission, replay on arrival, a submerged floor through
both transfers and the correct north–south passage on the map. WebGL 2 also
inspects the east–west profile with the renderer artifact unavailable.

For the optional aged-state test, run the following in the client directory
with the same server and worker setup. It restarts the runtime after waking
150 rooms, drives four players for a minute and traverses three cold doors.
Each join attempt reports the elapsed time to socket creation, socket open,
first message and predicted player on the same client clock.

```sh
GAME_DEMOS_BIN="$PWD/../server/target/debug/game-demos" \
CELLD_BIN="$(../../../scripts/celld.sh check)" \
CELLD_ESBUILD="$PWD/node_modules/.bin/esbuild" \
MOBPIT_SOAK=1 node --test tests/mobpit-soak-headless.test.mjs
```

## Native WebGPU browser verification

From the repository root, prepare the demo and renderer, then use the opt-in
Playwright suite. It starts its own temporary celld and gateway, so the live
preview's world is unaffected by the boss fight and content rollout.

```sh
examples/game/run.sh build
cargo build --manifest-path examples/game/server/Cargo.toml
examples/game/renderer/build.sh
cd examples/game/client
npx playwright install chromium
CELLD_BIN="$(../../../scripts/celld.sh check)" \
  GAME_DEMOS_BIN="$PWD/../server/target/debug/game-demos" \
  CELLD_ESBUILD="$PWD/node_modules/.bin/esbuild" \
  npm run test:webgpu
```

The suite opens all seven atlas links as the same returning guest. Each
visit must enter the requested room, become playable and render habitat
geometry. The suite also checks room preparation, persistent reuse and
playable arrivals. It compares the moving server ghost with the authoritative
replica over twelve doorway crossings, delaying one Welcome by 500 ms
to catch accumulated input lag. It also forces renderer initialization
and frame failures, destroys a real device after a room crossing, and
verifies that normal navigation does not trigger recovery. `npm run test:streaming` runs just these checks.

The full browser suite checks all four biomes and weather levels, settled camera
motion, a multiplayer boss fight, live and pinned content clients, effect
pool reuse, and six consecutive rendered room handoffs. The shooting soak
reports average frame rate, Wasm linear memory, JS heap after collection and
Chromium renderer/GPU process RSS. `MOBPIT_WEBGPU_SOAK_S` defaults to 120;
`MOBPIT_WEBGPU_SCREENSHOTS` saves comparison and gameplay screenshots when set
to a directory. `MOBPIT_CHROMIUM` selects an existing Chromium executable;
`MOBPIT_WEBGPU_SWIFTSHADER=1` opts into software rendering for headless machines
that have no native WebGPU adapter (`--use-gl=angle --use-angle=swiftshader`). The default client test suite does not
require the renderer artifact or a browser installation.

`npm run test:webgpu-parity` is the pinned comparison: the same seed, camera,
1280×720 viewport and recorded pointer path on Babylon and Three/WebGPU.
It covers the connected floors between zones, an outside wall corner, moving
frames at a shallow camera angle, remounting the WebGPU scene, a room
crossing and a rejoin. It logs the adapter backend and device. Build
`examples/game/three_scene` and open `/three-scene/` to check the same
renderer from a second consumer.
