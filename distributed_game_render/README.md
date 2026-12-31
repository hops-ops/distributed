# distributed_game_render

Frame planning, lighting, visibility and temporal state in Rust. The crate
has no device, browser, network or simulation dependency. Run its unit tests
and examples on a host with `cargo test -p distributed_game_render`. The
`distributed_game_three` crate re-exports these modules under `render` and
provides a WebGPU implementation.

## Read player settings

The rendering core parses fixed tiers (`low`, `medium`, `high`, `ultra`)
and temporal modes (`off`, `native`, `upscale`). A game can decide its
own defaults based on the available device.

```rust
use distributed_game_render::{quality::Tier, temporal::TemporalMode};

let budget: Tier = "high".parse().unwrap();
let mode: TemporalMode = "upscale".parse().unwrap();
assert_eq!(budget.lights(), 512);
assert_eq!(mode.scene_size([1280, 720]), [960, 540]);
assert!("unknown".parse::<Tier>().is_err());
```

## Schedule a view

Use distinct names for successive versions of a resource. Declare external
inputs once, then describe the passes in any order. Compile when the set of
outputs, effects or compatible resource descriptions changes.

```rust
use distributed_game_render::graph::{Graph, Storage::*};

let mut graph = Graph::new(&["scene"]);
let cell = Temporary(("rg16float", 32u32, 18u32));
graph.add("meter", &["scene"], &[("measured", cell)]);
graph.add("horizontal", &["measured"], &[("guide", cell)]);
graph.add("vertical", &["guide"], &[("exposure", cell)]);
graph.add("debug", &["guide"], &[("preview", Owned)]);
graph.add("develop", &["scene", "exposure"], &[("canvas", Owned)]);

let plan = graph.compile(&["canvas"]).unwrap();
assert_eq!(plan.steps().len(), 4); // no consumer for the preview
assert_eq!(plan.slots().len(), 2);
assert_eq!(plan.slot("measured"), plan.slot("exposure"));
assert_ne!(plan.slot("measured"), plan.slot("guide"));
```

Allocate one transient image per entry in `plan.slots()`. A descriptor must
identify compatible dimensions, format, sample count and usage. A slot
remains live through its last reader, including all of that pass's writes.
Keep persistent images such as shadow maps, output and motion history
outside the scratch pool. Use `plan.lifetimes()` to diagnose unexpected
memory use and `plan.steps()` for execution order.

## Budget a camera

Start each view with its own `quality::Controller`. Send one
`quality::FrameCost` for each completed visible draw. CPU and queue
durations have different meanings. A delayed completion can include browser
scheduling, other work on the queue and time spent waiting for presentation.
Provide `quality::PassCost` only when timestamps are available. Account for
overlapping intervals once.

```rust
use distributed_game_render::quality::{Controller, FrameCost, Tier};

let mut view = Controller::new(Tier::High);
for frame in 0..100 {
    view.observe(frame as f64 * 20., FrameCost {
        cpu_ms: 19.,
        queue_ms: 5.,
        ..Default::default()
    });
}
assert_eq!(view.quality().geometry, Tier::Medium);
assert_eq!(view.quality().lighting, Tier::High);
```

The controller normally waits for 24 samples. It can lower one budget after
1.5 seconds of sustained pressure or restore one after six seconds of spare
time. Four consecutive frames costing at least 250 ms each can trigger a
reduction after the same 1.5 seconds. Slow frames stay in the window when
measured CPU and queue time explain the gap between submissions.

Supply `active_lights` from the current `cluster::Frame::len()` to skip
light limits that would admit every source observed during the window.
For example, a view with 90 lights can reduce its list by going directly
from High to Low. A view with 64 lights can only benefit from other cuts.
Use `with_limits` for different ceilings, `suspend` during loading and
`restore` to reproduce the four recorded budgets in another view. Keep
queue depth and canvas resolution under the browser pacer's control.

## Feed the renderer

- `cluster::Frame` selects the relevant lights, packs a bounded upload and
  provides a CPU reference for the surface and air bins.
- `probes::Field` caches world-space geometry access in a ring and refreshes
  local light using bounded source selection. Rebase the upload with
  `first(origin)`. Call `refresh_occluded` with a survey of opaque boxes for
  local occlusion. Invalidate edited world bounds and clear on a world change.
- `temporal` defines sampling modes, pose discontinuities and history counters.
  Advance history for presented images. Multiple predicted steps or a
  correction can occur between consecutive presentations.
- `visibility` includes conservative bounds, a hierarchy, projected-error
  LOD, terrain meshlets, a page table with a byte budget and a bounded
  movement forecast. Feed it geometry already available to the client.
  Simulation ownership, collisions and subscriptions are independent.
