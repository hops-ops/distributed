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

## Live storms

Open the [storm atlas](http://localhost:5173/#map/22/-16/storm) and select
**Find a lookout**, then **Enter room**. The terrain worker calls the same
Rust front sampler as the game once a second. Its 65 × 65 rain field has
10 m spacing. Nine samples per vortex trace 40 seconds of travel. Dots
mark 10-second intervals and the shaded strip covers the 7 m damage radius.
The lookout search checks every projected segment against each candidate
room centre, keeping at least 31 m clear. The centre is a reference point.
A player can spawn elsewhere in the room and the front continues moving.

The map uses the device clock before joining. The live bearing waits for an
authoritative observation, and a clock correction invalidates the previous
eye position. The map and in-room forecasts are both read-only. Exploring
the atlas opens no room sockets and cannot wake a sleeping room.

The travelling world front supplies its signed absolute centre, heading,
width, strength, clock and vortex to the WebGPU renderer. The condensation
column uses the leaned and swaying axis, pressure-based radius, rotating noise
and low wall cloud. A bounded 192 × 224 GPU raymarch integrates the funnel and
ground skirt with analytical light extinction. Its mean visible depth maps
onto a subdivided screen-facing mesh for scene occlusion. A resident batch
draws up to 360 seeded flying debris fragments from the shared solver.
Resources are reused as the front travels and hidden outside view.

The authority schedules discrete strikes at surveyed orchards along the dry
leading edge. `build_strike` uses the elevated tree contact and a stable world
anchor. The joined ribbon batch shares timing and position with sky lighting,
water reflection and travel-delayed thunder. A missed event within the bounded
history produces aged char and crop effects subject to historical conditions.
It cannot revive a doused fire or relay a historical burn into another room.

The live storm and the local travelling-front tour use the same rendering
resources. Live damage samples the shared vortex field at the player's
position with a 7 m radius. The expedition HUD shows a danger warning and
retreat bearing within 31 m of that vortex even when cosmetic weather or
reduced motion hides the actual funnel. See [weather.md](weather.md) and
[fire.md](fire.md) for climate and combustion behavior.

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
