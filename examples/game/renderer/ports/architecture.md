# Procedural architecture and object authoring

Mob Pit uses `distributed_game_world::architecture` to generate a local, vertex-coloured temple landscape. The Rust geometry generator builds its meshes from seeded recipes and simulation footprints. Meshes follow the authoritative room layout, terrain, collision and doorway coordinates.

## Coverage

| Shared API | Geometry and behaviour |
|---|---|
| `Recipe::emit` | Fluted columns, carved square piers, rock clusters, branching deciduous trees, conifers, crystal outcrops, hollow fire altars, pagodas, watchtowers, copper-domed sunspires, pavilions, ruined arches, regional houses, markets, colonnades and guildhalls. |
| `plan_settlement` | Surveys foundations and approaches for water access, slope and elevation, selects the regional landmark, builds related civic and residential buildings on accessible sites, and retains crystal landmarks and 2–4 hearths. Dry meadow and steppe settlements grow more densely. Dry, gentle forest and meadow clearings may support dwellings on sites already allocated by the simulation. Flooded banks and highland slopes have sparser construction. |
| `BuildingStyle` | A facade recipe stores wall height, storey count, frontage ratio, window bays, street-facing columns, roof form and measured rise, and four pigments. Regional and supplied styles share the same bounded collision footprint. |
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

Compound tower recipes share podiums, timber or masonry storeys, arched windows and doors, curved layered roofs, rafter ends, dome profiles, folded banners, lanterns, ivy and gold finials. Regional dwellings use three-to-five-metre timber fronts and pitched gables, mossy hips or ochre and blue roofs. Their walls reach the existing 2.4-metre obstacle collision height. Decorative roof forms vary above the eaves. Steppe homes favour flat adobe terraces, with copper domes appearing on larger civic buildings. Glazed window bays, timber braces and lintels add detail. Authored facades also support spires and other supplied roof forms. Small reserved sites may host timber market stands with striped canopies, counters and ceramic wares. Larger civic buildings use shaded awnings and banded façades. Civic halls have banded cornices and ceremonial banners. The regional grammar and component-level variation produce distinct silhouettes while preserving a common architectural vocabulary. `Recipe::emit` returns hearth sockets in `Mesh::hearths`. The renderer uses them for the separate fire and lighting simulation.

The Mob Pit adapter (`examples/game/renderer/src/architecture.rs`) tessellates room walls and posts using the existing wall footprints. It maps obstacle kinds, terrain surveys and biome to shared recipes, places gateways on selected existing closed edges, and translates ramps/platforms into `PavedDeck`. A surveyed pedestrian network places a meeting square toward the actual residential and civic sites, joins accessible doorway mouths with broad streets, and reaches residences, landmarks and workshops along narrower flagstone paths. Paths connect to the existing route network where terrain permits. A subtle glazed inlay marks the meeting square. Pavers are inset into the authoritative terrain triangles, stay above the waterline and avoid obstacles, ramps, platforms, trenches and cultivated plots. The common doorway crossing is selected from the shared terrain edge. Separate dry banks can have independent road approaches. A streamed room retains its immutable layout and surveyed living sites, and caches the settlement plan for the active regional or reference-image mode. Buildings and vegetation share that pavement mask, including exclusions for surveyed spring ledges. The mask rasterizer visits only tiles in each route segment’s expanded bounds. The single indexed structure batch stores per-face material UVs, vertex colours, hearth proximity and object footprints for the WebGPU PBR masonry pass, shadows, fog and sight-line cutaways. Regional stone and the selectable Caldera finishes share the same geometry. Catalog finish changes replace the material on both the resident structure batch and the fixed smithy foundation. Concept mode shades only authored house masonry, preserving the regional workshop and its separate heated steel tools. The Babylon habitat fallback obtains the native geometry through `fallbackRoom` and uploads it with its own simplified materials and lighting.

### Flagstones and shoulders

The [road survey](../src/architecture/roads.rs) reserves half-metre
squares. [Paving](../src/architecture/roads/paving.rs) chooses seeded sites
inside that footprint, clips the polygons against adjacent sites and
reserved space, and cuts chips and fractures into their rims. It checks
the terrain at grid lines and diagonals before seating each bevel. The feet
extend 10 mm below grade. Gaps show the original ground, so the same
shoreline and wetness can run between the stones.

The [mineral bake](../mineral.rs) stores slope, tint and sediment affinity.
The second UV set records distance toward the rim and a stable stone
identifier. The [material](../src/render/masonry.wgsl) turns the grain per
piece and adjusts surface normals, wear and moss. A [shared road mask](../src/render/environment/verge.rs)
keeps roots off the walking surface and feathers gravel and compacted
earth into each district. Each page carries a margin, signed room address,
world seed and generation. A stale page cannot mark another district.
The [road survey](../../server/sim/src/mobpit/roads.rs) also supplies the
authority's [fuel map](../../server/sim/src/mobpit/living/fuel.rs). Any
one-metre square touching a canonical paving tile stops surface fire.
An ember can still cross the road and land on receptive ground. Local
facade previews can show an extra walk to an otherwise isolated building.
That presentation override cannot change the authority's fuel map.

