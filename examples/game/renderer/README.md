# Mob Pit WebGPU renderer

A Mob Pit page on [`distributed_game_three`](../../../distributed_game_three),
the shared `three-rs-wasm` client renderer. The Babylon.js page at
`/mobpit/` is unchanged. This crate is a separate workspace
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
| Canvas, keys, HUD, WebSocket | `client/src/mobpit/webgpu.ts` |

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
```

The page needs a browser with WebGPU. `three-rs-wasm` has no WebGL2
fallback: if `navigator.gpu` is missing, mount fails and the page says so.
The Babylon page keeps working.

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
- **No WebGL2 backend.** Adapter failure is terminal.
- **`Light::Sun` is not a roaming sun.** Its direction is
  `world_position().normalize()` (relative to the world origin) and it
  builds a fixed 2-cascade `SunCascade`. A pit that walks away from the
  origin would aim that light at zero. This scene uses a hemisphere plus one
  directional light whose direction is `(position - target)`.
- **Shadow maps stay off.** `cast_shadow` defaults to false. Turning them on
  needs a configured shadow map; an unconfigured one fails the frame.
- **No `CylinderGeometry`.** Columns and trees are boxes; boulders and mobs
  are `SphereGeometry`. `BufferGeometry` covers the terrain mesh and ramp
  wedges.
- **Tone mapping is `None`.** The offscreen target uses the canvas format's
  sRGB view (`add_srgb_suffix`) with `encode_srgb: false`, then
  `blit_with_tone_mapping(..., ToneMapping::None)`. Encoding in the shader
  and in an sRGB attachment would apply the transfer twice.
- **Coordinates.** The game plane is x, y with height z. three-rs is Y-up:
  three x = game x, three y = height, three z = game y. Room `(x, y)` sits
  at `(x, y) * ROOM_SIZE`. Facing uses `Quaternion::from_rotation_y(-face)`
  so yaw 0 looks along +game x.
- **`Object3D` is `Copy`.** Handles are cheap. Page-lifetime input closures
  are `Closure::forget`d; they leak for the life of the tab, which is the
  usual wasm-bindgen pattern.
- **Not used here, present in the crate:** glTF, WebP, skinning, TSL, and
  rapier3d 0.36. Authoritative movement stays `pit_step`. Rapier is linked
  by `three-rs-wasm` and not called.

## Still open

Beams, nameplates, weather, fog, the minimap, hit-stop, and screen shake
stay on the Babylon page. The WebGPU page sends bow shots (the wire path
through `aimShot`) and does not draw the beam. Proximity wake and the laser
query still go through the generated scratch-buffer pure module.
