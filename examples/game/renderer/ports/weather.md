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

The Mob Pit renderer bakes a compact higher-order sky volume using `Tables::daylight`, with square-root Reinhard encoding and trilinear GPU sampling. The sky combines a generated far-range panorama, sun, moon, stars, atmospheric haze, advancing convective cloud pages and a rainbow response. World controls select the solar hour, clock rate, season, local weather and lightning flashes. `air::bake_daylight` also supplies the original single-scatter volume format for other hosts and comparisons. Both functions use the same optical coefficients as the original atmospheric implementation. The procedural solar model covers local solar time and an approximate moon. Civil time, geographic longitude, detailed ephemerides and atmospheric refraction are outside its scope.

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

A persistent GPU segment batch receives the original seeded trunk and branches from `weather::channel::build_channel`. The first leader frame fixes the world anchor, and current room rebases only affect its render translation. The shader joins neighboring ribbons at their shared endpoints, advances the visible leader along per-segment arrival times, and modulates the channel's white core and blue corona using the optical envelope. A cloud-density sample attenuates embedded channels, while distant haze and an approximate horizon mask obscure ground contacts. An additional directional lamp illuminates visible structures from the strike bearing. Cloud panoramas, water reflections and sound-frame panning use the same current bearing or anchored ground contact. Disabling flashes hides the batch and zeros the lamp. The reduced-motion preference also disables the flash control, including after live preference changes.

## Reproducible numerical evidence

The independent upstream Node probe produces the checked-in numerical fixtures from AllWeatherJS 0.3.0, commit `8e715ffa6f6e8761f96f9fff88a0ad16f54db00a`. It loads the original MIT modules from a local checkout and requires no graphics context or copied assets.

```bash
node distributed_game_world/tests/references/weather-probe.mjs /path/to/AllWeatherJS \
  > distributed_game_world/tests/references/weather-fixtures.json
cargo test -p distributed_game_world --lib weather::reference_tests
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib lightning_model
```

The eight weather reference tests cover both hemispheres, low and obscured solar beams, the original direct-light tint lookup, reversed and near-horizontal local transmission paths, daylight scattering and metering, full weather transition/deposit/clock snapshots, four seasonal forecast distributions, crossed forecast windows, both return-stroke patterns, seeded and listener-anchored strike scheduling, and the analytic travelling front. The original single-scattering 115,200-byte daylight volume matches exactly, with FNV-1a 64 checksum `5f8abd4e0074c50c`. Higher-order scattering tolerances account for floating-point interpolation of the original f32 tables.

The native renderer model tests verify packed branch geometry, normalized descending-leader arrival coordinates, stable rebases and the common visual/acoustic world anchor. The headless habitat controls test verifies local climate and time, renderer remount, persisted preferences and the absence of lightning events when reduced motion disables flashes.
