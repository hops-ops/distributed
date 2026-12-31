# FireyJS native combustion port

Source [FireyJS 0.2.0, 93a4c301167d8f60d8373032b76059d18e4183ad](https://github.com/maxliebscher/FireyJS/tree/93a4c301167d8f60d8373032b76059d18e4183ad), MIT. The Rust implementation lives in `distributed_game_world/src/combustion.rs` and its neighboring `combustion/` modules. The numerical controls use seconds and local metres. Color and normalized heat values are artistic scene controls.

## Source coverage

| Source component | Native API and behavior |
|---|---|
| `presets.js` | All 25 `FirePreset` profiles, fourteen `PaletteId` linear HDR palettes and three `Quality` tiers, including source dimensions, speed, smoke, sparks, light and sound names. |
| `fire.js`, `math.js` | `FireSource`, `FireControls`, `FireOptions`, `FireState`, default gas ring (28 ports) and wall (9 ports), caller-defined bounded `FirePort` banks. Absolute time, cold start, staged ignition, residual heat, off/re-light, burst, jet feed history, radiance, draft/aloft wind, gimbal-related chamber response, light position and power. `WindHistory` reconstructs displacements from a bounded history. |
| `combustion.js`, `field.js` | `FuelField` backtraces rising gas sections and emits interleaved RG8 mass and enthalpy, including delayed banks for multi-port sources. `flow_texture` generates the periodic 64³ RGBA turbulence atlas. `split_at`, `jet_supply`, `gust` reproduce knot-splitting, burner cycles and wind response. |
| `particles.js` | `FireSource::particles` returns a fixed seeded allocation of ember and smoke trajectories, flight tails, size, opacity and HDR color for host billboards or volume renderers. |
| `fixtures.js`, `charcoal.js`, `wicks.js`, `hearths.js`, `fantasy.js` | All seventeen fixtures in `FIXTURE_NAMES` and `fixture_mesh`, including coal and log beds, torches/sconces, brazier, barrel, stove, gas ring, balloon burner, wax candle, lamp, match, lighter, ignition electrodes, wall, dragon and magic. Native hardware is generated with procedural lips, hollow vessels, fasteners, wood grain faces, ember cracks and heat colors. `Fixture` retains thermal burn state, fuel-dependent wick/coal feed, burnout crossing and relight. |
| `spread.js`, `area.js` | `FireFront` stores stable row-major fuel, burn rate, heat, moisture, char, smoke and elevation. Fixed 60 Hz propagation, downwind/uphill transfer, optional short-range radiation, bounded spot-fire ember flights, quench and char threshold timestamps. `FireArea` selects stable regional winners for limited flame ports. |
| `thermal.js` | Five source materials (`ThermalMaterial`), `ThermalBody`, retained heat/oxide/char/liquid/crust, oxygen and cooling controls, `ThermalStrip` localized diffusion and scene-linear `sample_thermal_color` / `sample_thermal_state_color`. |
| `propulsion.js`, `exhaust.js` | `ThrusterPreset`, `Thruster`, `thruster_mesh` with all four hardware types, source nozzle dimensions, plated turbine, regenerative rocket bell and magnetic annulus. Throttle, ambient pressure, gimbal and liner cooling are native state. Plume rendering uses the host GPU layer. |
| `metalwork.js`, `hot-metal.js`, `workshop.js` | Six `MetalworkPreset` workflows with generated workbench geometry, forge and heated billet, forging anvil/hammer following eight original strikes, blade temper/conduction, welding seam deposition, copper crucible heating and tilted casting stream. `MetalworkState` exposes heat, temper, progress, contact, arc, flow and elapsed active time. |
| `lava.js`, `channel.js`, `lava-field.js` | `LavaFlow` lava channel and magma pool, warped bed and analytic height/slope samples, three upwellings, layered velocities and crust cap, re-melting and quench, cooling-generated steam/ember source response. |
| `ash-flow.js`, `ash-field.js` | `AshFlow` follows an authored 3D route over a height sampler despite time seeks/cut, with moving basal head, trailing fingers, entrained fines and suspended column. Host accesses `AshLobe`, `density_at`, `shadow_at`, bounded RGBA volume (density, sunlight, basal heat, suspension), and exact periodic relief/gradient atlas. |
| `host.js` | `read_fire_weather`, typed weather signals, angle or vector direction and normalized rain/wetness/snow, opt-in water level, `fire_signal_keys` and `FireSource::signals`. The Mob Pit host owns its own clock and frame lifecycle. |

## Live hearth rendering

Mob Pit emits hearth sockets from its architectural recipes. `src/render/fire.rs` shares one `FuelField` across the streamed hearths and updates its RG mass/enthalpy volume at approximately 30 Hz. The WebGPU shader draws twelve translucent volume slices, a halo and a particle card per socket, with advected turbulence, ember detail and soot. Four native point lights follow the closest relevant emitters. The [light grid](../../../../distributed_game_three/lighting.md) supplies the remaining light to the terrain, buildings and characters. When an emitter changes slots, the two paths share its intensity during the fade. Local rain and snow suppress heat, and the World panel selects six hearth profiles, flame palettes or extinguished state. The `Hearth` five-cell model also supplies persistent heat for nearby materials. The sound layer receives the nearest three emitters, including candidates from the authoritative wildfire renderer. See [sound.md](sound.md).

## Volcanic cuts

The WebGPU client selects existing dry highland and steppe trenches by
seed. The flowing sheet sits at −1.65 m with at most 4.5 cm of vertical
relief, below the deepest water bed and above the fall floor. Five vapor
sources follow each channel. The rock faces illuminate from below. The
trench retains its authoritative stepping stones and fall rule.

One Rust `LavaFlow` and `ThermalBody` drive a shared 24×80 field. Each
7,680-byte update carries stream, liquid, cap and heat. `sample_skin` skips
the four neighboring slope samples needed for full geometry. The field
updates at up to 12 Hz with smooth flow between samples. While the cuts
are out of the active window, the thermal state continues at 1 Hz with no
field uploads. Rain and snow cool the crust. Reduced motion freezes flow
while cooling continues. A browser test samples seven projected sections
of the west trench in `pit.-6.0` and checks the player remains grounded.

## Live woodland and workshops

The [burnout measurements](fire-behavior.md) compare the original
four-metre cutoff with the current per-metre fuel model. The room surveys
a 10 × 10 grid every quarter second and integrates affected sites at 60 Hz.
Laser contacts and deterministic lightning test the actual point of impact.
Green leaves, cured stems, fallen litter and wood feed separate gas and
carbon reactions. Slopes and wind bias contact with immediate neighbors.
Dry firebrands can cross gaps. Local rain, snow, dousing and inundation
change which stems remain receptive. Burn damage follows release at the
player's feet. The orchard and each crop recover from their own losses.

**Find dry fuel** in the [world atlas](http://localhost:5173/#map/-88/-94/tree)
uses the same Rust survey as the simulation in a background worker. It
examines up to 49 rooms and samples the next 30 seconds in five-second
increments. It checks tree exposure, recent lightning, snow, precipitation,
water, walkable approaches and lines of sight. A reachable downwind fuel bed
across an edge can improve a candidate's rank. The lookup runs before joining
a room and cannot see another player's recent fire or dousing. The forecast
expires and the player must check the condition on arrival.

Press **V** to aim and **R** to fire. Move close and press **F** to douse a
burning patch. The **M** chart distinguishes active heat from cooling scars.
The **L** bearing can point to a fire across an edge within the same 52 m
range as the renderer. The authority calculates exposure at the player's
position. Accumulated snow shields fuel until the local thaw.

The leading edge of a front can strike a seeded orchard before the showers.
On first tick, restore or a tick gap, the authority can recover at most two
recent scheduled strikes within 240 seconds. A missed strike leaves local
aged char and crop cooldowns, subject to the historical rain, inundation and
saved fuel moisture. It generates no new burning heat or ember relay. The
stored strike timestamp prevents replay after dousing or restart. Durable
ember deliveries and ice fractures are described in [seams.md](seams.md).

The WebGPU client uses the room's reached mask and reported ages. The
Rust `Fireline` smooths the local release, glow and smoke independently.
Water cuts the affected metres immediately. The ground and grass use
reported biomass loss, so cooling ash stays bare until growth returns.
Signed world coordinates keep moving gusts and smoke continuous through
an origin change. Neighboring sources form groups which split around
gaps and reunite without restarting the surviving flames.

One instanced draw covers advancing flames within 48 m, with space for
8,192 roots. The shared burn field uses up to 164,100 bytes across 25 rooms.
Unchanged frames skip uploads. The renderer budgets 18 nearby volume
proxies for burning trunks, older room observations and lofted smoke.
Detached smoke drifts, thins and can outlive its source. Dropping a
low-ranked plume leaves the ground fire intact. Ash has 11 separate slots.
The separate volcanic ash run uses a seeded `AshFlow`
route over the lava cut with a moving basal head, rising backwash and trailing
billows. Rain reduces its intensity and wind bends the suspended cloud.
Reduced motion holds the ash phase. The cut retains its surveyed collision
and fall behavior. Nearby active fires feed the shared light and audio banks.

A surveyed smithy uses the authority's replicated thermal state. Use F to light
the furnace and heat steel, pour it when molten, forge the cooled billet, weld
the fins, and launch the rocket. A completed pour includes the crucible's return
to its hearth. Forging follows a full 9.68-second source hammer cycle of eight
strikes, and welding deposits the seam over 4.5 seconds. The prompt displays
progress and the authority rejects premature actions. The render adapter animates
the actual rigid tools and molten stream, controls metal radiance from heat,
emits contact sparks and moves the rocket with a raymarched exhaust plume and
historical smoke trail. All players observe the same work phase. The separate audio guest follows the replicated operation time and emits furnace, pour, hammer, welding and launch sounds at the smithy.

## Numerical reference fixtures

Tests compare results captured from the upstream CPU functions at revision 93a4c301167d8f60d8373032b76059d18e4183ad.

- Five materials, seed 91, heating for 2.3 seconds with power 0.83, cooling 0.08 and oxygen 0.72. Heat, liquid, char, fuel, temper and flame agree within 1e-12. A five-cell steel strip matches source f32 samples under localized input.
- A 7×5 front, seed 571, wind [2, 0.5], radiation 0.4, center ignition and 0.75 seconds of rain 0.08 reproduces 45 fixed steps, 34 active and 22 burning cells, including the damage cue at 0.0833333358 seconds and measured fuel loss.
- A 17×7 front with a zero-fuel strip and seeded spot-fire pool reproduces 48 active embers, first ember endpoints and progress after 0.8 seconds.
- Campfire, brazier and torch single-layer fuel volumes, seed 6138 at 0.73 seconds, reproduce the source volume centers and radiance within 1e-10, and the sum of packed volume bytes to within ten of the source sum.
- Periodic turbulence and ash erosion atlas byte checksums match exactly (132709292 and 135412505), with verified leading RGBA bytes.
- Source knot-splitting and periodic dragon/balloon supply are sampled at fixed source times. Further native tests check ignition chase, cut and delayed jet supply, all fixture meshes, wick burnout and relight, the six metalwork clocks, four nozzle states, lava cooling and continuing flow history, and ash route/fade behavior.

## Native adaptations

The numerical solvers and hardware recipes are reusable by other hosts. The playable scene integrates hearths, molten channels, wildfire, ash and the surveyed smithy. Native hardware uses representative source dimensions and materials, with simplified mechanical animation, particle variants and molten-bed detail.

```bash
cargo test -p distributed_game_world --lib combustion::
```
