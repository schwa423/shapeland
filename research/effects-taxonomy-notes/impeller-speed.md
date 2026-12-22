# impeller-speed: notes

Gatherer notes for the charter `research/effects-taxonomy.md`, area
`impeller-speed`. Gathered 2026-12-22. Checkout paths are relative to
`FLUTTER` (shallow clone of 2026-12-22). `FAQ` means
`docs/engine/impeller/docs/faq.md`. Issue numbers are flutter/flutter
unless marked otherwise. Version numbers above 3.29 (3.35, 3.41, 3.44,
3.47, 3.50) are as given by the sources; I could not check them
against memory.

How to read the evidence. There are three kinds:
(a) Flutter team claims in release posts and the FAQ. They are
quantified only on Pixel 7 Pro and iPhone 11 (Gallery transition,
text and advanced-blend benchmarks).
(b) Issue-tracker reports. Many are careful A/B measurements (same
APK, profile or release build, percentiles), but each covers one
device and one app.
(c) Third-party blogs. Mostly unsourced; one Medium post could not be
fetched (HTTP 403).
I found no independent, systematic, multi-device benchmark.
(d) Added in the second pass: the Flutter team's own device-lab
dashboards, read directly on 2026-12-22 (section 2a). These are the
strongest evidence here, because they run Skia and Impeller on the same
device model over the same scenes. They are still the team's scenes and
the team's five or six devices.

Backends are kept apart throughout: Metal (iOS, macOS), Vulkan
(Android), GLES (Android), GLES through ANGLE on D3D11 (Windows).

Short answer to the area's question, from section 2a. In the periods
when real Skia baselines existed (2023-06 to 2024-10 on phones, 2026 on
desktop), Impeller's consistent win is the **tail** (p99 and worst
frame), on every backend. The average is roughly at parity on Vulkan,
moved both ways on Metal, and is behind on GLES. On scenes that lean on
the raster cache or on many offscreen passes, Impeller is behind by 2-4x
on a low-end Vulkan phone.

## 1. Shader and pipeline compilation jank at first use

