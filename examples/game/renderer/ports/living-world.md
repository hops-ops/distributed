# Playing and verifying the living world

Start [WebGPU Habitats](../README.md#pin-and-setup), then use the links below on
the default development server. The [interactive guide](http://localhost:5173/guide/)
has instructions and direct launches. The [atlas](http://localhost:5173/) also lets
you choose any signed room in the world. The location links set an entrance
and a view. They do not install a scene or override its allocation rules.

**For shared events, try B → Sky & sea → Use live weather.** The local
clock starts at Still and controls the sun. Temperature, rainfall, ice,
crops and hazards follow server time even under a preview sky. A live
season lasts 6 minutes 24 seconds. Two guest identities in separate
browser profiles can watch the same change from different viewpoints.

**For sound, enable B → Play & sound → Sound.** Use V for first person,
WASD to move, B to close the settings and M to inspect the terrain.
The starting links use the default seed. The HUD uses the same place names
as the atlas. An unlisted room gets a label from the permanent bed survey.
Open Water, Shoreline, Waterfront, Shallows and Wetlands describe the area
and depth of the water. A storm or freeze can change the conditions without
renaming the room.

## Field guide

| Try this | What to look for | Where to trace it |
| --- | --- | --- |
| [Wildflower Meadow](http://localhost:5173/guide/#meadow) · Walk east, then turn to look behind you. Change season under B → Sky & sea. | The stalks part and spring back. Follow the grass down to the river and look for bare ground along the path and at the waterline. | [Grass controls and budgets](../README.md#grass-fields) · [Site survey](../src/habitat/grass.rs) · [Tracks](../../../../distributed_game_world/src/grass/contact.rs) |
| [Meadow Ford](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.22.-16&weather=live&toward=north) · Move north with W. Open M and select Passage. Try [two more wet gates](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.4.20&toward=north&weather=live). | A sloping bed below the waterline continues through the arch. Walk or row as depth permits. Crossing the seam should preserve the waterline without a jump. | [Terrain and supports](../../server/sim/src/mobpit/drainage.rs) · [Two wet gates](../../client/tests/mobpit-habitats-browser.mjs) |
| [Reedwater Falls](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.6.-8&weather=live&find=fall) · Open B and inspect the forecast. | Rain and thaw fill linked reservoirs. Delayed overflow reaches lower rooms. Spring discharge, plunge foam and mist respond to supply. | [Downhill routing](../../../../distributed_game_world/src/ecology/catchment.rs) · [Rain and snow budget](water.md#routed-rain-and-meltwater) |
| [Ice Crossing](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-9.-16&weather=live&find=fall) · Use M to find intact ice. Dash with E. | In cold conditions the player stands on the plate. A fracture removes support and opens a lead. Watch the falls freeze and the ice shed pieces during a thaw. | [Support, icicles and calving](water.md#seasonal-ice-and-fractured-leads) · [Fracture delivery and recovery](seams.md) |
| [Open Channel](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.6.8&weather=clear&toward=north&sea=windsea) · F to board, W to row. Steer into each opening against the current. | Cross from 6, 8 through 6, 9 to 6, 10. Turn and watch the earlier wake drift. Oars and rider follow the hull. Try to beach on a shoal. | [Keel clearance](../../server/sim/src/mobpit/skiff.rs) · [Handoff under latency](../../client/tests/mobpit-living-browser.mjs) |
| [Shell Strand](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.10.-7&weather=clear&hour=15.4&toward=west&sea=windsea) · Use V and walk towards the break. | Crests fold into tubes, throw spray, then send foam across wet sand. Water drains away before all the wet film and foam disappear. | [Crests and swash](../src/render/surf.rs) · [Retained shore water](water.md#shorelines-and-weather) |
| [Reef Garden](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-16.29&weather=clear&hour=15.8&find=deep) · Leave the boat if seated. Use V and hold X to descend. | Swim through coral, fish and kelp. View distance, scattering, shafts, caustics and sound respond to the submerged camera. Release X to surface. | [Water column](../src/render/underwater.rs) · [Reefs](weeds.md#deep-reefs) |
| [Kitchen Garden](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-12.18&weather=clear&season=summer&roots=1&find=garden) · Browse seeds with I first. Harvest with F, step onto that bed, then use I and choose Plant now within 15 s. | Harvest heals up to 18 HP. A second visitor sees the same crop choice and regrowth. Inspect roots, poles, trellises and hedges. Larger fields are scenery. | [31 seeds and timed regrowth](weeds.md#playable-cultivation-and-recovery) · [Two-player planting](../../client/tests/mobpit-planting-headless.test.mjs) |
| [Wild Orchard](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-16.16&weather=live&find=tree) · Pick ripe fruit with F. Change the view season under B. | Fruit returns after 65 s under healthy conditions. Watch leaf clusters, fruit, woody stems, moss patches and the snowline. | [Botanical detail tiers](weeds.md#nearby-specimens) · [Growth and burn state](../../server/rooms/src/zone/landscape.rs) |
| [Storm Road](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-3.1&weather=front&clouds=anvil&hour=14.2&find=storm) · V and look up. In B select Shape clouds. | A travelling front pulls debris into its vortex. Edit cloud direction, spacing, height, density and upper wisps. For actual danger use the atlas storm layer and Find a lookout. | [Moving front and lightning](weather.md#live-world-weather) · [Localized roof and leaf rain](../src/render/rain.rs) · [Live storm search](../../client/tests/mobpit-atlas-browser.mjs) |
| [Find dry fuel](http://localhost:5173/#map/-88/-94/tree) · Select **Find dry fuel** on the map. On a successful survey, choose **Enter room**. Follow the bearing, aim in V, ignite with R and approach to douse with F. | The leading edge can strike an orchard. Wind carries embers, heat consumes fuel and rain cools it. M distinguishes active burns from scars. Return to see pioneer cover and later woodland. | [Combustion](fire.md#live-woodland-and-workshops) · [Shared fire](../../client/tests/mobpit-wildfire-headless.test.mjs) · [Sleep and restart](../../client/tests/mobpit-seams-headless.test.mjs) |
| [Ember Foundry](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.4.-17&weather=fair&hour=16.93&find=smithy) · Follow the F prompts. Visit [Molten Ravine](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-6.0&weather=fair&hour=17.45&find=vent) afterwards. | Melt and pour steel, forge fins, weld the rocket and launch. A second visitor sees the same operation. At the ravine watch molten flow and drifting ash from the rim. | [Shared workshop](../src/render/foundry.rs) · [Lava and ash](fire.md#volcanic-cuts) · [Timing and sound](sound.md) |
| [Market Street](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-18.10&weather=clear&hour=16.5&toward=south) · Follow the paving to a building. Compare [The Blue House](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.7.3&weather=rain&hour=16.25&find=home). | Door orientation, roads and courtyards follow the dry parts of the terrain. Local craft, materials, trees and fields vary with the site. Glass reflects the sky and shows lamplight after dusk. | [Settlement survey](../src/architecture.rs) · [Street routing](../src/architecture/roads.rs) · [Building grammar](../../../../distributed_game_world/src/architecture/structures/buildings.rs) |
| [Land controls](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-11.-12&weather=clear&hour=14.8&controls=1&panel=land) · Try Landscape materials from an image, then Build from a reference image. Check the draft and use **Apply building** if prompted. Follow **Mark house** once a site appears. | Compare the same landscape before and after. Locate a dry foundation or export a textured GLB. Try farther inland if the four surrounding rings have no site. An invalid replacement preserves the prior result. | [Regional sampling](caldera.md#landscape-materials-from-an-image) · [House export](architecture.md#export-a-reference-building) · [Offline batch](concept-batch.md) |

## Reusing the generator

1. Start with the [world crate](../../../../distributed_game_world/README.md).
   Supply a seed, signed world coordinates, time, terrain and local obstacle
   surveys. Keep the same coordinate convention in the renderer and host.
2. Keep movement, boat clearance, ice support and ignition in the shared
   simulation. Store plot deadlines, player damage, fuel, fractures, seams
   and workshop state on the room authority. Only detailed renderers need
   per-frame meshes, texture arrays and light or sound pools.
3. Test an unselected room, an occupied neighbour and a sleeping neighbour.
   The [verification commands](../README.md#verification) cover native and
   Wasm agreement, live handoffs, device loss and the aged-store test.
   [Measurements and integration decisions](evaluation.md) record what
   has been tested and what remains hardware-dependent.

### Scope of the port

A catchment routes water through up to four 40 m steps. A fire can relay at
most twice before a new ignition. Dormant rooms recover recent events using
bounded history. Ice plates provide support. Detached ice, fish, debris,
breaking waves, local beach run-up, volume effects and hull pressure are
presentation. The real skiff checks still-water depth, terrain and walls,
and its detailed visual pose follows the waves.

The native models cover the 180 plant entries and 42 habitats of the reviewed
revision. Individual plant meshes and many visual effects use independent
geometry and budgets. The settlement and image tools infer a procedural
exterior from a front view. Reflected skies, receding walls and curtains in
the glass are shaders. The buildings have no playable interiors. This
implementation does not reproduce every upstream showcase, editor or asset.
