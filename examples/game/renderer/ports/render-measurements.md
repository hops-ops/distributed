# Measuring the rendering pipeline

Use the [replay guide](render-pipeline.md) to repeat these measurements.
The comparison runs from the game's presentation boundary. Both builds
receive the same local predictions, remote poses, game edits, weather,
camera, frame deltas and content. The renderer can make different choices
about visibility, light selection and shading. Unless marked as software checks, the measurements are local
observations on one Apple GPU using headless Chromium
149.0.7827.55 with WebGPU (`apple / metal-3`).
Concurrent work on the host affected scheduling, especially the tails.

## Matched builds

The baseline is the renderer from `52370720e` on main. Build both with
`wasm-pack` 0.15.0 in release mode with Binaryen enabled. A clean copy
of the baseline can be prepared separately without switching branches.

```sh
base="$PWD/target/review/base"
mkdir -p "$base"
git archive 52370720e | tar -x -C "$base"
(cd "$base/examples/game/renderer" && wasm-pack build --release --target web \
  --out-dir "$base/pkg" --out-name mobpit_renderer)
```

After building the current game, run the following from the same shell.

```sh
cd examples/game/client
export MOBPIT_BASE_RENDERER="$base/pkg" MOBPIT_BASE_LABEL='Main · 52370720e'
export MOBPIT_RENDER_LABEL='High · 4× MSAA' MOBPIT_RENDER_ROUNDS=3
MOBPIT_RENDER_QUERY='quality=high&temporal=off' \
  MOBPIT_RENDER_REPORT="$base/timed" npm run perf:replay
MOBPIT_RENDER_QUERY='quality=high&temporal=off&profile=off' \
  MOBPIT_RENDER_REPORT="$base/paced" npm run perf:replay
```

Each pair uses independent devices, a 1280×720 output, 4× MSAA and a fixed
60 Hz simulation step. The earlier build uses its original rendering
settings. The candidate uses fixed High to keep adaptation from changing
the experiment. Each device plays 60 setup frames, a 150-frame sweep and 30 frames
with the camera target fixed. The camera can keep settling. Only the
final 180 count. Order alternates every
15 frames. The test verifies matching inputs and lens settings, drains
work between blocks, and saves full-resolution images during the action
and at the end.

The first run measures the **union of GPU pass intervals**. Overlapping
passes count once. It omits gaps, most copies and presentation. The second
run disables instrumentation and uses the live queue gate. CPU time spans
the calls into the renderer. Queue time includes earlier work, completion
callbacks and browser scheduling. A 60 Hz clock, driver caches and other
apps affect both runs. None of these measurements gives a maximum FPS.

The measured module grew from 13,736,435 to 14,100,557 bytes (+2.7%).
With `gzip -9n` the same files took 5,722,931 and 5,862,486 bytes (+2.4%).
These sizes cover Wasm alone. The JavaScript glue, materials and wardrobe
are separate downloads. We compared 39 files shared between the
standalone production build and the authenticated SvelteKit build,
including these assets. All 112,157,009 bytes matched. This counts both
the compressed wardrobe and the models for an uncompressed fallback.
A normal visit needs only one version.
The Wasm SHA-256 digests start with `2f91d983302f` for the baseline and
`f9159d69963d` for the candidate at `1aee5de2d`. The JSON includes the
full hashes.

## Time to the first frame

We measured startup separately on the earlier `e3023cae8` build.
One first visit to the profiled market clip took 29.42 s from opening
the adapter to submitting a frame. Only 2.27 s was spent in mount.
The next two runs took 4.32 and 4.18 s overall. These observations
do not identify the cause of the outlier.

To examine the cost of waiting for character models, we opened the first
Coppercross frame with profiling off and prepared the same 19,710,360-byte
wardrobe three ways. Each ran once to prime the browser. We then used all
six orders of the three variants, opening a fresh page for each trial
on the local server. Timings below are medians in milliseconds from the
start of mount, after loading the Wasm module. Completion uses the WebGPU
queue callback. It excludes display presentation.

| Wardrobe preparation | Mount returned | Models ready | First submission | First completion |
|---|---:|---:|---:|---:|
| After mount | 2,116 | 3,172 | 4,666 | 4,768 |
| During mount, on the page | 2,149 | 1,240 | 3,640 | 3,752 |
| During mount, worker expansion | 2,281 | 726 | 3,892 | 4,036 |

