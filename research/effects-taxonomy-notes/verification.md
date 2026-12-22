# Effects taxonomy notes: verification

Status: complete for the 42 claims and the contradictions that bear on a
decision (2026-12-22). Nothing was built or run.

**Checkouts**: `SKIA` 152a825, `FLUTTER` 31362466, `FUCHSIA` e96bde933af
(public tree). `ENG` = `FLUTTER/engine/src/flutter`, `IMP` = `ENG/impeller`.
**AOSP** = branch `android17-qpr2-release` ([17Q2] below), files from
android.googlesource.com. **CR** = Chromium at 115c3d56, the commit
`chrome.md` cites. `#N` = flutter/flutter, `E#N` = flutter/engine.

**How sources were read.** Raw in every case: files, JSON, or page source
with the tags stripped. No summarizing fetch was used. Dashboard numbers were
queried again and the medians recomputed. Verdict "confirmed" means the source
says it, not that the source is right.

**Notes prefixes** as in `gap-pass.md`: ID impeller-design, IS impeller-speed,
SP skia-paint, SL skia-layers, AN android, CH chrome, FF flutter-framework,
FC fuchsia-ca-css, VE vello.

**Counts**: confirmed 29, confirmed with a correction or addition 12 (1, 4, 10,
14, 15, 16, 21, 25, 32, 37, 38, 39), refuted 0, not settled 1 (42, source closed). Refutations fell on statements in the
notes outside the 42; they are in sections 2 and 3.

## 1. Verdicts by claim

### Impeller against Skia: speed

| # | Verdict | Source and what it shows |
|---|---|---|
| 1 | Confirmed with a correction | Dashboard JSON, recomputed; Pixel 7 Pro, **Vulkan**. Table 1a. p99 is 36 to 56% lower ("about half" is fair). Worst frame is 22% better in 2023-10 and 43 to 67% better later, so "much better" holds only from 2024. Backend: the Impeller task sets the renderer on, the other passes no flag, and forced GLES is a separate trace |
| 2 | Confirmed; the switch dates stay inferred | Traces converge: Pixel 7 Pro, week of 2024-08-05, 2.48 against 2.55 ms average; iPhone 11, 3.68 against 5.39 on 2024-10-01 and 5.42 against 5.41 on 2024-10-16. #183663 (merged 2026-03-14) made the macOS scroll test explicitly Skia, to avoid duplicates when desktop moved. `FLUTTER/.ci.yaml` near 3382 still carries "Skia" comments |
| 3 | Confirmed for the numbers; **the phone's GPU is not settled** | Recomputed, table 1b. That it ran Vulkan is inferred, but well supported: its default trace matches the Impeller trace (5.08 ms) and not forced GLES (8.61) |
| 4 | Confirmed with a correction | `ENG/shell/common/rasterizer.cc:276`; `FLUTTER/packages/flutter_driver/lib/src/driver/timeline_summary.dart:48`. Skia runs report GPU time 0 on iOS; on Android and macOS the value is **absent**, not 0 |
| 5 | Confirmed, with new evidence | **Metal.** Table 1c. Impeller's GPU time stayed flat over the February 2024 step (1.46 to 1.43 ms) while raster-thread time doubled, so the step is not GPU work. That supports the "waiting for the display" reading without proving it. macOS average was still behind on 2026-04-15 (1.22 against 1.54) and level by 2026-12 |
| 6 | Confirmed | flutter.dev 3.13 post: "around half", iPhone 11 average, **Metal**. 3.22 post: Vulkan better on average, p90, p99, no numbers; the dashboards contradict it on p90 (claim 1). `FLUTTER/docs/engine/impeller/docs/faq.md:239-240`: undated |
| 7 | Confirmed | Comment of 2024-04-02, in both #143077 and #134432: iPhone 12 mini, profile mode, so **Metal**. Skia's 5.1 ms was with its raster cache |
| 8 | Confirmed (recomputed) | Low-end lab phone, table 1d. Memory medians reproduce to within 0.2 MB: Impeller lower in three of four at the switch |
| 9 | Confirmed; "the only" is an absence claim | #192364 (Adreno 702, open): worst raster frame 47.7 to 59.3 ms on Skia against 174 to 235 first; 72.6 against 150.1 on retest; profile build 35.2 against 41.5. #148493 (closed): a team member with the same phone saw dropped frames only in heavy benchmarks, no faster on the old renderer |
| 10 | **Confirmed with a material correction** | #131567, iPhone 13 Pro, **Metal**. Measured with **wide gamut on**. The author later found that dropping the redraw wins **only with texture reuse** and is much worse without it (about 12 ms before, under 8 ms on the branch). A team member reported different numbers and asked for traces; nobody refuted it. Texture recycling has since landed (E#44527), so the figure describes 2023 code |

Table 1a, ms, Skia / Impeller Vulkan:

