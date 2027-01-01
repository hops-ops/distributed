# Drawing one view with three-rs

A view owns its camera, light grid, transient images and presentation
history. Keep each view alive across frames. The Rust
[rendering core](../distributed_game_render/README.md) also works without
a GPU. The browser adapter binds its plans to the pinned three-rs renderer,
the game's materials and the canvas.

## Run the small example

The [three_scene consumer](../examples/game/three_scene/src/gpu.rs)
creates two floor tiles, walls, a ramp and a moving sphere. It needs no
game server. Run `examples/game/three_scene/build.sh` from the repository
root and start the [game client](../examples/game/README.md).

- The [plain scene](http://localhost:5173/three-scene/) uses spatial
  sampling. [Native temporal](http://localhost:5173/three-scene/?temporal=native)
  adds history without enabling photography.
- Open [the wet floor](http://localhost:5173/three-scene/?quality=high&temporal=upscale)
  to combine the two. The sphere submits previous and current transforms.
  Camera depth supplies the motion of the static surfaces.
- In the browser console, `window.threeScene.renderer.frameStats()`
  returns scene width and height, display width and height, stage count,
  accumulated samples and matching moving objects. Resize or orbit the
  camera to inspect the effect. A retained screenshot preserves history.

## A photographic view

Set `RendererConfig::photographic` at mount. The ordinary photographic
pipeline works on its own. Use `set_film` with a Low tier to skip
bloom and contact shadows. On a compact device you can defer the call to
`enable_transport` until a higher tier or stage inspection needs the
additional shaders. A device that rejects one can still present using
the basic photographic path. Report the error in the
application and stop requesting optional effects for that device.

```rust,ignore
use distributed_game_three::{
    film::{Atmosphere, Film},
    gpu::GpuApp,
    render::quality::Tier,
    RendererConfig, TemporalMode,
};

let config = RendererConfig {
    photographic: true,
    temporal: TemporalMode::Native,
    ..Default::default()
};
let mut app = GpuApp::mount(canvas, config).await?;
let film = Film { tier: Some(Tier::High), ..Default::default() };
app.enable_transport(film).await?;
app.set_atmosphere(Atmosphere { wetness: 0.6, ..Default::default() });
app.render()?;
```

Use `set_film` to change quality or inspect a stage. It recompiles the
schedule only on a settings change. `shot()` exposes the plan and
`scratch_bytes(scene, output)` estimates the pool for the supplied sizes.
The graph counts logical stages. A stage may issue multiple GPU passes.
For example, `World` includes shadows, opaque and transparent draws.
`set_pass_listener` labels groups of actual device passes for a profiler.

The [compiled shot](src/film.rs) determines which attachments to allocate,
write, bind and release. Requesting raw radiance prunes the optical passes
and retires their scratch storage. The two region filters keep the meter
cell and guide separate during the horizontal filter. The vertical filter
can overwrite the meter cell. HDR input, histories, depth, bloom's internal
pyramid and final colour have separate owners.

| Stage | Input and result |
|---|---|
| World | Linear HDR, camera depth and shadow maps from three-rs |
| Surface | Camera-space normals and linear depth reconstructed at scene resolution |
| Tiles and Spans | Minimum and maximum depth over 4×4 and 16×16 footprints |
| Indirect | Short screen-space gather, sky and light from the world probe grid |
| Reflection | Material-dependent screen-space trace or supplied denoised hits, with sky and probe fallback |
| Air | Single scattering along the view ray with directional shadow visibility and probe lighting |
| Combine | Bilateral reconstruction using depth and normals, preserving the fibre scattering channel |
| Temporal | Motion, coverage, clean history at output resolution and an optional presentation lens |
| Bloom, Obscurance | Highlight diffusion and depth contacts. Contacts shade the surface before air and temporal accumulation |
| Meter, Guide, Region | Local luminance and two edge-aware filters |
| Develop | Exposure, optional resolved detail, tone mapping and transfer to the display |

Supply the same linear HDR lighting to materials and the atmosphere.
On a non-sRGB canvas, `set_cinematic_exposure(Some(gain))` selects the
filmic curve, display transfer and colour grade. A gain of one is neutral.
The application can use `EyeExposure` to adapt the gain to sky access and
daylight. The alternative `None` preserves the original finish for
materials that already write their display palette.

An opaque surface can pack its effective roughness and metalness with
[`dg_pack_material`](src/gpu/optics/material.wgsl) in the spare HDR alpha
range above the fibre guide. Ordinary alpha defaults to a matte surface.
Transparent draws retain their opacity. A `PhotoPass` can provide an
aligned `ReflectionFrame` to reuse denoised lighting in the reflection
stage. This skips a second trace and its depth hierarchy draws.

`Film::reflections`, `indirect` and `shafts` allow the caller to omit work.
An inspection view can request the
individual stage independently. The optics use the current perspective
projection, including lens zoom and off-centre projection. They approximate
a single bounce. A screen-space ray cannot see the back of an occluder or
detail outside the frame.

### Memory per camera

The following figures come from `Film::compile` and
`Shot::scratch_bytes` for a 1280×720 photograph. High and Ultra can
reflect glossy materials in dry weather. **Upscale** uses a 960×540 scene. The pool covers
transient normals, depth ranges, transport, contact and meter images.
Separate allocations include the scene, MSAA, sun shadows, motion,
temporal history, bloom pyramid and final image.

| Tier | Spatial stages | Slots / logical images | Spatial or native TAA | Upscale |
|---|---:|---:|---:|---:|
| Low | 5 | 2 / 3 | 0.06 MiB | 0.06 MiB |
| Medium | 11 | 7 / 8 | 18.51 MiB | 10.44 MiB |
| High, reflections off | 11 | 7 / 8 | 19.20 MiB | 10.82 MiB |
| High, reflections on | 14 | 10 / 11 | 20.21 MiB | 11.39 MiB |
| Ultra, reflections on | 14 | 10 / 11 | 23.14 MiB | 13.04 MiB |

For example, estimate the pool before changing tiers on a second camera.

```rust
use distributed_game_three::{film::Film, render::quality::Tier};

let shot = Film { tier: Some(Tier::High), ..Default::default() }.compile(true);
let bytes = shot.scratch_bytes([960, 540], [1280, 720]);
assert_eq!(bytes, 11_946_528);
```

Native TAA and upscaling each add a temporal stage to these tiers.
They require their own history per view. A stage inspection excludes
temporal resolve. Motion inspection uses the velocity target instead.
The profiler's tracked allocations provide a broader per-device
estimate, including the buffers and textures of other systems.

### Bloom

[Five highlight bands](src/gpu/glow.rs) follow the threshold, Gaussian
radii and weights of three-rs-wasm e66d38c and Three.js r187. The render
passes share one command encoder. Compositing overwrites the initial
bright image after all ten horizontal and vertical filters have read
their inputs. The pyramid owns eleven RGBA16F textures, released when
the stage is pruned. Matching profiles and extents reuse the same images.

- Low omits the pyramid unless inspecting bloom.
- Medium and High keep the initial half-size bright pass. Each filter
  reduces its own axis after filtering, with a separate reconstruction
  of the narrowest band. This takes 3,701,312 bytes at 1280×720.
- Ultra and the original photographic settings retain the full reference
  filters, using 6,753,280 bytes at 1280×720. Both paths use the output
  dimensions after temporal resolution.

### Display scaling

Applications can pin a virtual display with
`set_display_override(Some(([width, height], density)))`. Pass the original
CSS size and pixel ratio directly when replaying frames on another screen.
Rounding the layout to fit the second monitor before computing the
drawing buffer can move the result by one pixel and reset temporal history.
Pass `None` to resume following the local canvas.

## Lighting across a handoff

Follow [Local lights and shared surfaces](lighting.md) for direct lighting
and analytic light through mist. Generate the local sources once from the
visible world and immediate neighbours. Use the same source positions and
powers for the probe refresh, including lamps behind the camera. Probe
emitters use **absolute** double-precision world coordinates. Material
bindings and the uploaded probe origin use coordinates relative to the
current view.

1. Keep a `render::probes::Field` for the view. Its 13×7×13 lattice moves
   in 3 m horizontal and 2 m vertical steps. A ring keeps overlapping
   samples on a move. Up to 256 emitters contribute, selected by influence.
2. Call `Field::refresh` with an absolute eye, a geometry survey and an
   iterator over emitters. Return `Access::Solid` inside ground. For air
   return `Access::Sky` with local sky visibility. Evaluate emitter changes
   independently of this survey.
3. Call `app.upload_probes(&field, origin)` after a refresh and after an
   origin change. Call `invalidate(low, high)` with affected world bounds
   when terrain, roofs or rooms change. Use `clear()` when changing worlds.
   Mob Pit samples resident terrain, surviving decks, canopy cover, ruins
   and cave roofs. Changing emitters refresh about ten times per simulation
   second. Solar, weather and fire edits also relight a paused camera.
   A paused scrub compares the current headlight beams with the last
   upload so a departing car takes its light with it. The grid follows
   the eye within a bounded distance of the subject. An elevated orbit
   can still see the ground around the player.

Each refresh sends 9,464 bytes of linear RGBA16F. Two filtered texture
reads and a blend across slices interpolate diffuse energy and visibility.
The atmosphere falls back to open sky outside the measured region.
On ordinary opaque surfaces the rain film fades near the edge of a
surveyed field. Materials that supply a roughness guide include their
own weather and shelter response.

For a city use `refresh_occluded` and supply solid walls, partitions and
decks for the requested world box. The CPU tests segments against their
bounding hierarchy. A source reaches less than seven metres. That leaves
at most 5 × 7 × 5 candidate sites per source. Two bit sets retain tested
and blocked paths by absolute lattice position, so moving the camera or
changing a lamp's intensity can reuse them. The survey includes two extra
cells on every side. A nearby room edit invalidates its paths immediately.
The game keeps the damage state of the visible mesh until the replacement
is drawn. It rejects the changed region from temporal history on the swap.

In Coppercross, a car outside the view can still illuminate a visible
wall. Each of the three rays per headlight checks the resident blocks along
its reach, including the extra clearance around masonry. A room handoff
changes the relative coordinates of the car and the walls together.
The same clipped beam reaches the surface, mist and probe passes.

For a cottage, switching off a hearth removes its contribution to the
indoor light field and the light that escapes through openings. The
daylight survey and luminous glass remain. A replacement survey after
damage only includes the fires that are still standing.

Geometry surveys and local light are approximations. The grid stores
diffuse radiance and sky access. Interpolation can leak across thin walls
and the survey treats glazed bays as emitting exterior surfaces. The field
does not store per-emitter shadow maps. Keep gameplay visibility, damage
and authoritative lighting rules independent.

## Motion between presentations

Select `TemporalMode::Off`, `Native` or `Upscale` at mount. Off uses the
configured spatial sample count. Both temporal paths use a single
jittered scene sample. Upscale rasterizes at 75% of each output dimension
rounded up, then resolves to the budgeted display resolution. The foreground
and DOM stay at output resolution.

- Set the camera once per draw after interpolation and local prediction.
  Set `set_temporal_origin` to the floating origin in Y-up world metres.
  Continuous handoffs preserve history using the absolute camera position.
- Use `track_motion(root)` for each moving subtree. Static geometry gets
  camera velocity from depth. Moving opaque depth writers add mesh velocity
  from the current and previous presented poses. Stable node identity matters.
  Replace the root when an entity identity changes. A skiff and its oars
  share a tracked root separate from the rider. When a guardian breaks,
  the stones get their own tracked skeleton. Removing the living actor
  leaves the stones moving until their separate animation finishes.
- Use `track_motion_part` for a moving part of an otherwise static indexed
  mesh. Supply its triangle index range and previous world bounds on every
  change. Mob Pit uses this for swinging doors and toppling street fixtures.
  Repeated requests for the same part coalesce before presentation.
  Unchanged frames incur no motion draw for the part. A motion buffer is
  retained while the source mesh is resident.
- Skinning and morph targets use their previous palettes and weights.
  For vertex animation call `register_motion_shader` with the material
  programs and their WGSL `deform(position, normal, uv)` implementation.
  The motion pass evaluates it for each pose with the corresponding
  sixteen rows of `u.custom`. When a compact material keeps the same
  deformation, call `reuse_motion_shader(&original, &compact)` before
  swapping it in. A different deformation needs its own registration.
- For a mesh without position morphs, `register_motion_shader_with_table`
  binds an immutable storage buffer in the same slot. Its words are
  available as `deltas` in WGSL. Kestrel Sound reuses the paint shader's
  table of blade positions. The [aircraft shader](../examples/game/renderer/src/render/flight/temporal.wgsl)
  combines that table with each pose's clock, rotor speed and rain.
  The two wing poses likewise use the same flex function as the paint
  pass. If the optional shader fails to register, the game reports the
  error in `info()` and keeps rigid motion.
- Call `invalidate_temporal_region` for a changed world region. A ray
  through a demolished wall rejects the old image even when the revealed
  surface lies beyond the edited box. Nearer surfaces keep their history.
  Use `reset_temporal` for a discontinuous camera or lighting cut. The
  renderer also detects jumps, projection changes, target changes and
  failed frames. Check the final settings for the draw. Mob Pit restarts
  sampling after a change to the shadow maps or a light cap that can
  affect the view. Reapplying a cap or overriding it again before the
  next draw can leave the visible settings unchanged.
- `set_motion_debug(true)` displays velocity. `temporal_stats()` reports
  the resolution, resets, pose matches, geometry and submission counts.
  For a screenshot, use `read_presented` on the retained image. A readback
  is asynchronous and should stay outside normal frame submission.

Use `set_temporal_lens` for a depth-aware shutter or selective focus
before development. Supply the fraction of a frame covered by the shutter,
axial focus distance and defocus radius at infinity for a 1080p display.
The lens reuses the retired history target. Only the sharp resolve becomes
the next frame's input. A camera cut suppresses motion blur and a zeroed
`temporal::Lens` skips the entire pass.

Use `present_resized_with_motion` for an effect that needs the resolved
colour and the original depth, such as the [Kestrel shutter](../examples/game/renderer/src/render/flight/shutter.rs).
Read depth from the scene at its own dimensions. Add the supplied jitter
offset to the display UV first. With MSAA, read multisampled depth with
zero offset. This compositing happens after the history update, so blur
does not accumulate on successive frames. The callback skips diagnostic
images and frames that restart temporal history. The game also suppresses
the shutter on changes of seat or view, abrupt turns, resizes, slow
frames and reduced motion.

The [colour reconstruction shader](src/gpu/temporal/resolve.wgsl) adapts
the MIT-licensed Three.js r187 and three-rs-wasm e66d38c temporal filters.
It clips reprojected colour against a 3×3 neighbourhood. The same nine
samples reconstruct the current colour at the output ray, accounting for
jitter in both temporal modes. The filter uses only positive weights.
As supported motion grows from 0.025 to 0.32 input pixels per frame,
the upscaler narrows the current filter and increases the contribution
of the present frame by up to 20 percentage points before luminance
weighting. This limits the blur from repeatedly resampling history.
Native sampling also considers the subpixel offset within the previous
pixel grid. Reveals and corrections keep their independent coverage
and rejection rules. See [sampling in motion](../examples/game/renderer/ports/render-measurements.md#sampling-in-motion).

Two full-size RGBA16F targets exchange roles only
after presentation. At 1280×720 this retains 14.06 MiB for the two images
and avoids a 7.03 MiB colour copy per frame. The renderer still copies
scene depth. The motion vectors, depth copy and resolve share one command
encoder.

The pinned three-rs custom material interface has one colour output.
Velocity is a separate pass, which adds work and retains geometry for
moving objects. Transparent particles and unregistered custom displacement
have no independent motion vectors. Thin moving details and disocclusions
can still exhibit a temporal trail. The coverage mask reduces history and
sharpening at reveals. Test the effect on the actual camera motion.

See [visibility and streaming](visibility.md) and
[Mob Pit's controls and measurements](../examples/game/renderer/ports/render-pipeline.md)
for working examples.