The replay viewer starts fetching and importing models on the page as
the device opens. This saved a median 1,057 ms to first submission in
the paired trials, with a saving in all six rounds. No channel differed
by more than one level in any retained frame. The viewer still installs
the models at the recorded frame and skips the download altogether for
clips without a wardrobe. Benchmarks keep the serial order for a separate
mount measurement. The live game already uses worker preparation with
an on-page fallback.

### Software WebGPU

We also forced Chromium to use SwiftShader in separate cold processes.
We requested a single 256×144 meadow frame with a compact shader set,
lush grass, a close camera and no characters. Both release builds drew
121,492 grass triangles and produced a nonuniform readback. Auto chose
Low in every group and omitted the optional transport shaders.

On this busy machine the main build took 1,421 s from mount to the
first queue completion. The candidate took 1,204 s. These were single
runs with different scheduling and background load. The main process
also ran at a lower CPU priority. Both delays were prohibitive.
This is a fallback correctness check only. All comparative timing tables
use hardware WebGPU.

## Replaying a live frame

The [round-trip test](../../client/tests/mobpit-replay-browser.mjs)
recorded 292 presentations in the live meadow on the optimized release.
It included 25 prepared terrain grids, the companion mask before and after
the detailed dog mesh arrived, and a resize from 1024×640 to 919×561.
The 1,333,898-byte recording was loaded in a new browser context at
double the original device pixel ratio. The test stepped through two
frames, released and restored its GPU resources, then finished playback.

Both retained frames were 919×561. Across the 515,559 pixels, the mean
absolute RGB difference was 0.0066 on a 0–255 scale. The 95th percentile
of channel errors was zero. All three channels matched at 508,666 pixels.
Fifteen pixels had a channel error above eight. The largest error was 29.
These counts compare the final
render targets, excluding browser scaling, the HUD and compression.
They describe a single capture. The command stream can be repeated
exactly, while asynchronous detail selection and device precision can
still affect individual pixels.

Replaying this capture in **fixed High** with two sampling modes took
112 warm-up frames and 12 paired blocks of 15 timed frames per mode.
Both modes returned all 180 timestamp samples. Both presented at
919×561 after the resize.

| Mode | Final scene | GPU p50 | GPU p95 | CPU p50 | Mean draws | Peak allocations |
|---|---|---:|---:|---:|---:|---:|
| 4× MSAA | 919×561 | 12.45 ms | 91.00 ms | 10.80 ms | 216 | 338.2 MiB |
| Temporal upscale | 690×421 | 9.98 ms | 85.23 ms | 11.00 ms | 236 | 298.3 MiB |

Upscaling had a lower GPU median in 8 of 12 blocks. The median
paired change was −2.08 ms. The extra draws include motion vectors.
CPU time includes profiling here. This short run compares sampling
modes within one build. Fine blades and distant leaves looked softer
in the upscaled capture.

### Queue pressure and handoffs

The [doorway test](../../client/tests/mobpit-arrival-browser.mjs)
on `1aee5de2d` crossed between two rooms twelve times. It delayed
player admission on crossing seven by 500 ms. Each crossing recorded
a median separation between predicted and authoritative positions
during movement. Those medians ranged from 12.5 to 47.8 cm with a
median of 18.1 cm. The delayed crossing had the largest median.
Seven crossings had a median of two unacknowledged inputs and the
delayed one had five. The idle queue held four inputs at startup,
then 3, 2, 2, 2, 3 and 3 after each round trip.

A separate arrival test measured 1,608 ms to the first playable frame
on entry and 185 ms after a handoff. Timing starts at the arrival
request and includes local server scheduling. The first playable frame
requires authority, input controls, player state and the scene to be
ready together. These observations describe one run.

During a separate 1280×720 session with temporal upscaling, we delayed
the renderer’s completion callbacks by 94 ms. This simulates delayed
notifications. It does not add GPU work. A held movement key moved
the player 0.70 metres. The client dropped the pixel ceiling from
1,474,560 to 1,036,800 and disabled the detail shadow on frame 309.
The screen tier went from High to Medium on frame 333 and Low on
frame 357. Geometry, light and shadow budget indices stayed at High.
The final grass count was 1,863,048 triangles.

A fresh browser at 1100×705 with device pixel ratio 1.25 replayed all
358 frames offline. The final film and temporal statistics matched
exactly, including the 960×540 scene, 1280×720 output and 19 tracked
poses. The earlier pixel ceiling of 2,304,000 also appears at the start of
the recording. This check compares control decisions and dimensions.
The retained-image check above measures pixels.

