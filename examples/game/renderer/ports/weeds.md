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

All geometry is regenerated from a seed. The WebGPU cover batch consumes native position, color, normal, material, wind and triangle buffers. The Babylon habitat fallback uploads native meshes with simplified materials. The Mob Pit adapter samples the playable terrain, water and obstacle layout, preserving portals and lanes.

Automatic regions include dry field margins, mountain pasture, flowering meadow, primeval understory, wetland, surface pond plants and marine reefs. Fine grasses, low clover and ferns form metre-scale clumps with bare gaps and regional species mixtures. Raised platforms and coastal foundations have terrain-following fringe plants, shale and occasional driftwood along their aprons. Terrestrial roots occupy dry terrain, while underwater forms are height-limited to the water column. Floating pads follow live water height in the GPU cover batch using the signed room coordinates. Regional architectural trees have continuous branching limbs, layered leaf sprays, varied pigments and open conifer boughs. The surveyed orchard fig uses the native botanical fruit tree recipe.

### Nearby specimens

In a near room the renderer can replace up to twenty coarse specimens with
their native detailed crowns, capped at 4,800 extra triangles per room.
The camera and player share a 5.6 m search radius. First person prioritises
the viewing direction. The host uses species-specific distance thresholds,
visible growth and the original seeded roots. Floating pads, submerged
plants, surface colonies, the orchard tree and decorative strands keep
their own geometry paths. Dormancy, char and regrowth survive the switch.

A move of 1.15 m or a substantial first-person turn can refresh a patch
during an idle streaming frame. One mask entry hides exactly the substituted
plant in the main draw. The replacement uses its existing tissue material,
wind and soil contact. Its visible leaf triangles receive rain. The rain
survey drops hidden catchments in the same update. Press **O** for active
counts or try the [primeval understory](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.22.-16&weather=clear&toward=north&hour=15.88&season=summer&plants=primeval).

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
per near room or 1,800 at middle distance. Ivy retains evergreen foliage
while deciduous creepers shed leaves in winter and retain their woody stems.
Far rooms omit the detailed climbers. Separate moss and lichen colonies use
a seeded surface graph, humidity, shade and age to spread through neighboring
points. Their near and middle budgets are 2,500 and 900 triangles respectively,
including species-specific crusts and shoots. The chosen substrate determines
the species, while humidity changes its pigment.

The native lamina generator adds pleated margins, serrations, lobes, divided
leaflets and rachises at inspectable tiers. Heritage cereal heads distinguish
kernels and awns, legumes grow pods and tendrils, and maize cobs carry husks.
Brassicas include cauliflower florets, kohlrabi and Brussels sprouts. Root crops
have tapered, swollen, clustered or cylindrical storage organs, lateral roots
and different leaf arrangements. Tomato, pepper, cucumber, pumpkin, fig,
strawberry and berry clusters have individually shaped fruit bodies. Wrapped
organs preserve split UV seams with welded normals.

## Explore the living world

Open **Explore** in the world atlas, highlight kitchen gardens, fig trees,
houses or deep water, then select a room and landmark to enter with a bearing.
The atlas surveys the seeded terrain at low water. In play, **M** shows live
water crossings, and **L** cycles local landmarks. **V** switches to first
person for close organ inspection. The **B** World panel has **Land → Planting**
with all 42 named presets and **Local climate** for automatic vegetation.
Season, sun and weather previews are in **Sky & sea**. Enable
**Explore quietly until I attack** in **Play & sound** to observe nearby
plants without attracting monsters before attacking.

For the default seed, these coordinates offer useful starting points.

| Room coordinates | What to explore |
|---|---|
| 22, −16 | Meadow Ford, regional meadow and river margins |
| 3, 4 | Root-bed cultivation preview with Planting set to Root bed (`rootBed`) |
| −12, 18 | Vegetable parcels with Planting set to Vegetables (`vegetables`) |
| −16, 16 | Wild Orchard, layered fruiting fig and winter dormancy |
| −88, −94 | Cinder Grove, weather-dependent ignition, dousing and recovery |
| −7, −12 | Reef Garden, dive among coral |
| −16, 29 and −3, −48 | Dense warm reef and colder kelp beds respectively |