| Window | Average | p90 | p99 | Worst |
|---|---|---|---|---|
| 2023-10-01, 7 d | 2.46 / 2.35 | 3.36 / 4.01 | 12.62 / 6.81 | 90.9 / 71.0 |
| 2024-02-01, 14 d | 2.50 / 1.95 | 3.37 / 3.23 | 13.47 / 6.69 | 94.0 / 53.9 |
| 2024-05-01, 7 d | 2.53 / 2.25 | 3.36 / 3.39 | 14.61 / 6.46 | 93.0 / 31.0 |
| 2024-07-01, 7 d | 2.46 / 2.51 | 3.33 / 3.83 | 12.61 / 8.03 | 81.2 / 37.5 |

Table 1b, low-end phone, average ms, six days before / week after the switch:

| Test | Before | After | December 2026 |
|---|---|---|---|
| Animated opacity | 5.19 | 19.97 (3.85x) | 10.76 |
| Colour filter and fade | 4.33 | 11.79 (2.7x) | 9.84 |
| Backdrop grid | 110.0 | 230.2 (2.1x) | 185.5 |
| Gradients, two tests | 14.26, 13.90 | 7.54, 7.67 (1.9x, 1.8x better) | 6.11, 6.23 |
| Cubic paths | 7.66 | 5.05 (1.5x better) | 2.50 |

Table 1c, iPhone 11, average ms, Skia / Impeller Metal: 2023-08 5.45 / 3.45;
2024-01 5.27 / 2.90; 2024-02-08 5.48 / 3.73; 2024-02-15 5.66 / 7.94; 2024-07
6.08 / 10.21; 2024-10-01 3.68 / 5.39. Worst frame 3.6 to 11.6 times better in
every window. macOS p99 in 2026-12: 8.91 / 2.70.

Table 1d, time to first frame, ms, before / after / December 2026: complex
layout 405 / 1,025 / 540; old gallery 556 / 1,031 / 694.

### Why Impeller has no raster cache

| # | Verdict | Source and what it shows |
|---|---|---|
| 11 | Confirmed | #131206 (2023-07-24): says the team had already decided not to port it, and lists the faults claimed. **The experiment ran on Skia, not Impeller.** 2.5 ms is p90 raster, complex-layout scroll, SM-A025V; 325 ms is the worst text-field frame, Moto G4 ("250ms+" in a comment). GPU time fell by over 1 ms a frame |
| 12 | Confirmed | `ENG/shell/gpu/gpu_surface_metal_impeller.mm:372`, `gpu_surface_vulkan_impeller.cc:288`, `gpu_surface_gl_impeller.cc:170`; `ENG/common/config.gni:29-31` (argument), `:66-67` (define) |
| 13 | Confirmed | #111691 (link to an internal page, 2023-03-04; "flexible", 2025-01-30); #106839 (2022-06-30) |
| 14 | **Confirmed with a correction** | E#44390: 6.35 to 0.67 ms average raster (Skia without a raster cache: 0.51). Its **author** closed it: a dependency was reverted, it was stale, and invalidation was not robust. The cliff worry there was one reviewer's comment. E#50503 was held for stencil-then-cover and then became redundant |
| 15 | Confirmed with a correction | `IMP/entity/contents/text_shadow_cache.h`: dropped after 240 unused frames, 8 MB budget. PRs #166228 (merged 2025-04-02), #177140, #191325. The last removed the single-glyph case, so the header's paragraph on it is stale |

### Impeller's gaps

| # | Verdict | Source and what it shows |
|---|---|---|
| 16 | Confirmed with a correction (softer wording) | `faq.md:254-262`; #115794 (2023-09-27) says only "might not be a good fit", passing on another's view |
| 17 | Confirmed; no longer memory | `ENG/display_list/effects/`: 8 image filters (blur, dilate, erode, matrix, colour filter, compose, local matrix, runtime effect), 4 colour filters (blend, matrix, two gamma), 6 colour sources (image, 4 gradients, runtime effect), 1 mask filter (blur), no path effect. A runtime effect can express several of the missing ones by hand |
| 18 | Confirmed | E#35426 (2022-08-17); `IMP/display_list/dl_dispatcher.cc:910` (`800 / 600` in integers, so 1) against `ENG/display_list/dl_canvas.h:215-216` and `skia/dl_sk_dispatcher.cc:355` (1.33) |
| 19 | Confirmed | #115794, open since 2022-11-21. `paragraph_skia.cc` says "will not"; #126673, which it cites, does not |
| 20 | Confirmed | `IMP/entity/contents/content_context.cc:539-541`, `display_list/canvas.cc:203`; docs.flutter.dev/perf/antialiasing: 4x MSAA for all rendering, SDFs on by default on desktop and off on mobile because of GPU cost on older phones |

### What each system retains