A separate unprofiled visit to the standalone WebGPU game opened
Wildflower Meadow (pit.2.-7) at 1280×720 with lush grass and the close
camera. The renderer drew 1,931,252 grass triangles both at first play and
after 100 animation callbacks. Auto started at High in all four
groups. It reduced screen effects to Medium and left geometry, lighting
and shadows at High. Both samples used the same output dimensions.

Two more checks exercised the live game independently of this recording.

- A signed-in player on the production SvelteKit host created a character,
  then opened Habitats on a three-node celld fleet. The WebGPU renderer
  drew nine rooms with 860,240 grass triangles.
- In Coppercross a second player faced away from an occupied car. We
  inspected the two uploaded headlight records with visibility culling
  on, off and on again. The car stayed outside the camera frustum and
  both beams remained identical. After the driver exited, neither beam
  remained in the list.

## Sampling in motion

[The sampling test](../../client/tests/mobpit-temporal-quality.mjs)
freezes the meadow and records 32 frames after eight lead-in frames.
All three modes used High, a 600×400 output and the same grass budget
of 1,904,356 triangles. The upscaler shaded a 450×300 scene. During the
pan the camera turned by 0.00045 radians per frame. For the reference,
`npm run perf:temporal -- --reference` renders the same poses with 4× MSAA
at 1200×800. Each 2×2 group gives one luma value at output resolution.
Error is the mean absolute luma difference from that image. The reference
also renders screen effects at the higher resolution.

| Sampling | Still change | Still contrast | Contrast after averaging | Still error | Pan change | Pan contrast | Pan error |
|---|---:|---:|---:|---:|---:|---:|---:|
| 4× MSAA | 0.056 | 18.630 | 18.588 | 10.161 | 8.667 | 18.754 | 10.234 |
| Native temporal AA | 1.253 | 14.779 | 14.458 | 7.875 | 3.336 | 11.169 | 9.437 |
| Temporal upscale | 0.678 | 11.002 | 10.747 | 9.343 | 2.043 | 7.874 | 11.191 |

Change is the mean absolute luma difference between consecutive images.
Contrast uses the absolute differences between adjacent pixels on both
axes. Averaging the still images before measuring contrast suppresses
detail from changing noise. All values are on a 0–255 scale. A softer
image also changes less during a pan. In this view, native temporal AA
came closest to the reference in both tests. The upscaler changed least
on the pan and deviated most from the reference. MSAA remains the
default for its detail and stability with a fixed camera.

A second test held the camera fixed and moved the player sideways by
75 cm. It repeated the correction with a different **previous** garment
colour. The corrected pose and outfit were identical in both runs.
The table shows mean absolute RGB differences on newly exposed ground,
using only pixels where the earlier colours differed by at least 15
levels per channel on average.

| Sampling | Pixels with a strong colour change | Before | Frame 1 | Frame 4 | Frame 8 |
|---|---:|---:|---:|---:|---:|
| Native temporal AA | 4,022 | 73.683 | 0.361 | 0.201 | 0.146 |
| Temporal upscale | 3,975 | 73.632 | 0.668 | 0.410 | 0.352 |

The result isolates the effect of old clothing colour. It does not
measure every kind of ghosting. Both tests serialize the GPU to read
pixels, so they cannot establish throughput.

### Reconstructing moving detail

We compared the earlier resolve at `cf1174985` to `354bb13fa`. Both use
the same nine colour samples for the neighbourhood bounds. The new
native filter also reconstructs the current colour from those samples
using their jittered positions. The upscaler narrows its filter and
takes more of the current frame when the depth test supports the
reprojection during motion.

We ran a separate set of 32-frame pans. Each started with eight lead-in
frames at 600×400 output. We compared against 1200×800 4× MSAA with
the same camera. In this experiment the 2×2 luma average was rounded
to the nearest level and six pixels were omitted at every edge. The
sampling test above truncates to an integer and keeps a larger interior.
Different resolutions can change effects and geometry selection too.

