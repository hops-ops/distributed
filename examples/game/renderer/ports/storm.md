# Lightning and tornado numerical ports

The `distributed_game_world::weather` library ports the renderer-free numerical systems of MIT-licensed [AllWeatherJS 0.3.0 at 8e715ffa6f6e8761f96f9fff88a0ad16f54db00a](https://github.com/maxliebscher/AllWeatherJS/tree/8e715ffa6f6e8761f96f9fff88a0ad16f54db00a) into reusable Rust. The port uses double-precision local world coordinates (`DVec2` for east/south, `DVec3` for east/up/south), seconds, metres and metres per second, matching the upstream coordinate conventions. Callers supply the time and world coordinates.

## Source and coverage

| Upstream source | Rust API and behaviour |
|---|---|
| `src/weather/channel.js` | `weather::channel::build_channel` emits up to 1,500 stepped main and side-fork segments, with identical per-discharge Mulberry integer streams, recursive midpoint displacement, trunk excursion scaling, arc-length arrival times, fork taper and primary/secondary/tertiary branching. |
| `src/weather/channel.js` | `StrikeGeometry`, `Branch`, `build_strike`, `Channel`, `Path` generate directed trunk polylines between arbitrary endpoints, exact waypoints, stratified forks, offshoots and ground arcs. Each path carries per-point leader arrival, thickness, optical power and seeded cooling. Host-placed branches use an independent stream to leave existing paths identical. |
| `src/weather/strikes.js` | `weather::directed::Timeline` validates schedules, prepares channels and arc-length-spaced light sections, evaluates arbitrary seconds, provides a sustained ignition/return/impact/afterglow envelope, reports colour cooling, point lights, cloud and contact lights, strongest strike and continuous closest-trunk projection. It can apply the stronger directed stroke to an existing automatic weather `Stroke`. |
| `src/weather/vortex.js` | `weather::vortex::Vortex`, `VortexConfig`, `TrackKey`, `LifeKey` provide ordered Hermite path interpolation, eased life-key wind/radius/moisture parameters, terrain-aware axis, leaned/swaying condensation column, 24-step inverse tip solve, cyclostrophic pressure, Vatistas swirl and low-level inflow/updraft. |
| `src/weather/vortex.js` | `debris_at` calculates deterministic repeated flights, pickup threshold, rise/drop and centrifugal spread, rotational lag, appearance fade, and spin. `VortexState::cloud_vortex()` also exposes the turning cloud deck parameters from `src/tornado.js::applyTo`. |

Automatic storm scheduling and the ordinary multi-return optical envelope are provided by `weather::storm::{Lightning, Strike, Stroke, Front}`. The WebGPU channel renderer consumes that `Strike` directly, including its cloud anchor and ground contact, and preserves its absolute anchor through rebases. The directed timeline produces its own sustained pulse while sharing `Strike`/`Stroke` with automatic storms, so the sky illumination can use the strongest event consistently.

Automatic lightning uses the native joined ribbon batch, leader and return timing, atmospheric attenuation, directional illumination and travel-delayed thunder. See [weather.md](weather.md) for the live integration. Directed strike light sections, authored storm fronts and vortex/debris states are callable world APIs. The playable scene currently uses automatic strikes and weather, while the authored tornado volume, debris meshes, shadow hull and directed-strike labs remain host integrations.

## Example API

```rust,ignore
use distributed_game_world::weather::{
    channel::{build_channel, build_strike, StrikeGeometry},
    directed::{DirectedStrike, Timeline},
    storm::Strike,
    vortex::{column, wind_at, debris_at, Vortex, VortexConfig},
};
use glam::{dvec2, dvec3};

let strike = Strike {
    id: 36, time: 1., cloud: dvec3(-145.25, 524., 82.75),
    ground: dvec2(-145.25, 82.75), strength: 1.,
};
let segments = build_channel(strike, 77, 14.5)?;
let direct = StrikeGeometry {
    start: dvec3(-40., 340., -300.), end: dvec3(5., 2., -90.),
    ground: true, seed: 4, ..StrikeGeometry::default()
};
let channel = build_strike(&direct, None)?;
let timeline = Timeline::new(vec![DirectedStrike {
    time: 1., geometry: direct, ..DirectedStrike::default()
}], 4, None)?;
let light = timeline.sample(1.15, 0).unwrap();

let vortex = Vortex::new(VortexConfig::default())?;
let p = vortex.at(7.3).unwrap();
let ring = column(&p, 60.);
let flow = wind_at(&p, dvec3(80., 10., -500.));
let debris = debris_at(&vortex, 12, 7.3, &p, None);
```

`build_strike` and `Timeline::new` accept an optional `Fn(f64, f64) -> f64` terrain sample for creeping ground arcs. `Vortex::at_ground` and `debris_at` accept a terrain callback at the axis and emission time, respectively. Returning a nonfinite height falls back to the level source plane. `debris_at` yields `None` below the pickup wind threshold.

## Validation

The native numerical cases reproduce fixture values evaluated directly by Node in the original AllWeatherJS library, independent of the game renderer. For the atmospheric channel with source id 36, seed 77 and ground elevation 14.5 m, both implementations generate 1,214 segments divided into 198 trunk, 565 primary, 381 secondary and 70 tertiary segments. Coordinates and leader arrival metadata agree within `1e-9` m and the tests explicitly compare seeded path power, directed trunk/branch samples and arrival/cooling values. Additional numeric reference fixtures compare directed timeline charge and intensity, arc-length light locations, vortex path, bent column and condensation radius, wind velocity, pressure deficit and seeded debris position.

Native tests cover deterministic replay, bounds, hierarchy and endpoint continuity, waypoints and approach cones, host-branch stream isolation, monotonic discharge and strongest-strike selection, light intensity conservation, time-order independence, continuous track velocity, condensation drying and moisture independence of wind, rotation direction, pressure gradient, debris pickup and rejection of invalid parameters. The pinned source probe reproduces the channel, directed timeline and vortex fixtures. The native renderer tests also verify world anchoring and packed leader geometry.

```bash
node distributed_game_world/tests/references/allweather-probe.mjs /path/to/AllWeatherJS
cargo test -p distributed_game_world --lib weather::
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib lightning_model
```