| # | Verdict | Source and what it shows |
|---|---|---|
| 21 | **Confirmed with a correction** | `SKIA/src/gpu/ganesh/image/GrImageUtils.cpp:749`, `src/gpu/graphite/TextureUtils.cpp:748`, `src/core/SkImageFilterCache.h:60` (32 MB, one evaluation). **The GPU path never had a cross-frame cache**, so it is neither "new" nor "moved": codereview.chromium.org/414483003 (2014), read again raw |
| 22 | Confirmed | `SKIA/include/gpu/graphite/GraphiteTypes.h`; `src/gpu/ganesh/GrBlurUtils.cpp:1172-1229` (axis-aligned, over half visible, exact 2x2, eighth-bit subpixel fraction); `AnalyticRRectBlurMask.cpp`; `graphite/Device.cpp:1680-1681`. The translation and clip apply only to draws on the deferred target, not to offscreen passes |
| 23 | Confirmed | `SKIA/src/gpu/graphite/PipelineManager.cpp` waits on the pipeline; `SharedContext.h:96` stores nothing by default and only Vulkan overrides it; `include/gpu/graphite/precompile/Precompile.h` takes paint options, draw types and pass properties, and says omitted combinations compile inline |
| 24 | Confirmed (headers under `IMP` searched for "cache") | Pipelines, glyphs, render-target allocations (kept 4 frames), images, text shadows, samplers, trig tables. No header for cached geometry, layers, filter results or backdrops. A shared backdrop lives one frame |
| 25 | Confirmed with a correction | `ENG/flow/raster_cache_key.h:84-86`: the key drops translation and keeps the rest of the matrix. `raster_cache_util.h:37`: 3. `layers/opacity_layer.cc`: own threshold is the maximum integer, and **its children are cached only when they cannot take the opacity themselves**. `image_filter_layer.cc:109-148`: filtered output first, else children with the filter applied on draw |
| 26 | Confirmed | CR `direct_renderer.cc:877-903, 1136-1175`; `damage_tracker.cc:465-489`; `compositor_animations.cc:84-90, 445-468`. Reuse needs the backing to have been drawn at the pass's full output rect; a copy request prevents skipping. A `backdrop-filter` using an SVG reference filter does not run on the compositor |
| 27 | Confirmed | [17Q2] `RenderNode.cpp:362-408`, `SkiaPipeline.cpp:81-111`, `BackdropFilterDrawable.cpp`. The filter is compared **by pointer**, so an equal but new filter misses |
| 28 | Confirmed | [17Q2] `Output.cpp:1466-1481`, `SurfaceFlinger.cpp:566-571`, `SkiaRenderEngine.cpp:1509-1600`. Stale blur reuse needs the client to set a target rate **and** a flag |
| 29 | Confirmed | linebender/vello #1137 (merged 2025-08-13), #1611 (merged 2026-05-04), `vello_cpu/CHANGELOG.md` 0.0.8; `vello_common/src/record.rs:1-34` at the pin. Reason given: unused, in the way of other work, the data promising, to be revisited |
| 30 | Confirmed; last point stays an inference | developer.apple.com JSON for `shouldRasterize`, `shadowPath`, `filters`; Core Animation guide: the path shape is used to draw and cache the shadow. The guide lists filter sub-properties as animatable; no page read says where they are evaluated |

### Android composer, backends, Chrome

| # | Verdict | Source and what it shows |
|---|---|---|
| 31 | Confirmed | [17Q2] three composer3 AIDL files read whole: no field or capability for a radius, non-rectangular clip, shadow, blur, free transform or shader. Also there: cursor, sideband, visible and blocking regions, per-frame metadata, lookup tables, picture profile |
| 32 | Confirmed with an addition | [17Q2] `OutputLayer.cpp:1178`; `LayerSnapshotBuilder.cpp:385, 455-461, 1547`; `LayerSnapshot.cpp:681, 731, 741`; `Flattener.cpp:554-571`; `CachedSet.cpp:263-271`; blur in `Output.cpp:889-890, 1008-1034`. **Addition: a layer from an unprivileged owner has its blur ignored once more than 10 blur requests from unprivileged layers have been counted, a side-channel defence** (`Output.cpp:795-822`) |
| 33 | Confirmed for public sources | [17Q2] `Properties.cpp:211-263`; `RenderEngine.h` defaults (GL, Ganesh); rollout flag file for the `cp3a` configuration; `device/google/zumapro` `device.mk:391-396`, opt-in only if the build uses Vulkan. CR `gpu_finch_features.cc:403-413`: Graphite on for Apple and Windows only. Shipped builds may differ |
| 34 | Confirmed | CR `gl_surface_egl_surface_control.cc:342-493`: visibility, z, buffer, crop, destination, orientation, opaque flag, secure flag, colour space and HDR data, frame rate, damage |

### Flatland and Flatland2

| # | Verdict | Source and what it shows |
|---|---|---|
| 35 | Confirmed | `FUCHSIA/sdk/fidl/fuchsia.ui.composition/flatland.fidl`, for example `:667-712, 953-970`; no match for a rounded clip, mask, blur, filter, shadow or backdrop |
| 36 | Confirmed | `flatland2.fidl:81-225, 259-304`; hints are stored in `flatland.cc` and `flatland_session_types.h`, and only a unit test reads them |
| 37 | Confirmed with an addition | `display_compositor.cc:599-633`: all or nothing across **all displays** at once, with a TODO. RFC-0162. "No damage tracking" rests on finding none in `vk_renderer.cc` |

