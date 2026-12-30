# Measuring the rendering pipeline

Use the [replay guide](render-pipeline.md) to repeat these measurements.
The comparison runs from the game's presentation boundary. Both builds
receive the same local predictions, remote poses, game edits, weather,
camera, frame deltas and content. The renderer can make different choices
about visibility, light selection and shading. All measurements here are
local observations on one Apple GPU using headless Chromium
149.0.7827.55 with WebGPU (`apple / metal-3`).
Concurrent work on the host affected scheduling, especially the tails.

## Matched builds

The baseline is the renderer from `9a6d0024b` on main. Build both with
`wasm-pack` 0.15.0 in release mode with Binaryen enabled. A clean copy
of the baseline can be prepared separately without switching branches.

```sh
base="$PWD/target/review/base"
mkdir -p "$base"
git archive 9a6d0024b | tar -x -C "$base"
(cd "$base/examples/game/renderer" && wasm-pack build --release --target web \
  --out-dir "$base/pkg" --out-name mobpit_renderer)
```

After building the current game, run the following from the same shell.

```sh
cd examples/game/client
export MOBPIT_BASE_RENDERER="$base/pkg" MOBPIT_BASE_LABEL='Main · 9a6d0024b'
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

The measured module grew from 13,369,401 to 13,786,466 bytes (+3.1%).
With `gzip -9n` the same files took 5,602,114 and 5,769,102 bytes (+3.0%).
These sizes cover Wasm alone. The JavaScript glue, materials and wardrobe
are separate downloads. The two hosts produced identical renderer files.
The Wasm SHA-256 digests start with `ca50ecb26d70` for the baseline and
`210d34bc64ec` for the candidate at `e3023cae8`. The JSON includes the
full hashes.

## Time to the first frame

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

## Replaying a live frame

The [round-trip test](../../client/tests/mobpit-replay-browser.mjs)
recorded 281 presentations in the live meadow on the optimized release.
It included 25 prepared terrain grids, the companion mask before and after
the detailed dog mesh arrived, and a resize from 1024×640 to 919×561.
The 1,404,612-byte recording was loaded in a new browser context at
double the original device pixel ratio. The test stepped through two frames, released and restored its GPU
resources, then finished playback.

Both retained frames were 919×561. Across the 515,559 pixels, the mean
absolute RGB difference was 0.0069 on a 0–255 scale. The 95th percentile
of channel errors was zero. Thirteen pixels had a channel error above
eight. The largest error was 34. These counts compare the final
render targets, excluding browser scaling, the HUD and compression.
They describe a single capture. The command stream can be repeated
exactly, while asynchronous detail selection and device precision can
still affect individual pixels.

Replaying this capture in **fixed High** with two sampling modes took
101 warm-up frames and 12 paired blocks of 15 timed frames per mode.
Both modes returned all 180 timestamp samples. Both presented at
919×561 after the resize.

| Mode | Final scene | GPU p50 | GPU p95 | CPU p50 | Mean draws | Peak allocations |
|---|---|---:|---:|---:|---:|---:|
| 4× MSAA | 919×561 | 6.11 ms | 14.47 ms | 5.00 ms | 193 | 326.3 MiB |
| Temporal upscale | 690×421 | 5.92 ms | 12.98 ms | 5.00 ms | 213 | 295.8 MiB |

Upscaling had a lower GPU median in 11 of 12 blocks. The median
paired change was −0.88 ms. The extra draws include motion vectors.
CPU time includes profiling here. This short run compares sampling
modes within one build. Fine blades and distant leaves looked softer
in the upscaled capture.

### Queue pressure and handoffs

We tested the live controls separately on `cf1174985`. During a captured
1280×720 session with temporal upscaling, we delayed the renderer’s
completion callbacks by 94 ms. This simulates delayed notifications.
It does not add GPU work. A held movement key moved the player about
half a metre. The client dropped the pixel ceiling from 1,474,560 to
1,036,800, disabled the detail shadow and reduced the screen tier from
High to Medium to Low. Geometry, light and shadow budget indices stayed
at High. The final grass count was 1,921,688 triangles.

A fresh browser at 1100×705 with device pixel ratio 1.25 replayed all
1,556 frames offline. The final film and temporal statistics matched
exactly, including the 960×540 scene, 1280×720 output and 19 tracked
poses. The earlier pixel ceiling of 2,304,000 also appears at the start of
the recording. This check compares control decisions and dimensions.
The retained-image check above measures pixels.

Two more checks exercised the live game independently of this recording.

- A signed-in player on the production SvelteKit host created a character,
  then opened Habitats on a three-node celld fleet. The WebGPU renderer
  drew nine rooms with 881,168 grass triangles.
- In Coppercross a second player faced away from an occupied car. We
  inspected the two uploaded headlight records with visibility culling
  on, off and on again. The car stayed outside the camera frustum and
  both beams remained identical. After the driver exited, neither beam
  remained in the list.

## Sampling in motion

[The sampling test](../../client/tests/mobpit-temporal-quality.mjs)
freezes the meadow and records 32 frames after eight lead-in frames.
All three modes used High, a 600×400 output and the same grass budget
of 1,903,844 triangles. The upscaler shaded a 450×300 scene. During the
pan the camera turned by 0.00045 radians per frame.

| Sampling | Still change | Still contrast | Contrast after averaging | Pan change | Pan contrast |
|---|---:|---:|---:|---:|---:|
| 4× MSAA | 0.056 | 18.644 | 18.602 | 8.666 | 18.764 |
| Native temporal AA | 1.367 | 15.096 | 14.726 | 3.135 | 10.793 |
| Temporal upscale | 0.677 | 11.020 | 10.765 | 1.251 | 6.554 |

Change is the mean absolute luma difference between consecutive images.
Contrast uses the absolute differences between adjacent pixels on both
axes. Averaging the still images before measuring contrast suppresses
detail from changing noise. All values are on a 0–255 scale. A softer
image also changes less during a pan. MSAA remains the default for its
detail and stability with a fixed camera.

A second test held the camera fixed and moved the player sideways by
75 cm. It repeated the correction with a different **previous** garment
colour. The corrected pose and outfit were identical in both runs.
The table shows mean absolute RGB differences on newly exposed ground,
using only pixels where the earlier colours differed by at least 15
levels per channel on average.

| Sampling | Pixels with a strong colour change | Before | Frame 1 | Frame 4 | Frame 8 |
|---|---:|---:|---:|---:|---:|
| Native temporal AA | 3,981 | 74.004 | 0.281 | 0.153 | 0.112 |
| Temporal upscale | 3,975 | 73.630 | 0.668 | 0.407 | 0.352 |

The result isolates the effect of old clothing colour. It does not
measure every kind of ghosting. Both tests serialize the GPU to read
pixels, so they cannot establish throughput.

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

At a fixed 864×486 view, 776 of 2,624 terrain patches and 5,186 of 33,703
trees survived selection. Depth rejected 1,214 of the tree candidates.
Total submitted triangles, including the extra depth pass, fell from
740,308 to 260,888. In Habitats, a separate view selected 22 of 348
terrain meshlets, eight at full detail.

On the final release the [device regression](../../client/tests/mobpit-visibility-browser.mjs)
repeated the 864×486 view with the updated tree bounds. It drew 776
patches and 5,073 trees, with 1,327 trees hidden by the depth test.
The fraction of readback bytes that changed by more than eight levels
against the exhaustive draw was 0.00316% in the held view and 0.00036%
after a sharp turn. In a separate crossing, the terrain selected 35 of
348 meshlets with 16 at full detail and retained its 112,640-byte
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

### Character motion

Retaining compact vertex indices and morph data cut mirrored motion
geometry for a dressed Vesper rig from 6,300,192 to 4,466,280 bytes.
Two rigs went from 11,005,316 to 8,108,560 bytes. On the frozen morph
sequence all 34 native comparisons matched exactly. Of 17 upscaled
comparisons, one differed at eight pixels by one level out of 255.
This measures the motion geometry allocation only. Colour, depth, velocity
and the two history images have separate costs.
