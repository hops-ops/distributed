# distributed_game_three

Reusable browser renderer for [`distributed_game`](../distributed_game)
titles. Downstream games (Mob Pit, Meridian, …) depend on this crate
instead of copy-pasting `examples/game/renderer`.

See [drawing one view](frame.md) for frame scheduling, motion vectors,
temporal AA, upscaling and photographic lighting. See [visibility and
streaming](visibility.md) for geometry budgets and GPU culling. The
[device-independent core](../distributed_game_render/) is re-exported as
`distributed_game_three::render`.

The host build is pure Rust: math, Y-up coordinates, orbit / first-person
camera, a scene graph, mesh data, materials, lights, pointer input and
renderer config. Unit tests cover that layer with `cargo test -p
distributed_game_three`.

[`layers::Layers`](src/layers.rs) packs square RGBA8 texture arrays for
batched materials. Bake each image independently through its 1×1 mip level.
Choose `Encoding::Srgb` for color and `Encoding::Linear` for data. Alpha
always remains linear. The descriptor validates dimensions and byte counts
both offline and before WebGPU upload. Mob Pit uses it for architectural
surfaces and plant organs.

[Local lights and shared surfaces](lighting.md) covers the bounded
cluster grid for opaque geometry, transparent surfaces and participating
media, including custom emitter profiles and comparison modes.

On `wasm32-unknown-unknown` the `gpu` module mounts a canvas, builds a
[`three-rs-wasm`](https://github.com/takahirox/three-rs-wasm) scene and
runs the WebGPU frame loop. `GpuApp::info` records the adapter backend,
name and device type. `listen_orbit` and `listen_canvas` return guards
that drop the canvas callbacks, so a remount sees one response per
gesture. `three-rs-wasm` is pinned at
`e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e` (edition 2024, rustc 1.94+).
The crate is `publish = false` because that pin is a git revision.

`RendererConfig::photographic` finishes a frame as a camera would. Places
where things meet get less of the light around them, seen from the depth
of the frame. A large part of the frame that lies in the shade gets
lighter and keeps its contrast, and bright light rolls off instead of
ending at white.

For a surface that scatters light between fibres, an opaque shader may
return alpha `1 + s` in the floating-point target. The photographic pass
then reduces ambient obscurance by the fraction `s` (0 to 1) and presents
the surface as opaque. Alpha values from 0 to 1 keep their usual meaning.

Mob Pit's wasm-bindgen page stays in `examples/game/renderer` and calls
this crate for the GPU work. Room layout, `pit_step` and entity sync stay
in that demo. `examples/game/three_scene` is a second consumer: connected
floors, outside wall corners and a ramp, with no Mob Pit room types.

```rust
use distributed_game_three::{CameraRig, RendererConfig, Vec3};

let mut camera = CameraRig::from_config(&RendererConfig::default());
camera.set_follow(Vec3::new(0.0, 1.2, 0.0));
let (eye, target) = camera.eye_and_target();
assert!(eye.y > target.y);
```

Native checks:

```sh
cargo test -p distributed_game_render -p distributed_game_three
cargo clippy -p distributed_game_render -p distributed_game_three --all-targets -- -D warnings
cargo check -p distributed_game_three --target wasm32-unknown-unknown
```

## Rendering under load

The browser controller is `FramePacing` from `@hops-ops/distributed/game`.
Sample input before checking `canRender(device)`. When the queue has room,
size the backing buffer using `pixels` as an area ceiling, draw, and call
`submitted()` once after the last pass. It shares a completion promise with
startup code and allows two outstanding frames on hardware or one on software.
Pass `false` as the third argument for covered startup draws.

For a rigid mesh with no authored tangents, `gpu::set_shadow_payload` stores
four floats per vertex in the unused tangent attribute. Include
`gpu::SHADOW_PAYLOAD_WGSL` in the surface shader and read `shadow_payload(s)`.
Share the geometry handle and disable vertex colors so the shadow and color
passes use the same cached buffers. Keep authored tangents for materials
that depend on them.

### Metal benchmark

After building the Mob Pit renderer and game client, run `npm run perf:metal`
in `examples/game/client` on a Mac with hardware WebGPU. The test rotates the
camera for 1,080 submitted frames in Coppercross with the real material library
and a 2× display scale. It rejects software adapters and records frame intervals,
CPU time, backing sizes and queue completion latency. Queue latency includes
browser scheduling. Use `METAL_P95_MS` to enforce a frame interval budget on
an otherwise idle benchmark machine.
