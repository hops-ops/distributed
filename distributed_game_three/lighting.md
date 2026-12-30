# Local lights and shared surfaces

Each camera has a [`cluster::Frame`](../distributed_game_render/src/cluster.rs) and a
[`LightGrid`](src/cluster/gpu.rs). Keep both between frames. Every material
using the grid reads the same storage binding. A camera can render opaque
and transparent surfaces in the same pass. Each fragment looks up its own
world position. Lights along the camera ray use a separate list for
participating media.

## Preparing a view

Build each light in the same coordinate system as the visible meshes.
After rebasing a world, use the new origin for both the lights and the
view-projection matrix. The matrix is column major. In the usual perspective
projection clip W is positive eye depth in metres.

```rust
use distributed_game_three::cluster::{Frame, LocalLight, Mode, Shape};

let mut frame = Frame::default();
let lamp = LocalLight {
    shape: Shape::Spot {
        direction: [0., -1., 0.],
        inner: 0.95,
        outer: 0.8,
    },
    layers: 1,
    air_range: 5.,
    ..LocalLight::point([1., 3., -9.], 12., [4., 3., 2.])
};
let camera = [
    1., 0., 0., 0.,
    0., 1., 0., 0.,
    0., 0., -1., -1.,
    0., 0., -0.1, 0.,
];
frame.prepare(camera, [0.; 3], [lamp], 0, Mode::Clustered);
assert_eq!(frame.candidates([1., 1., -9.], 1, false).count(), 1);
```

On WebGPU, create a grid with `LightGrid::new(app.renderer()).await`.
Bind `grid.buffer()` in the material's group 1 buffer list. Its index
must match the argument of `cluster::surface_shader`. Every frame call
`grid.update(app.renderer(), &frame)` before drawing. If the frame
already has an encoder for compute, use `grid.encode` on that encoder
and submit before drawing. Each update uploads an 80-byte header and
80 bytes per selected source. The default storage allocation is
`cluster::STORAGE_BYTES` bytes per camera.

## Writing a surface shader

Include the string returned by `cluster::surface_shader(binding)` once in
a three-rs surface program. The following helper adds reflected light to the
upstream surface. The caller supplies the material's **linear** base colour.

```wgsl
fn local_lit(v: VertexOut, input: LitSurface, albedo: vec3<f32>) -> LitSurface {
    var result = input;
    let normal = normalize((transpose(u.view) * vec4(input.normal, 0.)).xyz);
    let surface = dg_surface(albedo, normal, input.roughness, input.metalness);
    let view = normalize(u.camera.xyz - v.position);
    result.emissive += dg_local_lighting(surface, v.position, view, 1u);
    return result;
}
```

`dg_local_lighting` sums linear reflected light. Add material emission
once. The surface also accepts `occlusion`, `transmission` and
`subsurface` in [0, 1]. `dg_wet` applies a wet film with the supplied
water normal. For a custom angular distribution pass a WGSL definition
of `dg_incident` to `cluster::surface_with`. The two `light.custom`
floats are available for game-specific inputs. Mob Pit uses them for
[headlamp cutoff and lantern dimensions](../examples/game/renderer/src/render/local_lights.wgsl).
Layers are bit masks. An emitter reaches any surface with at least one
shared bit. Custom profiles must return zero outside the declared range
and behind a rectangular emitter. Use two rectangles with opposite
normals for a panel that lights both sides.

For a [fog pass](../examples/game/renderer/src/render/lantern.wgsl),
include `cluster::shader(binding)` instead. Use `dg_air(uv)` with UVs from
the same projection, increasing upward. Fetch the indices with
`dg_index(list, i)` for `i < list.count`. Reject sources with
`air_range == 0` and test the distance to the finite ray **segment**
up to opaque geometry against `air_range`. In all shaders, including
glossy reflections, keep light contributions inside their declared
support sphere. A candidate list can contain false positives.

## Budgets and verification

The default grid has 20 × 12 screen tiles and 15 depth slices. The final
slice covers everything beyond 112 m. Assignment runs on the GPU after
conservative projection on the CPU. Up to eight lights use direct
evaluation. Each 32-bit word packs two entries, each with a 12-bit
source index and four bits that let a fragment skip the light record
early. Surface lists mask out quarters of the depth slice using a
conservative sphere test against the tile cone. At depth `w` the tile
is within `slope * w` of its centre ray. Intersecting that expanding
radius with the source gives a near and far depth. Very wide lenses
can make the quadratic ill-conditioned, in which case the source stays
in the list. Air lists bound the first possible contribution along the ray. Use `dg_index` to get an
unpacked index, or follow the `dg_entry` and `dg_source` loop in
[the shared surface shader](src/cluster/lighting.wgsl) for the fast path.
The last subdivision of the far slice stays open to infinity.

For a view with at least 96 active lights, a cell with up to 190
candidates can fit four shorter lists in the unused end of its allocation.
Each contains up to 80 entries. Use `dg_surface_list(p, dg_depth_bit(p))`
for the quarter containing the surface. In fog use
`dg_air_list(uv, dg_air_limit(end))` for the visible ray length in 8 m
steps. Keep the per-entry depth and support tests.

On a short surface list, membership already guarantees a possible
intersection with that quarter. A rectangular light can reuse the four
bits to identify quarters entirely behind its plane. `dg_direct_list`
exposes this extra test to `dg_local_lighting`. `dg_surface_list` hides
it so angled reflections on a wet surface still see the whole sphere.
Fog retains its independent bounds. The plane test accounts for lens
shift and jitter. A long ray or a short list that overflows uses the
broad list. A broad list exceeding
512 candidates evaluates all selected lights in original order.
No storage grows in response to an overflowing cell.

A separate scene budget limits the visible source set. Zero permits
the maximum 4,096 lights. The budget prioritises bright sources close to
the eye. `Frame::with_budget_fade()` smooths the change when two
sources trade places at the cutoff. `Frame::stats` computes occupancy from the submitted bounds
without reading back the GPU. Sample it in the inspector when needed.

Mob Pit exposes `setLightBudget(limit)`, `setLightMode(mode)` and
`localLightStats()` on `window.mobpit.renderer`. Mode 0 selects the
automatic path, mode 1 evaluates every selected source, and mode 2 allows
only one index per bin to test overflow. Keep camera, clock and budget
fixed when comparing modes.

| Stats index | Meaning |
|---|---|
| 0–2 | Sources submitted, active lights, lights rejected by the scene budget |
| 3–5 | Nonempty surface clusters, highest occupancy, overflow count |
| 6–8 | Nonempty air tiles, highest occupancy, overflow count |
| 9–11 | Bytes uploaded, bytes allocated on device, requested mode |
