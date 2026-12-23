# Seeded game worlds

`distributed_game_world` generates local terrain and environmental detail for
native tools and Wasm games. The host supplies the seed, signed tile address,
coordinate convention, permitted building sites and simulation clock. The
crate has no renderer, networking, browser or asset-server dependency.

## Choosing features

| Consumer | Features | Available work |
| --- | --- | --- |
| Simulation, prediction and map survey | `default-features = false` | `Site`, stable ground-cover placement, drainage samples, basin incision, bank grades and shared inlets |
| Renderer or native preview | `presentation` (default) | The above plus architecture, botany, materials, horizon, weather, combustion, water dynamics, optics and sound |
| Offline material tools | `bake` | Presentation plus PNG and JPEG input and output for the [material baker](examples/bake_materials.rs) |

Mob Pit keeps [simulation](../examples/game/server/sim/Cargo.toml) small and
enables the full library in its [renderer](../examples/game/renderer/Cargo.toml).
Game rules stay in the host. The same seed can serve different renderers,
quality settings and resource budgets.

## Connecting tiles

1. Work in metres local to the tile. Evaluate continuous fields with the
   integer address and local offset kept separate. Adjacent owners must
   agree on lattice corners even for negative and distant coordinates.
2. Call [`water::sample`](src/water.rs) with a continuous noise sampler.
   Its signed `depth` is a carving signal. To connect a passage, evaluate
   both approaches in canonical order and blend the same `Inlet::survey`
   from either tile. Reserve structures, ramps and holes before excavation.
3. Use `Basin::carve` to lower the plain. Give `BankGrade::smooth` a
   rectangular grid with a halo of at least `BankGrade::halo` samples for
   the full elevation span. Its `rise` is metres per grid step. Trim the
   halo after smoothing. Keep the overlap needed by the collision solver.
4. Share the resulting heights and triangle diagonal with collision,
   prediction and the visible mesh. Clip the surface at `Basin::level()`.
   **Actual depth** is `Basin::depth_above(bed)` after grading. A positive
   value means submerged ground. Never fill a missing floor sample.
5. Plant on the measured ground and select materials using the same site
   fields. Keep waves, wetness history and camera effects local so eviction
   cannot alter player movement or a recorded simulation.

The complete adapter lives in [Mob Pit drainage](../examples/game/server/sim/src/mobpit/drainage.rs).
[Room movement](../examples/game/server/sim/src/mobpit.rs) and
[mesh generation](../examples/game/renderer/src/terrain_mesh.rs) use its
elevations. The [integration guide](../examples/game/renderer/README.md#how-a-water-crossing-works)
includes playable routes, controls and cross-room checks.

## Checks and authoring

From the repository root, run the following commands.

```sh
cargo check -p distributed_game_world --no-default-features
cargo test -p distributed_game_world --all-features --all-targets
cargo run -p distributed_game_world --features bake --example bake_materials -- --list
```

See [port decisions and measurements](../examples/game/renderer/ports/evaluation.md)
for source revisions, feature coverage and renderer-specific constraints.
[Attributions](THIRD_PARTY_NOTICES.md) cover the upstream work.