### Vulkan on mobile, and usage

| # | Verdict | Source and what it shows |
|---|---|---|
| 38 | Confirmed with a correction | `IMP/renderer/backend/vulkan/render_pass_builder_vk.cc:188-298`, `workarounds_vk.cc:14-26`. But `driver_info_vk.cc:378-440` now refuses Vulkan **entirely** on Adreno 650 and older and on PowerVR before CXT. So on Android Vulkan the path without destination reads is in practice **newer PowerVR only** (the Pixel 10 family, with driver 25.1 or later) |
| 39 | Confirmed with a correction | `SKIA/src/gpu/graphite/vk/VulkanCaps.cpp:290-301, 1439-1445`; `src/gpu/ganesh/vk/GrVkCaps.cpp:400-428`; [17Q2] `GraphiteGpuContext.cpp:50-52`. The 50 to 60% has no device or date. Graphite applies memoryless MSAA on every vendor; only Ganesh singles out Adreno |
| 40 | Confirmed | `ENG/shell/gpu/gpu_surface_vulkan_impeller.cc:77, 132, 254`; `ENG/shell/platform/android/surface/deferred_root_surface.h:24-26` now **depends** on partial repaint being off |
| 41 | Confirmed | CR `damage_tracker.cc:203-229, 520-531`. The rect is the surface's drawable content rect; a second pass handles damage from removed layers |
| 42 | **Not settled**: not re-checked, source closed to automated reading | chromestatus.com/robots.txt disallows `/data/`. Two of the seven are republished elsewhere and were confirmed raw: backdrop-filter ~40.477%, clip-path ~48.654% (web-platform-dx.github.io). Cite those; attribute the other five to the closed source. All count declarations, not rendering |

## 2. Contradictions settled

### Those that bear on an API or retention decision

| C | Outcome |
|---|---|
| 1, 11 | **The statement exists**: #131206 says it had been decided not to port the raster cache. IS:480 "not found" is wrong. The conversation of PR #122787 holds no such statement (its diff was not read), so drop it as a second source. Percentiles: claim 11 |
| 21 | **Neither side is general.** Redraw against store depends on texture reuse; the case for storing holds only when the target is recycled. One phone, Metal, wide gamut, 2023 (claim 10) |
| 14 | **Skia's one-draw analytic shadow is Ganesh's only.** Graphite does not override `drawShadow`: it gets a tessellated mesh, blur as fallback, and the tessellation cache key needs a Ganesh build (`SKIA/src/utils/SkShadowUtils.cpp:352-388, 612`). So true for HWUI, false for elevation shadows in RenderEngine on Graphite. AN:189-190 needs the condition |
| 13, 18 | Graphite has four strategies (`SKIA/src/gpu/graphite/ResourceTypes.h:59-67`); **on Vulkan always the input attachment**. The two renderers differ on Imagination and both can be right: Graphite's comment says reads are coherent only within the same sample, while Impeller's shader reads all samples (that link is an inference) |
| Follow-up 2 | **Destination reads are not one cost on Adreno.** Ganesh disables them, because they "fail" there (`GrVkCaps.cpp:638-642`), and copies; Graphite uses them with a barrier. This corrects AN:488. Unexplained by either |
| 22 | Metal repaints partially, Vulkan never. #161626 merged 2025-01-16: still a full-size offscreen and a partial blit, now reused. The rule is width at most 70% **or** height at most 70% (`ENG/flow/compositor_context.cc:199-224`), not area |
| 6 | ID is right: a saveLayer is its own target and does not break the parent; a backdrop read does, and so does an advanced blend without fetch |
| 10 | IS is right: finishing onscreen after the last backdrop requires framebuffer fetch, no backdrop left and a single pass on the stack (`IMP/display_list/canvas.cc:1965-1980`) |
| 7 | Both, for different targets: **layers are 4x MSAA, filter passes single-sample**. The 3.35 post has one line, "Removed MSAA from intermediate targets", and does not say which |
| 8 | ID is right: rect, uniform-radius rrect, circle and superellipse are analytic; other solid shapes, unequal corners included, take a mesh (`canvas.cc:791-810`). #169423 is still open, so whether that fixed its slowness is unknown |
| 12 | Two issues, one sample app: #131567 is the pass-overhead measurement; #131568 (contiguous backdrops needing 7 passes) is the motive for sharing |
| 16 | Skia's mirror blur **is implemented** by deferring the tiling (`SKIA/src/core/SkImageFilterTypes.cpp:2677-2681`); the header TODO is stale. Chrome composes a mirror crop for backdrops (CR `skia_renderer.cc:3295`) |
| 17 | Different units. Chrome: 38 settings, against 255 observed pipeline labels. Android 17 QPR2: **120 settings in the main list, 105 compiled in** (counted by script), against 249 labels in the newer list. AN's "24 paint combinations" is not the size of the 17 QPR2 list; its older snapshot could not be fetched |
| 19 | Chrome allows Vulkan on Qualcomm **only** on the Adreno 630 with a driver above 512.444 (CR `gl_switches.cc:830-837`). Impeller does the reverse: newer than 650 only. Do not generalize either to "Adreno and Vulkan" |
| 20 | No conflict; keep the four renderers apart |

