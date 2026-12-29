# Bounced light: comparison results

This note records what the isolated comparison page can show, what this
cloud machine actually measured, and which recommendation still depends on
a real GPU.

## Setup

The room is two chambers joined by a doorway. The lit chamber has a red
wall, a green wall, an 8 cm divider, a dark alcove, one moving crate and
one point light whose colour and intensity change. The camera path visits
five named viewpoints: doorway, thin wall, colour bleed, dark corner and
moving crate.

Modes on the same canvas:

| Mode | What it is |
| --- | --- |
| Baseline | Current `distributed_game_three` lighting: hemisphere plus direct lights, no bounce |
| Light probes | `three-rs-wasm` `LightProbeGrid`, 7×4×6 probes, two bounce passes |
| SSGI | Screen-space gather, two slices, eight steps, temporal blend |
| Solstice | Not on this canvas. See the fallback section |

## What this machine measured

Adapter reported by the page: `BrowserWebGpu`, device type `Other`.
Chrome's own adapter info: vendor `google`, architecture `swiftshader`.
**These numbers are software rendering. They are not real GPU performance.**

| Mode | CPU frame | GPU complete | Bake | Tracked bytes |
| --- | ---: | ---: | ---: | ---: |
| Baseline | 0.5–0.7 ms | 1–25 ms | — | 24.6 MiB at 1280×720 |
| Light probes | 0.5–0.8 ms | 1–4 ms | 1784 ms | 24.6 MiB plus a 12 KiB probe atlas estimate |
| SSGI | 0.7–1.0 ms | 1–2 ms | — | 24.6 MiB, of which 18.4 MiB is SSGI targets |

The probe bake completing in 1.8 s on SwiftShader is evidence that the
library bake ran. The frame times are not usable as a hardware budget.

Canvas screenshots and `canvas.toDataURL` stayed blank on this machine.
A raw WebGPU clear of the same browser also failed to appear, and
`mapAsync` aborted with `A valid external Instance reference no longer
exists`. Headless and headed Chrome both hit that SwiftShader failure.
Matched room screenshots therefore could not be captured here.

## Solstice fallback

A faithful slice was not portable. Evidence from Solstice at the revision
cloned for this experiment:

- `GiVolume::new` takes `Gpu`, `GpuScene`, `CullWork`, the lighting bind
  group and the shadow view.
- `gi/voxelize.wgsl` reads cluster instances, packed vertices and
  triangles from the virtual-geometry pool.
- Screen probes bind Solstice's G-buffer, not a three-rs colour target.
- The workspace pins `wgpu = "30"`; this renderer pins `wgpu = 26.0.1`.
- The README lists static scenes only, 20 cm finest voxels, thin-wall
  leaks, and about 150 MB for the GI volume.

Baking this room into Solstice's own viewer would also miss the moving
crate, which that GI path does not support. The comparison page labels
Solstice as a separate viewer rather than a fourth canvas mode.

## Artifacts each method is expected to show

These are the questions the MacBook bench has to answer. They are not
claimed as observed here.

- **Baseline:** dark alcove stays dark; red and green walls do not tint
  the floor; the thin wall stays opaque.
- **Light probes:** baked bounce and colour bleed; lag or a stale bake
  when the light changes; the moving crate does not update the probes
  until the next bake.
- **SSGI:** contact bounce and bleed that follow the camera; trails when
  the crate or light moves; missing bounce for surfaces that leave the
  screen.
- **Solstice, if viewed separately:** multi-bounce in a static room;
  possible leak through the 8 cm wall because the finest voxels are 20 cm.

## Integration cost

| Mode | Cost to adopt in `distributed_game_three` |
| --- | --- |
| Baseline | Already shipping |
| Light probes | Library API already in the pinned crate. Needs a bake step, an atlas budget, and a policy for moving lights |
| SSGI | Not a library feature. Needs a normal or MRT pass, gather targets, and a composite. This experiment's pass is isolated |
| Solstice | A second renderer, wgpu 30, cluster bake, and no moving objects |

## Recommendation

**Adopt baked light probes as the first bounced-light path for
`distributed_game_three`, and keep the current baseline as the fallback
for weak hardware.**

Why this is the leading candidate, from the library and the room design
rather than from MacBook pictures:

- The pinned crate already bakes and samples `LightProbeGrid`.
- Mob Pit rooms are mostly static architecture, which is what probes fit.
- Runtime cost after the bake is a texture sample, which is the only
  option here that can stay cheap on integrated GPUs.
- SSGI remains the better read on moving lights and moving objects, and
  should stay an optional high-quality path until a MacBook bench shows
  its frame time.
- Solstice's GI is not a slice this renderer can take without also taking
  its geometry pipeline, and its own notes rule out the moving objects
  this game needs.

**Fallback:** if the adapter is software, `Cpu`, or an integrated GPU that
misses the frame budget, stay on baseline lighting. Do not bake probes on
the first playable frame.

## What still depends on a MacBook

Run `./bench.sh` on a MacBook and replace the software table. These
conclusions depend on that run:

- Whether probe bounce is visible enough in the doorway and bleed views
  to justify the bake.
- Whether SSGI trails on the moving crate are acceptable.
- Real frame time and memory for each mode, named with the Metal adapter.
- Whether weak-hardware fallback should trigger on bake time, frame time,
  or adapter class.

Until that bench exists, this pull request is evidence of the comparison
harness and the integration limits, not a finished visual verdict.

## Checks run here

- `cargo test` — 8 host tests passed
- `cargo clippy --all-targets -- -D warnings`
- `cargo clippy --target wasm32-unknown-unknown -- -D warnings`
- `cargo check --target wasm32-unknown-unknown`
- `./build.sh` produced the wasm package

## Known limits

- No real GPU on this cloud machine.
- WebGPU canvas capture and buffer mapping failed on SwiftShader.
- SSGI here reconstructs the gallery gather; it does not run the gallery's
  generated MRT shaders.
- Probe atlas bytes are estimated from the grid size, not from a driver
  memory query. Browsers do not expose GPU memory.
- GPU time is queue completion, not a timestamp query. three-rs-wasm only
  requests `TIMESTAMP_QUERY` when `galleryUi` is set, and its own passes
  do not write timestamps.