## Playable cultivation and recovery

On dry, fertile sites the world can add a grain, clover or cover-crop field
within 13 m of a kitchen garden. The renderer surveys slope, high water and
footpaths before fitting each parcel. A half-metre margin keeps the furrows
away from roads, player spawns, springs and working garden beds. In **B** →
**Land**, the twelve vegetable bed plans and seven arable profiles request
up to three parcels per room. Fields share the cover draw and cache their
planting layout. Terrain-conforming soil ridges, irregular edges, tramlines,
crop groups, winter stubble and persistent fire scars give each parcel its cultivated
character. Their rows are scenery. Look for the low timber frames and an
**F** prompt to identify harvestable beds.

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

Press **I** to browse 31 crops. Use **1**, **2** or **3** to choose roots,
fruit or greens and the arrow keys to select a seed. **Keep selection** stores
a local preference. Within 15 seconds of a harvest, stand on the picked bed
and choose **Plant now**. The first valid planting wins. It restarts that
plot's growth timer and all visitors see the new variety from seedling to
maturity. If nobody replants, the previous variety grows back. Fruiting
plants keep established stems after picking. Fire closes an open planting
window and delays recovery. The selected variety survives.

The [illustration baker](../../../../distributed_game_world/examples/bake_garden.rs)
renders the mature native specimens offline, choosing a view for each to
show roots or fruit. Opening the collection fetches a single 896 × 448 PNG
on demand. The [shared game input](../../server/sim/src/mobpit.rs) reserves the
upper seven button bits for a five-bit seed and two-bit, one-based bed.
The room checks the footprint, movement mode, fire state and deadline.
Each ten-bit section of `PitView.plantings` carries the variety (0 means
the seeded default), four bits for the remaining window and a freshly
sown flag. Deploy the generated client, renderer, room host and cell worker
together when changing this wire contract.

Open **B**, choose the Land tab and enable **Show a cutaway of garden roots**
to inspect lifted soil sections with actual storage organs and roots. Healthy
cultivated plants retain edible foliage or fruit in winter. Orchard branches
lose their leaves while ripe figs remain visible. Winter dormancy
still shapes wild specimens. Season and planting previews affect the local
view while crop readiness and fire spread follow the shared simulation.

Press **R** or click to fire a laser. A resolved hit on the orchard or dry
land can ignite the fuel map.
Lightning and windborne embers also start and spread fire. Press **F** at an
active fire edge to douse it and wet the ground. Rain and inundation quench
fire, and wet soil limits later ignition. Snapshots retain timed dousing
intervals and precise scar state so recovery and arriving embers respect the
soil's recent history. Burned plots and the orchard reset regrowth while hot. The authority and harvest prompt use the same published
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

## Deep reefs

Follow a deep-water atlas bearing, swim into open water, hold **X** to dive
and tap **V** to view the seabed at eye level. Release **X** to surface.
Marine gardens use stable surveyed shelf cells. Warm-water islands have
encrusting buttresses, stacked scalloped table corals, grooved brain corals,
branching sea fans, sponges and fluted algal cups. Colder shelves support
coherent kelp beds with folded, twisted ribbons and rooted stipes. Fine
branched algae vary their growth habit by species and seed. Reef islands
leave sand tongues and passages between colonies. Native botanical materials,
caustics and underwater deformation reveal these shapes under changing light.

The folded sea fan keeps a short attached foot, five spokes, two staggered
rows of connecting veins and tapered tips even in its 44-triangle stand
form. Denser variants add intermediate veins. Solid outcrops respect the
surveyed clearance for a swimmer in a shallow column.

The reef **colony** mesh allows 39,000 near and 10,000 distant triangles per room.
Close geometry enters within 11 m of the room's edge and remains until 15 m.
The progressive scheduler spreads detailed generation over separate frames
while preserving colony positions. Tiny sites can reuse their near mesh at
a distance when the distant recipe yields no geometry. Six densely aquatic rooms are tested for
both budgets, submerged bounds, finite normals and seeded reproducibility.

