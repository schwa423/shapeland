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
| GLES (3.44.9, Sep 2026): default pipelines are linked synchronously on the raster thread before the first frame, about 91 ms on an Adreno 612. PR #185723 (moving this to the IO thread) was on master but not in 3.47.x. | #193502 (2026-09-29) |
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
| Vulkan backend "feature complete" in 3.22, with performance called "acceptable" | 2024-05 | flutter.dev/blog/whats-new-in-flutter-3-22 |
| "Impeller outperforms the old renderer" in worst frame and on average. No numbers | FAQ, 3.22-era text | FAQ lines 239-240 |
| The 3.27 post (Android default) and the 3.29 post (GLES fallback) give no numbers | 2024-12-11, 2025-02-12 | flutter.dev/blog/whats-new-in-flutter-3-27, -3-29 |
| Engine member: automated perf tests show Impeller generally beating Skia | gaaclarke, 2026-09-14 | #192364 |

Dashboards: `docs/engine/impeller/docs/benchmarks.md:1-39` lists
Skia-against-Impeller dashboards at flutter-flutter-perf.skia.org.
Not fetched (JS app). Caution, inferred from the checkout: the "Skia"
baseline tasks pass no Impeller flag (e.g.
`dev/devicelab/bin/tasks/new_gallery__transition_perf.dart`), and
`--no-enable-impeller` is passed only when `enableImpeller == false`
(`dev/devicelab/lib/tasks/gallery.dart:139-140`,
`perf_tests.dart:1064-1065`). So the baselines are probably no longer
Skia on Android since 3.27, nor on iOS since 3.29.

### Issue-tracker reports, by workload

