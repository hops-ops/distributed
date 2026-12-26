# Mob Pit WebGPU renderer

A Mob Pit page on [`distributed_game_three`](../../../distributed_game_three),
the shared `three-rs-wasm` client renderer. It uses the same procedural
world, presentation, and HUD as the Babylon.js page at `/mobpit/`. This crate is a separate workspace
(`examples/game/renderer`), excluded from the framework workspace and from
`examples/game/server`, because it is a wasm-pack cdylib and
`three-rs-wasm` is edition 2024 and pins Rust 1.100
(`rust-toolchain.toml` here). Scene, camera, mesh, lighting, material,
input and the WebGPU frame loop come from `distributed_game_three`; this
crate keeps `pit_step`, `pit_room` / `terrain` meshes and the JS bindings.

## What runs where

| Work | Where |
|---|---|
| Zone watches, doorway handoffs, `handoffFrame`, `InputPacer` | `client/src/mobpit/client.ts` (unchanged networking) |
| Predicted `pit_step` | This crate, `step_components`, called from the page's `predict` hook. The generated scratch-buffer module is not loaded. |
| Room meshes (`pit_room`, `terrain`) | This crate, in Rust, for the 5×5 around the authority room. GPU upload goes through `distributed_game_three`. |
| Proximity wake (`roomsInReach`) and bow path (`laserPath`) | Still the generated pure module inside `client.ts` |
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

That writes `examples/game/client/public/mobpit-renderer/` (gitignored).
Then the usual demo:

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
cargo test
cargo clippy --all-targets -- -D warnings
cargo clippy --target wasm32-unknown-unknown --all-targets -- -D warnings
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
- **Shadow maps stay off.** `cast_shadow` defaults to false. Turning them on
  needs a configured shadow map; an unconfigured one fails the frame.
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
  rapier3d 0.36. Authoritative movement stays `pit_step`. Rapier is linked
  by `three-rs-wasm` and not called.

## Presentation

Both pages show biome-tinted grid floors and walls, round props, tier-specific
mobs and player capsules, health bars, names and doors, predicted and
confirmed laser paths, impact marks, swings and terrain-draped slam warnings.
Weather and boss proximity affect fog and lighting. The camera supports orbit
and first person, with camera-relative controls, hit stop and shake.

The WebGPU page renders the replicated entities and the predicted local
player in Rust. It matches the Babylon palette, grid spacing, radial fog,
light intensity, and inertial orbit/zoom. Both pages trim their drawn terrain
to the room boundary, and each room draws half of its doorway strip. Wall
segments stop at the adjoining corner posts so the top faces never overlap
at a four-room junction. The physics still samples the two-metre passages
beyond the boundary. The
WebGPU server ghost appears when the authoritative and predicted poses
differ visibly. Beam segments, impact discs and shot markers reuse scene
nodes and share their fade materials. Proximity wake and the laser query still go
through the generated scratch-buffer pure module.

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

The suite first checks room preparation, persistent reuse and playable
arrivals. It compares the moving server ghost with the authoritative
replica over twelve doorway crossings, delaying one Welcome by 500 ms
to catch accumulated input lag. It also forces renderer initialization
and frame failures, destroys a real device after a room crossing, and
verifies that normal navigation does not trigger recovery. With the same
environment, `npm run test:streaming` checks WebGPU arrivals and repeated
handoffs. Run `npm run test:fallback` separately for worker caching,
unavailable workers and renderer recovery.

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