| View | Mode | Still | 0.00045 rad/frame | 0.002 rad/frame | 0.009 rad/frame |
|---|---|---:|---:|---:|---:|
| Meadow | Native | 8.06 → 7.90 | 9.77 → 9.47 | 10.77 → 10.39 | 11.77 → 11.33 |
| Meadow | Upscale | 9.38 → 9.38 | 12.34 → 11.23 | 13.91 → 11.83 | 14.76 → 12.71 |
| Market | Native | 1.67 → 1.64 | 2.11 → 2.01 | 2.32 → 2.18 | 2.69 → 2.52 |
| Market | Upscale | 2.29 → 2.29 | 3.06 → 2.81 | 3.74 → 2.73 | 4.24 → 3.12 |
| Old Wood | Native | 6.21 → 6.05 | 5.98 → 5.88 | 6.17 → 6.00 | 6.45 → 6.26 |
| Old Wood | Upscale | 6.79 → 6.79 | 7.18 → 7.02 | 8.02 → 7.18 | 8.41 → 7.32 |

Mean absolute luma error fell in all 18 moving pairs, by 1.6–6.2%
for native and 2.3–27.0% for upscaling. Contrast and the change
between successive frames both increased in every moving pair.
Comparing each frame's change to the reference's change gave a
smaller error in 12 of 18 pairs. The additional detail also makes
some motion less stable. At the fastest pan, MSAA still matched the
meadow reference more closely than either temporal mode.

For the same two revisions we profiled 1280×720 playback separately.
Each row pools two runs of 180 scored frames per build. Each run
alternated the builds every 15 frames. The last two columns compare
the 24 matched block medians. The draw and triangle counts matched in
all six comparisons.

| View | Sampling | Earlier GPU p50 | Revised GPU p50 | Paired change | Faster blocks |
|---|---|---:|---:|---:|---:|
| Coppercross | Native | 14.81 ms | 15.00 ms | −0.29 ms | 14/24 |
| Meadow | Native | 6.56 ms | 6.33 ms | −0.20 ms | 14/24 |
| Old Wood | Native | 8.84 ms | 8.57 ms | −0.09 ms | 14/24 |
| Coppercross | Upscale | 8.23 ms | 8.16 ms | −0.15 ms | 16/24 |
| Meadow | Upscale | 7.30 ms | 7.34 ms | −0.57 ms | 15/24 |
| Old Wood | Upscale | 7.56 ms | 7.35 ms | −0.23 ms | 16/24 |

The largest change between pooled medians was 0.27 ms. The relative
order in the two columns changes with the scene and the sampling mode.
Whole-frame measurements include other passes and host contention.
The clearest reason to use the revised filter is its detail in motion.

## Isolating a change

These experiments helped choose implementations during development.
Each compares **one change** on an intermediate build. They use release
Wasm without the final Binaryen pass unless specified. Their timings
cannot be added to predict a frame time.

### Light selection in rain

A 24-lens GPU assignment sweep found all 6,120 expected light contacts.
In 12 rainy Coppercross views with the budget lifted, up to 2,683 sources
were active. The largest surface and air lists held 241 and 400 entries.
Neither exceeded 512. Displayed samples differed from exhaustive lighting
by at most one channel level, or three with overflow forced.

Long lists spend time fetching sources far from a fragment. We tried using
spare space at the end of a list for four shorter lists by depth. A 720p
shader comparison with 512 lamps alternated order across 120 market poses.
Pass time improved in 79 pairs, with a median paired reduction of 0.75 ms
(6.8%). The 90th percentile went from 31.7 to 59.3 ms. Unchanged shadow
passes also spiked, so the result supports a median gain only.
[Overflow and packing rules](../../../../distributed_game_three/lighting.md)
retain the original broad list for dense cells.

A second experiment tightened the spotlight bounds and marked one-sided
windows that could skip direct lighting for an entire cell. Wet pavement
and fog still use the full window contribution. A sweep of 160 lenses
retained all 18,346 expected direct contacts and 22,271 wet or fog
contacts while rejecting 990 back faces.

We swapped the assignment and shading code together on the optimized
`a1d37ada7` build, with 512 lamps at 720p and 4× MSAA. We repeated a
240-pose rainy orbit twice, alternating order within each run. The median
cost of assigning lights rose from 0.162 to 0.197 ms. The main scene fell
from 9.08 to 8.45 ms. Across all timed passes, GPU time improved in 310
of 480 pairs with a median paired saving of 0.59 ms (5.9%). The median
went from 11.93 to 11.45 ms and p90 from 20.00 to 19.11 ms. All six
sampled images matched byte for byte, including repeat draws.

