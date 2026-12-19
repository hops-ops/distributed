# distributed_game_three

Reusable browser renderer for [`distributed_game`](../distributed_game)
titles. Downstream games (Mob Pit, Meridian, …) depend on this crate
instead of copy-pasting `examples/game/renderer`.

The host build is pure Rust: math, Y-up coordinates, orbit / first-person
camera, a scene graph, mesh data, materials, lights, pointer input and
renderer config. Unit tests cover that layer with `cargo test -p
distributed_game_three`.

On `wasm32-unknown-unknown` the `gpu` module mounts a canvas, builds a
[`three-rs-wasm`](https://github.com/takahirox/three-rs-wasm) scene and
runs the WebGPU frame loop. `three-rs-wasm` is pinned at
`e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e` (edition 2024, rustc 1.94+).
The crate is `publish = false` because that pin is a git revision.

Mob Pit's wasm-bindgen page stays in `examples/game/renderer` and calls
this crate for the GPU work. Room layout, `pit_step` and entity sync stay
in that demo.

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
