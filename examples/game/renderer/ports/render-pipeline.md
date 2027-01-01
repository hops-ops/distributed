# Mob Pit rendering and replay

Every draw starts at the existing Rust view boundary. The game client
predicts the local player, interpolates other actors, applies confirmed
changes and submits a camera. The renderer decides what to draw and how to
light it. Its budgets have no effect on simulation ticks, room watches,
combat, collision, ownership or the server.

The starting point was a study of
[RaySynapse at 00c8069](https://github.com/georgevibing/raysynapse/tree/00c8069d915d7b508938173d96b9b3f4bd13d932)
(MIT). We used its ideas about visibility, temporal sampling, light
transport and examining individual passes. The implementations here use
Rust, WGSL, WebGPU and the existing pinned three-rs-wasm. The game uses
its own meshes and materials. No external rendering runtime or reference
assets are required.

## What carries over to another game

The useful separation is between decisions a renderer can make on any
device and the work each backend must submit. For example, the game knows
a shop lost its roof. It gives that information to the lighting and
visibility code once. The camera decides which reflections, shadows and
detail pages it can afford this frame.

| Rendering problem | Reusable part | What the game supplies |
|---|---|---|
| Schedule work and bound memory | [Pass graph and quality controller](../../../../distributed_game_render/) | Requested image, feature limits, CPU and queue samples |
| Follow motion through a correction | [Temporal history](../../../../distributed_game_three/frame.md#motion-between-presentations) | Current poses after prediction, stable identities, world origin and edited areas |
| Shade many emitters consistently | [Local light grid](../../../../distributed_game_three/lighting.md) | Linear light sources, material response and the camera projection |
| Light surfaces outside the frame | [Probe field](../../../../distributed_game_three/frame.md#lighting-across-a-handoff) | Sky access, opaque members and nearby emitters including those behind the camera |
| Draw distant terrain | [Bounds, pages and visibility](../../../../distributed_game_three/visibility.md) | Displacement limits, mesh error, room topology and camera motion |
| Reproduce a slow scene | [SDK pass profiler](../../../../js/README.md#profiling-webgpu-frames) | A presentation command stream and a matching local content build |

The [small 3Rs example](../../../../distributed_game_three/frame.md#run-the-small-example)
uses the same scheduler and temporal resolver with only two floor tiles,
a ramp and a moving sphere. Start there to integrate another title.

See the [rendering measurements](render-measurements.md) for paired runs,
image comparisons, trade-offs and the recipes to repeat the tests.

## Look at the renderer

From the repository root, start a local viewer. The first run builds
the SDK and WebGPU renderer. Later runs reuse the renderer. Add
`--build` to refresh the Rust and shader build after changes.

```sh
examples/game/run.sh replay
```

Open [View recordings](http://localhost:5173/mobpit/replay/). The viewer
loads the local renderer, materials and wardrobe, with no account, game
server or gateway. Select a reference scene, pause, advance one frame or
save the rendered PNG. Changing sampling, quality or inspection output
while paused replays from the beginning and stops on the same frame.
Drag the timeline or use the arrow keys to choose a frame. Going back
replays the earlier poses, lighting and edits to rebuild history. A paused
reference scene can be linked directly, for example
[the breach at frame 105](http://localhost:5173/mobpit/replay/?scene=combat&frame=105).
Use `paused` to load the first frame. Imported data stays out of the URL.

On browsers with worker WebGPU, the viewer transfers its canvas to a
dedicated worker. The first frame can still take several seconds while the
GPU prepares shaders and accepts scene data. The page stays responsive
during that work. The viewer uses the page renderer if the worker cannot
start. Benchmarks always use the page renderer to measure synchronous
submission without message latency. The live game has its own render loop.

The flight reference is an unoccupied pass over Kestrel Sound. To inspect
a moving aircraft, record a piloted flight. The recording includes the
dusk, rear view and motion blur switches. The shutter uses depth after
temporal reconstruction and stays off during motion inspection. This
keeps the wing and wiper velocities visible in the debug image.

| Scene | What to look for |
|---|---|
| [market](http://localhost:5173/mobpit/replay/?scene=market) | Coppercross after dark, lit windows, headlamps, fog and wet paving |
| [meadow](http://localhost:5173/mobpit/replay/?scene=meadow) | Fine grass at a low camera angle |
| [forest](http://localhost:5173/mobpit/replay/?scene=forest) | Old Wood canopy, wind and moving silhouettes |
| [caverns](http://localhost:5173/mobpit/replay/?scene=caverns) | Crystal Cavern and access to the sky |
| [portrait](http://localhost:5173/mobpit/replay/?scene=portrait) | A close view of a remote Vesper character |
| [sea](http://localhost:5173/mobpit/replay/?scene=sea) | Atmospheric falloff at the coast |
| [combat](http://localhost:5173/mobpit/replay/?scene=combat) | Impact light and a breach in the Guild Hall masonry |
| [doorway](http://localhost:5173/mobpit/replay/?scene=doorway) | Two actors crossing the boundary between Grid rooms |
| [flight](http://localhost:5173/mobpit/replay/?scene=flight) | Kestrel Sound ridges, moving viewpoint and forest visibility |

To use a live game, run `examples/game/run.sh mobpit` from the root.
In Habitats, press **B** or click the compass to open **World controls**.
Choose **Graphics quality** above the tabs to apply Auto, Low, Medium,
High or Ultra without leaving the room. Other WebGPU modes put the same
selector in the overlay (**O**). Auto adjusts to the available frame time.
The browser remembers a manual choice for future visits. A valid quality
in a shared URL takes precedence for that visit. Replay settings are separate.

On a software adapter, Habitats starts Auto or Low without compiling the
optional lighting passes. Selecting Medium, High or Ultra prepares those
passes once while the room keeps running. The selector becomes available
again when preparation finishes. A recording that switches to a higher
screen budget prepares the passes before playback.

### On-foot camera

Select **B → Play & sound → Camera** to change the framing. Share a view
by copying its URL. The vertical field of view stays at 0.93 radians
(53.3°) on foot. A wider viewport reveals more of the street on both
sides. The table gives the projection of an upright character on level
ground at the camera's follow point, with a clear view.

| Camera | Boom | Eye height | Downward pitch | Right offset | Height of a 1.8 m character |
|---|---:|---:|---:|---:|---:|
| `camera=exploration` (default), standing or walking | 2.85 m | 1.79 m | 7.7° | 35 cm | 59.6% |
| Exploration, sustained run | 3.10 m | 1.83 m | 7.7° | 38 cm | 55.0% |
| `camera=combat` | 5.6 m | 2.26 m | 10.3° | 38 cm | 30.8% |
| `camera=overview` | 12.8 m | 4.35 m | 16.3° | centred | 13.5% |

The camera eases between presets. Exploration responds to the player's
speed in metres per second. Its boom stays at 2.85 m through a 2.5 m/s
walk, then eases to 3.10 m at full running speed (5 m/s). Follow
smoothing and movement anticipation leave the player about 10 cm ahead
of the follow point on a straight run away from the camera. In a 30 fps
run this puts a 1.8 m subject at 53.3% of screen height. Dragging
controls the orbit angle. Wheel zoom takes ownership of the radius until
a preset is selected again. Zooming inward allows deliberate close-ups
as near as 1.95 m in Exploration, with gradual depth of field below 2.78 m.
The ordinary walking and running camera keeps scenery in focus. The
shoulder camera leads movement by up to 28 cm and pulls in beside
standing walls. Reduced motion snaps to a stable preset radius and
removes the lead. The low, centred `camera=close` framing remains
available for terrain demos. Replays store the framing and zoom state
with the orbit and accept both eight-value and historical fifteen-value
camera samples.

### Light and movement at street level

In cinematic Habitats, Vesper skin and clothing receive a cooler sky and
less light from the ground. Four samples around the feet in the wide
shadow map pick up reflected sunlight from exposed pavement. The room
and canopy masks attenuate this outdoor contribution. Folds on the
game shirt follow its sewn pattern and arm motion. The fitting room
keeps its studio lights and fine mesh.

Coppercross streets use a common pattern for wear, roughness and water.
Rain gathers in low patches beside the kerb and drains at the grates.
In meadows the blades and the ground share a density pattern so gaps
reveal soil. Check both with the game clock held steady when comparing
changes to materials.

At [20:30 in the rain](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.20.-60&weather=rain&hour=20.5&quality=high)
look across the junction. Streetlamps and headlights scatter in the same
layer of air that softens the distant buildings. The cinematic pass
estimates transmission from each light to the closest point on the view
ray and back to the eye. Only a fraction of the light scattered there
reaches the eye. The wet asphalt keeps its dark patches between reflections.

On foot, nearby sidewalk residents can turn toward a passerby, nod or
check the road while waiting. Only the closest twelve retained residents
and the local player take part. These poses leave routes, collisions and
the network state unchanged. Reduced motion disables them.

Watch the hem and sleeves when the player comes to a stop. Hair and loose
cloth follow the pose with a short delay. While idle, the player shifts
weight, breathes and occasionally glances aside. Reduced motion quiets
these movements. The game still uses the same skeleton for foot placement.

### Sunlight and ground contact

Visit the Guild Hall in [Coppercross at 08:42](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.20.-60&weather=clear&season=summer&hour=8.7&quality=high).
Watch the near end of the rug as the doors swing open. The window bars,
moving doors and surviving masonry cast into the same directional shadow
map. The film passes sample that map along the view through the room and
across the sunlit floor. Scattering covers the occupied storey. The
extra floor reflection covers open ground-floor city rooms. Upper floors
use the visible surfaces for bounce and cottages keep their own daylight
probes. This avoids reflecting a floor across a partition or an open stair.

The shadows beneath furniture follow the surviving legs and supports.
Walk around a parked car on a slope to see the difference between the
shadow under the body and the contact at each tyre. Nearby people cast a
small shadow beneath each heel and toe that fades as the foot lifts.

Try the same street [in rain](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.20.-60&weather=rain).
Wet soles carry water indoors for a few steps. Moving tyres throw a low
spray and leave tracks that fade sooner than dry skids. On dry sand the
feet kick up dust. In the meadow each landing bends nearby blades. Close
walkers use the animated heel strike. First person and distant walkers
use distance travelled. These short-lived marks belong to the viewer.
The world still owns excavations and persistent ruts.

### Rendering options

[Inspect the meadow](http://localhost:5173/mobpit/webgpu/?world=habitats&zone=pit.2.-7&grass=lush&camera=close&profile=gpu&record=1)
or add the following query parameters to a WebGPU view. Use the same
rendering options on the offline viewer.

| Parameter | Behaviour |
|---|---|
| `quality=auto` | Live default. Starts at High on hardware or Low on software. Adjusts geometry, local lights, shadows and screen effects independently. A replay follows the captured budget decisions. Reference clips hold the starting tier. |
| `quality=low` | Up to 64 local lights. Wide 1024 shadow map, exposure and tone mapping. Skips bloom, contacts and secondary light transport. |
| `quality=medium` | Up to 192 lights. Wide 2048 shadow map, contacts, bloom, diffuse bounce and air sampled at one quarter of each scene dimension. |
| `quality=high` | Up to 512 lights. Adds detailed shadows, material reflections and lens effects with temporal sampling. Lighting samples at one third of each dimension. |
| `quality=ultra` | Up to 4096 lights. Longer reflection traces. Lighting samples at half of each dimension. |
| `denoise=on`, `off` or `raw` | Force filtered contact and reflection rays, skip them or show noisy rays. Live Habitats enables filtering on unconstrained hardware at High or Ultra screen quality. Replay follows recorded switches. Synthetic clips start with it off unless requested. |
| `quality=legacy` | Original photographic finish in the current build. Geometry and local lighting still use the new implementation. Use an actual earlier build for a performance baseline. |
| `temporal=off` | 4× spatial MSAA. Default for software, Low or legacy starts, Grid and the airfield. |
| `temporal=native` | Jittered temporal antialiasing at the budgeted output resolution. Default for live Habitats on hardware at Auto, Medium, High and Ultra. |
| `temporal=upscale` | Jittered scene at 75% on each axis, resolved to the full budgeted output. |
| `inspect=motion` | Motion vectors. Selects native temporal sampling if disabled. |
| `inspect=depth`, `normals`, `indirect`, `reflection`, `air`, `probes`, `obscurance`, `bloom`, `exposure`, `radiance` | Isolate one photographic stage in Habitats. `inspect=final` restores the photograph. |
| `indirect=0`, `reflections=0`, `volumetrics=0` | Disable individual contributions to the final frame. |
| `profile=gpu` | Opt into the live pass and allocation inspector. The offline viewer profiles by default. `profile=off` disables it. |
| `record=1` | Start a view recording on live mount. Use **Export view** to download the accumulated frames. |

A fixed tier still respects the backing pixel ceiling. The live
[frame pacer](../../../../js/src/game/frame-pacing.ts) handles queue depth
and resolution. The optional Rust controller consumes its completions
and CPU times, plus timestamp results when profiling. It responds to
sustained pressure and takes longer to raise detail again. It skips light
limits large enough to hold every light seen during that window. For
example, crossing a field with five torches will leave the light budget
available for a nearby town. Browser queue delay includes scheduling.
Local lights are applied during the scene draw. The cluster pass only prepares
their lists. If dense draws dominate slow frames, Auto can reduce the light
budget before sacrificing shadow detail. Without timestamps it tries reducing
screen effects first and then checks whether the scene is still overloaded.
Fixed tiers never use this controller.

Tiered Habitats on hardware combines scene-linear HDR, then applies a
filmic curve, sRGB conversion and a subtle colour grade at display time.
Grass, characters and sky preserve their linear lighting. Procedural
materials authored in display colours decode their palette at the
material boundary. The radiance inspector shows the input to development.
The lighting passes use alpha for strand coverage and material properties.
Development writes an opaque frame so a saved replay shows the same hair
and fine detail as the WebGPU canvas.
Sky access at the camera drives gradual eye adaptation under cover. A
camera cut resets the exposure and reduced motion uses fixed gain.

Roughness and metalness guide both the reflection filter and the mix with
probe and sky light. Polished surfaces reflect on dry days. Shelter
limits additional wetness. Reflection inspection shows the contribution
at four times brightness. When filtered rays are active, the lighting pass
uses the denoised hits instead of tracing a second set.

Sampling is selected when the device opens. Live recordings store the
resolved mode and replays honour it. At High and Ultra, the temporal
resolve leaves a clean history and uses the retired colour target for a
depth-aware lens pass. The shutter covers up to 5 ms of motion, bounded
to six pixels at 1080p. Deliberate close zoom, companion portraits and
two-subject greetings bring the background out of focus. A dialogue host
can call `window.mobpit.setConversationFocus(entityKey)` to follow the
speaker's face and call it without an argument to release focus. The cue
travels with the pose in a recording. A wall shortening
the boom alone never triggers this. First person, reduced motion and
diagnostic views bypass the lens. The airfield retains its own shutter.

On software adapters, the final pass gathers exposure and glow directly
from the resolved image. It skips the intermediate brightness and bloom
textures. A compact view at Low also skips compiling the extra lighting
shaders unless an inspection needs them. An adapter that rejects those
shaders keeps the Low photographic pipeline and reports the fallback. The viewer
exposes motion and stage settings independently of gameplay controls.

## Record a view

1. Start the game with `record=1`. Wait for a playable frame, move or
   cross a room boundary, then choose **Export view**.
2. Open **View recordings** in a fresh tab or browser profile. Use
   **Open recording** to load the downloaded `.view.json` file from disk.
3. Use **Step** or **Play**. Files replay the sequence of presentation
   calls in order with the captured frame deltas, even on a slower device.
   **As captured** follows recorded settings. Selecting a fixed tier
   overrides quality changes while retaining camera motion and pixel limits.

The [recording format](../../client/src/mobpit/render-recording.ts) stores
renderer calls, content versions, camera and lens state at pose and draw
time, display sizes, predicted poses, edits and compact shader selection.
It tracks when the wardrobe and close companion meshes became available.

- The viewer decodes accepted terrain grids before playback, then supplies
  each one at the same point as the original worker delivery. This keeps
  preparation off a crossing frame if the worker finished in time.
- Authoritative soil and pool updates are separate from mesh changes.
  A slam can use the new ground height before the mesh arrives. A moving
  pool updates its existing room without changing which survey expires
  next. Restarting clears the recorded samples. Older files without pool
  data use the original water level. Files without separate soil reports
  use the mesh update for both geometry and soil.

The viewer accepts only known method signatures. A device remount starts a new take.
The limits are 3,600 frames and 64 MiB. Export does not contact a server.
Treat files as private game data. They can contain actor identifiers,
appearance, positions and authored materials. No login credentials or
network tickets are needed for playback.

Use a matching content and renderer build. The viewer replays the
captured CSS dimensions and display density, including size changes. It
limits replay to 4,096 pixels per side and 8,294,400 pixels in total.
The original view's smaller frame budgets still apply. A software adapter
uses the compact shaders even when playing a hardware recording.
Streaming completion, hardware, shader precision, changes to generated
terrain and a different wardrobe can still change the image. The reference clips control those
sources of variation where possible.

## Compare builds

Run these commands from `examples/game/client`. Use hardware WebGPU for
timings. For an existing earlier build, point `MOBPIT_BASE_RENDERER` at
the directory containing its `mobpit_renderer.js` and matching
`mobpit_renderer_bg.wasm`. For example, build the renderer in an adjacent
checkout with its own lockfile and toolchain. Both builds share the same
client and art assets. Keep optimization settings equal.

```sh
npm run perf:replay -- forest
MOBPIT_BASE_RENDERER=/path/to/earlier/mobpit-renderer \
MOBPIT_RENDER_QUERY='quality=high&temporal=off' \
MOBPIT_RENDER_REPORT="$PWD/../../../target/review/paired" \
npm run perf:replay
```

To inspect motion, pass `MOBPIT_RENDER_SEQUENCE` instead of
`MOBPIT_RENDER_REPORT`. This exports every frame in the measurement window
as a PNG, with no HUD, scaling or compression loss. It also writes a JSON
file with the frame range, input digest, Chromium version, renderer
settings and module hashes. Both renderers
receive every pose, including the setup frames, and their cameras are
checked at each exported frame. Omit the baseline to capture one build.
The readbacks deliberately pause playback, so this mode turns off the
profiler and produces no timing report.

```sh
export_dir="$PWD/../../../target/review/motion"
MOBPIT_BASE_RENDERER=/path/to/earlier/mobpit-renderer \
MOBPIT_RENDER_QUERY='quality=high&temporal=off' \
MOBPIT_RENDER_SEQUENCE="$export_dir" npm run perf:replay -- market
```

A reference scene produces frames 0061–0240 at a simulated 60 Hz.
Allow about 600 MiB per pair of 720p sequences. With FFmpeg installed,
make a silent side-by-side clip from those frames. The earlier build is
on the left.

```sh
ffmpeg -framerate 60 -start_number 61 -i "$export_dir/market-before-%04d.png" \
  -framerate 60 -start_number 61 -i "$export_dir/market-after-%04d.png" \
  -filter_complex hstack -c:v libx264 -crf 16 -pix_fmt yuv420p \
  "$export_dir/market.mp4"
```

To isolate a slowdown from a live game, pass an exported view instead
of scene names. Both builds must support camera and display restoration.
This example compares two sampling modes on one build through frame 751.

```sh
MOBPIT_RENDER_TAKE=/path/to/mobpit.view.json MOBPIT_RENDER_END=751 \
MOBPIT_BASE_RENDERER=public/mobpit-renderer \
MOBPIT_BASE_QUERY='quality=high&temporal=off' \
MOBPIT_RENDER_QUERY='quality=high&temporal=upscale' \
MOBPIT_RENDER_REPORT=/tmp/mobpit-correction npm run perf:replay
```

Omit `MOBPIT_RENDER_END` to run to the last frame. The selected prefix
must have at least 16 frames. The player reconstructs state from the
beginning, scoring up to 180 frames in whole blocks of 15 at the end.
For shorter recordings it reserves about a quarter for setup when possible.
The player waits for the next recorded pose interval, skipping idle time
beyond one second per gap. The original pose intervals, resizes and
animation deltas (capped at 50 ms by the game) still reach Rust. The report marks the
midpoint and last frame without assuming when the camera moved. It includes
the input checksum and rendered images. Keep those images private if they
show sensitive play. Only the local player needs the source recording.

With a baseline and output directory, open `index.html` in that directory.
Drag the divider to compare pixels, switch between motion and the last
frame, and inspect each run's JSON or PNG. **Difference ×4** amplifies
changes between the two displayed frames. The statistics below the image
compare every pixel of the retained PNGs at their original size. Mean,
95th percentile and peak use absolute sRGB channel changes out of 255.
The pixel count uses the largest change among the three channels at each
pixel. Large differences can be intentional. Check the pictures to judge
whether a change helped.

Choose GPU passes or CPU submission, then drag across the timing chart
or use the arrow keys to read the matched samples. **Zoom to p95**
clips the plot to the slower 95th percentile and reports the number of
points above it. The underlying samples stay unchanged. The scene table
pools the original frame samples for median and p95 across all rounds.
Paired changes use the median of the matching block differences before
rounding. Select a round above the image to see just that pair's pictures,
counters, startup times and trace.

The report works from disk. Bookmark the page to return to the selected
scene, round, picture, timing metric and sample. The chart can point to
any measured frame. The pictures remain at the two recorded checkpoints.
If you share a report directory, the part of the URL starting with
`#scene=` also works on the other copy. Paths under the workspace
target directory stay out of version control.

- Omit scene names to run all nine. Each clip uses 240 submitted frames
  at 1280×720 with a fixed 60 Hz simulation delta. Frames 1–60 warm up the
  scene. **Sweep** covers frames 61–210. **Settle** covers frames 211–240.
  Frame 211 sets the final camera target. The camera can continue moving
  towards it, especially during the flight. Animation and weather continue.
- The default comparison verifies matching serialized inputs, checks the
  accepted lens controls at each block boundary and alternates
  two independent devices in 15-frame blocks, reversing order each time.
  The player drains queries and the queue between blocks. Motion PNGs are
  read after both devices finish a block. Interval statistics omit block
  boundaries. The benchmark requires all 180 scored GPU samples when
  timestamps are supported.
- Supply each query option once. The runner rejects duplicate keys so the
  JSON settings agree with what the viewer read. Terminal and file reports
  check paired inputs, build identities and measurement conditions.
- `MOBPIT_RENDERER` supplies a candidate outside the public folder.
  Film, motion, local light and visibility fixtures also use this
  override. Character models still come from the public folder.
  `MOBPIT_BASE_QUERY` can set the baseline's options separately. If you set
  `profile=off`, use it for both. The runner snapshots both Wasm files and
  their JavaScript bindings at launch and records their checksums. Paired
  builds must agree on timestamp support, device and output dimensions.
  `MOBPIT_BASE_LABEL` and `MOBPIT_RENDER_LABEL` name the builds in the report.
  `MOBPIT_RENDER_ROUNDS=3` repeats the pairs and changes starting order.
  An input checksum prevents pooling clips with different presentation
  commands. `MOBPIT_RENDER_INTERLEAVE=0` runs whole clips in sequence.
- Use `MOBPIT_RENDER_QUERY='quality=high&profile=off'` for a separate
  pass without WebGPU instrumentation. Both views use the live queue
  gate at the recorded resolution. The chart offers CPU submission and
  queue delay. The latter reuses each draw's existing completion callback.
  It includes browser scheduling and earlier work. Frame intervals are
  also limited by the display and the 60 Hz playback clock.
- The JSON includes p50, p95 and p99 in order, frame timings, block
  medians, the last GPU pass sample, the Chromium version, a Wasm checksum
  and the resource counters. **Wins** counts the 15-frame groups where the
  candidate had a lower median for the selected measurement. Ties count for neither build.
- Startup timings begin at renderer mount, after module loading and static
  input preparation. First submission includes the wardrobe where present.
  Benchmarks begin model preparation after mount. Normal playback
  [starts both together](render-measurements.md#time-to-the-first-frame)
  and waits for the recorded frame before installing the models.
  Shader call time covers synchronous creation calls over the entire clip.
  A driver cache hit can change these timings between runs.
  CPU duration covers the instrumented renderer calls for each frame,
  excluding viewer UI and query resolution. GPU pass
  duration is the union of measured pass intervals. It excludes gaps,
  presentation and most copies. Per-pass shares estimate overlap.
  The live game never waits for timestamp slots. Only this offline
  benchmark waits to avoid losing the costliest frames.
- Check the [SDK measurement definitions](../../../../js/README.md#profiling-webgpu-frames)
  before interpreting memory, uploads or triangles. The peak can include
  the staging buffer for a mid-run screenshot (3.52 MiB at 1280×720).
  Direct and indirect
  counts are separate. The latter use the GPU's actual argument buffers
  after instance culling. The combined total is unavailable when any
  indirect arguments could not be read. Compare multiple runs on an idle
  adapter before drawing conclusions about frame rate.

## Inspect and verify

In **View recordings**, switch between **GPU passes** and **Counters**
while playing or paused. Scroll through the full pass list to find smaller
contributions. Counters show the selected tiers, motion history,
transient image usage, active lights and visible geometry for the
current scene. Opening the panel computes cluster occupancy on the CPU.
Keep it closed while measuring submission time.

In a profiled live game call `window.mobpit.graphics()` and
`window.mobpit.recording()`. The viewer exposes `window.replay.graphics()`.
Both views expose the following Rust counters.

| Array | Entries in order |
|---|---|
| `film` | Geometry, light, shadow and screen tiers (0–3), logical scratch images, physical slots, scratch bytes, stages, probe sources, illuminated probes, rebuilt cells, uploads, inspection index, effect bits (bounce 1, reflections 2, scattering 4), optional shader fallback, blocked emitter-to-probe paths, newly tested paths, original finish flag |
| `temporal` | Mode, scene width and height, output width and height, samples, resets, moving instances, matched poses, deformed instances, invalidated regions, GPU motion commands, mirrored geometry bytes, instances using a custom displacement shader |
| `visibility` | [Meshlets, page uploads, compacted patches and trees, queued rooms](../../../../distributed_game_three/visibility.md) |
| `lights` | [Source count, selection, occupied clusters, overflow and storage](../../../../distributed_game_three/lighting.md) |

The headless suites build the game and start their own temporary rooms.
In addition to [Rust and Node](../../README.md#run), these tests need
`worker-build` 0.8.7 and the pinned celld from `scripts/celld.sh install`.
After the viewer or game has installed client dependencies, install Chromium
with `(cd examples/game/client && npx playwright install chromium)`.
Run the checks on a WebGPU machine.

```sh
export MOBPIT_WEBGPU_REQUIRED=1 MOBPIT_WEBGPU_SWIFTSHADER=0
examples/game/run.sh test-streaming
examples/game/run.sh test-render
cd examples/game/client
MOBPIT_RENDER_REPORT=/tmp/mobpit-sampling npm run perf:temporal -- --reference
npm run perf:metal
```

Open `/tmp/mobpit-sampling/temporal.html` for synchronized MSAA, native and
upscaled captures. Pick a point in any photograph or use the arrow keys to
compare the same patch of grass or garment across modes. Follow the 75 cm
position correction frame by frame. The numbers measure detail, change and
residual colour under a controlled view. The optional `--reference` also
renders the same camera with 4× MSAA at twice the width and height.
It compares each still and pan frame to that image reduced to the test
size with a box filter. A closer match can help distinguish fine detail
from extra noise or excessive sharpening. Scene sampling and lighting may
also change at a higher resolution. GPU readback serializes these tests,
so use the matched replay for timing.

Setting `MOBPIT_RENDER_REPORT` to an absolute path on `examples/game/run.sh test-render` also saves the
synthetic meadow session as `meadow.view.json` alongside its screenshots.
On hardware, the test collects at least 240 frames for the full comparison window.

For a new game start with the [Rust core](../../../../distributed_game_render/)
and the [three-rs integration guide](../../../../distributed_game_three/frame.md).
