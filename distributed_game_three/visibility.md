# Visibility and geometry streaming

Render visibility is local to a view. A client can stream a hill beyond the rooms it subscribes to, and it can keep simulating a nearby actor behind that hill. The [host module](../distributed_game_render/src/visibility.rs) works without a GPU. The [WebGPU module](src/gpu/visibility.rs) accepts the same bounds.

## Spatial queries

Build a `Hierarchy` from ordered `Bounds` once per version of a static mesh. Include all vertex displacement, for example the largest bend under wind. Keep nearby leaves next to each other. The tree retains their input indices, so `visit` can address geometry records directly. The visibility predicate must reject a parent only when it can reject every child.

- Use `span` for one draw of ordered strips. It returns the smallest contiguous range containing all visible leaves. Some interior strips can be outside the view.
- Use `intersects` to stop at the first candidate. Query the shadow volume separately so a caster outside the camera can still cast into it.
- Use `visit` when a batch accepts a compact list. For perspective LOD, compute the focal length in pixels from half the render height times the vertical projection scale. Pass this, the eye and the unit forward vector to `Bounds::projected_error`. All positions must use the same origin. The nearest depth makes boxes intersecting the camera plane request the finest available level.

For ordered meshes, pass the projected errors of successively coarser levels to `screen_lod`. The previous level is retained between 85% and 100% of the budget. Grid obstacles use their scaled radii and the chord error of each round cross-section. The terrain streamer uses height residuals.

Mob Pit builds these trees for room surfaces in [clip.rs](../examples/game/renderer/src/render/clip.rs). When an excavation replaces the floor and shoreline, [the replacement path](../examples/game/renderer/src/render/excavation.rs) removes the old surfaces and rebuilds the bounds from the edited meshes. Cached beds retain the original elevations for subsequent absolute excavation reports.

### City walls and covered ground

Mob Pit uses the hierarchy for [camera cutaways](../examples/game/renderer/src/render/clip/holes.rs).
A strip clear of the corridor from the eye to the hero can use a solid shader.
The three longest such spans keep each building batch within seven draws in
its original order. Strips along a fading room edge keep the fragment mask.
The sun still sees the full caster. The compact material uses one path for both.

The [street test](../examples/game/renderer/src/render/clip/street.rs) omits the
flat ground only when an intact slab covers it and the near plane remains
above it. Snow, excavation, pending recuts, partial paving ranges and room
fades keep the ordinary draw. The [device regression](../examples/game/client/tests/mobpit-city-depth-browser.mjs)
digs and refills the street to check that the hidden ground returns.

## Terrain pages

`GridMeshlet` covers 8×8 cells. A single layout provides two triangle lists and a split vertex order. The first 37 posts include every border sample and draw 40 triangles. A page of 44 more posts brings the tile to 128 triangles. Compute shared normals before packing. Use the same source samples and shader deformation on both sides of every edge.

`GridMeshlet::error` measures the maximum height difference between the two triangulations, including crossings between edges. Each axis must be uniformly sampled within a tile. Align any change of sample spacing to a tile boundary. Use the projected error to prioritize requests and a lower threshold to retain detail already present.

Each `PageTable` tracks one version of a dense set of pages. Submit a slice of `PageRequest` values to `prepare`. The uploader receives a resident slot and a source page index. Only successful uploads publish mappings. The table protects the highest priority pages before recycling slots. Lower `set_memory_limit` to retire slots from the end of the pool. Invalidate all affected tiles, including neighbours sharing an edited border, or replace the table when changing the content version. Draw the base for any missing slot.

The [mountain renderer](../examples/game/renderer/src/render/vista.rs) has one base draw and one detailed draw. It uploads the base once when changing the seed or recentering the sheet every four rooms. A separate 40-byte post layout gives a detail page size of 1,760 bytes. The pixel targets also control Grid obstacle detail. Upload budgets apply to terrain detail pages only. Base, draw list and other scene uploads are separate. GPU buffers reserve the maximum capacity once.

| `setGeometryBudget` | Target error | Resident pages | Detail pages per frame |
|---|---:|---:|---:|
| 0 low | 4 px | 128 | 16 |
| 1 medium | 2.4 px | 256 | 32 |
| 2 high, default | 1.25 px | 512 | 64 |
| 3 ultra | 0.6 px | Full sheet | 128 |

`setLod(false)` requests every tile at full detail, still admitting at most 128 pages per frame. Wait until fine and total counts match before comparing a reference image.

## Opaque instance draws

Build an `InstanceSelector` with the source storage buffer, record stride in 32-bit words, index count per instance, and optionally a `DepthPyramid`. Set bounds in source order on every change to those records. The bounds count determines the live prefix. The vertex shader reads `visible()` by instance index. Use `command()` as the geometry's indexed indirect buffer with no separate instance count.