### Materials and cuts

One opening layout reserves the doors and glazing before placing braces
and columns. The rails meet the jambs. A lower timber plate supports the
diagonal braces. Each doorway has recessed boards, hinges and a latch.
Angled reveals, a stone sill and a projecting lintel frame the windows.
The native generator records the glazed vertices separately from the
woodwork. The [WebGPU chart](../src/architecture/windows.rs) gives all four
panes one view behind the sash. The [glass shader](../src/render/windows.wgsl)
intersects the sight line with a recessed wall, ceiling and curtains. Light
changes at dusk, the sky reflects at grazing angles and the local wetness
controls window-specific droplets. The view is a shader effect. The solid
footprint still governs movement.

The mesh preserves a surface role per vertex and each face has one role.
Each half of a gateway uses the same edge owner for shape, palette and
masonry layer, including where two biomes meet. The room batch also carries
the information needed for the near-camera cutaway and hearth lighting.
The [material baker](caldera.md) supplies the texture arrays.

`rock_cut` takes the actual boundary samples around a trench. Layered
stone descends to a closure below the fall floor and never moves the
walkable lip. In selected highland and steppe cuts the inner walls pick
up the light of the [molten surface](fire.md).


### Shared boundaries and open water

Both banks contribute to one choice of stone, gate and wall for each
signed boundary. The survey uses the same canonical owner, climate, seed
and moisture on opposite sides. Agricultural boundaries favour fieldstone
and timber. A settlement can have a dressed civic wall or a gateway.
Some doorways have no overhead arch, so farm tracks, coastal inlets and
temple entrances have different silhouettes. The opening and its clearance
come from the physical layout.


The wall adapter surveys five positions along each solid span, on both sides of
the common room cut. Strong marine exposure selects a coastal rock span using
the same owner coordinates, seed and regional geology on both sides. The narrow
wall footprint becomes a fractured seaworn outcrop, with varying sedimentary
beds, salt-weathered crests, darker tidal erosion and chiseled facets. Rock
profiles meet precisely on the common seam. Their crest stays within the
original 1.6 m wall height and all vertices stay inside the original footprint.
Selected intact masonry and the jambs of actual arches remain as harbor ruins.
Wall-rooted ivy and moss use intact masonry spans. The rock has its own
lichen pigments. The existing structure batch uses the rock material with its
bedding aligned to the geological ledges.

