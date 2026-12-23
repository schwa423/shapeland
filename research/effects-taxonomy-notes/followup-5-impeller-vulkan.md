# Effects taxonomy notes: follow-up 5, Impeller on Vulkan

Round 2 notes for [the charter](../effects-taxonomy.md), Assignment 5 of
[the gap pass](gap-pass.md): GPU time and energy of Impeller against
Skia on one Vulkan phone (5a), and jank from pipeline variants on
Android Vulkan (5c). The two talks (5b) were not done. Gathered
2026-12-22.

**How pages were read.** Everything cited was read raw: GitHub issue and
pull request pages (HTML, no account), pictures attached to issues
(looked at directly), one juejin.cn article (HTML), dashboard data as
JSON. Search-engine summaries were used only to find addresses.
`FLUTTER` is the checkout at 31362466 (2026-12-22). `F#N` =
github.com/flutter/flutter/issues/N (or /pull/N). Dates given for issues
are opening dates; the pages did not show the dates of comments.

**Dashboards.** flutter-flutter-perf.luci.app has no robots.txt (404).
Values are medians, computed for these notes, over all runs in the
stated window: master branch, profile mode, lab devices.

## Short answers

| Question | Answer |
|---|---|
| Same-phone energy, Impeller against Skia? | **Yes, one source.** Xiaomi 14: whole-phone current 4 to 8% higher with Impeller on Vulkan than with Skia **on GLES** (F#156681, 2024-10) |
| Same-phone GPU load? | **Yes, same reporter.** Redmi Note 14 Pro+: peak GPU clocks per second 2.8 times Flutter's Skia on GLES, in a scene of 100 small circles (F#164607, 2025-03) |
| Same, with Skia **on Vulkan** inside Flutter? | None found |
| Per-frame GPU time from timestamps, both renderers, one Vulkan phone? | None found. Closest: one RenderDoc frame, 74 against 61 microseconds (F#156681) |
| Cost of one pass, resolve or destination read against Skia? | None found |
| Impeller's own GPU time on Vulkan phones? | Yes, many (section 2). **Vulkan dashboard GPU times from 2025-01-06 to 2026-11-19 are wrong and must not be used** |
| Do variant builds drop frames on Android Vulkan? | **One report says yes:** two builds of about 17 and 35 ms on a Pixel 8 Pro (2025-07). The dashboards show no change in worst frames when 10 of 27 lazy builds went away |

The earlier statement in these notes that no same-phone comparison of
GPU time or energy exists is therefore too strong. What exists is thin:
one reporter, two phones, simple scenes, and Skia on a different API.

## 1. Impeller against Skia on the same phone (5a)

### 1.1 Current draw, Xiaomi 14 (F#156681, opened 2024-10-14, still open)

Device: Snapdragon 8 Gen 3, Android 15. Method, as the reporter
describes it: external power monitor, average over 5 minutes, flight
mode, lowest brightness, 120 Hz, a list scrolled by script every 500 ms.
Numbers are from tables attached as pictures. Differences computed here.

| App and engine | Skia, GLES (mA) | Impeller, Vulkan (mA) | Difference | Impeller, GLES (mA) |
|---|---|---|---|---|
| List demo, 3.16 | 255 | 266 | +4.3% | 260 |
| List demo, 3.22 release | 251 | 266 | +6.0% | |
| List demo, 3.22 profile | 253 | 264 | +4.3% | 264 |
| List demo, 3.24.3 | 261 | 271 | +3.8% | |
| List demo, 3.26 pre-release | 254 | 268 | +5.5% | |
| Wonderous, 3.27.0-1.0.pre.205 | 351 | 378 | +7.7% | |

How far this carries:

- Two things change at once: the renderer and the graphics API. In 3.22
  profile, Impeller on GLES drew the same as Impeller on Vulkan.
- It is the whole phone, screen and CPU included. The rendering share of
  the increase is larger than these percentages (inference).
- One phone, one reporter, no repeat runs or spread given.
- The Flutter team did not reproduce it on the page as read. A triager
  tried Battery Historian without success. An engineer suspected the
  swapchain, the fence-waiter threads or dispatch, and mentioned a power
  lab. No numbers followed.

### 1.2 GPU figures from the same issue

| Measure | Skia, GLES | Impeller, Vulkan | Impeller, GLES |
|---|---|---|---|
| Average "waiting for GPU completion" per frame, 3.22 | 1.58 ms | 5.11 ms | 4.4 ms |
| Same, 3.24 | 2.18 ms | 5.1 ms | |
| RenderDoc duration of the one color pass, one frame | 61.4 us | 73.8 us (+20%) | not comparable |

- The first two rows are a **wait**, not GPU busy time. It includes
  scheduling and low clocks. An Impeller engineer wrote that these
  numbers match none of the team's Qualcomm or Arm benchmarks, and
  suspected the trace events first.
- The RenderDoc row is a sum of per-draw durations from a replay of one
  frame per renderer. On a tile-based GPU such sums probably leave out
  tile load, store and resolve (inference). For Impeller on GLES the
  capture charges 2.6 ms to the framebuffer discard at the end of the
  pass, which shows how unevenly such captures attribute work.
- Impeller recorded one color pass with depth, one draw per item; Skia
  merged items into two draws plus clears.

### 1.3 GPU load, Redmi Note 14 Pro+ (F#164607, opened 2025-03-05, still open)

Same reporter. Snapdragon 7s Gen 3, Android 15, Flutter 3.29.0. The
scene redraws 100 small circles once a second. Snapdragon Profiler; the
values are the **peaks** of the plotted curves (checked against the
screenshots), not averages.

| Renderer | GPU clocks/s | GPU utilization | Bus busy | Captured events |
|---|---|---|---|---|
| Flutter, Impeller Vulkan | 79.2 M | 6.61% | 6.04% | 613 |
| Flutter, Impeller GLES | 27.2 M | 1.97% | 6.34% | not given |
| Flutter, Skia GLES | 28.5 M | 2.07% | 8.11% | 87 |
| Android app (HWUI), Skia Vulkan | 43.7 M | 3.16% | 5.81% | 95 |

- Impeller on Vulkan peaks at 2.8 times Flutter's Skia on GLES and 1.8
  times HWUI's Skia on Vulkan.
- Impeller on GLES equals Skia on GLES. So in this scene the extra load
  belongs to the Vulkan path, not to Impeller's drawing method alone
  (inference).
- Current: Android app with Skia on Vulkan 324 mA, Flutter with Impeller
  on Vulkan 371 mA (+15%). **Different apps** (Java and Flutter), so
  this is not a renderer comparison.
- The scene is nearly idle: every load is under 7%. It says little about
  a heavy frame.
- Team reply: Impeller does not batch separate draws, and it is not
  clear that it should. More GPU use is expected, because the design
  moves work from CPU to GPU. Such an app was called "benchmark bait".
- The reporter adds that across all Canvas calls tested, Impeller on
  Vulkan trails Skia on Vulkan and Impeller on GLES in GPU use, power
  and instruction count. No numbers were given.

### 1.4 Weaker reports

| Report | Device, version | Figure | Weakness |
|---|---|---|---|
| F#168788, comment (2025-07-13 per `impeller-speed.md`) | Galaxy S25+, release build | GPU load about 50% with Impeller, 5 to 20% with Skia, simple list | Read off an on-screen meter; backend and version not stated |
| F#180958, opened 2026-01-14, open, P1 | OnePlus 15, Adreno 840; 3.38.4 to 3.40 pre | Gradient bubbles: 5 to 20 fps with Impeller, about 90 to 120 with Skia; fine on Adreno 730 | Frame rate, not GPU time; backend not confirmed |
| F#166126, opened 2025-03-28, open | Huawei BRE-AL00b, Android 12, 3.29.2 | None. Pages hidden under a sheet are still drawn with Impeller, not with Skia | Found during power work, but no power figure. The team relies on GPU depth culling here |
| F#148493 (2024-05) | Motorola Edge 30, 144 Hz; Pixel 7 | An engineer: animated complex opacity takes about 10 ms GPU on the Pixel 7, too much for 144 Hz | The Skia side is only "not faster" there |
| juejin.cn/post/7530854307195404340 (2025-07-25) | Pixel 8 Pro; version not stated | "GPU thread" average 2.81 ms with Impeller, 4.05 with Skia | **Not GPU time.** It is `Rasterizer::Draw`, the raster thread's CPU time |

## 2. Impeller's own GPU time on Vulkan phones

### 2.1 What the number is

- `GPUTracerVK` writes a timestamp at the start and end of the raster
  thread's command buffers and reports largest minus smallest per frame
  (FLUTTER/engine/src/flutter/impeller/renderer/backend/vulkan/gpu_tracer_vk.cc).
  It is a **span**: idle gaps count, and it depends on GPU clock.
- Off unless the app manifest sets
  `io.flutter.embedding.android.EnableVulkanGPUTracing`
  (FLUTTER/dev/devicelab/lib/tasks/perf_tests.dart:869-873).
- Skia has no counterpart. The summary counts only `GPUTracer` events
  and gives 0 when there are none
  (FLUTTER/packages/flutter_driver/lib/src/driver/gpu_sumarizer.dart:24).
- No power, energy or battery metric exists in flutter_driver, the
  device lab or the benchmarks (searched in the checkout).

### 2.2 A two-year hole in the data

**From 2025-01-06 to 2026-11-19 the Vulkan GPU times on the dashboards
are wrong.**

- F#161140 moved submission of the onscreen command buffer into
  presentation. The onscreen pass's end timestamp was then lost. Frames
  with one pass read about 0; frames with several passes left out the
  onscreen one.
- Reported as F#196096 (2026-11-06), fixed by F#196339 (merged
  2026-11-19). F#196822 (merged 2026-11-20) then turned tracing on by
  default for Android Impeller performance tests.
- The data agrees. Pixel 7 Pro `rrect_blur_perf`: 6.6 ms before
  2025-01-06, 0.07 after; 0.6 ms before 2026-11-19, 5.7 after.
- A shorter gap of the same kind: late April to early May 2024
  (F#147723).
- Frames with platform views are still not right (F#196834, open).

Any "GPU time improved" claim that crosses these dates needs a second
look. The Metal and GLES tracers are separate code; they were not
checked here.

### 2.3 Valid windows

GPU milliseconds, average / p90 / p99 / worst; raster-thread average in
brackets. Impeller on **Vulkan**.

**Pixel 7 Pro (Mali-G710 (memory))**

| Scene | 2024-07-01, 7 days | 2026-12-08, 14 days |
|---|---|---|
| New gallery transitions | 2.72 / 4.59 / 7.56 / 15.07 [2.51] | 3.71 / 5.87 / 16.6 / 24.6 [1.42] |
| Complex layout scroll | 3.59 / 4.41 / 5.50 / 9.85 [3.33] | 1.59 / 2.02 / 2.83 / 3.21 [1.16] |
| Animated advanced blend | 7.08 / 7.37 / 8.01 / 11.80 [4.97] | 6.81 / 7.24 / 8.77 / 12.60 [1.66] |
| Animated blur backdrop | 6.42 / 7.43 / 8.36 / 30.88 [4.25] | 5.24 / 6.56 / 8.18 / 10.06 [1.90] |
| Rounded-rect blur | 7.42 / 7.90 / 8.62 / 9.33 [1.96] | 5.64 / 6.41 / 7.13 / 8.54 [1.56] |
| Static path tessellation (average) | 5.91 [9.15] | 3.61 [2.63] |
| Dynamic path tessellation (average) | 5.83 [5.13] | 4.63 [2.46] |
| Image-filtered transform | no value kept | 1.91 / 2.15 / 2.60 / 3.12 [0.90] |
| Cull opacity (average) | no value kept | 1.13 [0.68] |

An earlier window (2024-02-01, 14 days) agrees with the 2024 column
within about 1.3 ms: gallery 2.93, complex layout 3.79, advanced blend
6.38, blur backdrop 6.40, static path 4.59.

**Low-end lab phone (`mokey`)**

| Scene | 2024-07-01, 7 days | 2026-12-08, 14 days |
|---|---|---|
| New gallery transitions | 4.43 / 7.22 / 11.99 / 19.59 [5.08] | 6.78 / 12.79 / 17.1 / 25 [5.54] |
| Animated blur backdrop | 18.30 / 22.64 / 40.15 / 44.36 [15.31] | 12.61 / 16.07 / 31.58 / 34.02 [8.94] |
| Home scroll | no value kept | 6.12 / 7.52 / 14.40 / 16.06 [4.65] |
| Complex layout scroll | no value kept | 3.28 / 3.75 / 10.11 / 11.07 [4.64] |
| Image-filtered transform | no value kept | 3.37 / 3.91 / 4.35 / 4.97 [4.18] |

**Galaxy S24 (SM-S921U1, Adreno 750 (memory))**, 2026-12-08, 14 days:
new gallery 2.41 / 3.95 / 4.84 / 5.98 [2.39].

What the tables show:

- Between 2024 and 2026 the effect scenes got much cheaper on the
  **CPU** and only a little cheaper on the **GPU**. Advanced blend: CPU
  4.97 to 1.66 ms, GPU 7.08 to 6.81.
- On the Pixel in 2026 the GPU average is above the raster-thread
  average in every scene listed. Raster-thread comparisons with Skia
  (all that `impeller-speed.md` has) therefore leave out the larger half
  of an effect frame.
- One animated blur backdrop costs a low-end phone 12.6 ms of GPU time
  on average and 31.6 at p99, against a 16.7 ms frame at 60 Hz.
- OS updates, clocks and lab setup changed over two years, so small
  differences mean nothing.
- Do not use `backdrop_filter_perf` (0.44 ms GPU beside 27.4 ms raster):
  the tracer has a pool of 128 queries (gpu_tracer_vk.cc:20), which that
  scene probably exhausts (inference).

### 2.4 One effect measured on its own

F#196728 (opened 2026-11-16, open): OPPO CPH2841, Adreno 840, Android
17, 1440x3168, Impeller Vulkan, engine 3.47.9. Six 80x80 blurred panels
in one backdrop group. GPU milliseconds, p50 / p90 / mean:

| Panel filter | GPU |
|---|---|
| Blur only | 7.20 / 8.69 / 7.40 |
| Color matrix outside the blur | 7.74 / 9.43 / 7.78 |
| Blur outside the color matrix | 6.01 / 7.57 / 6.60 |

The reporter's explanation: a color filter on the outside removes the
limit on coverage, so the blur runs over the whole backdrop. The p50
difference is 1.73 ms (29%) for the same picture; CPU time is about 3 ms
in all cases. Caveat: this engine predates the tracer fix (2.2), so the
onscreen pass may be missing from all three rows. The difference should
survive that (inference).

Also known already: advanced blend 55 to 16 ms GPU on a Pixel 7 Pro
(3.19; `impeller-speed.md`).

## 3. Pipeline variants and dropped frames on Android Vulkan (5c)

### 3.1 One direct report

juejin.cn/post/7530854307195404340 (2025-07-25; Pixel 8 Pro; Flutter
version not stated; a custom canvas animation with bubbles; DevTools
timeline). Backend is Vulkan, since the events are `PipelineVK::Create`.

- Dozens of `PipelineVK::Create` events; most did not affect the frame.
- Two did: about 17 ms in frame 28 and about 35 ms in frame 178. Those
  frames took 20 and 40 ms in total.
- The author guesses that the second came from a new effect appearing in
  mid-animation, and blames these builds for Impeller's few frames over
  16.7 ms: 0.29%, against 0.09% with Skia. Skia was slower on average
  and met 8.33 ms in 67.1% of frames, Impeller in 91.6%.
- One run, one phone, no trace published. Skia's side ran on GLES
  (inference: Flutter on Android does not use Skia on Vulkan).

### 3.2 What the team says, in order

| Date | Source | Content |
|---|---|---|
| 2023-06-15, -16 | F#128963, F#129050 | Building a variant on Vulkan takes on the order of milliseconds and causes jank, unlike Metal. The defaults did not match real use (sample count, format, blend, stencil). Closed later: after a dedicated, higher-priority worker pool, variant setup was about as fast as on Metal |
| 2023-06-27 | F#129660 | Variants no longer very concerning after that change; the disk cache is written again some frames after a new variant |
| 2024-02-15 | F#143540 | Low-end phone: warming all pipelines about 3 s with 4 threads and 2 s with 1, because the driver serializes. Twice as long without a disk cache. Pixel 4a: 550 ms in total. Batching and derivative pipelines did not help |
| 2025-03-15 | F#165261 | A lazy mode was added, because building everything at startup can slow cold start |
| merged 2026-01-09 | F#180022 | Lazy mode removed: with it, jank was to be expected on the first use of a pipeline. On low-end devices the render thread had been waiting behind unneeded background builds; it now builds the needed pipeline itself. No measurement given |

In the checkout the switch for lazy mode is still parsed, but nothing
in FLUTTER/engine/src/flutter/impeller reads it (searched).

### 3.3 The prebuilt variants were mostly the wrong ones until 2026-10

- F#194595 and F#194597: in the golden-image suite, **0 of about 620,500
  draws** used a prebuilt variant. The usual mismatch was the depth
  compare function, then blend, format and primitive type. After the
  change, 610,441 of 620,533 (98.4%). Merged 2026-10-28.
- The report's example is from the Metal section of the suite. The
  defaults are in shared code, so Vulkan was affected too; the dashboard
  confirms it (next table).
- F#195001 (merged 2026-10-27) added counters to the dashboards.

New gallery transitions, Impeller Vulkan:

| Device | Draws using a prebuilt variant | Variants built on demand | Prebuilt but never drawn |
|---|---|---|---|
| Pixel 7 Pro, 2026-10-27, before | 0% | 27 | |
| Pixel 7 Pro, 2026-10-28, after | 81.9% | 17 | |
| Pixel 7 Pro, 2026-12-08, 14 days | 81.9% | 17 | 34 |
| `mokey`, 2026-12-08, 14 days | 80.8% | 17 | 34 |
| Galaxy S24, 2026-12-08, 14 days | 84.8% | 13 | 33 |

So docs.flutter.dev's statement that all pipeline state objects are
built upfront is still not true on phones.

### 3.4 Did it show in frame times? A before-and-after check

The change of 2026-10-28 is close to an experiment. Raster-thread
milliseconds, average / p99 / worst, windows of 5 days:

| Scene and device | From 2026-10-23 | From 2026-10-29 | From 2026-11-03 |
|---|---|---|---|
| New gallery, Pixel 7 Pro | 1.39 / 8.14 / 25.39 | 1.39 / 8.18 / 25.69 | 1.39 / 8.14 / 25.63 |
| New gallery, `mokey` | 5.48 / 15.91 / 51.41 | 5.54 / 16.50 / 53.67 | 5.48 / 15.72 / 50.30 |
| New gallery, Galaxy S24 | 2.42 / 12.92 / 27.69 | 2.42 / 12.62 / 27.48 | 2.40 / 12.02 / 26.81 |
| Complex layout scroll, `mokey` | 4.52 / 7.38 / 28.56 | 4.59 / 8.10 / 28.85 | 4.52 / 7.50 / 27.49 |

**Ten fewer builds on demand changed neither p99 nor worst frame.** In
these scenes variant builds are not what sets the worst frame. Limits:
17 builds remain; the disk cache may make repeat builds cheap on a lab
phone (whether it is cleared between runs was not checked); other
commits landed in the same days.

### 3.5 What profiled cold-frame stalls turned out to be

| Issue | Device, version | Cause found |
|---|---|---|
| F#193391, 2026-09-26, open | Two Adreno phones (SM8850, SM8750), a production app | 4 to 12 stalls of 26 to 166 ms per page transition on Vulkan; one of 34 to 52 ms on Impeller GLES; Skia one frame of about 20 to 27 ms. 20 to 57% of raster-thread samples were in the **driver's memory allocation**. The minimal sample stayed mostly within budget |
| F#193635, 2026-10-01, open | Galaxy Z Flip6, Adreno 750, Android 16; 3.41.3, 3.47.5 | First page push allocates **two full-screen resolve textures** (about 11 MiB each) on the raster thread: 9 to 13 ms in the sample, up to 113.9 ms in a private app |
| F#193368, 2026-09-25, open | Embedded Linux board, Adreno 640; 3.47.4 | `PipelineVK::Create` totals 2,095 ms over 65 calls at startup, about 32 ms each. Startup, and not a phone |
| F#197277, 2026-11-24, open | Galaxy A16, Mali-G68; 3.50.1 | One missed latch leaves the swapchain a buffer behind; raster p95 goes from 2.7 to 5.0-7.2 ms until the surface is recreated. Waiting, not work |

**Reading.** A variant build can drop a frame on Android Vulkan (3.1),
and at tens of milliseconds it is far above budget. But it is rare, and
it is not the main cause in the stalls that were profiled: there, memory
allocation was. For a new renderer both point the same way: create
pipelines **and** intermediate textures before the frame that needs them
(inference).

## 4. Retention

- **Pipeline variants:** key is pipeline type plus options; kept for the
  life of the context; on Vulkan also a disk cache. F#197087 (opened
  2026-11-20, closed): the disk cache was written only every 50 frames,
  so apps opened briefly never wrote it and rebuilt every pipeline at
  each launch.
- **Memory for intermediate textures:** F#193635 and F#193391 show the
  price of allocating on the frame that needs it.
- Nothing new on retained effect results.

## 5. The two talks (5b): not done

YouTube's robots.txt disallows the caption and transcript addresses
(`/api/`, `/youtubei/`, `/timedtext_video`), so no transcript could be
read without a browser. `vd5NqS01rlA` and `gKrYWC_SDxQ` remain unread.

## 6. Looked for and not found

**Not found**

- Impeller against Skia with **both on Vulkan** inside Flutter: no GPU
  time, load or energy figure.
- Per-frame GPU time from timestamps or counters for both renderers on
  one Vulkan phone, beyond the single RenderDoc frame in 1.2.
- Energy per frame, or power per rail (Android's on-device rail monitor),
  for either renderer.
- Any power figure published by the Flutter team.
- The cost of one pass, one resolve or one destination read in Impeller
  against Skia on Vulkan.
- An independent repeat of F#156681 or F#164607.
- An issue in flutter/flutter that ties a dropped frame on Android
  Vulkan to a `PipelineVK::Create` event. The only such report is the
  article in 3.1.

**Searches made (2026-12-22)**

- GitHub issue search in flutter/flutter, each with "impeller" and in
  part with "skia" or "vulkan": battery, "power consumption", "power
  usage", energy, mAh, "battery drain", thermal, overheating, "GPU
  time", "GPU usage", "GPU utilization", "GPU load", "snapdragon
  profiler", "gpu counters", AGI, perfetto.
- For variants: "PipelineVK::Create", PipelineVK,
  "vkCreateGraphicsPipelines", "CreateGraphicsPipeline", "pipeline
  variant", "pipeline cache", PSO jank, "shader cache miss", "lazy
  shader mode", "WaitAndGet", "first time" jank, "PrioritiesElevated".
- The same power and utilization phrases outside flutter/flutter: no
  hits. flutter/engine could not be searched (the query is refused).
- Web search in English and Chinese for power, GPU time and energy,
  including arXiv, theses and rail-monitor traces: only F#156681 and
  F#164607 have measurements. A TU Delft thesis compares frameworks, not
  these renderers. Several blogs claim lower power without data.
- Benchmark repositories: `sero583/flutter-benchmark` compares desktop
  Vulkan with Skia GL and lists no results in its README;
  `weike516/impeller_benchmark` has no description beyond its name.
- Left out because of robots.txt: medium.com, stackoverflow.com, reddit.

## 7. Corrections to earlier notes, and contradictions

1. `impeller-speed.md` (near line 537) says no GPU time or energy
   against Skia on any Vulkan phone. Replace with section 1: it exists
   for two phones, against Skia **on GLES**, from one reporter.
2. `impeller-design.md:429` says no report or measurement of variant
   jank on Android Vulkan. There is one (3.1), plus the team's statements
   of 2023 and 2026 and the before-and-after check in 3.4.
3. `impeller-design.md:187` says `--impeller-lazy-shader-mode` defers the
   default pipelines. F#180022 removed that; the switch now has no
   effect in the renderer (3.2).
4. Docs against code: "all pipelines upfront" (3.3).
5. The team called variants settled in 2023, yet until 2026-10 none of
   the prebuilt variants matched a draw in the golden suite. Both can
   hold: builds may be fast enough most of the time.
6. F#164607 has Impeller on GLES equal to Skia in GPU load; F#156681 has
   Impeller on GLES equal to Impeller on Vulkan in current. The scenes,
   phones and measures differ. No general statement about "the Vulkan
   path costs more" is safe.
7. "GPU time" in blogs and DevTools often means the raster thread's CPU
   time. Check before citing.

## 8. Leads for other areas

- F#194832 (2026-10-20): composed filters with shared backdrops went
  from 7-8 ms to over 20 ms after F#181743 (3.41.3 and later).
- F#199171, F#199180, F#199181 (drafts, 2026-12-22): cropping backdrop
  blurs to what is visible. Measured only on an M5 Pro with Metal.
- F#198637 (2026-12-14): reusing Vulkan render passes had become costly
  in scenes with hundreds of passes; fixed.
- F#197846 (2026-12-03): with one swapchain type, Impeller's buffers are
  not compressed on an Adreno 730; small extra composition cost.
- F#144748 (2024-03): GPU time fell when CPU time rose on an iPhone;
  clock changes were the explanation offered. A warning for any reading
  of GPU milliseconds without clocks.
- F#166765 (2025-04-08): batching of draws declined for the near term.
