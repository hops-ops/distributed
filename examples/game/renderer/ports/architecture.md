# Procedural architecture and object authoring

Mob Pit uses `distributed_game_world::architecture` to generate a local, vertex-coloured temple landscape. The Rust geometry generator builds its meshes from seeded recipes and simulation footprints. Meshes follow the authoritative room layout, terrain, collision and doorway coordinates.

## Coverage

| Shared API | Geometry and behaviour |
|---|---|
| `Recipe::emit` | Fluted columns, rock clusters, branching deciduous trees, conifers, crystal outcrops, hollow fire altars, pagodas, watchtowers, copper-domed sunspires, pavilions and ruined arches. |
| `plan` | Selects a primary landmark at an eligible obstacle site and up to three nearby secondary buildings, then targets 2–4 fire altars among remaining eligible sites. Retains crystal landmarks and most ordinary cover. Dense groves may have one small shrine. |
| `Region` and `Palette` | Slate-roofed highland watchtowers and evergreen whorls, adobe and copper steppe architecture with spreading acacias, mossy forest pagodas and ancient broadleaf trees, and blue-roofed meadow pavilions with golden-green trees. |
| `Mesh` | Indexed polygon faces with hard surface edges, ring lofts, fluted axial profiles, tapered limbs and retained placement footprints. All coordinates are local metres in `x, up, z` order. |
| `gateway` | Extruded masonry voussoirs and gilded jambs over an existing passage. The arch begins at 3.9 m and preserves the full clear span. The renderer keys the edge from the lower coordinate shared by both room owners. |
| `PavedDeck` | Tiled surface, inset turquoise edge lines, tapered stone courses, contrasting cornice and arched bridge-pier recesses. The slope and top surface are exactly the supplied collision plane. |

Highland pines and the occasional forest conifer grow eight staggered
tiers of branches. Each limb bends down towards its middle, then rises to a
lighter tip. Forked sprays grow on both sides of the limb. Snow follows
their folded ridges, leaving green pockets between shoots. This uses the
existing foliage material and the architecture batch. The trunk and roots
keep the original collision footprint.

Compound tower recipes share podiums, timber or masonry storeys, arched windows and doors, curved layered roofs, rafter ends, dome profiles, folded banners, lanterns, ivy and gold finials. The regional grammar and component-level variation produce distinct silhouettes while preserving a common architectural vocabulary. `Recipe::emit` returns hearth sockets in `Mesh::hearths`. The renderer uses them for the separate fire and lighting simulation.

The Mob Pit adapter (`examples/game/renderer/src/architecture.rs`) tessellates room walls and posts using the existing wall footprints. It maps obstacle kinds and biome to shared recipes, samples the local terrain, places gateways on selected existing closed edges, and translates ramps/platforms into `PavedDeck`. The single indexed structure batch stores per-face material UVs, vertex colours, hearth proximity and object footprints for the WebGPU PBR masonry pass, shadows, fog and sight-line cutaways. Regional stone and the selectable Caldera finishes share the same geometry. The Babylon habitat fallback obtains the native geometry through `fallbackRoom` and uploads it with its own simplified materials and lighting.

### Materials and cuts

The mesh preserves a surface role per vertex and each face has one role.
Each half of a gateway uses the same edge owner for shape, palette and
masonry layer, including where two biomes meet. The room batch also carries
the information needed for the near-camera cutaway and hearth lighting.
The [material baker](caldera.md) supplies the texture arrays.

`rock_cut` takes the actual boundary samples around a trench. Layered
stone descends to a closure below the fall floor and never moves the
walkable lip. In selected highland and steppe cuts the inner walls pick
up the light of the [molten surface](fire.md).

## Gameplay and geometric constraints

The layout remains authoritative. Landmark bases stay in existing reserved obstacle sites. Roofs, ornaments, canopies and upper door arches are decorative above the simulation's cylinder and wall collision. Open corridors and ordinary ground-level traversal retain their original clearance. Trench stepping stones become separate masonry bridge piers at their original walkable locations. Banners are static folded geometry. Terrain, weather materials, fire particles, lighting and vegetation ground cover belong to the renderer and other world modules.

## Upstream reference and scope

[img2threejs, revision d4a67955a83f4b8c9a2a4da02fe9443f13c560e4](https://github.com/img2threejs/img2threejs/tree/d4a67955a83f4b8c9a2a4da02fe9443f13c560e4), is Apache-2.0 licensed and served as a design reference. Its `docs/ARCHITECTURE.md`, `forge/stage2_spec/` and `forge/stage3_build/generate_threejs_factory.py` describe staged component and profile/loft construction. The original Rust recipes apply those general ideas to game-oriented footprints. Image intake, vision inference, semantic decomposition, reconstructed models, automated rigging, model-specific texture extraction and JavaScript factory emission are outside this implementation. See [caldera.md](caldera.md) for the separate material authoring workflow.

## Validation

Shared tests cover repeatable output, finite geometry, distinct focal skyline heights, bounded foundations, crystal retention, deterministic settlement planning and clear passage widths. Across 64 seeds the conifer check requires foliage above two metres, coverage around the lower crown and progressively shorter tiers reaching the leader. Renderer tests also verify neighbouring edge agreement.

The renderer tests enforce at most 40,000 structure triangles and 75,000 vertices per sampled room, a 600,000-triangle structure budget across a reference 5×5 neighbourhood, valid facade UVs, and exact projected ramp and platform coverage. They can be run independently of a browser.

```bash
cargo test -p distributed_game_world --lib architecture::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib architecture
```