Strongly marine approaches can open a passage across its entire width.
Where four open sea edges meet, four independently generated basalt faces
share a weathered summit. Each quarter keeps the original 0.4 m footprint,
1.6 m collision height and an embedded stone foot. Each costs 88 triangles.
Offshore rooms omit the ordinary post-top hearths. See [the marine survey](water.md#marine-coasts-and-reefs).

### Workshop

The surveyed smithy reserves a 1.28 m site with a 0.92 m collision cylinder for its masonry furnace, mold table, steel anvil and rocket gantry. Native geometry provides a separate crucible, heated billet, hammer, electrode, rocket and fins. The room's workshop state controls molten metal, pouring, timed hammer blows, the moving weld seam and launch. The WebGPU adapter reuses the uploaded rigid meshes, moves the tools, and renders incandescent sparks, raymarched furnace flame and exhaust density, and a historical smoke trail. The settlement road reaches the workshop without covering its footprint or the adjacent garden and tree sites.


### Export a reference building

Open **B → Land → Build from a reference image**. A local worker examines
a front-view PNG or JPEG. A confidence below 60% waits for confirmation.
You can change roof shape and rise, storeys, bays, columns and masonry
material. The image supplies pigments and proportions. The grammar supplies
depth and unseen sides. **Mark house** pins one usable
foundation even when another is closer after a handoff.

The marker waits for the local landscape to show the active design before
it considers any neighbour. This prevents an early, faster-loading neighbour
from capturing the bearing while a local house is still being rebuilt.
From deep water the renderer checks up to four rings of rooms around the
observer, within the signed coordinate limits. It verifies the same eligible
footprint and building recipe as the destination. One spare streaming frame
can process a layout or a terrain survey. It skips up to eight known offshore
or otherwise ineligible candidates. The result stays with the occupied room
and requires no server wake. The [offshore regression](../../client/tests/mobpit-concept-browser.mjs)
starts in `pit.-11.-12`. With the default seed the normal authored plan in
`pit.-9.-14` builds the marked house.

**Export building (.glb)** creates a self-contained glTF 2.0 binary locally
in a dedicated worker. [Batch export](concept-batch.md) uses the same
native grammar for offline image sets. The file uses the same authored house mesh as the game, with the inferred roof shape and rise, storey count, window bays, columns, and trim pigments. A triangular reference roofline places a gable toward the entrance. The authored ground floor retains its observed glazed bays alongside a separate entrance, and saturated cool as well as warm window colors carry through to the model. For portability it uses a representative 2.4 m collision radius, a ground-level origin, and metre coordinates with Y up. The footprint may differ from a smaller or larger building site in the current room.

The GLB includes indexed mesh primitives, facade UVs, normalized normals, per-vertex craft pigments, and embedded PNGs for the selected material's base color, tangent normal, and occlusion/roughness/metalness maps. The base-color alpha carries the Caldera relief height for hosts that support it. Roof, timber, glazing, and metal trim use their authored pigments and corresponding glTF PBR materials. The original reference image, room layout, and game simulation are unnecessary to open the exported asset in a glTF reader. Runtime weather, cutaways, and room lighting are supplied by the host rather than baked into the building. Export does not change the active concept, and restoring regional buildings still clears the image-generated geometry and material.

## Gameplay and geometric constraints

The layout remains authoritative. Outside boss rooms and the classic pillar pattern, dry existing obstacle sites may enlarge into dwelling foundations (look 4). A deterministic clearance survey chooses a 2.25–3.2 m radius only when the complete foundation and access lip are dry, away from the central doorway cross, spawn points, original and adjusted mob homes, neighbouring obstacle circles, ramps, platforms and trenches. Growth preserves existing site centres and all non-selected obstacles; the same allocated radii determine native and predicted movement, ray colliders, terrain support, gardens, workshop siting, vegetation and road clearance. The dwelling walls reach the original obstacle height and its stone approach is inscribed inside the reserved footprint. Landmark bases stay in existing reserved obstacle sites. If a room has no residential site, an applied reference may preview its facade on one dry, gently sloped column or boulder footprint at least 0.8 m in radius. The original reserved circle, trees, crystals and hearths are preserved. Roofs, ornaments, canopies and upper door arches are decorative above the simulation's cylinder and wall collision. Open corridors and ordinary ground-level traversal retain their original clearance. Trench stepping stones become separate masonry bridge piers at their original walkable locations. Banners are static folded geometry. Terrain, weather materials, fire particles, lighting and vegetation ground cover belong to the renderer and other world modules.

## Upstream reference and scope

[img2threejs, revision d4a67955a83f4b8c9a2a4da02fe9443f13c560e4](https://github.com/img2threejs/img2threejs/tree/d4a67955a83f4b8c9a2a4da02fe9443f13c560e4), is Apache-2.0 licensed and served as a design reference. Its `docs/ARCHITECTURE.md`, `forge/stage2_spec/` and `forge/stage3_build/generate_threejs_factory.py` describe staged component and profile/loft construction. The original Rust recipes apply those general ideas to game-oriented footprints. The local concept import decodes a PNG or JPEG in a browser worker and surveys visible facade bounds, roofline and rise, window rhythm, pilaster or column count, storey elevations and colors in Rust. These observed features determine a collision-sized `BuildingStyle`; the confidence estimate and image coordinates are returned with the result. A representative local wall crop also conditions one of the 24 Caldera material equations, generating six PBR channels and a renderer-ready pack. The imported pack is bound to the authored house masonry tags. Roads, local temples, walls and the ground retain their regional materials, while the normal catalog finish control still changes regional masonry globally. The workflow is procedural image-conditioned architecture and material generation. A single photo provides visible facade evidence; building depth, obscured sides, metre-scale heights, doors and other unseen components use the bounded architectural grammar. See [caldera.md](caldera.md) for the material authoring workflow.

## Validation

Shared tests cover repeatable output, finite geometry, distinct focal skyline heights, bounded foundations, crystal retention, terrain-aware settlement density, authored facade geometry and clear passage widths. Photo-inspired fixtures verify roof shapes, window bays, storeys, pigment sampling, crop bounds and the PBR channels of all 24 material equations. An additional spired building reference tests vertical columns and window rhythm, comparing the emitted 3D mesh with flat-roofed and column-free versions. A gabled reference with saturated blue glass verifies the frontal ridge orientation, glazing color and retained ground-floor window count. A production room test reconstructs native meshes for surveyed full-sized house sites directly from image metadata, then verifies exact regional restoration. GLB tests decode binary position accessors independently and compare them with the native authored geometry. Across 64 seeds the conifer check requires foliage above two metres, coverage around the lower crown and progressively shorter tiers reaching the leader. Renderer tests also verify connected streets and paths in a village fixture, dry meadow and forest settlements with connected, dwelling-sized home foundations, neighbouring edge agreement, dry-bank and seam paving, and clearance around obstacles, ramps and garden beds.

The renderer tests enforce at most 40,000 structure triangles and 75,000 vertices per sampled room, a 600,000-triangle structure budget across a reference 5×5 neighbourhood, valid facade UVs, and exact projected ramp and platform coverage. They can be run independently of a browser.

```bash
cargo test -p distributed_game_world --lib architecture::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib architecture
```
