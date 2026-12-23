# WeedsJS native vegetation port

Source revision [ceb06436d4314594aeea9d988ae9eb51196e37cc](https://github.com/maxliebscher/WeedsJS/tree/ceb06436d4314594aeea9d988ae9eb51196e37cc), version 0.24.1, MIT. The source catalog and numeric profiles were inspected using the upstream CPU geometry API. The native runtime generates species meshes and textures procedurally from catalog data and seeds.

## Catalog and runtime

The reusable implementation is in `distributed_game_world/src/botany.rs` and its neighboring `botany/` directory. `Species::ALL` has all 180 geometry catalog IDs, with their scientific name and taxonomy scope, source heights, variant counts, detail distances, pigmentation, material map IDs and ecological/harvest flags. `BIOMES` contains all 42 source biome IDs, including all twelve bed plans, seven arable profiles, lagoon, reef and coral garden. `SURFACES` contains the six source moss and lichen profiles. The seven reef animals retain the source kingdom distinction. Where a profile omits a measurement, the native recipe supplies a sensible value.

| Source modules | Native functions and behavior |
|---|---|
| `geometry.js`, `taxonomy.js`, `species.js`, `plants.js`, `botany.js`, botanical shape modules | `Species::info`, `Root::new`, `get_plant_data`, `Mesh::grow_detail`. Generate folded blades, awned grains, branching panicles, broad leaves, pinnate and unfurling ferns, cupped petals, umbels and spikes, fruit and underground storage organs. All 180 specimens generate seeded geometry at five native detail levels. |
| `seed.js`, `biome.js`, `community.js`, `habitat.js`, `field.js` | `cell_seed`, `habitat`, `scatter`, `Biome::sample`. Stable cell assignment, local metres, climate and disturbance, color bands, densities, root masks, surface slope and exposure. |
| `arable.js`, `beds.js`, `cultivation.js`, `tracks.js` | `bed_plan`, `FieldPattern`, `TrackProfile`, weighted crop choices and repeating bed sections. Source bed rows and tramline dimensions are retained. |
| `lagoon-plan.js`, `lagoon-reef.js`, `reef-*.js`, `aquatics.js` | `lagoon_plan`, aquatic site gating, clustered coral/algal species, floating pads and emergent shore plants. Procedural ribbons, feather and fork algae, cushion sponge, table and brain coral, reef rose, sea fan, anemone, sea star and sea cucumber. |
| `seasons.js`, `produce.js`, `roots.js`, `garden-*.js` | `PlantState`, `Root::pick`, growth, maturity, cut height, wet and drought pigment, seasons, fruit or head removal, underground root cutaways and regrowth. |
| `climber-plan.js`, `climbing.js`, `vine-form.js`, `hop-plan.js`, `hedge-plan.js` | `SupportPath`, `train_climber`, `climber_mesh`, `vine_plan`, `hop_plan`, `hedge_mesh`. Guide sampling, openings, growth fraction, root and trellis layouts, clipped box, round, cone and ball hedges. |
| `surface-field.js`, `surface-net.js`, `surface-geometry.js` | `Colony::from_mesh`, `Colony::edit`, `Colony::advance`, `Colony::mesh`, `Root::surface_cover`. Weld surface positions across UV seams, propagate through connected triangle edges, paint, scrape, wear, change moisture, grow six surface species and generate shoots or crust plates. |
| `surface-map.js`, `tissue.js`, `reef-skin.js`, texture generators | `get_plant_map` produces all thirteen named semantic RGBA8 channel sets, seeded and caller-owned. |
| `contacts.js`, `contact-node.js`, `surface.js` | `ContactController`, `ObstacleMask`, stable actor order, motion trails, teleport reset, obstacle clearance and taper. Mob Pit's shared WGSL cover shader bends foliage around the player's swept path. |

All geometry is regenerated from a seed. The WebGPU cover batch consumes native position, color, normal, material, wind and triangle buffers. The Babylon habitat fallback uploads the native meshes with simplified materials. The Mob Pit adapter samples the original playable terrain, water and obstacle layout, preserving portals and lanes. The WebGPU World panel exposes the 42 named planting presets and an automatic regional setting. Automatic regions include dry field margins, mountain pasture, flowering meadow, primeval understory, wetland, surface pond plants and marine reefs where open seawater occurs. Terrestrial roots occupy dry terrain, and rooted underwater forms are height-limited to the water column. Native moss and lichen appear on damp ground and propagate through sampled masonry face and cap cells, following the actual wall normals. Trees are independent regional scenery recipes in the architecture module, with branching limbs, fine leaf sprays, varied pigments and open conifer boughs.

## Organ materials and climbing plants

Leaf, tissue, pad, reef, surface, stem, fruit and fern layers each have a
32² linear map. The baked mip chains total 43,680 bytes. The renderer reads
a layer tag, local UVs and wind attributes from the same plant batch.
Wrapped surfaces split UVs at the seam and weld the duplicate normals.
A narrow cutaway keeps tall foreground leaves off the player at low angles.

The room adapter trains ivy, Boston ivy and Virginia creepers along actual
forest and damp meadow walls. It samples the ground at the stem and leaves
doors, obstacles and holes clear. A continuous woody path survives density
changes. The foliage allocation covers up to three sites and 5,000 triangles
per near room or 1,800 at middle distance. Winter removes the deciduous
colonies. Far rooms omit all three. Separate moss and lichen colonies use a
seeded surface graph, humidity and age to spread through neighboring points.
Their 2,500-triangle near budget includes species-specific crusts and shoots.

The native lamina generator adds pleated margins, serrations, lobes, divided
leaflets and rachises at inspectable tiers. Heritage cereal heads distinguish
kernels and awns, legumes grow pods and tendrils, and maize cobs carry husks.
Brassicas include cauliflower florets, kohlrabi and Brussels sprouts. Root crops
have tapered, swollen, clustered or cylindrical storage organs, lateral roots
and different leaf arrangements. Tomato, pepper, cucumber, pumpkin, fig,
strawberry and berry clusters have individually shaped fruit bodies. Wrapped
organs preserve split UV seams with welded normals.

Mob Pit's authority surveys dry, cleared garden pads. Three repeated crop plots
use the same site and identity for harvesting as the renderer. Species vary by
site across storage roots, fruiting plants and leafy or head crops. Raised soil
and shallow furrows follow the terrain. Low timber edges, flowering borders,
clipped hedges and slender stakes or trellises punctuate the beds. Picked produce
ripens in place. A lifted soil section exposes actual root and tuber organs when
inspection is active. Harvests and fire damage modify growth, reproductive age
and soot through the original roots so regeneration leaves the planting identity
intact. The woodland adapter resolves seeded ecological cohorts at the original
crown positions. Immediately after fire, a few charred stems remain. Pioneer
herbs, grasses and moss establish next, followed by scrub and youthful ferns.
Mature damp stands favor shade-tolerant ferns and broadleaf understory. Older
canopy cohorts thin lower groundcover without relocating their neighbors.

Climbing beans, tomatoes and cucumbers follow metre-scale stem guides on their
installed stakes and rails. Leaflets, lobed blades, flowers and hanging produce
are fixed to these guides. Scorched canes remain visible while leaves and fruit
recover. Every plot follows the same authority scar sample as its harvest prompt.

The room renderer caches its original root survey across growth, seasonal and
fire updates. Exact heat readings remain available to flame effects. Foliage
geometry changes at ignition, cooling and healing thresholds. Mature fruit
trees retain their woody branches and shed seeded leaf clusters. Settlement
trees use a dedicated room batch with immutable healthy geometry and selective
crown indices and soot pigment during recovery. The surviving canopy casts real
shadows and supplies the tree portion of the cached rain interception grid.
Wall creepers retain their attached stems, stone colonies recolonize their
original surfaces, and thin ash patches reveal scorched dry earth between crowns.


Marine gardens survey the actual shelf in stable independent cells. Large
layered table corals, branching sea fans, brain corals, sponges, colorful algae
and sea grass establish warm-water islands with sand tongues between them.
Colder deep shelves support tall leathery kelp and mixed fronds. Their meshes
share the botanical material charts and underwater deformation with the wild
cover. The additional reef batch has a fixed triangle cap across the whole
room, including fully flooded shelves. Schooling fish use seeded body lofts,
rayed fins and GPU school motion over the surveyed water depth. A short
camera-local clearance fade keeps submerged first-person encounters readable
when the eye passes through flexible foliage or coral branches.

## Reference examples and verification

Visual references inspected from the source were the [hayfield](https://maxliebscher.github.io/WeedsJS/plants.html?site=hayfield), [primeval woodland](https://maxliebscher.github.io/WeedsJS/plants.html?site=primeval), [lagoon](https://maxliebscher.github.io/WeedsJS/plants.html?site=lagoon), [coral garden](https://maxliebscher.github.io/WeedsJS/plants.html?site=coralGarden), the [climbers](https://maxliebscher.github.io/WeedsJS/climbers.html) and [moss](https://maxliebscher.github.io/WeedsJS/moss.html). The native tests check all catalog entries and every tier for finite seeded geometry, all biome presets and bed plans, signed hash fixtures sampled directly from upstream `seed.js`, root identity after masking, submerged canopy clearance, harvest/regrowth, connected-surface colony propagation, guides and hedge profiles, contact ordering/trails and material-map channel generation. Mob Pit tests verify adjacent terrain color seams, rooted geometry, repeatable placement, aquatic exclusions and bounded batch size.

## Native adaptations

Native recipes preserve botanical families, ecology, organ distinctions and profile metadata through independently generated mesh topology, stand silhouettes and texture pixels. Native fields use deterministic room strata, mixed-detail batches and organ-level primitives. Live Mob Pit weather and actor contact drive GPU deformation, and precipitation uses selected real leaf triangles for runoff. Garden beds, harvest, regrowth and colony painting are reusable host APIs used by the room adapter. The upstream authoring labs, tile-instance streamer and GLB editor are separate applications.

```bash
cargo test -p distributed_game_world --lib botany::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib habitat
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib climbers
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib architecture::tree_cover
```
