# Seeded game worlds

`distributed_game_world` generates local terrain and environmental detail for
native tools and Wasm games. The host supplies the seed, signed tile address,
coordinate convention, permitted building sites and simulation clock. The
crate has no renderer, networking, browser or asset-server dependency.

## Choosing features

| Consumer | Features | Available work |
| --- | --- | --- |
| Simulation, prediction and map survey | `default-features = false` | `Site`, stable ground-cover placement, basin incision, bank grades, inlets, coast, hydraulics, shore, springs, ecology and combustion |
| Renderer or native preview | `presentation` (default) | The above plus architecture, botany, grass, materials, horizon, weather presentation, boats, breakers, ice geometry, spectral waves, optics and sound |
| Offline material tools | `bake` | Presentation plus PNG and JPEG input and output for the [material baker](examples/bake_materials.rs) and [seed illustrations](examples/bake_garden.rs) |

Mob Pit keeps [simulation](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/server/sim/Cargo.toml) small and
enables the full library in its [renderer](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/renderer/Cargo.toml).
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
   prediction and the visible mesh. The reference waterline is
   `Basin::level()`. For moving water add the local rise to this datum,
   then subtract the graded bed to find depth. A positive value means
   submerged ground. Never fill a missing floor sample.
5. Plant on the measured ground and select materials using the same site
   fields. Keep waves, wetness history and camera effects local so eviction
   cannot alter player movement or a recorded simulation.

The complete adapter lives in [Mob Pit drainage](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/server/sim/src/mobpit/drainage.rs).
[Room movement](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/server/sim/src/mobpit.rs) and
[mesh generation](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/renderer/src/terrain_mesh.rs) use its
elevations. The [integration guide](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/renderer/README.md#water-crossings-and-surface-interaction)
includes playable routes, controls and cross-room checks.

## Connecting weather, drainage and vegetation

The [ecology module](src/ecology.rs) takes a seed, horizontal world metres
as two `f64` values and elapsed seconds on one clock. Pass the same time
to every owner of a shared point. Keep render coordinates local and
convert the vertical axis at the host boundary.

1. Sample `Front::at` at the contact point for wind, rain and the moving
   storm. Use the host's temperature function to partition rain and snow.
2. Cache a [catchment survey](src/ecology/catchment.rs) at each shared
   grid vertex. Give `Catchment::survey` the vertex, grid spacing in metres
   and a normalized regional height function. Sample it with the current
   clock and the host's cold fraction. It evaluates delayed upstream
   contributions through four downhill links. Precomputed reservoir
   responses supply storage, melt, overflow and rise even after sleep.
3. Add those rises to the reference waterline to form a
   [`WaterField`](src/ecology/runoff.rs). Sample its bilinear surface
   and slope in tile UV coordinates. The host chooses a contact model,
   including how far to blend opposing edge derivatives. In Mob Pit the
   authority sends [one packed water contact](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/server/sim/src/mobpit/living.rs)
   with player state so prediction can replay the same current and ice.
4. Survey initial fuels once with [`Woodland::new`](src/ecology/woodland.rs).
   Use `step_spatial` with rain and stage sampled per cell. Its normalized
   cell centres map to the host's local metres. Saturation prevents
   ignition and burning. Preserve wet cells separately from the compact
   visible scar string when persisting the simulation.
5. The host owns authority, inputs, action deadlines and delivery between
   rooms. The [Mob Pit adapter](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/server/rooms/src/zone/landscape.rs)
   advances at quarter-second boundaries, ages persisted damage on wake,
   resolves strikes, shares ice fractures and forwards embers. Its
   bounded recovery rules avoid a tick loop over an absent world.

## Growing a continuous grass field

The [grass module](src/grass.rs) supplies presentation data for any
heightfield. Sample `Stand::survey` with the local `Site`, rise per horizontal
metre on both axes, available space (one for open soil, zero in a building)
and the sand fraction from [`Coast::sand`](src/water/coast.rs). Keep height and
traits at terrain vertices. Reuse the host's triangle split when planting
roots and test the current waterline before drawing a blade.

Use `Density::at` at the closest possible point of each patch to bound its
candidate count. The [WGSL helpers](src/grass/blades.wgsl) scatter a stable
prefix per patch and merge successive `BLADE_ROWS` at distance. The optional
[flowering heads](src/grass/spike.rs) share one index list for rye, fescue
and oats. Attach the selected head to its blade tip. The [Mob Pit
adapter](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/renderer/src/render/grass.rs) shows how to feed
the same field to a compute pass and indexed meshes.

Feed grounded actors with stable IDs to [`Imprint`](src/grass/contact.rs).
Call `shift` with the change in render coordinates during an origin handoff
and `clear` on a teleport. The local impression recovers in 1.6 seconds.
There is no actor trail to replicate or persist.

## Cultivating a site

Keep a [`Planting`](src/ecology.rs) per working plot. Zero selects its
seeded variety. Positive IDs resolve to one of 31 crops in the
[botanical catalog](src/botany/planting.rs). Keep deadlines and access checks
in the host. A renderer can use the variety, remaining harvest time and
freshly sown flag to distinguish a new seedling from regrowth on a mature
vine. The [Mob Pit garden](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/renderer/ports/weeds.md#playable-cultivation-and-recovery)
shares that state across players.

## Checks and authoring

From the repository root, run the following commands.

```sh
cargo check -p distributed_game_world --no-default-features
cargo test -p distributed_game_world --all-features --all-targets
cargo run -p distributed_game_world --features bake --example bake_materials -- --list
```

See [port decisions and measurements](https://github.com/hops-ops/distributed/blob/c6a51c0021d54278755a4891a005c6d4c0372468/examples/game/renderer/ports/evaluation.md)
for source revisions, feature coverage and renderer-specific constraints.
[Attributions](THIRD_PARTY_NOTICES.md) cover the upstream work.