Call `encode` once per queue submission before using the draw. It clears counters on the queue, then compacts visible records and writes the indirect instance count. Pass `None` to copy the original records in order. An invalid view also takes this path. Use direct draws if the device cannot create the optional pipeline. Atomic compaction has no ordering guarantee, so keep sorted transparency separate.

For a contiguous part of a resident table, use `encode_range`. The same source offset applies to the boxes and instance data. The shader starts its output at zero. With selection disabled the copy also starts at zero, in source order. A valid empty range produces a zero-instance draw. An out-of-bounds or inverted range falls back to the full live prefix.

Use conventional WebGPU clip depth, 0 near and 1 far. Render opaque occluders into a single-sampled depth attachment cleared to 1. Build the pyramid in the same camera pose and before testing instances. Recreate it when changing the source view. Each mip keeps the farthest depth, including any uncovered pixels in odd final rows and columns. The selector projects all eight corners, expands silhouettes and skips occlusion for boxes crossing the near plane. Set the pixel margin to cover projection jitter, and use zero minimum diameter for full silhouette detail.

`DepthPyramid::new` builds down to one cell. For small instances, `DepthPyramid::with_max_levels` stops earlier. If the projected rectangle covers more than two cells on either axis at the last level, the selector keeps the instance visible. For a single-level source matching the supplied extent with both dimensions multiples of 16, a workgroup can build the first four levels of its tile in one dispatch. Other sources use the overlapping reduction at each level.

[Kestrel Sound](../examples/game/renderer/src/render/flight/visibility.rs) selects dry terrain patches by frustum. The visible ground and collision samples keep their full resolution. For the 512×288 depth pass, the renderer fits [two triangles per four-by-four cell](../examples/game/renderer/src/aviation/scenery/ridges.rs) when surveying the islands. A plane below every post also lies below every triangle between those posts. Adjacent cells take the lower corner height at their shared vertices. This closes gaps without raising either surface above its bound.

The western extension of the chart makes the easting and northing grids different sizes. Each patch uses the physical coordinates of its corners and every elevation within them. The grove survey keeps a prefix count per longitude column. Each frame the renderer selects the columns within 4,600 m of the eye, beyond the shader's 4,580 m fade. It passes the range to both the compute path and the direct fallback. Only the direct shader needs a nonzero base index.

Only cells wholly above the sea contribute depth. If the near plane might intersect the land or sea, or the eye leaves the forest survey, the renderer sets `CullView::depth_bias` to `None`. The selector keeps its frustum and size tests and ignores the pyramid. In clear views, four depth levels reject distant trees behind the ridges. The compacted records are reused only while the camera matrix, target dimensions, thresholds, occlusion state, tree interval and survey stay identical. The original forest remains available to the shadow atlas. Disabling LOD bypasses the occluder pass and draws all patches and all trees in the selected columns.

## Crossing a room boundary

`Forecast` extrapolates bounded motion in the ground plane. In Mob Pit, both the worker and scene use 0.75 seconds capped at half a room. The worker continually reorders the unbuilt strips outside the resident window. The scene ranks the next outer row and uses spare build capacity for shoreline and landscape in the travel direction. Urgent nearby geometry takes priority, existing fade and retirement limits still apply, and the authoritative interest set stays unchanged.

Prediction can replay the first inputs in a new room before a draw
changes focus. The client primes movement from the original floor so
the latest observed cuts apply once. For a resident destination, the
last complete report of parking, rubble and damaged walls can also
seed the first step. A focused report for the same room and seed takes
priority. Priming leaves the live collision state and the next focused
notification to targeting intact. Dropping a visual detail page has no
effect on these colliders.

## Observing the renderer

Read `window.mobpit.renderer.visibilityStats()` for the current geometry tier and counts. The counters for a scene that is absent remain zero.

| Word | Meaning |
|---|---|
| 0 | Geometry tier |
| 1–3 | Terrain meshlets in sheet, visible, detailed |
| 4–7 | Resident detail pages, uploaded pages, uploaded bytes and byte budget for this frame |
| 8–9 | Candidate and drawn flight terrain patches |
| 10–12 | Trees within the selected columns, drawn trees and trees rejected by occlusion |
| 13 | GPU sample frame, zero until available |
| 14–15 | Pending room builds and cumulative rooms built |

Words 8–13 arrive together by asynchronous readback about every 15 frames. Slow readback leaves the last completed sample available. No selection decision waits for it.

After building the game client and renderer, run the headless checks from the repository root.

```sh
cargo test -p distributed_game_render -p distributed_game_three
cargo test --manifest-path examples/game/renderer/Cargo.toml --lib
cd examples/game/client
node --test tests/mobpit-terrain-preparation.test.mjs tests/mobpit-visibility-browser.mjs
```
