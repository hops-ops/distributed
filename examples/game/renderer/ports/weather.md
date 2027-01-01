# Solar atmosphere, climate and storm timing

The shared `distributed_game_world::weather` modules adapt the MIT-licensed [AllWeatherJS 0.3.0 at 8e715ffa6f6e8761f96f9fff88a0ad16f54db00a](https://github.com/maxliebscher/AllWeatherJS/tree/8e715ffa6f6e8761f96f9fff88a0ad16f54db00a) numerical environment. Callers use metres and seconds for local phenomena, kilometres for planetary optics, and degrees for solar latitude, bearing and north rotation. These functions run independently of a graphics device, including in native tools and WebAssembly.

## Numerical coverage

| Original source | Rust implementation |
|---|---|
| `src/weather/solar.js` | `air::sun_position` and `forecast::Clock::light` provide declination, local solar hour, moon approximation, night, twilight, directional tint and weather-dependent ambient/direct energy. The clock wraps between days and years. |
| `src/weather/solar-air.js` | `air::solar_beam` integrates the curved atmospheric path with Rayleigh, aerosol and ozone densities. `direct_tint` caches the original 41-entry f32 chromaticity table. `sky_radiance` performs the independent 144-step sightline and 128-step solar quadrature. `bake_daylight` generates the original 40×45×16 cube-root RGBA8 volume. |
| `src/weather/atmosphere.js` | `air::Tables::bake` prepares the 256×64 direct transmission and 32×32 multiple-scattering tables. `radiance` evaluates curved optical paths, optionally including higher-order scattering and ground reflection. `exposure` uses the original shared solar-elevation meter. |
| `src/air.js` | `air::layer_path`, `Profile::new` and `Profile::transmission` calculate local exponential air layers and bulk visibility, including grazing paths and elevation changes. The local mist and scattered-light kernels are available in `weather::clouds`. |
| `src/weather/forecast.js`, `src/weather.js` | `forecast::Preset`, `Conditions`, `Weather`, `Clock` and `Deposits` provide eight climate presets, deterministic forecast windows, elapsed-time smoothing, integrated wind travel, seeded periodic flow, wet ground, retained water on foliage and fabric, and snow cover. `Weather::customize` accepts a complete climate target. |
| `src/weather/lightning.js` | `storm::Lightning`, `Strike` and `Stroke` preserve deterministic strike scheduling, frozen world-space contact positions, the stepped leader interval, alternating return timings, contact pulse and luminous afterglow. `Strike::audible_at` exposes acoustic propagation time. `Weather::charge` exposes the global optical charge beginning at first contact. |
| `src/storm-front.js` | `storm::Front::new` and `Front::sample` supply analytic phase and gust fields, observer-dependent precipitation, fog, clouds, wind turning, integrated travel and two scheduled strikes for a moving weather front. |

The ordinary `Weather` state handles global weather and forecast history. The optional cloudscape and coverage samplers, passing-front fields, directed-strike timeline, tornado and precipitation components have independent typed APIs so an author can evaluate them for any observer and combine them with host-managed weather. The JavaScript convenience state's optional automatic layering of these systems and callback lifecycle are host responsibilities in the Rust API. See [precipitation.md](precipitation.md) and [storm.md](storm.md) for their numerical ports and integration APIs.

The WebGL 2 habitat client can sample the native 40×45×16 atmospheric
volume, 256² cloud cover and a 2048×144 distant relief field. Its sky and
lighting use a simpler shader. The full scattering, precipitation and
lightning presentation described here runs in WebGPU.

The Mob Pit renderer bakes a compact higher-order sky volume using `Tables::daylight`, with square-root Reinhard encoding and trilinear GPU sampling. The sky combines a generated far-range panorama, sun, moon, stars, atmospheric haze, advancing convective cloud pages and a rainbow response. World controls select the solar hour, clock rate, season, local weather, lightning flashes and the authored cloud formation. The four authored families use the shared cloudscape spacing/development/strata parameters, a wrapped signed-world field, seeded variation, advected density and the same optical panorama as the ordinary sky. They present towering anvils, stacked lenticular lenses, aligned cumulus streets and rotating storm bands while the local front continues to determine surface rainfall and wind. `air::bake_daylight` also supplies the original single-scatter volume format for other hosts and comparisons. Both functions use the same optical coefficients as the original atmospheric implementation. The procedural solar model covers local solar time and an approximate moon. Civil time, geographic longitude, detailed ephemerides and atmospheric refraction are outside its scope.

## Live world weather

Mob Pit uses the shared `ecology::Front::at` field for gameplay. Fronts travel
at 3.6 m/s on a signed world grid, repeating every 192 seconds with a 98 m
half-width and varying showers along the front. The room clock uses authority
Unix seconds. The renderer reconciles that clock from observations and keeps
front positions continuous through camera and room rebases. Signed local
climate determines rain and snow, water accumulation, snowmelt and ice.
Combustion samples rain at the ignition contact and active fuel cells, and
ember transfer uses the same boundary lane weather on either side.

The live year starts at the spring equinox. One season lasts two front
cycles. The renderer uses a fractional day for the sun so the light moves
smoothly between calendar days. The visible disc and directional shadows
share a bearing and elevation, including at low sun. Direct light fades
at the horizon before the moon takes over. Low air softens the far ridges
more than high ground, especially in rain.

Clouds travel with the front in world coordinates. Wind near the ground
can turn locally, steering grass and loose dust. The listener samples
the velocity from `Front::at` before integrating that frame's drift.
The velocity already includes gusts, distance to the band and rotation
around the core. Vegetation and nearby emitters limit their response to
18 m/s. The forecast still reports the full velocity. In an authored
sky the prevailing wind varies with position and season. Terrain,
footsteps and tyres sample retained snow and moisture at their own
locations in the same moving window of rooms.

The default Live weather mode follows the authority. The weather, season,
cloudscape and solar controls also support local presentation, including the
44-second travelling storm tour. Those settings change the rendered sky and
precipitation. The forecast, actual contact weather, hydrology and damage
continue to follow the shared world clock. The expedition HUD warns of the
live vortex within 31 m and shows its retreat direction even during a local
preview or with reduced motion. The shared damage radius is 7 m.

## Shape clouds

Open **B → Sky & sea** and select anvil, lenticular, cloud streets or spiral.
**Shape clouds** changes the orientation, scale and optical properties of
the volume. [Open a sunset with a custom profile](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.6.8&weather=fair&hour=16.94&toward=north&clouds=anvil&cloudProfile=96,560,1.12,1.24,0.81&controls=1).
The URL stores bearing (0–360°), spacing (180–1,800 m), density (0.1–1.6),
height scale (0.4–1.6) and high wisps (0–1). Invalid profiles fall back to
the selected family. Reset removes the override. Choosing another family
loads its seed-dependent defaults. Restoring live weather clears the edit.

The 307 m cloud base stays fixed. Height stretches the 478 m deep layer
and updates the sun probes as well as the view ray. Tower growth and anvil
caps follow a continuous advected moisture field. Cloud streets follow
wind-aligned bands with local gaps. Each family wraps over 64 horizontal
cells. A complete set of parameters is captured once for eight strips
of a 1,024 × 192 panorama. Sky and reflections blend between finished
pages while the next page is being drawn. The extra controls use one
additional uniform vector, with no change to the number of panoramas.

Clouds shade the ground. `overcast.wgsl` looks from each place along the sunlight
up to their height and reads the panorama there, so the sun and the ground go dark
together. It fills two maps of 64 × 64 places in the shared climate block, one for
the rooms around the eye and one for 2.5 km of plain.

Live front motion, damage, snow and rainfall remain on the world clock.
The GPU receives bounded phase offsets computed in double precision for
the world cover, erosion, rotating deck and separate noise wavelengths.
That keeps subsecond drift and neighbouring viewpoints consistent at long
uptimes and distant signed coordinates.

## Example

```rust,ignore
use distributed_game_world::weather::{
    air::{direct_tint, Profile, Ray, Tables},
    forecast::{Preset, Weather},
    storm::Front,
};
use glam::dvec2;

let mut weather = Weather::new(Preset::Fair, 42);
weather.clock.hour = 17.2;
weather.forecast_every(Some(120.));
weather.set(Preset::Rain, false);
weather.advance(1. / 60., dvec2(10., -30.));
let solar = weather.clock.light(weather.conditions);
let c = weather.conditions;
let local = Profile::new(0., c.clouds, c.fog, c.rain, c.snow);
let visibility = local.transmission(200., 1.6, 7.).unwrap();
let tint = direct_tint(solar.sun.y);
let tables = Tables::bake();
let sky = tables.radiance(0.42, 0.3, solar.sun.y, 0.75, Ray::default());

let front = Front::new(dvec2(0., 0.), 120., 3300., 217., 19).unwrap();
let passage = front.sample(30., dvec2(10., -30.));
```

## Lightning in the WebGPU client

A persistent GPU segment batch receives the original seeded trunk and branches from `weather::channel::build_channel`. The first leader frame fixes the world anchor, and current room rebases only affect its render translation. The shader joins neighboring ribbons at their shared endpoints, advances the visible leader along per-segment arrival times, and modulates the channel's white core and blue corona using the optical envelope. A cloud-density sample attenuates embedded channels, while distant haze and an approximate horizon mask obscure ground contacts. An additional directional lamp illuminates visible structures from the strike bearing. Cloud panoramas, water reflections and sound-frame panning use the same current bearing or anchored ground contact. The travelling front captures the same world-space rain footprint in its lower cloud layer and uses the authoritative orchard contact and terrain height to direct live discharges. In Live mode, recently observed strike times generate visible flashes and thunder. Recovered historical strike state contributes aged local burn scars. Disabling flashes hides the batch and zeros the lamp. The reduced-motion preference also disables the flash control, including after live preference changes.

## Reproducible numerical evidence

The independent upstream Node probe produces the checked-in numerical fixtures from AllWeatherJS 0.3.0, commit `8e715ffa6f6e8761f96f9fff88a0ad16f54db00a`. It loads the original MIT modules from a local checkout and requires no graphics context or copied assets.

```bash
node distributed_game_world/tests/references/weather-probe.mjs /path/to/AllWeatherJS \
  > distributed_game_world/tests/references/weather-fixtures.json
cargo test -p distributed_game_world --lib weather::reference_tests
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib lightning_model
```

The eight weather reference tests cover both hemispheres, low and obscured solar beams, the original direct-light tint lookup, reversed and near-horizontal local transmission paths, daylight scattering and metering, full weather transition/deposit/clock snapshots, four seasonal forecast distributions, crossed forecast windows, both return-stroke patterns, seeded and listener-anchored strike scheduling, and the analytic travelling front. The original single-scattering 115,200-byte daylight volume matches exactly, with FNV-1a 64 checksum `5f8abd4e0074c50c`. Higher-order scattering tolerances account for floating-point interpolation of the original f32 tables.

The native renderer model tests verify packed branch geometry, normalized descending-leader arrival coordinates, stable rebases and the common visual/acoustic world anchor. The headless habitat controls test exercises local climate and time, renderer remount, persisted preferences and reduced-motion flash suppression. Native room tests cover ignition weather, bounded strike catch-up, dousing, historical scars and the vortex damage radius. The shared ecology test samples the front on both sides of its period wrap.