| Workload | Device / backend / release | Result | Date | Source |
|---|---|---|---|---|
| 5 BackdropFilters in a list | iPhone 12; 3.7-3.10 | Raster about 16 ms vs 6 ms on Skia. Diagnosis: each backdrop ends the pass, snapshots, blurs and redraws, with no reuse across non-overlapping regions. Fixed by engine#42039 | 2023-05 | #126353 |
| Paths (Rive, Lottie) | Pixel 7 Pro, iPhone 12 mini | Rive: Skia 5.1 ms/frame; Impeller 43.7 ms before stencil-then-cover (StC), 10.6 ms after. Before StC, ~80% of Impeller raster time was path work (~50% in libtess). Skia spent >90% on CPU distance-field and AA masks: fast once cached, slow while warming | 2024-02 to 05 | #143077 |
| Image resize | Pixel 8 emulator; 3.24 | 21-28 s vs 0.5 s on Skia (CPU resize path). Moving to GPU resize (engine#54606) brought it to 0.67-0.76 s, still slower than Skia | 2024-08 | #153623 |
| Many blur widgets | iPhone X; 3.26 | Fixed by `backdropKey` / `BackdropGroup` (PR #157278). No numbers | 2024-10 | #156455 |
| Asymmetric rrect blur | Adreno 740, Pixel 6a; 3.29-3.32 | Stutters on Impeller, steady 60 fps on Skia. Diagnosis: misses the analytic fast path and falls back to a generic Gaussian. Open | 2025-05 | #169423 |
| Text list fast scroll | S10+, A52, Pixel 9 Pro, S25 | "Visibly worse"; GPUWatch about 50% vs 5-20% on Skia. Open | 2025-05 to 2026-02 | #168788 |
| Backdrop macrobenchmark | S10+; 3.35 | Impeller raster worse (traces only). Open | 2025-09 | #174984 |
| Cards / blur / all effects | Adreno 610, GLES; 3.47.2 | p50 raster 8.5/3.4, 28.8/8.7 and 41.7/10.3 ms (Impeller/Skia). Causes: GL state reissued per draw, with no shadowing; 5 backdrops make ~9.35 passes per frame. Fix PR #193427 | 2026-09-02 | #192147, #187009 |
| Scroll | Adreno 506, GLES and Vulkan; 3.41-3.44 | About 30 fps vs 55 fps on Skia. On Mesa freedreno the cause was 4x MSAA without MSRTT; at 1 sample, 58.3 fps vs Skia's 58.7 | 2026-05 to 11 | #187009 |
| POS app | Adreno 702, Vulkan; 3.47.2 | Worst raster 202 vs 57 ms; a retest gave 150 vs 73; not reproducible in profile builds | 2026-09 | #192364 |
| Cards + text | Mali-G31/G57/G71, GLES; 3.44-3.50 | p50 about 1.9-2.4x Skia; `ReactorGLES::React` dominates. Glyph-atlas CPU work is suspected. Master changes #197674 and #197416 closed about 60% of the text gap. P1, open | 2026-11/12 | #195767 |
| Minimal repro | PowerVR BXM-4-64, GLES; 3.47.9 | Average raster 1.29-1.87x Skia; p99 2.3-3.0x | 2026-11-24 | #197281 |
| FragmentShader rect | Windows | 3 passes and 2 MSAA resolves; 30 ms vs 2.7 ms on Skia (title only) | 2026 | #192994 |
| Backdrop blur | Windows | Higher raster cost than Skia; bounded blur loses the grouping benefit (title only) | 2026 | #191207 |

Verdict:
- Metal and Pixel-class Vulkan: **ahead or at parity**, on team data
  only.
- Mid-range Vulkan: **mixed**; some reports the team could not
  reproduce (#148493, 2-3 ms frames at 144 Hz).
- GLES fallback on weak GPUs: **behind**, by 1.3-4x on p50, in
  several careful 2026 reports. Partly fixed; open as of December
  2026.

## 3. Worst frame and percentiles

| Fact | Source |
|---|---|
| Team: Skia compiles shaders during frames, which makes its worst frames worse. Impeller wins on worst frame (no numbers) | FAQ lines 239-240, 263-265 |
| Skia's raster cache also caused worst-frame swings. Disabling picture-complexity caching cut the fullscreen-textfield worst frame by about 250-325 ms but cost about 2.5 ms of complex-layout p90; GPU time and memory were lower without it. This caching was deliberately not ported to Impeller | jonahwilliams, #131206 (2023-07-24) |
| Counter-evidence: p99 2.3-3x Skia (#197281); 99% vs 34% of frames over budget in a blur scene (#192147) | as cited |
| macOS M1 Pro, 3.47.9 Metal: worst raster per route change 142-144 ms vs 27-57 ms on Skia, spent in `waitUntilScheduled` in `presentSurfaces`. Suspected surface reallocation. Open | #197987 (2026-12-05) |

## 4. Startup, memory, binary size

| Fact | Source |
|---|---|
| Binary: Impeller adds about 100 KB per architecture, compressed, shaders included. Removing Skia GPU shrinks the engine 17% (engine PR #52748) | FAQ lines 122-123, 268-278 |
| Specialization constants: about 350 KB less uncompressed on iOS (2024-02) | 3.19 post |
| iOS memory (3.10, 2023-05-10): fewer passes and intermediate targets, plus lossy texture compression. Wonderous "pull quote" screen "almost in half" | flutter.dev/blog/whats-new-in-flutter-3-10 |
| Android memory (user reports, 2025-11 to 2026-11): GL mtrack up to about 3.5 GB; 928 MB idle on a Z Fold 7 from offscreen targets whose size changes every frame (blur, saveLayer, backdrop). The render-target cache matches exact size only, and a backdrop read allocates a second MSAA target. On GLES, Impeller's counter grows 5-8x faster than Skia's | #178264 |
| Render-target cache keeps unused targets 4 frames | `engine/src/flutter/impeller/entity/render_target_cache.h:17-22` |
| Android cold start (user reports, Sep 2025 to Oct 2026): often slower on Impeller; roughly even on Pixel 6. Low-end GLES: 3.2-3.6 s vs 0.7-0.9 s (Tab A7 Lite), and 5.5 s vs 1.5 s (A12), with `LinkProgram` calls of 90-110 ms before the first frame. chinmaygarde (2025-09-22) blamed pipeline initialization and said work was planned. Open | #175577 |
| 3.35 to 3.44 regression: Adreno ≤650 build a Vulkan context, then fall back to GLES (+44 ms probe, +91 ms pipelines). Slow cold starts in Play Vitals rose from 4.71% to 8.44%. Fix PR #193875 | #193502 |
| Vulkan context reuse PR gave about 1.17x on time to first frame, then was reverted | PR #166784 / #166938 |

Verdict:
- Binary size: **ahead**.
- Memory: **ahead** on iOS (team data); **contested** on Android
  (users).
- Startup: **behind** on Android GLES and low-end devices (users; the
  team acknowledges it).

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

- Dashboard numbers (JS app, not fetched).
- An independent multi-device benchmark.
- Talk numbers (youtube.com/watch?v=gKrYWC_SDxQ, not watched).
- Team Android Impeller-against-Skia numbers after 3.19.
- The merged status and effect of PRs #193427, #193875 and #185723.
- The bodies of #191207 and #192994.
- An explicit team statement that the raster cache is off under
  Impeller by design.
- The Medium post (403).

## Contradictions between sources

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

## Where I stopped

Interrupted by an app restart. Covered: the FAQ and the benchmarks
doc, the Impeller paths for raster cache, pipelines, backdrop and
text shadow in the checkout, release posts 3.10, 3.13, 3.16, 3.19,
3.22, 3.27 and 3.29, docs.flutter.dev/perf/impeller, and issues
#126353, #143077, #153623, #156455, #169423, #168788, #174984, #187009,
#192147, #192364, #195767, #197281, #197987, #148493, #175577, #193502,
#178264 and #131206.

Planned next:
- whether PRs #193427, #193875 and #185723 merged, and with what
  effect;
- the bodies of #191207 and #192994;
- #123671 (saveLayer split into several passes);
- #116815 and #138798 (text);
- release notes for 3.32-3.50 (docs.flutter.dev/release/release-notes)
  on Impeller performance;
- the dashboard pages in benchmarks.md;
- `dev/benchmarks/macrobenchmarks/lib/src/*.dart` (one definition
  each for backdrop_filter, rrect_blur, path_tessellation, text);
- `engine/src/flutter/impeller/geometry/geometry_benchmarks.cc` for
  any Skia comparison.