A separate [seabed layer](../src/habitat/seabed.rs) handles scattered
submerged species. Sparse pools, floating lilies, banks and harvestable
plants stay with their original cover. Above 80 fully submerged roots,
each 10 m cell has one or more patches of at most 80 roots. A change in
humidity or woodland age leaves this layer alone. A season change still
updates it. Crossings and turns cannot reroll its seeds.

The [renderer](../src/render/seabed.rs) fills a cold view at once. During
travel one spare upload goes to the nearest pending patch across the
resident rooms. It measures distance from both the camera and player to
the actual footprint. The near tier enters at 10 m and lasts to 14 m.
The middle tier enters at 22 m and lasts to 27 m. Changing tier keeps the
previous draw in place until its replacement is available. This trades
additional draws for smaller, local builds and uploads.

In `pit.6.9` all 1,142 roots took 92,520 triangles at middle detail and
235,980 at near detail. Scroll algae accounted for 86,546 of the 143,460
added triangles. The same roots now occupy 22 patches. The largest near
patch has 19,511 triangles. A native test compares every root and total
triangles against the unpartitioned mesh at each tier for the three
Open Channel rooms and Reef Garden. See the [frame measurements](evaluation.md#size-and-frame-evidence).

Up to four schools occupy surveyed pockets of sufficiently deep water.
Warm reefs have tang, butterflyfish, wrasse and anthias. Cod occupy colder
marine shelves and trout inhabit deeper inland water. Seeded body lofts,
articulated fins and GPU schooling give these fish individual motion and
local avoidance of swimmers and vessels. A camera-local clearance fade keeps
near foliage and coral branches readable when the player enters them.

## Reference examples and verification

Visual references inspected from the source were the [hayfield](https://maxliebscher.github.io/WeedsJS/plants.html?site=hayfield), [primeval woodland](https://maxliebscher.github.io/WeedsJS/plants.html?site=primeval), [lagoon](https://maxliebscher.github.io/WeedsJS/plants.html?site=lagoon), [coral garden](https://maxliebscher.github.io/WeedsJS/plants.html?site=coralGarden), the [climbers](https://maxliebscher.github.io/WeedsJS/climbers.html) and [moss](https://maxliebscher.github.io/WeedsJS/moss.html). The native tests check all catalog entries and every tier for finite seeded geometry, all biome presets and bed plans, signed hash fixtures sampled directly from upstream `seed.js`, root identity after masking, submerged canopy clearance, harvest and regrowth, connected-surface colony propagation, guides and hedge profiles, contact ordering and trails, and material-map channel generation. Mob Pit tests verify adjacent terrain color seams, rooted geometry, repeatable placement, water-height tracking of floating pads, route and field clearance, aquatic exclusions and bounded batch size. Garden tests cover winter produce and trellises across 31 seeds, root inspection, and fruit visibility in recovering plots. Authority tests cover shared harvest timers, sleep and the published scar gate. Succession tests follow the quantized burn bands to their seeded end state and check wet and dry weather on the same cohort.

## Native adaptations

Native recipes preserve botanical families, ecology, organ distinctions and profile metadata through independently generated mesh topology, stand silhouettes and texture pixels. Native fields use deterministic room strata, mixed-detail batches and organ-level primitives. Live Mob Pit weather and actor contact drive GPU deformation, and precipitation uses selected real leaf triangles for runoff. Walking through vegetation bends nearby foliage along the player’s swept path. The room adapter uses the native harvest, growth and damage state for planted crops and burn scars. Direct mowing (`PlantState::mow`), individual organ picking (`Root::pick`), hedge shaping and colony painting, wear or scraping are reusable authoring APIs. The upstream interactive mowing, drag-contact, climber and moss labs, tile-instance streamer, and local GLB-model editor remain separate applications. The live game exposes harvesting, fire damage and dousing, root inspection and automatic surface growth through its own room controls. Players can replant entire beds. Single-stem placement and custom hedge or surface edits are native authoring operations. Marine animals and fish schools serve as environmental life.

```bash
cargo test -p distributed_game_world --lib botany::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib habitat
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib climbers
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib reef
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib architecture::tree_cover
cargo test --manifest-path examples/game/server/Cargo.toml -p mobpit_rooms --lib landscape
```