In a separate CPU experiment, 5,082 street lamps from 25 Coppercross
rooms went through the [light selector](../../../../distributed_game_render/src/cluster.rs).
Computing exact tile intervals after budget selection reduced work
without changing the uploads. We compared `745b9ba10` with `2d32bada4`
in Node 26.15.1 using Wasm built at optimization level 3. The input
omitted lamp half-height, so both builds used the larger of half-width
and 12 cm. An orbit at 9.5 m and vertical field of view 0.93 radians
put an average of 1,698 lamps in view before selection.

| Lamp limit | Original CPU time | New CPU time | Median paired saving |
|---:|---:|---:|---:|
| 64 | 266 μs | 109 μs | 59% |
| 192 | 274 μs | 124 μs | 55% |
| 512 | 296 μs | 152 μs | 48% |
| 4,096 | 273 μs | 226 μs | 19% |

The medians include lamp conversion, selection, projection and packing
over 13 paired rounds of 65 views. Thread CPU time excludes scheduling
and GPU submission. The packed bytes and rejection counts matched
on 151 poses at each limit. A further 5,000 randomized native trials
matched across modes, source order, lens and budget changes.

### Coppercross streets and walls

The [city visibility rules](../../../../distributed_game_three/visibility.md#city-walls-and-covered-ground)
let 72.8% of the submitted facade triangles in one rainy market view
and 99.4% in a view outside the Guild Hall use an opaque shader.
The shadow map kept the entire wall. In two 720p replay pairs with
world counters, all 24 blocks per scene submitted fewer world triangles
per frame. The median reductions were 10,640 in the market and 7,680
in combat. Both added a median five world draws and one pipeline.

Five High pairs per scene measured 900 frames per build with temporal
sampling off. Both scenes improved in 36 of 60 paired blocks. The
median paired changes in GPU pass time were −3.4% for market and −3.6%
for combat. Severe stalls affected the runs. Pooling the individual
frames yielded higher medians, from 21.9 to 24.0 ms and 17.8 to 19.8 ms.
The geometry reduction is reliable. A speedup remains unproven.

These isolated city trials preceded a correction to the reference
blast. Their combat fixture included a surface normal that selected a
flat impact. The final matched runs use the same volume as a live grenade.
The largest mean absolute RGB difference across moving and held images
was 0.000214 out of 255. The market changed by at most two channel
levels. At most two pixels per combat capture differed by more than five
levels, with a maximum of 18. In 42 additional views, whole shadow
spans, caster totals and light counts matched across wet streets, winter
with native temporal sampling and upscaling.

### Kestrel Sound

The western extension of the flight chart changed the terrain from
a square to 1,185 × 761 survey posts. We checked both coasts, the
strait and a moving approach. At 864×486 the [device regression](../../client/tests/mobpit-visibility-browser.mjs)
selected 778 of 5,101 terrain patches and 6,158 of 42,401 trees.
The [terrain occluders](../../../../distributed_game_three/visibility.md#opaque-instance-draws)
hid 242 trees after frustum selection. We compared this view with drawing
all patches and trees. In two runs, 0.00226% and 0.00369% of readback
bytes differed by more than eight levels. Just after a sharp turn the
figures were 0.00048% and 0.00054%. The order of depth ties can vary.

We then checked the GPU's selected positions across 824 matched
1280×720 views. We replayed 152 moving views and swept another 168
poses at each of four seeds (`0x0b1d5eed`, 0, 1 and 4,294,967,295).
Both devices ran the same Wasm. For a full-density reference we
replaced only the depth pass's terrain geometry, using the original
survey heights for every cell with at least one corner at or above
−4 m. This gives a 1,601,742-vertex reference draw. The two selectors
received the same matrices and tree ranges. We matched each tree by
the exact bits of its horizontal coordinates and checked that those
were unique within each draw.

The reduced surface kept all 3,735,392 reference selections and
547,305 more. It rejected 1,623,663 instances by depth. These counts
include repeated trees across frames. The near-ground guard bypassed
depth rejection in 53 views. These checks look for missing trees even
when the final picture would hide them. They cover sampled views and
seeds only.

The [cockpit tests](../../client/tests/mobpit-temporal-browser.mjs)
also exercise camera cuts, resize and the post-resolve shutter in all
three temporal modes. With a stationary aircraft and camera we changed
only the wing bend or wiper position. At 768×432, the motion inspector
marked 2,301 pixels for the wing and 477 for the wiper with native
temporal AA. With upscaling it marked 1,004 and 461. Each count fell to
zero once the part stopped. Tracking the airframe alone missed both
movements.

In a separate Habitats crossing, terrain selection retained 35 of
348 meshlets with 16 at full detail and stayed within a 112,640-byte
per-frame upload ceiling.

The tree test only needs four depth levels. Building these together
replaced nine dispatches with one at 512×288. All 48,960 cells matched
the earlier reduction. Across 768 isolated samples per variant, median
GPU time for this step fell from 29.58 to 4.58 **microseconds**. The
moving comparison also showed a lower median in all 16 paired rounds.
[Visibility tests](../../client/tests/mobpit-visibility-browser.mjs)
compare against a view with culling disabled to catch missing silhouettes.

### Old Wood

Keeping complete tree crowns together in the index buffer lets each
view select one span and each shadow map retain its own casters. In a
close view the previous clip lost a crown. Against the unrestricted
image, 4,888 pixels differed by more than eight levels in at least one
colour channel. With the new bounds, four pixels did. Across 24 views
at 1280×720 the worst case was 16 pixels out of 921,600.

Four High replay pairs measured 720 frames per build. Direct triangle
submissions averaged 1,965,069 before and 1,816,416 after. Indirect
counts stayed the same. Median shadow time fell from 3.10 to 2.41 ms
with 45 of 48 blocks faster. Total pass time went from 9.38 to 8.68 ms
with 39 blocks faster and the same 5.0 ms CPU median. Scene time alone
rose from 4.98 to 5.25 ms. The same change
reduced the meadow shadow time from 0.82 to 0.73 ms, but total pass
medians moved from 6.91 to 7.02 ms. Repeating the original meadow build
against itself produced a 10.7% gap in mean pass times on this machine.

### Bloom

Replaying the same frozen HDR scene and final development pass isolates
the highlight filter. Both variants draw 12 passes. Medium and High use
one encoder and smaller separable filters. The table measures the union
of those passes. Texture sizes count only the RGBA16F bloom pyramid.

| Output | Original bytes | Compact bytes | Original median | Compact median | Faster pairs |
|---|---:|---:|---:|---:|---:|
| 1280×720 | 6,753,280 | 3,701,312 | 0.118 ms | 0.089 ms | 127 / 144 |
| 1920×1080 | 15,193,920 | 8,315,792 | 0.131 ms | 0.089 ms | 116 / 120 |

The 1080p median in four-frame bursts went from 0.131 to 0.111 ms.
Displayed differences on these market samples reached 3 levels out of
255. At an incomplete filter footprint in the bottom-right corner of
1282×722, a synthetic 2×2 emitter gained 4.49% peak red. Ultra and legacy
use the original filter footprint.

### Lighting through walls

A separate Wasm microbenchmark in Node replayed 909 solid members and
306 nearby window sources from Coppercross with simplified power and sky
access. The field tested 4,333 segments and blocked 171. A fixed refresh
took a median 0.070 ms with only sky access and 0.225 ms with cached
obstruction tests. Scrolling cost 0.263 ms. Forcing a rebuild cost
1.806 ms. The [probe field](../../../../distributed_game_three/frame.md#lighting-across-a-handoff)
reuses tests while scrolling and invalidates them on geometry changes.

### A switched hearth

We held a 512×288 camera inside the cottage in `pit.20.-60` at 22:00
with the default seed and High settings. After 18 draws we extinguished
the brazier, waited 40 draws and relit it for another 30. The clock
stayed fixed. We checked the three [light arrays](../src/render/ruin.rs)
on their way to the GPU by summing the absolute values of the components
in each. The arrays include directional information. Their totals are
useful for checking updates but do not measure brightness.

| State | Daylight | Interior lamps | Light escaping through openings |
|---|---:|---:|---:|
| Lit | 693.73 | 539.11 | 24.41 |
| Extinguished | 693.73 | 366.23 | 14.16 |
| Relit | 693.73 | 539.11 | 24.41 |

The wall and rug lost the fire's glow while light from the glass
remained. The [room bake](../../../../distributed_game_world/src/masonry/daylight.rs)
can apply that change without rerunning the daylight survey.

### Character motion

Retaining compact vertex indices and morph data cut mirrored motion
geometry for a dressed Vesper rig from 6,300,192 to 4,466,280 bytes.
Two rigs went from 11,005,316 to 8,108,560 bytes. On the frozen morph
sequence all 34 native comparisons matched exactly. Of 17 upscaled
comparisons, one differed at eight pixels by one level out of 255.
This measures the motion geometry allocation only. Colour, depth, velocity
and the two history images have separate costs.