### The rest

| C | Outcome |
|---|---|
| 2 | Variants are built on the calling thread since E#52375 (`content_context.cc:201`). Defaults go to a queue, and since #180022 (2026-01-09) a caller that needs a pending one compiles it itself instead of waiting |
| 3 | Both: the 3.13 post lists compute for "a few operations" (E#42192); E#39543 was test only; at head only test compute shaders remain |
| 4 | iPhone 12 mini, Metal (claim 7) |
| 5 | Both: 1 to 1/16, with 1/8 kept until the kernel passes 41 taps (`gaussian_blur_filter_contents.cc:754-781`) |
| 9, 24 | On by default for macOS, Windows and Linux; opt-in on phones. The 3.47 post makes Impeller the desktop default |
| 15 | The guess is refuted: nothing in `ENG` uses the scaled backdrop layer. Chrome does |
| 26 | Both: the draft's page carries "First Public Working Draft, 18 November 2026" and says the Backdrop Root lacks consensus |
| 28 | `config.gni:29-31` is the argument, `:66-67` the define |
| 30 | Android's table still marks `setMaskFilter` unsupported. [17Q2] `jni/Paint.cpp:945` sets it on the Skia paint without a check, so the row looks stale; no test was run |
| 34, 35 | Use the second, exact version; the RFC states intent, the GPU path does more |
| 23 | `IMP/README.md:189, 217`: default on Android since 3.27, trying Vulkan first; the FAQ is older text |

25, 27, 29, 31 to 33 are matters of dating or wording that `gap-pass.md`
already states correctly; not re-checked.

### Follow-ups against earlier files: which stands

| Follow-up | Against | Stands |
|---|---|---|
| 3: the GPU filter cache was transient from the start | SL retention section; gap pass "new" | **Follow-up 3** (claim 21) |
| 3: origin of the disabled raster cache, E#32213 (2022-03) | ID "not found" | Follow-up 3 |
| 3: layer hoisting removed 2016-07-13, off since 2014-10-29 | SL "about 2016 (memory)" | Follow-up 3; dates not read again |
| 2: Ganesh copies on Adreno | AN:488 | **Follow-up 2** (`GrVkCaps.cpp:638-642` read) |
| 2: downscale passes 0, 1, 2, 3, 4 up to sigma 4, 8.9, 17.8, 35.6, 71 | SL "log2(sigma/4)" | Follow-up 2; the 0.9 tolerance is in `SkImageFilterTypes.cpp:1954-1968` |
| 2: general paths under RenderEngine are rasterized on the CPU | not stated earlier | Holds: sample count 1 leads to the raster atlas (`RendererProvider.cpp:101-111`) |
| 2: HWUI and Chrome present damage on Vulkan, Impeller does not | consistent with ID | Holds; HWUI read again ([17Q2] `CanvasContext.cpp:1291-1339`, `VulkanSurface.cpp:496-543`) |
| 1: label counts | gap pass's quick look | Follow-up 1. Recounted: 255 Chrome labels, 34 on all 9 sites; 249 new Android labels, maximum 72 |
| 7: the output cache is invalidated by any new snapshot of a session owning layers in the run | FC 1.5 "invalidated by image binding" | **Follow-up 7**: it read the code, FC read the interface text. The patches are not in the public tree, so not re-checkable here |
| 8: about 100 us for a full layer on the Pixel 9 | its own source's 75 | Follow-up 8's reasoning; local documents, not re-checkable here |

## 3. Corrections the synthesis must carry

1. Skia never kept GPU filter results across frames. Do not call it a cache
   that was removed.
2. The Rive, iPhone 11 and #131567 numbers are **Metal**. The Pixel 7 Pro and
   low-end phone numbers are Vulkan (the second inferred). The dashboard and
   issue figures are raster-thread times, not GPU costs.
3. The numbers against the raster cache (2.5 ms, 325 ms) come from switching it
   off **in Skia**. They do not measure Impeller without it.
4. #131567: add wide gamut, the dependence on texture reuse, and the date. "The
   team could not reproduce it" becomes "one member saw different numbers".
5. Impeller's unmerged tessellation cache: closed by its author over a reverted
   dependency and invalidation, not because reviewers feared cliffs.
6. The analytic elevation shadow is a Ganesh feature.
7. "No destination read" on Impeller Vulkan now means newer PowerVR, the Pixel
   10 family included. Older Adreno gets no Vulkan at all.
8. On Adreno, Ganesh copies for a destination read; Graphite does not.
9. HWUI's cached effect output compares filters by pointer: rebuilding an equal
   filter each frame defeats it.
10. SurfaceFlinger ignores blur past 10 unprivileged requests. A precedent for a
    hard limit on effects, given as a security measure.
11. Flutter's Skia cache holds an opacity layer's children only when they cannot
    absorb the opacity, so it does not cache every fade.
12. Flatland's direct scanout is all or nothing over all displays.
13. Android 17 QPR2 precompiles 105 settings, not 24.
14. Impeller's partial-repaint limit is by width or height, not area.
15. Skia's blur supports mirror tiling.
16. Usage shares: cite the open source for backdrop-filter and clip-path.

Inferences (gap pass, section E) that a source settled:
- Layer hoisting: dated by follow-up 3; no longer memory.
- Children-then-output order in Flutter: the code supports it. Whether an
  animated radius reliably reuses the children was not traced.
- iPhone averages include waiting: supported by flat GPU time (claim 5), still
  an inference.
- The low-end lab phone runs Vulkan: supported (claim 3), still an inference.
- macOS filters animate in the render server: they are animatable; where is
  still an inference.

All other items in section E stay inferences.

## 4. Not settled, and why

- **Claim 42**, five of seven shares: closed to automated reading.
- **The low-end lab phone's GPU**: the public tree only links an internal page.
- **Cause of the February 2024 iPhone step**: not GPU work; no source names it.
- **The missing raster cache as the cause of the 2 to 4x regressions**: fits the
  tests that regressed; no source says so.
- **What the 3.35 post's MSAA line covers**: the post does not say.
- **The lazy-shader switch**: #180022 says the mode was removed, yet the switch is
  still defined (`ENG/shell/common/switches.cc:565`). It is passed to one Android
  class and no use of it was found, so it looks inert (by grep).
- **Why Ganesh and Graphite disagree on Adreno**: neither explains it.
- **Shipped flag values** on Android and Chrome field trials: not public.
- **Whether HWUI draws a mask filter on the GPU today**: needs a run.
- **Follow-up 2's figures from Arm's blog and guide**: not re-checked, source
  closed to automated reading. Its other vendor figures (Qualcomm, Imagination,
  Samsung, Meta, the slides) were not read again either: the task's list did not
  include them.
- **Follow-ups 7 and 8**: their sources are not public. FC 1.5's Gerrit pages:
  not re-checked, source closed to automated reading.
- **#122787's diff**, and the older Android snapshot behind AN's unlabelled
  statements: not read.

## Second pass: follow-ups 5 to 7

Status: complete for the 14 claims asked for (2026-12-22). Numbering here is
its own. Same verdicts and sources as above. **PATCH NNN** = the Effects API
patches by step number, which this pass could read (first pass: "not in the
public tree"). They are under review and not in the `FUCHSIA` checkout. They
were read as text; the review site was not loaded and nothing was run.

**Counts**: confirmed 7 (1, 2, 3, 7, 8, 9, 12), confirmed with a correction 7
(4, 5, 6, 10, 11, 13, 14), refuted 0, not settled 0. **No confirmed claim here
rests on a run**: 7, 8, and 11 to 14 are readings of code.

### What the synthesis must carry

1. **Android's cached sets (7): the strong claim stands**, by reading. A
   hand-kept field list misses shadow colour and rounded-to-rounded corners.
2. **Snapshot identity (12)**: a session that owns both effect and content redoes
   everything on a radius or opacity change. Stands, and a test fixes it as
   the intended behaviour for radius.
3. **The 4-entry, 120-frame limits (11) belong to the second level only.** The
   finished outputs have no count cap: one display-sized image per live effect.
4. **Impeller's Vulkan GPU times between 2025-01-06 and 2026-11-19 (1) are
   unusable**, and none of the first pass's medians used them.
5. **The two device reports (2) change two things at once**: Impeller on Vulkan
   against Skia on GLES. They are not renderer comparisons on one API.
6. **An embedded party's backdrop (6)** stopping at its own root is an inference
   from a rule about root elements. The draft does not mention frames.

### Verdicts

| # | Claim | Verdict | Source and corrected wording |
|---|---|---|---|
| 7 | Android's cached sets miss changes of shadow colour and, with the public flags, of corner radius | **Confirmed by reading, not tested** | [17Q2] `CompositionEngine/include/.../planner/LayerState.h`, all 23 compared fields read: no corner radius, shadow, border or stretch. A set is dropped only when the hash or a compared field differs, or a buffer updates (`planner/Flattener.cpp:35-96`, `planner/Planner.cpp:145-190`). Shadow **length** is noticed, through the visible region (`Output.cpp`, about :645). A radius going **between zero and non-zero** on an opaque layer is noticed too, since it changes `isOpaque` and so what is visible below (`LayerSnapshot.cpp:240-243`, end of `merge`). Rounded to rounded is noticed only under `rounded_corner_opaque_optimization`, whose public value file is `trunk_staging` alone; the values on shipped phones are not public. Layer caching itself is a per-device setting, off by default (`SurfaceFlinger.cpp:566-571`) |
| 12 | Invalidation by session snapshot | **Confirmed** | PATCH 060 `effect_output_cache.cc`, `Check()`: pointer comparison of each contributing session's snapshot, before stacks and parameters. PATCH 130 test `SameSessionStackAndEffectReturnsSessionMiss` changes only a radius and expects a full redo. For **opacity** it follows from the same code; no test of the same-session case was found. "Contributing" = owns a layer stack directly in the run; content in a nested effect counts through that effect's output revision |
| 11 | Two retained levels, their keys, 4 entries, 120 idle frames | **Confirmed with a correction** | Level one, finished output: PATCH 060 `effect_output_cache.h`, one map a display, key = transform handle + occurrence; dropped in the first frame without the effect; **no count cap**. Level two, flattened input and pyramid: PATCH 130 `effect_input_cache.h`, key = display + the same key; `kMaxEntries` 4, `kMaxProtectedEntries` 1, `kIdleFrames` 120. The 4 and the 120 are level two's. A level-one hit deliberately does not refresh level two. Spare *targets* also go after 120 idle frames (PATCH 040), a separate rule |
| 14 | Every target is display-sized; nesting to depth 8 | **Confirmed with an addition** | PATCH 040 `display_compositor.cc`: the pool is made with the display's `size`; `effect_target_pool.h`: each live effect, nested or not, holds one target. PATCH 020 `kMaxEffectNestingDepth = 8`. **Beyond 8 the effect is ignored** with a log line and its content drawn unfiltered (test with 10). So a chain of 8 holds 8 display-sized images |
| 13 | Gaussian 3 to 13 passes, 2 to 7 on a radius-only change, dual Kawase 5 to 13 | **Confirmed with conditions**, recomputed from the pass sequence | PATCH 090, 110, 130 `blur_operator.cc`. Gaussian, L = log2 d: miss 3 (L = 0), then 4, 5, 7, 9, 11, 13 for L = 1 to 6; hit 2, 3, 3, 4, 5, 6, 7. Kawase, L = 3 to 7: miss 2L - 1 = 5 to 13; hit L - 1 = **2 to 6**. Conditions: both axes blurred (one axis at full size is 2 and 1); flatten allowed at half size, else one more on a miss; **sigma under 192 px**, as no cap was found in the plan and the next step is 15 and 8. The hit counts hold only if the cached area covers the new one and the needed levels exist. **A blur smaller than the screen that is growing usually misses** (a TODO in the code says so) |
| 1 | Dashboards' Vulkan GPU times wrong from 2025-01-06 to 2026-11-19 because of a tracer bug | **Confirmed** | #161140 (merged 2025-01-06) moved the onscreen command buffer's submission into presentation, so the frame's end was marked before that buffer ended; #196096 reported it (2026-11-06); #196339 fixed it (merged 2026-11-19). Series queried again, `rrect_blur_perf`, average GPU frame time, Pixel 7 Pro, medians: 7.4 ms (2024-07), 6.7 (2024-12), **0.07 (2025-01-10), 0.04 (2025-07), 0.74 (2026-06), 0.62 (2026-11-10)**, 5.6 (2026-11-22), 5.6 (2026-12-10). So wrong values are **small, not always zero**, and could pass for good ones. An older gap: GPU probes off in April and May 2024 (#147723). Frames with several surfaces are still not timed right (#196834). **The first pass's medians for claims 1 to 8 are raster-thread times, first-frame times and memory; the one GPU time cited (claim 5) is an iPhone on Metal, 2023-24. None is affected** |
| 2 | The two device reports: figures, device, Skia side on GLES | **Confirmed** (issue pages raw; tables are pictures, viewed) | **#156681**, Xiaomi 14, Snapdragon 8 Gen 3, whole-phone mean current, Skia on GLES against Impeller on Vulkan: list demo 251/266 mA release and 253/264 profile (3.22), 255/266 (3.16), 261/271 (3.24.3), 254/268 (3.26 pre); Wonderous 351/378. That is +3.8 to +7.7%. In 3.22 profile, Impeller on GLES also draws 264. **#164607**, Redmi Note 14 Pro+, Snapdragon 7s Gen 3: GPU clocks a second 79.2 M (Impeller on Vulkan) against 28.5 M (Flutter's Skia on GLES), 2.8 times, and 43.7 M for an Android app with Skia on Vulkan. The 79.2 M is the top of the plotted range, a **peak**; utilization peaks at 6.6%. 324 against 371 mA compares **two different apps**. Both open, one reporter, not reproduced by the team on the page |
| 3 | No draw in the golden suite used a prebuilt pipeline variant until 2026-10-28; two builds of about 17 and 35 ms dropped frames on a Pixel 8 Pro | **Confirmed** | #194597 (merged 2026-10-28): 0 of 620,533 draws before, 610,441 (98.4%) after. The suite is a golden-image run, and the earlier report's labels (#193319) are **Metal**, so the share is not a Vulkan measurement. The stalls: one run by one author on juejin.cn, read raw; frames of 20 and 40 ms. In the same run Impeller was **faster** on average (2.81 against 4.05 ms) but had more frames over 16.67 ms (0.29 against 0.09%) |
| 8 | HWUI repaints a backdrop filter on every drawn frame | **Confirmed** by reading | [17Q2] `libs/hwui/RenderNode.cpp:280-284`: a node with a backdrop filter always damages itself, with the reason in a comment. "Drawn frame" = a frame in which that window draws; an idle window pays nothing. No widening by the blur radius there |
| 5 | Behind-sampling shaders need the framebuffer-read permission; the front-most 10 blur requests are honoured | **Confirmed with a correction** | [17Q2]. **Every** custom compositor shader needs it, not only those that sample behind: a shader must be registered, and `registerShader` checks `READ_FRAME_BUFFER` (`SurfaceFlinger.cpp:11353-11374`, `:11699-11708`); an unregistered one has no effect (end of `LayerSnapshot::merge`). The limit: `Output.cpp:787-822`, layers walked front to back (`:558`), counting **unprivileged owners only** and each blur region separately; later ones lose their blur. Behind-sampling shaders are not in that count |
| 4 | Chrome stops SVG filter graphs on cross-origin frames | **Confirmed with a correction to its status** | blink-dev thread, raw: intent for M149 (2026-04-28), "pushed back to M150", on for all users; frames that are cross-origin or restricted (sandboxed), and plugins. **In the tree**: at CR (version 162) the removal is unconditional, with no flag left (`embedded_content_painter.cc:60-73, 154-215`; `paint_property_tree_builder.cc:205-245`). Skipping such frames inside an SVG resource has a kill switch, status `stable`. So: *planned for M150, and unconditional in the current code*; no release note was read. Filter Effects 1, 15.5 (editor's draft) says **should not**, a recommendation. The thread says WebKit does it for cross-origin frames and Gecko does not |
| 6 | An embedded party's backdrop stops at its own root | **Confirmed as an inference** | **Filter Effects 2**, section 3, https://drafts.csswg.org/filter-effects-2/, raw; First Public Working Draft dated 2026-11-18. A Backdrop Root is formed by "The root element of the document (HTML)", because nothing is above it. The words iframe, embedded and cross-origin do not occur in it, so what an embedded page sees is **our deduction**. The draft notes that Backdrop Root lacks working-group consensus. Write "follows from", not "specifies" |
| 9 | Core Animation 2014: 5 and 7 passes, 0.1 to 0.2 ms idle a switch | **Confirmed against the transcript** | nonstrict.eu, session 419, raw. Blur, dark style: content, downscale, horizontal, vertical, upscale and tint = 5; vibrancy adds 2. Idle 0.1 to 0.2 ms a gap: 0.4 to 0.8 ms for the blur, 0.6 to 1.2 with vibrancy. The transcript is automatic (it has "contact switch") and says "four passes" where it means four gaps. The dark style is the cheapest. iOS 8 mobile GPUs only |
| 10 | Flutter sends Flatland frame-sized images; Gfx shadows off from February 2019 | **Confirmed with a correction** | `ENG/shell/platform/fuchsia/flutter/external_view_embedder.cc:94, 127, 159, 385-450`: one frame-sized image **for each run of drawing between embedded views**; embedded views do get translation, scale, rectangular clips and opacity (:283-360, :611-670). Shadows: `FUCHSIA` commit d3cfdb970c2 (2019-02-20) changes the **default** from `SCREEN_SPACE` to `UNSHADOWED`. A session could still ask for shadows, and a debug key still offered them after 2019-03-12 (914c28fc2bc), until the outside setting was removed on 2020-04-11 (bff0bd5e27b). Say "off by default from February 2019" |

### Where this changes the notes

- Section 2 row on follow-up 7 and the last list of section 4 call its sources not
  re-checkable: superseded by claims 11 to 14 here. The rest of that note is
  still not re-checked.
- Follow-up 6, trust rule 7, "CSS draft ... drafted": drafted is the root-element
  rule; the embedding is inferred (6).
- Follow-up 6, "a custom shader over what is behind needs the permission": any
  custom compositor shader does (5).
- Follow-up 6, "the product drew no shadows": the default, as in 10. What each
  product set was not traced.
- Follow-up 7, summary rows "Gaussian 3 to 13" and "dual Kawase 5 to 13": add
  "sigma under 192 px, both axes, half-size flatten" (13).

### Not settled in this pass

- Whether claim 7 shows on a screen: needs a device with layer caching on.
- Whether M150 itself carried the filter change: no release note read.
- Every cost in follow-up 7: the patches contain no measurement that was found
  here, and pass counts say nothing about time.
