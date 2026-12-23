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

All geometry is regenerated from a seed. The WebGPU cover batch consumes native position, color, normal, material, wind and triangle buffers. The Babylon habitat fallback uploads the native meshes with simplified materials. The Mob Pit adapter samples the original playable terrain, water and obstacle layout, preserving portals and lanes. The WebGPU World panel exposes the 42 named planting presets and an automatic regional setting. Automatic regions include dry field margins, mountain pasture, flowering meadow, primeval understory, wetland, surface pond plants and marine reefs where open seawater occurs. Terrestrial roots occupy dry terrain, and rooted underwater forms are height-limited to the water column. Native moss and lichen appear on damp ground and propagate through sampled masonry face and cap cells, following the actual wall normals. Regional trees use independent architecture recipes with branching limbs, fine leaf sprays, varied pigments and open conifer boughs. The surveyed orchard fig uses the native botanical fruit tree recipe.

## Organ materials and climbing plants

Leaf, tissue, pad, reef, surface, stem, fruit and fern layers each have a
32² linear map. The baked mip chains total 43,680 bytes. The renderer reads
a layer tag, local UVs and wind attributes from the same plant batch.
Wrapped surfaces split UVs at the seam and weld the duplicate normals.
A camera-local clearance fade keeps tall foreground leaves off the player at
low angles and clears nearby flexible submerged foliage at eye height.

The room adapter trains ivy, Boston ivy and Virginia creepers along actual
forest and damp meadow walls. It samples the ground at the stem and leaves
doors, obstacles and holes clear. Coastal rock spans have their own attached
lichen and weathering. A continuous woody path survives density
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

## Playable cultivation and recovery

On dry, fertile sites the world can add a grain, clover or cover-crop field
within 13 m of a kitchen garden. The renderer surveys slope, high water and
footpaths before fitting each parcel. A half-metre margin keeps the furrows
away from roads, player spawns, springs and working garden beds. In **B** →
**Land**, the twelve vegetable bed plans and seven arable profiles request
up to three parcels per room. Fields share the cover draw, including
seasonal stubble and persistent fire scars. Their rows are scenery. Look for
the low timber frames and an **F** prompt to identify harvestable beds.

Mob Pit's authority surveys dry, cleared garden pads and an orchard tree.
Three repeated crop plots use the same surveyed sites for harvesting and
rendering. Storage roots, fruiting plants and leaf or head crops vary by seed.
Raised soil, shallow furrows, low timber edges, flowering borders, clipped
hedges and slender trellises follow the terrain. Climbers such as beans,
tomatoes and cucumbers attach their foliage and fruit to metre-scale stem
guides. Scorched canes remain while their leaves recover.

Find gardens and fig trees from the world atlas or cycle local landmarks with
**L**. Approach a ripe plot or orchard and press **F** or the on-screen harvest
button. A harvest heals up to 18 HP immediately. The nearest plot within 2.35 m
is selected, and figs can be picked within 2 m of their tree. Harvest state
is shared among players. The three plot timers are 46, 72 and 36 seconds in plot
order, and figs return after 65 seconds. Snapshots retain these timers through
room sleep. Picked produce visibly grows back at its original roots.

Open **B**, choose the Land tab and enable **Show a cutaway of garden roots**
to inspect lifted soil sections with actual storage organs and roots. The World
panel also offers all planting presets, seasonal appearance and hearth styles.
Healthy cultivated plants retain edible foliage or fruit in winter. Orchard
branches lose their leaves while ripe figs remain visible. Winter dormancy
still shapes wild specimens. Season and planting previews affect the local
view while crop readiness and fire spread follow the shared simulation.

Press **R** or click to fire a laser. A resolved hit on the orchard or dry
land can ignite the fuel map.
Lightning and windborne embers also start and spread fire. Press **F** at an
active fire edge to douse it and wet the ground. Rain and inundation quench
fire, and wet soil limits later ignition. Burned plots and the orchard reset
regrowth while hot. The authority and harvest prompt use the same published
scar threshold, and ready cultivated fruit remains visible through residual
soot after that threshold clears.

Woodland succession follows stable, seeded original cohorts. A few scorched
stems survive a severe burn. Pioneer herbs, grasses and moss establish first,
followed by scrub and youthful ferns. Recovery advances toward the original
stand age as the scar heals. Mature damp stands favor shade-tolerant ferns and
broadleaf understory, and older cohorts thin their lower groundcover. The
surveyed soil determines the guild's moisture preference. Live rain nourishes
the same community and preserves its root positions.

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

Visual references inspected from the source were the [hayfield](https://maxliebscher.github.io/WeedsJS/plants.html?site=hayfield), [primeval woodland](https://maxliebscher.github.io/WeedsJS/plants.html?site=primeval), [lagoon](https://maxliebscher.github.io/WeedsJS/plants.html?site=lagoon), [coral garden](https://maxliebscher.github.io/WeedsJS/plants.html?site=coralGarden), the [climbers](https://maxliebscher.github.io/WeedsJS/climbers.html) and [moss](https://maxliebscher.github.io/WeedsJS/moss.html). The native tests check all catalog entries and every tier for finite seeded geometry, all biome presets and bed plans, signed hash fixtures sampled directly from upstream `seed.js`, root identity after masking, submerged canopy clearance, harvest and regrowth, connected-surface colony propagation, guides and hedge profiles, contact ordering and trails, and material-map channel generation. Mob Pit tests verify adjacent terrain color seams, rooted geometry, repeatable placement, aquatic exclusions and bounded batch size. Garden tests cover winter produce and trellises across 31 seeds, root inspection, and fruit visibility in recovering plots. Authority tests cover shared harvest timers, sleep and the published scar gate. Succession tests follow the quantized burn bands to their seeded end state and check wet and dry weather on the same cohort.

## Native adaptations

Native recipes preserve botanical families, ecology, organ distinctions and profile metadata through independently generated mesh topology, stand silhouettes and texture pixels. Native fields use deterministic room strata, mixed-detail batches and organ-level primitives. Live Mob Pit weather and actor contact drive GPU deformation, and precipitation uses selected real leaf triangles for runoff. Walking through vegetation bends nearby foliage along the player’s swept path. The room adapter uses the native harvest, growth and damage state for planted crops and burn scars. Direct mowing (`PlantState::mow`), individual organ picking (`Root::pick`), hedge shaping and colony painting, wear or scraping are reusable authoring APIs. The upstream interactive mowing, drag-contact, climber and moss labs, tile-instance streamer, and local GLB-model editor remain separate applications. The live game exposes harvesting, fire damage and dousing, root inspection and automatic surface growth through its own room controls.

```bash
cargo test -p distributed_game_world --lib botany::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib habitat
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib climbers
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib architecture::tree_cover
cargo test --manifest-path examples/game/server/Cargo.toml -p mobpit_rooms --lib landscape
```