| Fact | Source |
|---|---|
| Skia's problem: shaders were generated and compiled just in time during frames, because Flutter's API was thought too expressive to know the shader set ahead of time. First-run jank was reported as early as 2015 (#813). | FAQ lines 143-157 |
| Workarounds: a generic warm-up at launch (PR #27660), then a user-facing `ShaderWarmUp`. Both were platform-specific and hard to write, went stale with each app version, and slowed startup. | FAQ lines 159-176 |
| SkSL capture (#53607): train the app, bundle the captured shaders, precompile them at launch. It was per-platform, enlarged the app, slowed launch and missed any flows that training did not reach. First frames took up to 6 s (#97884), and shaders were not consistent across devices. FAQ says no Google app used it. | FAQ lines 178-209 |
| Impeller: shaders are hand-written and compiled offline at engine build time. There is no runtime shader generation, reflection or compilation, and there are fewer than 50 shaders. Pipelines are "ready well before" the Dart isolate starts. Summary line: "Impeller is ahead-of-time (AOT) mode for rendering." | FAQ lines 136, 254-265 |
| Team claim: since the iOS default (early 2023), "the vast majority" of shader-jank issues are fixed. | FAQ lines 230-237 |
| Residual first-use cost: shader programs are precompiled, but pipeline-state variants (blend, sample count, format, primitive, depth/stencil) are created at runtime. A default set is warmed when `ContentContext` is constructed; other variants are created lazily. A warmed variant is used only if its options match field for field. | `engine/src/flutter/impeller/entity/contents/content_context.cc:534-560, 843-853`; `.../entity/contents/pipeline_variant_recording.h:42-52` |
| Vulkan: pipelines compile asynchronously on a worker task runner, and `VkPipelineCache` is persisted to disk. A draw whose pipeline is not ready blocks on its future (`WaitAndGet`). | `engine/src/flutter/impeller/renderer/backend/vulkan/pipeline_library_vk.cc:24-30,150-202`; `.../renderer/pipeline.h:95-143`; `.../vulkan/pipeline_library_vk.h:45` |
| GLES (3.44.9, Sep 2026): default pipelines are linked synchronously on the raster thread before the first frame, about 91 ms on an Adreno 612. PR #185723 moves this to the IO thread; it merged 2026-07-23 and shipped in 3.50.0, not 3.47.x (section 4a). | #193502 (2026-09-29) |
| Vulkan: PR #180022 re-prioritizes pipeline compile jobs so that a needed pipeline jumps the queue. Merged 2026-01-09, shipped in 3.44.0. The PR gives no measurement | PR #180022; release notes 3.44.0 |
| Vulkan: the on-disk pipeline cache is written every 50 acquired frames, and at swapchain teardown, on a worker thread | `engine/src/flutter/impeller/renderer/backend/vulkan/pipeline_library_vk.cc:289-306` |
| Third-party (Medium, Sep 2025, Pixel 8 Pro): about 14 Skia `ShaderCompile` events lined up with frame spikes. Impeller had none, but some `PipelineVK::Create` events made tail spikes. **Secondhand**: from a search digest; the post itself returned 403. | medium.com/@raiden.lpf666/skia-vs-impeller-a-performance-comparison-e1c7dfd9e861 |

Verdict: Impeller is **ahead** on shader-compile jank, by construction,
and the team reports the issue class closed on iOS. The residual cost
moved elsewhere: pipeline-variant creation on first use (on workers,
for Vulkan) and synchronous pipeline linking at startup on GLES.

## 2. Steady-state frame time (raster thread CPU, GPU)

### Team-published

| Claim | Who / device / release / date | Source |
|---|---|---|
| Gallery transitions: average raster time "around half" of Skia's | Flutter team; iPhone 11; 3.10 to 3.13; 2023-08-16 | flutter.dev/blog/whats-new-in-flutter-3-13 |
| Credited to: partial repaint, concurrent pass encoding, text work, a convex fast path that skips tessellation, compute shaders, earlier culling | same | same |
| Text-heavy benchmark: p90 and average "nearly halved". This is Impeller against its own earlier builds, not against Skia | iPhone 11; 2023-11-15 | flutter.dev/blog/whats-new-in-flutter-3-16 |
| Android Gallery p99, p90 and average improved over a year. Part of this came from a device switch (S10 to Pixel 7 Pro) | same | same |
| Advanced blend, Vulkan: average GPU time 55 to 16 ms; p90 raster CPU about 110 to 22 ms (Impeller against itself) | Pixel 7 Pro; 3.19; 2024-02-15 | flutter.dev/blog/whats-new-in-flutter-3-19 |
| Multiple backdrop filters 20-70% faster after dropping an unneeded onscreen-read capability | same | same |
| Vulkan backend "feature complete" in 3.22, with performance called "acceptable". The same post says the Vulkan backend beats the old renderer on average, p90 and p99 in the team's benchmarks (no numbers; section 2a disagrees for p90) | 2024-05 | flutter.dev/blog/whats-new-in-flutter-3-22 |
| Backdrop blur rewritten, "similar to Skia's": CPU and GPU cost nearly halved (Impeller against itself, a pathological benchmark) | iPhone 11, Metal; 3.22; 2024-05 | flutter.dev/blog/whats-new-in-flutter-3-22 |
| A Lottie animation took 64 ms per frame of raster-thread CPU; stencil-then-cover made it nearly 10x faster, at slightly higher GPU use (Impeller against itself) | "a recent iPhone", Metal; 3.22; 2024-05 | same |
| "Impeller outperforms the old renderer" in worst frame and on average. No numbers | FAQ, 3.22-era text | FAQ lines 239-240 |
| The 3.27 post (Android default) and the 3.29 post (GLES fallback) give no numbers | 2024-12-11, 2025-02-12 | flutter.dev/blog/whats-new-in-flutter-3-27, -3-29 |
| Engine member: automated perf tests show Impeller generally beating Skia | gaaclarke, 2026-09-14 | #192364 |

Release posts and notes for 3.29 to 3.50 give no Skia comparison and
almost no numbers. What they list that bears on speed:

| Release | Change | Source |
|---|---|---|
| 3.32 (2025-05) | Blur sped up "by removing redundant attachments"; partial repaint avoids frequent allocation; cache for text shadows (#166228) | flutter.dev/blog/whats-new-in-flutter-3-32; release notes 3.32.0 |
| 3.35 (2025-08) | MSAA removed from intermediate targets; path rendering; nine-patch images use Porter-Duff fast path; initialization on a new thread cuts startup; **lossy texture compression no longer the default** (a memory saving given back for fidelity) | flutter.dev/blog/whats-new-in-flutter-3-35 |
| 3.44 (2026-05) | Vulkan: better memory management of caches, better CPU/GPU synchronization when frames drop | flutter.dev/blog/whats-new-in-flutter-3-44 |
| 3.47 (2026-08) | Impeller becomes the default on macOS, Windows and Linux; SDF rendering of simple shapes | flutter.dev/blog/whats-new-in-flutter-3-47 |
| 3.50 (2026-11) | SDF path extended to lines, thin borders, rounded corners and gradients; OpenGL shader setup on a background thread | flutter.dev/blog/whats-new-in-flutter-3-50 |

### 2a. The team's device-lab dashboards, read directly

Source for every number in this section: flutter-flutter-perf.luci.app
(the current host of the dashboards that
`FLUTTER/docs/engine/impeller/docs/benchmarks.md` links), queried
2026-12-22 through the same anonymous JSON endpoint its page uses.
Measured by Flutter's CI on master, in profile mode. Each number is the
**median, computed by this gatherer, over all runs in the stated
window** (40 to 450 runs). Values are milliseconds of
`GPURasterizer::Draw` on the raster thread
(`FLUTTER/packages/flutter_driver/lib/src/driver/timeline_summary.dart:48,88-120`),
**not GPU time**. The Skia runs report a GPU time of 0, so GPU time
cannot be compared.

Trace names, all under `FLUTTER/dev/devicelab/bin/tasks/`: "gallery" is
`new_gallery*__transition_perf`.

**The "Skia" traces are mislabelled after 2024.** The baseline tasks
pass no Impeller flag, so they follow the platform default.
`new_gallery__transition_perf` (Android) converges with the Impeller
trace between 2024-07-24 and 2024-07-28; `new_gallery_skia_ios` converges
with `new_gallery_ios` by the window of 2024-10-16. Only data before
those dates is Skia. This confirms from data what the first pass
inferred from the task files. PR #183663 (merged 2026-03-14) had to make
the macOS scroll baseline explicitly Skia for this reason. The devicelab
comments still say "Skia" (`FLUTTER/.ci.yaml:3382,3392`).

Baselines that still run Skia today, because they pass
`enableImpeller: false`: `complex_layout_scroll_perf_macos`,
`complex_layout_macos__start_up`, `new_gallery_windows_skia`,
`platform_view_macos__start_up`, `very_long_picture_scrolling_perf`.

#### Android, Vulkan and GLES against Skia: gallery transitions

| Device | Window | Renderer | avg | p90 | p99 | worst |
|---|---|---|---|---|---|---|
| Pixel 7 Pro | 2023-10-01, 7 d | Skia | 2.46 | 3.36 | 12.6 | 90.9 |
| | | Impeller Vulkan | 2.36 | 4.01 | 6.8 | 71.0 |
| | | Impeller GLES | 3.06 | 5.32 | 7.8 | 31.0 |
| Pixel 7 Pro | 2024-02-01, 14 d | Skia | 2.50 | 3.37 | 13.5 | 94.0 |
| | | Impeller Vulkan | 1.95 | 3.23 | 6.7 | 53.9 |
| | | Impeller GLES | 3.25 | 5.25 | 9.0 | 40.8 |
| Pixel 7 Pro | 2024-05-01, 7 d | Skia | 2.53 | 3.36 | 14.6 | 93.0 |
| | | Impeller Vulkan | 2.25 | 3.39 | 6.5 | 31.0 |
| | | Impeller GLES | 3.38 | 5.22 | 11.5 | 27.6 |
| Pixel 7 Pro | 2024-07-01, 7 d | Skia | 2.46 | 3.33 | 12.6 | 81.1 |
| | | Impeller Vulkan | 2.51 | 3.83 | 8.0 | 37.5 |
| | | Impeller GLES | 3.50 | 5.39 | 12.3 | 28.9 |
| "mokey" (the lab's low-end phone) | 2024-07-01, 7 d | Skia | 6.41 | 7.54 | 33.8 | 189.7 |
| | | Impeller Vulkan | 5.08 | 6.32 | 12.0 | 97.2 |
| | | Impeller GLES | 8.61 | 16.28 | 19.6 | 48.7 |

- Vulkan, Pixel 7 Pro: average from parity to 22% better; p90 from 4%
  better to 19% **worse** than Skia; p99 about half; worst frame much
  better.
- Vulkan, mokey: about 20% better on average, 16% on p90, nearly 3x
  better on p99.
- GLES: worse on average (1.2-1.4x) and on p90 (1.6-2.2x), yet still
  better than Skia on worst frame, and on p99 except near parity on the
  Pixel in mid-2024.
- That mokey's default trace is Vulkan is an inference: it matches the
  Impeller trace and not the forced-GLES one. A team member said on
  2026-06-15 that he was not sure which backend it uses (PR #185723).

GLES against Vulkan today (2026-12-08, 14 d; no Skia left to compare):
Pixel 7 Pro average 1.96 vs 1.42, p99 9.2 vs 8.4. mokey average 9.7 vs
5.5, p90 15.9 vs 7.6. So the GLES fallback costs about 1.4x to 1.8x of
Vulkan on the same phone.

#### Android, Vulkan: the switch of 2024-07-26 as a before/after test

When the default flipped, every flagless Android benchmark went from
Skia to Impeller within days, on the same devices. Before is 2024-07-20
to 07-26, after is 2024-07-28 to 08-04 (rows marked * use 07-10 to 07-24
against 07-29 to 08-12). Controls that did not change renderer stayed
flat: Pixel `static_path_tessellation` 9.18 to 9.19 and
`animated_advanced_blend` 5.52 to 5.53 (both already Impeller), and
mokey `very_long_picture_scrolling` 14.37 to 14.45 (pinned to Skia).
The last column is Impeller two years later, at 2026-12-08.

| Scene (average raster ms) | Device | Skia | Impeller Vulkan | Dec 2026 | Ratio at switch |
|---|---|---|---|---|---|
| animated opacity over complex children (`animated_complex_opacity`) | mokey | 5.19 | 19.97 | 10.71 | **3.8x worse** |
| colour filter and fade | mokey | 4.33 | 11.79 | 9.78 | **2.7x worse** |
| grid of backdrop blurs (`backdrop_filter`, e2e) | mokey | 110.0 | 230.2 | 182.9 | **2.1x worse** |
| animated image filter over complex children | mokey | 29.9 | 57.4 | 31.0 | 1.9x worse |
| image filter under an animated transform | Pixel 7 Pro | 1.88 | 2.95 | 0.89 | 1.6x worse |
| same | mokey | 5.05 | 5.65 | 4.15 | 1.1x worse |
| full-screen text field | mokey | 4.64 | 6.17 | 3.78 | 1.3x worse (worst frame 26.9 to 10.0, better) |
| blurred rounded rects (`rrect_blur`) * | Pixel 7 Pro | 1.96 | 2.42 | 1.55 | 1.2x worse |
| complex layout scroll * | Pixel 7 Pro | 2.72 | 3.41 | 1.16 | 1.3x worse (p99 13.6 to 7.6, better) |
| same * | mokey | 6.48 | 6.17 | 4.61 | parity (p99 29.1 to 7.2, better) |
| clip, shader-mask and colour-filter cache scenes | mokey | 4.4-4.6 | 5.4-5.7 | 4.0-18.6 | 1.2x worse |
| opacity peephole scenes over one draw or a grid | mokey | 5.3-6.7 | 5.4-6.8 | 3.2-5.7 | parity |
| grid of backdrop blurs (timeline test) * | Pixel 7 Pro | 47.3 | 45.1 | 27.4 | parity |
| gradients (static and dynamic) | mokey | 14.3, 13.9 | 7.5, 7.7 | 6.1, 6.2 | **1.8-1.9x better** |
| cubic Bezier paths | mokey | 7.66 | 5.05 | 2.46 | 1.5x better |
| same * | Pixel 7 Pro | 4.15 | 1.92 | 0.59 | 2.2x better |

- The worst regressions are the scenes named for cached opacity, filter
  and fade layers, which Skia served from the raster cache. The scene
  file for animated opacity says it is written to defeat the opacity
  peephole
  (`FLUTTER/dev/benchmarks/macrobenchmarks/lib/src/animated_complex_opacity.dart`).
  That the missing raster cache is the cause is an **inference** from
  this and from `EnableRasterCache()` being false; no source states it
  for these traces.
- `color_filter_cache` on mokey got worse later, not better: 5.56 at the
  switch, 18.6 in December 2026. Cause not found.
- The Dec 2026 column mixes engine work with any change of device OS or
  clocking, so do not read it as progress against Skia.

#### iOS, Metal against Skia: gallery transitions, iPhone 11

| Window (7 d from) | Renderer | avg | p90 | p99 | worst |
|---|---|---|---|---|---|
| 2023-08-01 | Skia | 5.45 | 16.58 | 21.7 | 219 |
| | Impeller | 3.45 | 4.79 | 6.4 | 24.5 |
| 2024-01-01 | Skia | 5.27 | 16.56 | 21.7 | 235 |
| | Impeller | 2.90 | 3.28 | 17.1 | 20.2 |
| 2024-03-01 | Skia | 6.33 | 16.49 | 20.7 | 551 |
| | Impeller | 8.50 | 16.63 | 21.3 | 50.8 |
| 2024-07-01 | Skia | 6.08 | 16.43 | 21.3 | 552 |
| | Impeller | 10.22 | 16.89 | 24.0 | 64.9 |
| 2024-10-01 | Skia | 3.68 | 4.14 | 7.5 | 560 |
| | Impeller | 5.39 | 6.76 | 13.8 | 155 |

- 2023 to early 2024 supports the team's "around half" claim on average.
- From mid-February 2024 to October 2024, the last period with a real
  Skia trace, Impeller is **1.3-1.7x slower on average** and also worse
  on p99. The step falls between the windows of 2024-02-08 (3.49) and
  2024-02-15 (8.65); Skia rose only from 5.36 to 5.68. Cause not found.
  Impeller later fell to 1.66 (2026-12), with no Skia left to compare.
- Values of p90 near 16.5 ms suggest the raster thread waiting for the
  display rather than working, so these averages may include waiting.
  That is this gatherer's reading, not a source's.
- Worst frame: Impeller better by 3.6x to 12x in every window.

#### macOS, Metal against Skia (explicit baseline): complex layout scroll

| Window (14 d from) | Renderer | avg | p90 | p99 | worst |
|---|---|---|---|---|---|
| 2026-04-15 | Skia | 1.22 | 1.05 | 9.2 | 42.2 |
| | Impeller | 1.54 | 1.62 | 2.9 | 23.9 |
| 2026-12-08 | Skia | 1.82 | 2.05 | 8.9 | 14.2 |
| | Impeller | 1.82 | 2.07 | 2.7 | 11.4 |

#### Windows, GLES through ANGLE against Skia (explicit baseline): gallery

| Window (14 d from) | Renderer | avg | p90 | p99 | worst |
|---|---|---|---|---|---|
| 2026-09-15 | Skia | 0.83 | 1.01 | 6.8 | 109 |
| | Impeller | 1.32 | 1.99 | 3.4 | 47.8 |
| 2026-12-08 | Skia | 0.81 | 0.99 | 6.7 | 112 |
| | Impeller | 1.17 | 1.83 | 2.9 | 47.9 |

The same shape on both desktops: Impeller equal or behind on average and
p90, ahead by 2x or more on p99.

### Issue-tracker reports, by workload

| Workload | Device / backend / release | Result | Date | Source |
|---|---|---|---|---|
| 5 BackdropFilters in a list | iPhone 12; 3.7-3.10 | (User report, Metal.) Raster about 16 ms vs 6 ms on Skia. Diagnosis: each backdrop ends the pass, snapshots, blurs and redraws, with no reuse across non-overlapping regions. Fixed by engine#42039 | 2023-05 | #126353 |
| Paths (Rive, Lottie) | Pixel 7 Pro, iPhone 12 mini | Rive: Skia 5.1 ms/frame; Impeller 43.7 ms before stencil-then-cover (StC), 10.6 ms after. Before StC, ~80% of Impeller raster time was path work (~50% in libtess). Skia spent >90% on CPU distance-field and AA masks: fast once cached, slow while warming | 2024-02 to 05 | #143077 |
| Image resize | Pixel 8 emulator; 3.24 | 21-28 s vs 0.5 s on Skia (CPU resize path). Moving to GPU resize (engine#54606) brought it to 0.67-0.76 s, still slower than Skia | 2024-08 | #153623 |
| Many blur widgets | iPhone X; 3.26 | Fixed by `backdropKey` / `BackdropGroup` (PR #157278). No numbers | 2024-10 | #156455 |
| Asymmetric rrect blur | Adreno 740, Pixel 6a; 3.29-3.32 | Stutters on Impeller; **no measurement in the thread**, and the 60 fps for Skia is the reporter's wording, not a number taken. Backend not stated. A related report, #162312, gives about 10 fps lost on a Samsung SM-X200 (3.29 pre-release, 2025-01) and closed 2026-05-29. Diagnosis (jonahwilliams, 2025-05-30): misses the analytic fast path and falls back to a generic Gaussian. Open | 2025-05 | #169423 |
| Text list fast scroll | S10+, A52, Pixel 9 Pro, S25 | "Visibly worse". The one number is GPUWatch about 50% vs 5-20% on Skia (S25+, 2025-07-13). **Backend, GPU and most versions are not stated**, so this cannot be filed as Vulkan or GLES evidence. No maintainer diagnosis. Open | 2025-05 to 2026-02 | #168788 |
| Backdrop macrobenchmark | S10+; 3.35 | Impeller raster worse (traces only). Open | 2025-09 | #174984 |
| Cards / blur / all effects | Adreno 610, GLES; 3.47.2 | p50 raster 8.5/3.4, 28.8/8.7 and 41.7/10.3 ms (Impeller/Skia). Causes: GL state reissued per draw, with no shadowing; 5 backdrops make ~9.35 passes per frame. The 9.35 passes leave about 18 ms per frame blocked in swap (GPU-bound); the plain scene spends 6.5 ms encoding GL in one pass (CPU-bound). Closed by PR #193427, **never re-measured on this GPU** in the thread; see 2b | 2026-09-02 | #192147, #187009 |
| Scroll | Adreno 506, GLES; 3.41-3.44 | About 30 fps vs 55 fps on Skia (Android 8.1 user report; its "Build 34 ms" is UI-thread time, and the 2026-12 checkout runs Skia on Android 9 and older even with Impeller requested, so which renderer his "Impeller" runs used is unclear). On a second Adreno 506 with Mesa freedreno (GLES, 3.44.6) the cause was 4x MSAA without MSRTT: 34.1 fps, then 58.3 at 1 sample, vs Skia's 58.7. Its saveLayer and blur scene: 14.5 fps, 48.3 with offscreen MSAA off, Skia 36.7 | 2026-05 to 11 | #187009 |
| POS app | Adreno 702, Vulkan; 3.47.2 | Worst raster 202 vs 57 ms; a retest gave 150 vs 73 with equal lost frames (25 vs 24); not reproducible in profile builds (41.5 vs 35.2). On a PowerVR GLES device in the same thread, Impeller's worst raster was better (25.3 vs 33.3) | 2026-09 | #192364 |
| Cards + text | Mali-G31/G57/G71, GLES; 3.44-3.50 | p50 about 1.9-2.4x Skia; `ReactorGLES::React` dominates. On the Mali-G31 the p90 is near parity on stable (16.1 vs 16.0, Cards) while p50 is 10.9 vs 6.2. Measured cause on the G57: about 1,583 glyph lookups per frame for 23 new glyphs in 414 frames. The reporter found PR #193427 **changes nothing** on the G31. See 2b for what the text fixes did. P1, open | 2026-11/12 | #195767 |
| Minimal repro | PowerVR BXM-4-64, GLES; 3.47.9 | Average raster 1.29-1.87x Skia. For p99 the issue's summary says 2.3-3.0x, its own ratio line says 1.0-2.2x (blank page) to 2.4-3.5x (scroll) | 2026-11-24 | #197281 |
| 140 rects with a `FragmentShader` | Windows, GLES via ANGLE/D3D11, SDF path; master and 3.47.4 | 30.0 ms (33 fps) vs 2.70 ms (120 fps) on Skia, and 2.5 ms in a build that skips the SDF path. Scales with rectangle count at constant area: 7 rects 2.49 vs 1.18 ms. Cause: mask, colour and blend passes, so 421 passes, 700 draws and 280 MSAA resolves per frame; the resolves are 15.1 of 31 ms. A team member confirmed the code path; open | 2026-09-18 | #192994 |
| 36 backdrop blurs, sigma 15 | Windows, GLES via ANGLE; RX 580 | Ungrouped p50 11.2 ms vs 4.06 on Skia; grouped and unbounded 3.85 vs 3.88 (**parity**); grouped and bounded 8.66 vs 3.79. Skia gains nothing from grouping. Open | 2026-08-17 | #191207 |
| Same app | Windows; Radeon Vega 8, measured by gaaclarke (team) | Impeller only: ungrouped p50 8.70, grouped 2.19 | 2026-09-09 | #191207 |
| Real app (Icarus) dragging one icon | Windows; RTX 4070; Skia on 3.44.4, Impeller on 3.47.6, so versions differ | p50 5.65 vs 1.67 ms, p99 8.68 vs 2.88. One static blurred thumbnail costs about 1 ms per frame, which Skia took from its raster cache. Skia had 10-13 ms shader-compile frames a few times a session; Impeller none | 2026-10-05 | #191207 |
| Three backdrop panels | Windows; RTX 4070; 3.50.1 | **GPU** ms per frame: 0.907 vs 0.227 on Skia; 0.469 with a shared key. RenderDoc: 8 resolves vs 0, and 4 full-window redraws vs 1 | 2026-11-27 | #191207 |

### 2b. What the fix PRs changed

| PR | Merged | Shipped | The authors' own measurement | Device-lab dashboards, 10-day medians either side |
|---|---|---|---|---|
| #193427, skip redundant GL state within a pass | 2026-10-02 | 3.50.0 | Impeller on **web** (WebGL 2), not Android: GL calls per frame down 39.7% and 38.8%; raster CPU 13.41 to 12.47 ms and 60.86 to 56.13 ms, 7-8% | No gain on Android GLES: Pixel 7 Pro gallery average 1.89 to 1.95; mokey 8.78 to 9.49. Windows gallery 1.32 to 1.24 |
| #193922, same for sampler parameters (split out) | 2026-10-14 | not in the 3.50.0 notes | Call counts on web | Flat (Pixel 1.95 to 1.97, mokey 9.43 to 9.62) |
| #193875, reject known-bad Vulkan drivers before building a full Vulkan context | 2026-10-08 | 3.50.0 | **None given** | No change expected or seen: mokey is not on the reject list (GLES startup 474 to 479 ms) |
| #185723, link GLES programs on the IO thread | 2026-07-23 | 3.50.0 | gaaclarke, Pixel 4a, GLES: first frame rasterized 1,320 to 615 ms, framework init 60 ms slower. Author, a Tizen TV: boot 4 s to 2 s | mokey GLES 1,781 to 571 ms; Windows 1,648 to 632 ms (section 4a) |
| #197674, pack the glyph hash key | 2026-12-02 | after 3.50.0 | Text raster about 12% lower, Redmi Note 9 | mokey text-list 3.17 to 3.09 ms |
| #197416, survive a failed atlas resize | 2026-12-01 | after 3.50.0 | A robustness fix; claims no speed gain | not isolated |
| #191838, blur groups filter only the union of their regions | 2026-09-03 | 3.50.0 | None in the PR. The #191207 reporter saw no change in his scene | not isolated |
| #192124, linear and radial gradients in the single-pass SDF shader | 2026-09-03 | 3.50.0 | Windows VM: linear gradient p50 19.1 to 5.67 ms; **Skia 1.73** | not isolated |

So for the "GLES re-issues all state" diagnosis: the redundancy was
real and is gone, but the fix did not close the gap where it was
re-measured (Mali-G31; the lab's Pixel and mokey). No one re-measured
the Adreno 610 that motivated it.

### 2c. Causes, each tied to its source

| Cause | Backend | Evidence |
|---|---|---|
| **Pass breaks.** A backdrop read, or an advanced blend without framebuffer fetch, ends the pass; the old contents are then redrawn full size into a new 4x MSAA pass, and clips are replayed. The code comment says redrawing is cheaper than storing and loading MSAA textures | all | `engine/src/flutter/impeller/display_list/canvas.cc:2589-2740`; RenderDoc counts in #191207 |
| If the root pass needs a readback, the **whole frame** goes to an offscreen MSAA target and is blitted to the screen at the end | all | `canvas.cc:1759-1772, 2801-2804` |
| **Destination reads.** With framebuffer fetch no pass break is needed for advanced blends. Vulkan does it with an input attachment that is also the colour attachment (a subpass self-dependency); disabled on Adreno 630 and older and on **all PowerVR** | Vulkan | `engine/src/flutter/impeller/renderer/backend/vulkan/workarounds_vk.cc:10-30`, `capabilities_vk.cc:925-928`, `render_pass_builder_vk.cc:188-193`; `docs/engine/impeller/docs/blending.md:83-100` |
| **MSAA resolve on Vulkan** is a resolve attachment of the render pass, so it is part of the pass itself; the multisample and depth-stencil targets are transient (lazily allocated) **only if** the driver offers such memory, otherwise fully resident. Offscreen MSAA is always on | Vulkan | `render_pass_builder_vk.cc:140-195`; `allocator_vk.cc:165-166,218-245,277-290`; `capabilities_vk.cc:732-739` |
| **MSAA resolve on GLES** is cheap only with `EXT_multisampled_render_to_texture`. Without it, ES 3 devices still get 4x offscreen MSAA and a blit resolve | GLES | `engine/src/flutter/impeller/renderer/backend/gles/capabilities_gles.cc:220-234`; #187009 (2026-11-29) |
| **GL state and upload cost per draw**: measured on Adreno 610, Mali-G57 | GLES | #192147, #195767 |
| **Glyph preparation every frame**, even with a warm atlas; Skia reuses prepared text | all in code, measured on GLES | #195767 (2026-11-18, 2026-11-27) |
| **No raster cache**: on the G57, drawing static cards from a captured image cut Impeller from 6.96 to 3.92 ms, and Skia's 3.63 to 3.47. So redrawing static content is most of that gap | GLES | #195767 (2026-11-27) |
| **CPU tessellation of complex paths** each frame, removed in 2024 by stencil-then-cover. It had been blocked: clips used the stencil buffer, and storing a depth buffer across pass breaks was judged too costly. Solved by moving clips to depth and replaying them after a break | all | #123671 (closed 2024-03-12); #143077 |
| Primitive restart is disabled on all Adreno for speed | Vulkan | `workarounds_vk.h:14-18` |
| Profile engines emit a GL debug group per draw, which inflates GLES numbers taken in profile mode: 20.5 vs 12.0 ms on one scene | GLES | `engine/src/flutter/impeller/tools/args.gni:9-10`; #192147 |

### 2d. Which Android devices get Vulkan (checkout of 2026-12-22)

Order of the checks: Android 9 and older run **Skia** (API below 29,
also Vivante GPUs). Otherwise Impeller, on Vulkan unless one of these
sends it to GLES:
- the emulator; Huawei; MediaTek with a vendor partition below API 31;
  a list of 15 boards, mostly Exynos up to 9825
  (`engine/src/flutter/shell/platform/android/android_context_dynamic_impeller.cc:23-160`);
- by GPU: **Adreno 650 and older**; Mali-G72; Maleoon; Samsung Xclipse
  without Vulkan 1.3; PowerVR older than CXT; Pixel 10 with an old driver
  (`engine/src/flutter/impeller/renderer/backend/vulkan/driver_info_vk.cc:378-440`);
- no Vulkan 1.1 or a missing extension.

Backend selection for API below 29:
`engine/src/flutter/shell/platform/android/flutter_main.cc:34,294-300`.

- The Adreno rule is recent: on 3.35.7 these GPUs ran Vulkan, on 3.44
  they run GLES (#193502). So for a large class of 2017-2020 phones the
  move was from Vulkan back to the backend that measures 1.4-1.8x
  slower in the lab. The reason was correctness: the maintainer gave up
  on GPUs with incomplete framebuffer fetch (#178498, 2025-11). No
  performance figure was given for the trade in #178498 or #178285.
- No source found for what share of devices ends up on each backend. The
  shares in `docs/engine/impeller/docs/android.md` (77% with Vulkan 1.1)
  predate the reject list.

Verdict (revised in the second pass):
- iOS/Metal: **ahead** on average in 2023 to early 2024, **behind** on
  the team's own benchmark from February to October 2024, unknown since,
  because no Skia baseline has existed after that.
- macOS/Metal: **parity** on average (2026-12), behind in 2026-04.
- Android/Vulkan, Pixel 7 Pro and the low-end lab phone: **parity to
  slightly ahead** on ordinary UI transitions; **behind by 2-4x** on
  scenes of animated opacity, colour filters and stacked backdrop blurs
  on the low-end phone; **ahead by 1.5-2x** on gradients and curves.
  These comparisons date from July 2024.
- Vulkan user reports are fewer and weaker than the GLES ones: #192364
  shrank on retest; #148493 closed after the team measured 2-3 ms frames
  on the reported phone (Adreno 645L, 2024-05-31), though the same
  comment found dropped frames in the animated-opacity benchmark there.
- Android/GLES: **behind**, 1.2-1.4x on average in the lab (2023-2024) and
  1.3-4x on p50 in careful 2026 user reports. Still open in December 2026.
- Windows/GLES via ANGLE: **behind**, 1.4-1.6x on average in the lab,
  more in blur-heavy user scenes.

## 3. Worst frame and percentiles

| Fact | Source |
|---|---|
| Team: Skia compiles shaders during frames, which makes its worst frames worse. Impeller wins on worst frame (no numbers) | FAQ lines 239-240, 263-265 |
| Skia's raster cache also caused worst-frame swings. Disabling picture-complexity caching cut the fullscreen-textfield worst frame by about 250-325 ms but cost about 2.5 ms of complex-layout p90; GPU time and memory were lower without it. This caching was deliberately not ported to Impeller | jonahwilliams, #131206 (2023-07-24) |
| Team dashboards support the FAQ on worst frame on every platform with a real Skia baseline, and on p99 everywhere but iPhone 11 from February 2024 and near parity for GLES on the Pixel (section 2a) | flutter-flutter-perf.luci.app, read 2026-12-22 |
| Counter-evidence, both GLES: p99 2.3-3x Skia (#197281); 99% vs 34% of frames over budget in a blur scene (#192147) | as cited |
| macOS M1 Pro, 3.47.9 Metal: worst raster per route change 142-144 ms vs 27-57 ms on Skia (medians of only 4-6 samples; user report; no team comment), spent in `waitUntilScheduled` in `presentSurfaces`. Suspected surface reallocation. Open | #197987 (2026-12-05) |

## 4. Startup, memory, binary size

| Fact | Source |
|---|---|
| Binary: Impeller adds about 100 KB per architecture, compressed, shaders included. Removing Skia GPU shrinks the engine 17% (engine PR #52748) | FAQ lines 122-123, 268-278 |
| Specialization constants: about 350 KB less uncompressed on iOS (2024-02) | 3.19 post |
| iOS memory (3.10, 2023-05-10): fewer passes and intermediate targets, plus lossy texture compression. Wonderous "pull quote" screen "almost in half" | flutter.dev/blog/whats-new-in-flutter-3-10 |
| Android memory (user reports, 2025-11 to 2026-11): on **Vulkan**, GL mtrack up to about 3.5 GB (models not named), and 928 MB idle on a Z Fold 7 (3.44.4) from offscreen targets whose size changes every frame (blur, saveLayer, backdrop). The render-target cache matches exact size only, and a backdrop read allocates a second MSAA target. On **GLES** (Galaxy A04, 3.41.8 and 3.50.0) Impeller's counter grows 5-8x faster than Skia's, but that counter does not track resident memory: total memory stayed flat. No same-device Vulkan-against-Skia figure is given | #178264 |
| Render-target cache keeps unused targets 4 frames | `engine/src/flutter/impeller/entity/render_target_cache.h:17-22` |
| Android cold start (user reports, Sep 2025 to Oct 2026): often slower on Impeller; roughly even on Pixel 6. Low-end GLES: 3.2-3.6 s vs 0.7-0.9 s (Tab A7 Lite), and 5.5 s vs 1.5 s (A12), with `LinkProgram` calls of 90-110 ms before the first frame. chinmaygarde (2025-09-22) blamed pipeline initialization and said work was planned. Open | #175577 |
| 3.35 to 3.44 regression: Adreno ≤650 build a Vulkan context, then fall back to GLES (+44 ms probe, +91 ms pipelines). Slow cold starts in Play Vitals rose from 4.71% to 8.44%. These figures are one app on one phone (Redmi Note 10, 3.44.9); cold start was 877 and 838 ms vs 770 and 761 on Skia. Closed by PR #193875 (3.50.0), with no measurement after | #193502 |
| Vulkan context reuse PR gave about 1.17x on time to first frame, then was reverted | PR #166784 / #166938 |

### 4a. Startup and memory on the team's dashboards

Same source and method as 2a; time to first frame rasterized, ms.

| Platform, test | Skia | Impeller | Later |
|---|---|---|---|
| Android/**Vulkan**, mokey, complex layout: before and after the 2024-07 switch | 403 | **1,029** | 462 (2024-09), 1,895 (2025-03), 643 (2025-06), 539 (2026-12) |
| Android/**Vulkan**, mokey, old gallery | 556 | **1,036** | 539 (2024-09), 1,909 (2025-03), 725 (2025-06), 695 (2026-12) |
| Android/**GLES**, mokey, complex layout | no Skia run of the same date | 1,781 (2026-07) | 571 after #185723, 441 (2026-12) |
| macOS/Metal, complex layout (2026-04-15; explicit Skia) | 152 | 200 | 2026-12: 80 vs 93 |
| Windows/ANGLE, complex layout: before and after the switch of June 2026 | 108 (2026-05), 62 (2026-06) | **1,490** (2026-07-01) | 632 after #185723, 249 (2026-12) |

- The Windows switch date is inferred from the step in the trace, in
  line with 3.47 making Impeller the default there.
- On Vulkan the switch cost 1.9-2.6x on first frame on a low-end phone. The
  number has moved up and down since, and in December 2026 is still
  above the 2024 Skia value (539 vs 403), if the device setup did not
  change. Causes of the individual steps not traced.
- With the IO-thread fix, GLES now starts faster than Vulkan on the
  same phone (441 vs 539 ms).

Memory of the whole process on mokey, Vulkan, `end-median` in MB
(`total_kb` in `dev/devicelab/lib/tasks/perf_tests.dart:2376-2378`,
divided by 1000), Skia 2024-07-10 to 07-24 against Impeller 2024-07-29 to
08-12:

| Test | Skia | Impeller Vulkan | Dec 2026 |
|---|---|---|---|
| complex layout scroll | 93.2 | 60.5 | 74.6 |
| gallery navigation | 188.5 | 86.3 | 102.9 |
| gallery back button | 95.5 | **146.6** | 91.1 |
| gallery image cache | 57.4 | 54.9 | 62.0 |

So on Vulkan the team's own numbers favour Impeller in three of four
tests at the switch. The user reports of huge Vulkan memory concern
offscreen targets whose size changes every frame, which these tests do
not exercise (inference).

Verdict:
- Binary size: **ahead**.
- Memory: **ahead** on iOS (team data). On Android/Vulkan, **ahead** in
  three of four lab tests, **contested** by user reports with blur and
  saveLayer. On Android/GLES, only user reports.
- Startup: **behind** on every platform with a comparison (none found
  for iOS): Android
  Vulkan, Android GLES (users; the team acknowledges it), macOS and
  Windows (lab).

## 5. Slow effects per engine

- **Skia:**
  - a new shader combination at first use;
  - novel complex paths (CPU masks, fast once cached) (#143077);
  - raster-cache churn (#131206).
- **Impeller:**
  - Each backdrop, and each filtered saveLayer, ends the render pass
    (`FlipBackdrop`). Framebuffer fetch is used only for the last
    backdrop with a single pass
    (`engine/src/flutter/impeller/display_list/canvas.cc:1964-1985`).
  - Generic-geometry Gaussian blur; only rect, rrect and rsuperellipse
    have analytic blur (`entity/contents/solid_rrect_blur_contents.*`,
    `solid_rsuperellipse_blur_contents.*`; #169423).
  - Text shadows, and CPU work on the glyph atlas (#195767, #116815).
    Emoji: atlas overflow made emoji lists janky on iOS until updates of
    sub-regions landed (#138798, closed 2024-05-17; no numbers).
  - On desktop only, simple shapes with an image, sweep or conical
    gradient, or shader paint: three passes instead of one (#192994).
    SDF rendering is on by default for Windows and Linux and off on
    Android.
  - Advanced blends before framebuffer fetch.
  - Path tessellation before stencil-then-cover.
  - `drawImageRect` with a colour filter lowered to a saveLayer
    (#165998).
  - Opacity layers applied per item (engine #40101).
  - GLES draw overhead (#192147).

## Retention

| What | Source |
|---|---|
| Flutter's raster cache is **off for every Impeller surface**: `EnableRasterCache()` returns false. It is compiled out in `SLIMPELLER` builds | `engine/src/flutter/shell/gpu/gpu_surface_metal_impeller.mm:372`, `gpu_surface_vulkan_impeller.cc:288`, `gpu_surface_gl_impeller.cc:170`; `flow/raster_cache.cc:5`; `common/config.gni:67` |
| Why: unpredictable frame times, unmeasured GPU and VRAM cost, unmaintainable heuristics. Not ported to Impeller, and proposed for removal from Skia: the charter's "cache added then restricted" case | #131206 |
| Effect: `RepaintBoundary` changes neither raster time nor memory under Impeller | #178264 |
| A contributor (2026-12-02): general engine raster caching is not being pursued | #195767 |
| Partial repaint only when damage is ≤70% of width or height (the resolve-texture and blit overhead) | `engine/src/flutter/flow/compositor_context.cc:198-225` |
| Backdrop reuse **within a frame only**: the same `backdrop_id` shares one texture; if the filters are equal, one filter pass runs over the union of their coverage | `canvas.cc:1944-2020`; #156455 |
| `TextShadowCache`: keyed by text fingerprint, sigma, colour and scale; kept 240 frames after last use; LRU within a byte budget. Its own comment: not "substantially better" than Skia | `engine/src/flutter/impeller/entity/contents/text_shadow_cache.h:52-69,129` |
| Pipelines are kept per descriptor; a Vulkan pipeline cache persists on disk | `pipeline_library_vk.h:45` |
| No cross-frame tessellation cache found; stencil-then-cover cut per-frame CPU cost | #143077 |
| Glyph atlas kept across frames and grown in place (engine #52849); it was once rebuilt per pass (#116815) | as cited |

Inference: under Impeller, animating opacity or transform over a
subtree re-renders the subtree every frame. Blur results are never
reused across frames, except text shadows.

## Looked for and not found

- GPU time under Skia (the dashboards record 0), and any real Skia
  baseline on phones after 2024-10.
- A Skia comparison in `dev/benchmarks/macrobenchmarks` or
  `impeller/geometry/geometry_benchmarks.cc`: both are
  renderer-neutral or Impeller-only micro-benchmarks.
- An independent multi-device benchmark.
- Talk numbers (youtube.com/watch?v=gKrYWC_SDxQ, not watched).
- Published team numbers for Android after 3.19 (the dashboards are the
  only ones).
- A Vulkan report from a user with a clean same-device percentile
  comparison against Skia, as exists for GLES.
- An explicit team statement that the raster cache is off under
  Impeller by design.
- The Medium post (403).

## Contradictions between sources

- **Corrected from the first pass.** It said #197674 and #197416 closed
  about 60% of the text gap. The 60.64% belongs to four draft prototypes
  that were closed unmerged (#197830, #197831, #197501, #197850), on a
  Mali-G57. What landed is credited with about 12%, by its author
  (#195767, 2026-12-03; #197674).
- The FAQ and the 3.22 post (faster on average, p90 and p99) against the
  team's dashboards: p90 on the Pixel 7 Pro was worse than Skia's in
  most windows read (better only in February 2024), and the iPhone 11 average was worse from February
  2024. Worst frame agrees.
- #192147 blames redundant GL state for "the whole gap"; #195767 and the
  dashboards show no Android gain from removing it.
- 3.47 post: Impeller on Windows and Linux targets Vulkan. Issues, the
  checkout and team comments: Windows runs GLES through ANGLE, and a
  Vulkan renderer there is only an option (#191207, 2026-09-09).
- `docs/engine/impeller/docs/blending.md` lists all PowerVR as lacking
  framebuffer fetch, and Adreno 630 and older; the reject list now keeps
  Adreno up to 650 off Vulkan altogether.

- FAQ lines 239-240 (faster on average and worst frame) against the
  2026 GLES and mid-range reports. Probably different device
  populations.
- docs.flutter.dev (2026-08-21) says Impeller "builds all pipeline
  state objects upfront". The checkout creates non-default variants
  lazily.
- Fallback for devices without Vulkan:
  - the 3.27 post says Skia;
  - the 3.29 post says Impeller GLES;
  - `docs/engine/impeller/docs/android.md:5-6` (stale) says Skia GLES.
- #192364: the reporter's retest halved the gap, and the problem did
  not reproduce in profile builds.

## Leads for other areas

- `flutter-framework`: `BackdropGroup`; no raster cache under
  Impeller; `RepaintBoundary` has no raster effect.
- `impeller-design`:
  - `FlipBackdrop` and framebuffer-fetch gating;
  - analytic blur contents and `uber_sdf_contents.*`;
  - the blur's 1/8 downsample (engine #50363);
  - the opacity peephole (#40101, #52707).
- `skia-layers`: Skia's mask and distance-field caching (#143077).
- Synthesis: the cost centre is the count and size churn of offscreen
  passes, not shader count. Impeller gave up cross-frame retention.

## Not established

- Impeller against Skia on phones since late 2024: neither renderer's
  later improvement can be compared, because the lab's baselines
  silently became Impeller.
- Why iPhone 11 raster times stepped up in mid-February 2024, and how
  much of them is waiting for the display.
- GPU time or energy against Skia on any Vulkan phone, and any
  measurement on Vulkan of the cost of one extra pass, one MSAA resolve
  or one destination read. The causes in 2c are read from code and from
  GLES and ANGLE captures.
- The effect of #193875 on the devices it is for, and of #193427 on
  Adreno 610.
- What moved Vulkan first-frame time between 2024-08 and 2025-06, and
  why the colour-filter cache scene slowed after the switch.
- The commit that flipped the Android default in July 2024; its date is
  inferred from the traces.
- Talk numbers (youtube.com/watch?v=gKrYWC_SDxQ) and the Medium post.
