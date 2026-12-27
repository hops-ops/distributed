# Precipitation, runoff and cloud numerical ports

The MIT-licensed [AllWeatherJS 0.3.0 at 8e715ffa6f6e8761f96f9fff88a0ad16f54db00a](https://github.com/maxliebscher/AllWeatherJS/tree/8e715ffa6f6e8761f96f9fff88a0ad16f54db00a) numerical weather systems have native Rust equivalents under `distributed_game_world::weather`. The solvers accept host world positions and geometry callbacks. Coordinates use local metres with +Y up, +X east and +Z south. Time is measured in seconds.

## Source and coverage

| Upstream | Rust port |
|---|---|
| `src/precipitation-core.js` | `precipitation::PrecipitationField` retains the low/medium/high budgets, configurable volumes, density, seed, droplet sizes and terminal speeds. Seeded rain/snow slots survive camera movement, wrap and reset at the volume boundary, and produce sloped contacts, drift, impact admission, swept roof crossing and clipped airborne receiver segments. |
| `src/runoff.js` | `runoff::Runoff` stores persistent metric droplets on host parameter charts. It samples surfaces and finite-difference tangents, handles live deformation, projects gravity to the full surface metric, simulates capillary pinning, growth, evaporation, coalescence, sliding and outlets, releases drops over the rim, integrates flying drops with drag and gravity, sweeps moving triangle bounds and refines contacts against the actual surface, and catches the nearest receiving surface or ground. |
| `src/rain-skin.js` | `runoff::{fresnel, bead_light, rain_cap, rain_skin}` reproduces the wet film and metric capillary bead response using linear colours and host-supplied position/chart derivatives. |
| `src/weather/{coverage,column,cloudscape}.js` | `clouds::{CoverageMap, fill_columns, column_rate, Cloudscape, CloudscapeSpec}` generates a 512² RGBA8 weather map, gradients and connected rain cells on the original 16,384 m tile, repeats and bilinearly samples it on the tilted 52,428.8 m field coordinates, projects rain back to the cloud base with the original 23 s drift, validates layered cloud controls and evaluates moving ellipse shower footprints. |
| `src/clouds/noise.js` | `clouds::CloudNoise` generates the original seeded 96³ RG8 volume (or a chosen resolution) from periodic Voronoi and gradient lattices. The Rust sampler supports repeated trilinear filtering with interpolated mips. |
| `src/clouds/{density,layers}.js` and `src/storm-front.js` | `clouds::{cloud_density, CloudDensityState, StormCloud, vortex_shade}` evaluates the convective and layered cloud volumes, banks, updrafts, tower growth, cloud streets, shower plumes, scud and dry slots, fine erosion, storm-front deformation and turning vortex deck. `air_roots`, `cloud_range`, `cloud_level` and `cloud_extinction` port the stable spherical layer geometry and extinction. |
| `src/local-air.js` | `clouds::{mist_phase, mist_depth, air_colour}` reproduces local single-scattering phase, analytic density integral and visibility-weighted inscattering. |

## Live precipitation and clouds

`src/render/rain.rs` samples the streamed terrain, ramps and platforms, including wet surfaces at the current catchment water level. Impact contacts use the actual surveyed ground or water surface. Architecture triangles populate a quarter-metre roof grid, and nearby exposed roof slopes and botanical leaf triangles receive capillary runoff. The precipitation and runoff solvers retain absolute world positions through floating-origin changes. A single instanced GPU batch renders up to 7,200 active rain streaks, snowflakes, impact rings and attached or falling droplets. Roof coverage and the nearest runoff contacts supply shelter, drip and gutter sound controls. The room cache retires unloaded tiles and limits active runoff to six nearby rooms.

The WebGPU cloud pass marches a reduced periodic noise atlas in
`cumulus.wgsl` and updates a bounded three-page panorama. `panorama.rs` keeps
it in one buffer with the light of the clear air and the mountains that
`mountains.wgsl` surveys once for each world, and the sky, water, lightning
and the fallen star all read that buffer. The moving front builds a rolled shelf, feeder towers,
anvil, rotating deck and broken shower curtains in signed world coordinates.
The cloudscape chooser adds towering anvils, lenticular banks, cloud streets
and rotating storm bands. Local rain and snow slots enter and leave the pools
according to the shared `ecology::rain_at` footprint and interpolated
room-corner temperatures. A room enters the runoff calculation when any part of it can be wet.
The liquid fraction at each roof or leaf patch controls its direct feed,
including when the room centre is dry. Six pools with up to 28 patches
each retain their own water between showers. Live rainfall feeds shared catchment storage, delayed downslope
flow and snowmelt, while the bank film reflects inundation and exposed wet
sediment. Camera-local weather and travelling-front previews supply visual
precipitation and wet contacts. World water levels, load-bearing ice and the
live forecast continue on the authority clock.

## Host APIs

`PrecipitationField::new(PrecipitationConfig)` initializes the bounded pools. A host calls `update(eye, WeatherInput, dt, &mut host)` each frame. `WeatherInput` includes optional absolute time, wind vector and strength, rain, snow, wetness and season. Read the active `rain()`, `snow()` and `impacts()` slices after the update. `PrecipitationHost` supplies optional ground height, roof height and a clipped `RainSegment` receiver. Enable `has_roof` or `has_receiver` when implementing those callbacks. `rain_fraction(position)` and `snow_fraction(position)` supply the local proportions of the respective peak rates for advected showers, both defaulting to one. The default `()` host describes flat, unsheltered ground. A short custom volume finishes the departing fall before wrapping the slot, so a shallow near-surface passage still generates a contact. A receiver can intercept a falling streak even when its own bead pool is full.

`Runoff::new(RunoffConfig)` allocates a bounded persistent drop pool for any number of parameterized surfaces, including real plant leaves, gutters, tile slopes and built structures. `RunoffHost::surface(index, UV)` samples current deformed geometry. Optional area and visibility affect direct feed, and ground/impact callbacks report landing. A host supplies `RunoffControls { rain, water, wind }` and calls `update` after updating surface transforms. A `RainSegment` can then be sent to `intercept` to seed a drop from actual airborne rain. Set `direct_rain: false` for a receiver driven only by visible precipitation. `add_drop` allows author-controlled placement. `drops()` exposes world coordinates, attachment/chart, normal, motion, radius and flying state for bead rendering. The physics consumes at most six substeps per update, with zero elapsed time leaving the state untouched.

`CoverageMap::new()` and `CloudNoise::default()` are immutable field data that can be shared by CPU evaluators or uploaded to GPU. `CoverageMap::rain_source(position, flow, wind)`, `.rain_rate`, and `Cloudscape::shower_rate` let the host modulate surface precipitation independently of camera motion. `Cloudscape::new(spec, flow)` validates and fixes each ellipse in world coordinates at creation. The public `CloudDensityState` carries weather, shear, sun, optional cloudscape, moving storm and vortex settings for `cloud_density` queries. The volume's `data()` supplies base-level RG8 bytes and its `sample` function mimics repeated interpolated texture sampling. The local-air functions may be used by camera/scene samplers without a graphical context.

## Validation

The reproducible probe script at `distributed_game_world/tests/references/allweather-probe.mjs` imports pure numerical modules from a local checkout of the original AllWeatherJS. It prints source numeric fixtures for atmospheric/directed lightning, vortex, precipitation, runoff, weather coverage and volume noise.

```bash
node distributed_game_world/tests/references/allweather-probe.mjs /path/to/AllWeatherJS
cargo test -p distributed_game_world --lib weather::
```

For an 80-frame mixed precipitation sequence using a moving camera, seed -41 and low quality, the original and Rust results independently produce 296 visible rain particles, 163 visible snow particles and 27 live contacts. The first active rain/snow slot positions and contact age match the upstream values within `1e-9`. Native tests also cover camera jumps, repeatability, sloped contacts and roof eaves, clear-weather retirement, metric terminal speeds and delivery to external receivers.

On two parameterized blades under five seconds of rain, seed -42, both implementations produce 63 spawned drops, 9 merged, 11 dripped, 9 caught, 2 landed and 52 attached remaining. The first drop's position and metric radius match upstream to `1e-9`. Further tests cover volume-conserving coalescence, moving pinned beads and their normals, zero-time update, moving receiving surfaces and pool saturation.

The first sixteen bytes of the original 512² coverage/column map and the first and last 24 bytes of an independently generated 8³ cloud-noise volume match exactly. Rain-source density and trilinear periodic sampling agree with the upstream numeric fixtures. Cloud density and local air tests cover bounded and finite output, rain cell drift and smooth shoulders, and continuous horizontal optical depth. The CPU cloud kernels reproduce the source field equations. GPU textures and rendering use host-specific resolution, filtering and raymarch budgets. Browser habitat tests cover live weather changes, remount and environmental audio.
