# distributed_game_three

Reusable browser renderer for [`distributed_game`](../distributed_game)
titles. Downstream games (Mob Pit, Meridian, …) depend on this crate
instead of copy-pasting `examples/game/renderer`.

The host build is pure Rust: math, Y-up coordinates, orbit / first-person
camera, a scene graph, mesh data, materials, lights, pointer input,
renderer config, GLB inspection, clip blending and shadow-map settings.
Unit tests cover that layer with `cargo test -p distributed_game_three`.

[`layers::Layers`](src/layers.rs) packs square RGBA8 texture arrays for
batched materials. Bake each image independently through its 1×1 mip level.
Choose `Encoding::Srgb` for color and `Encoding::Linear` for data. Alpha
always remains linear. The descriptor validates dimensions and byte counts
both offline and before WebGPU upload. Mob Pit uses it for architectural
surfaces and plant organs.

## Rigged characters, animation and shadows

[`character`](src/character.rs) inspects a self-contained GLB, lists its
clips and validates a [`ClipBlend`](src/character.rs) or
[`ShadowSettings`](src/character.rs) without a GPU.

On wasm32, `GpuApp::spawn_character` loads that GLB through the pinned
`three-rs-wasm` importer (`import_animated`). Instantiating the result
builds the joint hierarchy and GPU skin. `Character::play`,
`crossfade` and `apply_blend` drive an `AnimationMixer`; `update` writes
the pose before the frame. `GpuApp::enable_shadows` turns on the
directional sun's shadow atlas; `set_shadows` marks casters and
receivers. `three-rs-wasm` skins the shadow pass from the same pose.

The crate ships the Khronos Fox sample as [`FOX_GLB`](src/character.rs).
Keep [`assets/FOX.md`](assets/FOX.md) with the model: PixelMannen (CC0),
tomkranis for rigging and animation (CC BY 4.0), AsoboStudio and scurest
for the glTF conversion (CC BY 4.0). Spawn it at
[`FOX_METRE_SCALE`](src/character.rs) (`0.02`) so it stands about 1.6 m.

```rust
use distributed_game_three::{inspect_glb, ClipBlend, ShadowSettings, FOX_GLB};

let info = inspect_glb(FOX_GLB).unwrap();
assert_eq!(info.clips, ["Survey", "Walk", "Run"]);
let blend = ClipBlend::crossfade("Walk", "Run", 0.4).unwrap();
assert!((blend.total() - 1.0).abs() < 1e-12);
ShadowSettings::character().validate().unwrap();
```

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

Mob Pit's wasm-bindgen page stays in `examples/game/renderer` and calls
this crate for the GPU work. Room layout, `pit_step` and entity sync stay
in that demo. The live habitats path does not load the Fox. Developers
can add `guest=fox` to spawn it through `GpuApp::spawn_character`.
`examples/game/three_scene` is a second consumer: connected floors,
outside wall corners, a ramp and that Fox, with no Mob Pit room types.
Heightfield triangles face +Y so the ground is visible from above and
can receive the sun shadow. `examples/game/client` runs
`npm run test:character-shadows` on a frozen Walk pose: ground pixels
must differ from the sky, the patch under the Fox must darken with
shadows on, and distant ground must stay put.
`examples/game/three_scene/bench.sh` prints the adapter and frame times
for 1, 20 and 100 animated Foxes with shadows off and on.

```rust
use distributed_game_three::{CameraRig, RendererConfig, Vec3};

let mut camera = CameraRig::from_config(&RendererConfig::default());
camera.set_follow(Vec3::new(0.0, 1.2, 0.0));
let (eye, target) = camera.eye_and_target();
assert!(eye.y > target.y);
```

Native checks:

```sh
cargo test -p distributed_game_three
cargo clippy -p distributed_game_three --all-targets -- -D warnings
cargo check -p distributed_game_three --target wasm32-unknown-unknown
```
