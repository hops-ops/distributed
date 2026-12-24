# Mob Pit · How a fire burns out

**Wildfire design study** · Baseline [hops-ops/distributed at 16da5613](https://github.com/hops-ops/distributed/tree/16da5613de2711038fc07c743a107b6bd8920059) · 23 December 2026, Chicago

**Recommendation.** Make the moving edge and the dying edge parts of one fuel-driven process. Keep heat, flame, char and airborne smoke separate. Start by fixing the spent-fuel loop and the shared visual cutoff. Let a large fire last by reaching fresh fuel, finding sheltered pockets and burning wood. Making every grass flame live longer would exaggerate a problem already visible in the trace.

This document describes a proposed change to the [current implementation](fire.md#live-woodland-and-workshops). The storm, spread and damage rules remain unchanged. The companion [paving experiment](architecture.md#flagstones-and-shoulders) changes presentation only.

## What a player should see

A gust lays the grass over. Just behind the bending tips, a bright edge rolls downhill with the wind. It pauses where a damp swale interrupts the thatch, splits around the wet center and meets again on the far side. The older side loses height and brightness unevenly. The advancing side can still be growing. A black trail stays black while the last red points go out. A fallen branch can still be burning in the middle. Smoke from a pocket that just went out continues moving away.

If the wind turns, the already warm flank can become the new head. It takes time to heat the new fuel. The old head leans over, shortens and dies where its local supply runs out. The surviving pockets keep their ages. Dousing cuts flame and danger immediately where water lands.

## Why the current fire blinks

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

**The leading edge has timing. The dying edge has one switch per cell.** The current [Fireline](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/combustion/fireline.rs#L65-L81) reconstructs arrival over connected one-metre sites, including the edges of neighboring rooms. Each site's attack saturates after 0.24 s. From then on, all reached sites share the same eased heat. [Scar](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/ecology/woodland.rs#L88-L111) encodes eight heat and eight char levels. [Ground flames](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/examples/game/renderer/src/render/wildfire/front.rs#L88-L102) stop at 0.17. Interpolation shifts the frame of the jump. It cannot separate sixteen identical histories.

**Ash can turn back into apparent flame.** [Recovery](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/ecology/woodland.rs#L405-L426) adds biomass when heat is below 0.05 and some char remains. Even a tiny refill re-enables [neighbor heating](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/combustion/spread.rs#L404-L483). The renderer can show a warm site before that new mass has burned. Holding depleted fuel at zero while preserving char stopped the late returns. The 64-sample loss remained. Turning off local embers also left the abrupt loss in place.

**The underlying signals get mixed again in the client.** [Scorch](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/examples/game/renderer/src/scorch.rs#L50-L65) combines char with 93% of heat, so apparent grass destruction can reverse on cooling. Smoke, light and sound candidates use hot cells. A column can lose its source or change rank while the field is still visible. Preserve the current connected arrival solver and its dry-site exclusions, then give each channel its own lifetime.

### What the measurements cover

The native probe runs the checked-out `Woodland` and `Fireline` logic, using seed 73, a 40 m room with a central 5 × 5 patch of burnable cells, all 16 sites supported per cell, normalized fuel 0.85, fuel rate 0.725 and moisture 0.17. One ignition starts at local [2, 2]. The default case has a 4 m/s east wind and no rain. Use elevation 0, char threshold 0.37, water level −5, unity ignition strength and the central cell at index 55. The room advances at 250 ms and presentation at 60 Hz, with immediate delivery. The probes run 64 s. They measure eligibility before camera culling, pixel shading and the separate volume pass. The measurements do not count actual visible pixels.

The room probe uses actual generated surveys, terrain, moving weather, water and snow at the default world seed. It attempts eight starts per room, 24 s apart, beginning at epoch 1798011322. The comparison counts an accepted run if any initially fueled cell was depleted, later published grade 0, then returned to grade 2 or above with less than 0.3% of initial fuel. Grade 0 can still contain residual heat.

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

### Do we have dormant or dead grass already?

Partly in the rendering. [Stand.straw](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/distributed_game_world/src/grass.rs#L27-L55) varies with local conditions and vigor. [Blade growth and pigment](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/examples/game/renderer/src/render/grass/grow.wgsl#L80-L144) respond to season and other visual state. The [shared fire survey](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/examples/game/server/sim/src/mobpit/living/fuel.rs#L26-L63) derives one generic stock from cover, seeded variation and biome, with a moisture floor. A tree changes placement and presentation without a separate woody fuel reservoir. Rain, wet ground, flooding and snow already influence ignition. The fire has no distinct authoritative living leaves, cured stems, litter and wood to consume.

| Fuel | Small spark | Sustained front | What remains |
|---|---|---|---|
| Lush leaves, little litter | Usually fails or scorches tips | Must pay the local drying cost before it can contribute | Damp, bent or scorched blades, surviving crown |
| Green over dead thatch | May catch in the dry layer | Low, intermittent flame under the green tips | Burned litter under partly standing grass |
| Dry cured or dormant tops | Easily carried if stems connect | Fast, wind-shaped leading edge, short local flaming | Black stems, scattered short glows, living roots where plausible |
| Rain-soaked dead grass | Fails until sufficiently dry | Front stalls or forks around it | Wet, dark straw that can dry again |
| Logs, shrubs, deep litter | Fine material catches first | Longer gas release, localized glowing and smolder | Char and a lingering smoke source where mass remains |
| Water, bare rock, paving | No ordinary surface fuel | A firebreak for contact spread | An explicit ember may land beyond it on receptive fuel |

## Implementation order

### 1. Fix the fuel ledger first

**Ownership** — `distributed_game_world/src/combustion/spread.rs` and `ecology/woodland.rs`, observed by the Mob Pit room authority.

- Record **actual consumed mass** on each fixed step, before recovery or clamping. Accumulate it per cell and fuel class for the publication interval. Preserve enough precision for a barely burning fringe. Deriving consumption by subtracting snapshots confuses burning with regrowth, clipping and harvesting.
- A spent site can cool and retain char. Allow regrowth only after a continuous cool dwell, with roots or a new growth source, appropriate season and available water. Store new biomass separately from old residue. It becomes a viable fuel bed only after a class-dependent continuity threshold. Lighting it again requires new ignition or sufficient fresh exposure. Rain can improve later growth without instantly buying new flammable stock.
- Keep warmth, active flaming, contact danger and eligibility for interaction distinct. Existing `FuelSurvey::exposed` checks heat above 0.42 and site support. A douse target currently uses a lower 0.18 threshold. Explicitly test the published grades, exposed feet, damage, use prompt and harvest behavior together. If residual heat can hurt, show a readable ground warning. Never deal silent damage because the flame budget is exhausted.

**Pass when** the 20 recorded starts have zero returns from a trace refill alone, including the center at 36.75 s. Repeat with local embers disabled. A fully recovered stand can burn again under a new strike. Checkpoint, sleep and wake preserve both the cooling dwell and recovery progress. The current direct guard is a diagnostic control and would fail this last test.

### 2. Turn used fuel into local emission

**Ownership** — shared Rust computes a small release envelope. `Fireline` and `examples/game/renderer/src/render/wildfire` reconstruct its shape. This is the first visual change to ship behind a switch.

Give the authority a short-lived store for volatilized material. Keep char oxidation on a separate, slower path. The equations below are a game model in normalized mass units. Fuel-specific yields, times and ignition doses need calibration.

```text
available gas = previous gas + volatile yield × newly decomposed dry mass
gas burned = available gas × (1 − exp(−dt / mixing time)) × oxygen factor
remaining gas = available gas − gas burned − gas dispersed
flame power = gas burned × heat yield / dt
afterglow power = oxidized char × char heat yield / dt
```

Constrain yield fractions and losses so mass is never negative or counted twice. Preserve a separate residual temperature. Do not drive emission from hot unconsumed material alone. Start with a single fine-fuel class, then specialize it in step 3.

Retain arrival time past the 0.24 s ignition ramp. For each reached one-metre site, retain onset, local allocation, remaining fraction, short vapor release and the last time it produced heat. Compute the trailing edge from the amount already spent, local fuel depth and progression along the wind. Normalize site contributions back to the authority's budget. Use a smooth spatial field across room edges for tufts and gusts. Independent per-cell random timers would make the same square boundaries visible in a different order.

| Visible cue | First tuning sweep in game seconds | Termination |
|---|---|---|
| New tongue | 0.10–0.25 s rise from a reached edge | Cannot start in a disconnected dry pocket |
| Grass gas tail | 0.12–0.42 s decay constant after supply falls | Lose height, break into shorter tongues and cool continuously |
| Fine glowing points | 0.6–2.5 s decay in a subset of the spent bed | No new flame, light source or damage from a cosmetic point |
| Coarse wood or protected litter | Test sustained release and intermittent glow across 8–30 s, scaled by retained mass | Ends when that particular source runs out or is quenched |
| Detached smoke | Test 2–6 s of downwind transport and thinning | Existing density fades independently of its vanished source |
| Water strike, inundation or invalid site | Immediate local flame and hazard removal | Preserve existing airborne smoke and persistent scars |

These are tunable visual starting values for a compressed game clock. They are neither measured wildland residence times nor a blanket lifetime for a fire. Tune the distance between the head and tail at walking speed, then tune the length of the incident by changing the connected supply and wind exposure.

**Pass when** the steady test loses no fully lit 16-site cell in one ordinary frame. No abrupt four-cell drop on the same recorded inputs. Log the maximum per-frame loss and largest connected area lost. Repeat at 30, 60 and 120 Hz with offset publication phases. Hard quench, flooding, unload and an authority correction are separate labeled cases. Compare the rendered captures as well as counts, because a threshold can still pop in WGSL.

### 3. Share fuel composition with the meadow

**Ownership** — `grass::Stand`, `FuelSurvey` and `living::fuel_weather_at_altitude` share one seeded site description. `grow.wgsl` consumes the visual projection. Keep seasonal gameplay on the server clock even when a player changes a local preview setting.

Start from the same density, slope, shade, salt exposure, wear and habitat at each surveyed location. Accumulate four dry-mass reservoirs per active site or coarse cell. Keep curing, dormancy and moisture independent. Use recent rain, pond coverage, snow and exposure to determine dead-fuel wetness. Let live tissue change more slowly. Debit a drying cost before live tissue feeds the gas pool. Move senescent growth into cured stems and fallen litter while preserving total mass. Anchored tree and log sites own coarse fuel.

A front preheats fuel by a bounded contribution from nearby burning sites, with losses for cooling, evaporation and spread over distance. The existing solver takes the strongest neighbor and a separate maximum for radiant heat. A bounded contribution from multiple burning faces can heat a green patch more than one spark without multiplying an entire incident. Limit the sum to energy actually released. Retain explicit spot embers as isolated ignition attempts.

Persistent vegetation loss follows consumed biomass. A radiative flash may bend or discolor blades transiently. Do not restore a burned root when the transient heat drops. Show spring shoots rising through char only as actual biomass returns.

**Pass when** the same weak ignition fails on saturated and mostly green bare stands, travels along connected dry thatch beneath green tips and burns cured grass under the same wind. A sufficiently long adjacent burn can dry a partially green patch. A gap of rock or open water stays clear. Accumulated consumption plus remaining mass plus explicit exports balances the supplied dry mass and growth within a documented numerical tolerance.

### 4. Give the whole fire a wind history

**Ownership** — `distributed_game_world` supplies exposure and directional connectivity, the room runtime exchanges boundary facts, and the renderer chooses a bounded number of emitters.

1. Evaluate one continuous wind field in signed world coordinates and shared time. Use its slower component to steer heat transfer, faster coherent gusts for grass and flame bend, and a low-pass history for rising smoke. A turn changes where heat lands. It cannot erase the old direction's warm ground.
2. Track connected **active fuel** through the existing one-metre dry support. Build components over facing samples. A corner touch across water is insufficient. Splitting preserves the times and remaining mass on both sides. On a merge, join the supports without restarting either side, duplicating fuel or creating flame in the gap. Recompute only touched boundaries. Use overlap with previous membership to keep presentation handles stable.
3. Give a connected group several emission peaks along its length. Share a plume, broad gust motion and an energy-weighted sound bed. Keep the head vigorous and the rear quieter. Retain local low tongues, glow and independent wood pockets. Smooth emitter reassignment with hysteresis. A distant slot being evicted must never delete an entire nearby ground edge.
4. Keep airborne smoke after its parent goes cold. Advect a bounded density history or a small pool of detached puffs, thinning with age. A spent site produces new smoke only while actual smoldering continues. A shower cools progressively until local quench conditions apply. A bucket or flood cuts the affected area on the authority update.

Use the same release and shutdown interface for a brazier, forge and exhaust where useful. Their fuel comes from the authored feed, stock or throttle. Molten material radiates while hot. Keep those sources distinct from grass spread. The reported field measurements establish the wildfire failure mode only.

**Pass when** a dry strip bends coherently, a wet fork divides a front into two active arms, both keep their ages, and their eventual meeting creates neither a double flash nor a seam. Turn the wind by 90° in a long corridor before it is fully alight. The former flank should develop a new head after heating. The smoke already downwind should curve gradually. Test a stopped brazier separately.

### 5. Preserve multiplayer authority through handoff

The room owns a 10 × 10 array of four-metre cells. Keep that bounded grid. Only hot or changing cells need finer state. The existing 100-character scar remains a cheap compatibility projection. Preserve the 250 ms survey step and the existing fixed-step integrator during the first experiment.

- Publish a versioned sparse delta with a room revision and a quarter-second authority time. For an active cell, send index, ignition generation, entry edge or anchor, onset age, release, remaining fraction, phase and any explicit stop reason or time. Add a 16-bit reached mask where partial wet cuts or damage require authoritative one-metre support. Include a full active snapshot on join, then deltas and explicit removals. Measure the encoded size in the actual transport.
- Quantize after integration. Keep sufficient precision around zero. A late viewer reconstructs current ages instead of replaying all ignitions. Reject stale generations and out-of-order deltas. If a legacy peer has only heat and char, retain the old visual contract until the richer representation is negotiated.
- Use signed world keys for cross-room support. The current [landscape relay](https://github.com/hops-ops/distributed/blob/16da5613de2711038fc07c743a107b6bd8920059/examples/game/server/rooms/src/zone/landscape.rs#L630-L690) is a limited windblown ignition path with a 12 s cooldown and a two-hop allowance. It cannot express a broad shared edge on its own. Exchange bounded, idempotent contact masks and entry ages separately from airborne embers. Deduplicate owner, edge, generation and tick. Neither neighbor can spend the other's fuel.
- A road currently lives in the renderer's `RoadNetwork`. Before promising it as a gameplay firebreak, extract a shared deterministic occupancy survey in Rust and use it for server collision, prediction and rendering. Block ordinary contact in both directions. Keep radiative heating and explicit spotting separate. Verify that a one-metre diagonal or a coarse neighbor never bypasses a wet cut.
- Carry active mass, temperature, age, moisture and recovery through room sleep, save and celld restoration. Exercise elapsed-time reconstruction, including a viewer returning after a long absence. Keep old checkpoints loadable. A listener arriving late must hear the existing incident without a new ignition transient.
- Preserve the current 8,192 instanced ground tongues, 18 wildfire volumes and separate 11 volcanic slots as starting ceilings. Maintain the 25-room window and limit work to occupied cells and dirty edges. Log clipped candidates, slot turnover, allocation spikes, per-view bytes, server tick time, client CPU and GPU times. Never count a hidden proxy as evidence that a visible fire has gone out.

**Release gate.** Two clients approach the same burning room from opposite directions. Include one late observer, a reconnect, dropped and reordered updates, a room-origin change, sleep, a wind reversal and a water strike at the boundary. Compare danger, consumed mass, recovery and visible shape. No stale reignition, hidden hazard, lifted flame, duplicated burn or missing shoreline cut. Capture the same encounter at ground and overhead camera height in clear, rainy and night conditions. Target a measured p95 frame at or below 16.7 ms on the chosen 60 Hz hardware, with burn-heavy and ordinary frames reported separately.
