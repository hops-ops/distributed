# Mob Pit · How a fire burns out

A fire advances as neighboring fuel dries and releases gas. It recedes where that supply runs out, even while another flank grows. Glowing carbon and drifting smoke continue after the flame has gone. This is a game model in normalized dry mass and accelerated game seconds.

Build the [WebGPU client](../README.md#pin-and-setup) and open [Cinder Grove](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.-88.-94&weather=live&hour=16.4&season=summer&camera=close&grass=lush). Aim at dry grass or the orchard with **V**, fire with **R**, and move close to use **F**. Look across the slope for the moving edge, then raise the camera to follow it around water and paving. The atlas can find dry fuel if the room is wet or already spent. Local lighting, rain and season controls only change presentation.

## Results

| Measurement | Earlier fire | Fuel-driven fire |
|---|---:|---:|
| Most sites losing flame in one 60 Hz frame at the original 0.17 threshold | 64 | 4 |
| Largest adjacent group lost in that frame sweep | At least 16 | 2 |
| Last flame above 0.17 in the initial 400-site burn | 28.45 s | 38.13–38.14 s |
| Accepted generated-room ignitions | 20 / 24 | 20 / 24 |
| Accepted runs with a return on trace fuel | 18 | 0 |

The [residence replay](../../../../distributed_game_world/tests/fire_residence.rs) exercises the actual wire encoding, decoding and presentation envelope. All 400 sites eventually burn. At the current draw threshold, at most three sites fall out in one frame at 60 Hz. The test also samples 30 and 120 Hz and a second survey phase. These are eligibility counts before camera clipping and shading. An explicit water strike is allowed to remove a whole wet area at once.

The [generated-room replay](../../server/sim/tests/generated_wildfire.rs) repeats the three rooms and weather window below with and without local firebrands. One start is rained out and three are too wet. Neither series has a depleted-site restart. Fifteen accepted fires spread beyond the first metre with firebrands enabled, thirteen without. Each attempt gets a fresh room. In the separate dry single-site test, 0.85 units of cured grass last 4.22 s above 0.025 release and 1.65 units of wood last 16.65 s. Both leave glowing char.

## How the model works

### Fuel, heat and recovery

The 10 × 10 room survey retains its quarter-second clock. Each patch has sixteen one-metre support samples. Only disturbed patches need detailed reaction state. [Woodland](../../../../distributed_game_world/src/ecology/woodland/transport.rs) advances that state at 60 fixed steps per game second. Each step uses the previous release field, so iteration order cannot accelerate a front.

A solid-mass debit records the amount decomposed in each class. Heat, usable fuel, new shoots and the fraction of vegetation lost have separate histories. The first shoots mask some of the scar. A site needs at least 16 cool seconds for fine material or 34 for wood before growth, then enough shoots to form a new cohort. Recruitment requires 33% or 55% of local capacity respectively. A new ignition needs at least 12% available stock and adequate energy. Cooling alone cannot start a flame. Surface wetness, local inundation and the water held in living leaves have different effects.

### Flaming, glowing and smoking

The [reaction](../../../../distributed_game_world/src/combustion/pyrolysis.rs) partitions each debit among volatile gas, solid carbon and inert material. Only the mixed and burned part of the gas produces flame. Unburned gas can disperse. Carbon oxidizes more slowly and feeds glow and smoke. Tests balance the stocks against the integrated flows after every step.

The room tests a grounded player's own dry metre, height and release above 0.42 before applying burn damage. Both the use prompt and the server require a reported release grade of at least 12/63 within 4.7 m. The bucket wets a 5.8 m disk. Cut metres stop emitting immediately, the other side of a patch can keep burning, and already detached smoke continues drifting. Where water hits a hot patch, a short cloud of steam lifts from the hottest contact point. A late observer cannot replay that puff from the wet ground. Dousing never restores lost vegetation.

### Living leaves, cured stems, litter and wood

The [fuel survey](../../server/sim/src/mobpit/living/fuel.rs) shares stand density, length, shade and straw with the meadow. Standing dead stems and litter vary with season. Green tissue needs sustained heating to dry, although a spark can ignite receptive litter underneath it. A tree contributes wood at its actual root. The authority samples the midpoint of each of 32 seasonal bands so neighboring rooms agree regardless of when they wake. Blades follow the same seasonal curve continuously.

A signed road and settlement survey excludes paving, terrain cuts, obstacles and unsuitable roots before transfer. A square touching a paved half-metre tile is conservatively excluded. Snow shields unheated metres even when an adjacent flame melts its own cover. A receding waterline leaves moisture where the bed was flooded.

### Wind and connected fronts

Only face neighbors on compatible ground exchange ordinary heat. Slope and a shared, time-varying wind bias the transfer. The receiving metre limits combined input, owns its mass and keeps its age through a merger. Explicit firebrands can cross a gap. A turn in the wind changes where subsequent heat and smoke go.

The [renderer](../src/render/wildfire/incident.rs) tracks connected sources in signed world coordinates. Splits preserve the largest surviving component's identity. Peaks feed light and sound. Smoke continues moving under its own velocity as it adjusts to the new wind. Displaced puffs fade when competing for the 18 local volume slots. A separate draw can show up to 8,192 ground flames within 48 m. Volcanic ash has 11 independent slots.

Grass and soil sample the same four-channel field of loss, residual temperature, ember glow and representation. The 25-room buffer is at most 164,100 bytes. Stable frames skip writes and an unchanged page table permits one aligned partial write. Dense understory geometry batches subsequent scar changes for up to 0.75 s before requesting another streaming slot. Initial fire damage, crop availability, grass, ground, and fire signals update independently of that throttle.

### Multiplayer, restart and limits

The [room seam contract](seams.md) separates live contact, water and durable spotting. The versioned fire header describes the set of patches. Each changed patch carries its own generation, revision, time, reached and quenched masks, loss and hot-site samples. Late observers join at the current age. Membership changes retire stale rows. The old scar projection and pre-existing save readers remain available. Regenerate and deploy the game client and workers together because the game schema adds entity kind 5.

A zero-gap checkpoint restores the simulation without rerolling an ignition. On long gaps the room ages its own pockets with bounded work. There is no continuous spread through arbitrary sleeping rooms. Live wind, heat and reaction rates are gameplay approximations. The model has no fluid solver or full history of weather over a sleeping forest. Authored hearths, metalwork, rocket exhaust and volcanic ash retain their own source rules.

### Observed cost at Cinder Grove

One release run on an Apple M5 Max used headless Chromium 149 at 1440 × 810 with lush grass. The camera stayed on the same ground. Of 1,769 frames after ignition, 762 had at least 50 active sites, with a peak of 95. GPU timestamps spanned the first to last recorded pass on every third frame.

| 95th percentile | Before ignition | At least 50 active sites |
|---|---:|---:|
| Frame interval | 9.2 ms | 9.1 ms |
| Synchronous renderer call | 1.5 ms | 1.8 ms |
| GPU span | 5.19 ms | 5.58 ms |

No ground flames were dropped for capacity. Up to 20 lower-priority volume candidates competed beyond the 18 available slots. The longest GPU span in the busy subset was 15.02 ms. These measurements include the rest of the scene, vary with live weather and describe one machine. A separate 300-tick native benchmark measured 0.062 ms at p95 for the active room's landscape update alone, including ticks between reaction batches.

## Reproducing the checks

Run from the repository root.

```sh
cargo test --locked -p distributed_game_world --test fire_residence -- --nocapture
cargo test --locked -p distributed_game_world --lib combustion::pyrolysis -- --nocapture
cargo test --locked --manifest-path examples/game/server/Cargo.toml -p game_sim --test generated_wildfire -- --nocapture
cargo test --locked --manifest-path examples/game/server/Cargo.toml -p mobpit_rooms native_room_contact_and_douse -- --nocapture
cargo test --locked --release --manifest-path examples/game/server/Cargo.toml -p mobpit_rooms active_fuel_weather -- --nocapture
```

The synthetic burn peaked at 2,265 bytes for the complete fire header and patch strings before outer framing. The native two-host test measures actual zone deltas, the late baseline and contact separately. Run [the full game smoke suite](../../README.md) for the two-client celld test and the SvelteKit fleet. The latter uses a generated floor for its jumping and landing check.

## Baseline at 16da5613

The [previous implementation](https://github.com/hops-ops/distributed/tree/16da5613de2711038fc07c743a107b6bd8920059) produced the following trace on 23 December 2026. The table and source links in this section refer to that revision.

| Time in the controlled run | Observation |
|---|---|
| 4.30 s | All 400 one-metre samples in the 20 m square qualify to show ground flame. |
| 11.00 s | The center's fuel reaches zero. All 16 center samples still qualify. |
| 21.45 s | Those 16 samples vanish together, more than ten seconds after the fuel was spent. |
| 23.00 s | Four four-metre cells change from heat grade 2 to 1. |
| 23.20 s | On the same interpolated frame, 64 samples cross the display threshold. The field goes from 336 to 272. All 25 column candidates still qualify before ranking and culling. |
| 28.45 s | Ground-flame eligibility reaches zero. Every cell has lost its final 16 samples as a group in this first pass. |
| 31.25 s | Cold-enough ash at the center regains 0.000850 fuel units out of 0.85. |
| 35.30 s | The first weak ground flames qualify again without another external ignition. |
| 36.75–36.80 s | The center reaches grade 2 with raw heat 0.2204, below its consumption threshold of about 0.259. It still holds that entire 0.1% refill. All 16 center sites qualify by 36.80 s. |

**The leading edge has timing. The dying edge has one switch per cell.** The baseline [Fireline](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/combustion/fireline.rs#L65-L81) reconstructs arrival over connected one-metre sites, including the edges of neighboring rooms. Each site's attack saturates after 0.24 s. From then on, all reached sites share the same eased heat. [Scar](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/ecology/woodland.rs#L88-L111) encodes eight heat and eight char levels. [Ground flames](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/examples/game/renderer/src/render/wildfire/front.rs#L88-L102) stop at 0.17. Interpolation shifts the frame of the jump. It cannot separate sixteen identical histories.

**Ash can turn back into apparent flame.** [Recovery](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/ecology/woodland.rs#L405-L426) adds biomass when heat is below 0.05 and some char remains. Even a tiny refill re-enables [neighbor heating](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/combustion/spread.rs#L404-L483). The renderer can show a warm site before that new mass has burned. Holding depleted fuel at zero while preserving char stopped the late returns. The 64-sample loss remained. Turning off local embers also left the abrupt loss in place.

**The underlying signals get mixed again in the client.** [Scorch](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/examples/game/renderer/src/scorch.rs#L50-L65) combines char with 93% of heat, so apparent grass destruction can reverse on cooling. Smoke, light and sound candidates use hot cells. A column can lose its source or change rank while the field is still visible. The new version separates those signals at the source.

### What the measurements cover

The baseline probe ran the original `Woodland` and `Fireline` logic, using seed 73, a 40 m room with a central 5 × 5 patch of burnable cells, all 16 sites supported per cell, normalized fuel 0.85, fuel rate 0.725 and moisture 0.17. One ignition starts at local [2, 2]. The default case has a 4 m/s east wind and no rain. Use elevation 0, char threshold 0.37, water level −5, unity ignition strength and the central cell at index 55. The room advances at 250 ms and presentation at 60 Hz, with immediate delivery. The probes run 64 s. They measure eligibility before camera culling, pixel shading and the separate volume pass. The measurements do not count actual visible pixels.

The baseline room probe used actual generated surveys, terrain, moving weather, water and snow at the default world seed. It attempts eight starts per room, 24 s apart, beginning at epoch 1798011322. The comparison counts an accepted run if any initially fueled cell was depleted, later published grade 0, then returned to grade 2 or above with less than 0.3% of initial fuel. Grade 0 can still contain residual heat.

| Room | Accepted attempts | Runs with a return | Same starts with spent regrowth held off |
|---|---:|---:|---:|
| `pit.2.-7` | 6 / 8 | 6 | 0 |
| `pit.2.-10` | 7 / 8 | 5 | 0 |
| `pit.-88.-94` | 7 / 8 | 7 | 0 |
| **Total** | **20 / 24** | **18** | **0** |

These are correlated samples of one weather window. The generated-room surveys exclude player actions, extra lightning, incoming room relays, sleeping rooms and packet loss. The guard isolates a cause. Permanent suppression of regrowth would break the living world. The room starts used cell 66 in `pit.2.-7`, 65 in `pit.2.-10` and 66 in `pit.-88.-94`. For each attempt, seed the local `Woodland` with `grid::mix(ctx.seed, 14006, ctx.x, ctx.y)`. Sample the current water field before `kindle_weather`. Skip starts below water or rejected by that method. Compare each surviving start over 256 quarter-second steps of `step_weather_spatial`. For the control, require at least 0.000001 remaining fuel before the recovery branch runs.

## What real fire suggests for this game

**Visible flame is fed by gases.** Heating drives off water. Thermal decomposition of the solid, or pyrolysis, releases gases and vapors. They mix with air and burn above the plant. The solid can also oxidize at the surface. A fading gas supply, glowing char, smolder and cooling ash can overlap across a fire. A grass stem has little standing mass. A log or deep litter bed can support a very different tail. [Prichard and colleagues, *Fuels and consumption*, §2.3](https://www.fs.usda.gov/rm/pubs_journals/2022/rmrs_2022_prichard_s001.pdf#page=14) and [USFS Fire Lab, *Burning rate*](https://research.fs.usda.gov/firelab/projects/burningrate).

**Green, dormant, dead and wet answer different questions.** Curing describes how much of a grass stand has senesced. Live material generally slows spread. Dry thatch below a green canopy can still carry a front. Dead material after rain can be difficult to ignite. A dormant plant may retain a living crown under cured leaves. Strong, sustained heating can dry some green tissue enough for it to contribute. There is no single reliable color or moisture cutoff. [Cruz and colleagues, grass senescence field experiments](https://connectsci.au/wf/article-abstract/24/6/838/21068/Effects-of-curing-on-grassfires-II-Effect-of-grass?redirectedFrom=fulltext) and [CFA, *Grassland curing guide*](https://www.cfa.vic.gov.au/ArticleDocuments/1727/grassland-curing-guide.pdf.aspx?Embed=Y#page=8).

**Wind shapes both the fire and its reach.** Buoyancy and airflow create peaks, troughs and intermittent bursts that transfer heat to fresh fine fuel. A change in wind can promote a flank to a new head. Two approaching fronts do not always accelerate in the same way. Use correlated gusts, local exposure and a limited heat budget at the meeting point. [USFS flame structure](https://research.fs.usda.gov/firelab/projects/flamestructure), [Finney and colleagues](https://www.fs.usda.gov/rm/pubs_journals/2015/rmrs_2015_finney_m001.pdf#page=2), [South Australian CFS on wind changes](https://www.cfs.sa.gov.au/plan-prepare/during-a-fire-what-to-do/bushfire-behaviour/) and [experiments on interacting fire fronts](https://connectsci.au/wf/article/31/5/492/21834/Interaction-between-two-parallel-fire-fronts-under).

**Separate local residence time from total incident duration.** The whole fire can last while an individual point flames briefly. Borrow the idea of time of arrival and remaining fuel fraction from [Mandel et al., WRF–SFIRE §3.5](https://gmd.copernicus.org/articles/4/591/2011/gmd-4-591-2011.pdf#page=7). A bounded game approximation is enough here.
