# Notes: flutter-framework

Gatherer area: Flutter above its rendering engine, as a consumer of
effects (layer tree, widgets to layers, repaint boundaries, raster
cache, compositor optimizations). Primary source: shallow clone at
`FLUTTER` (HEAD 31362466d292, 2026-12-22). Paths below
are relative to that checkout: `fw/` = `packages/flutter/lib/src/`,
`eng/` = `engine/src/flutter/`. Nothing built or run.

## 1. The layer vocabulary (`dart:ui` SceneBuilder)

The full set of compositor-visible operations is small and fixed
(`eng/lib/ui/compositing.dart:259-593`):

| SceneBuilder op | Engine layer (`eng/flow/layers/`) | Notes |
|---|---|---|
| `pushTransform`, `pushOffset` | `TransformLayer`, (Offset = transform) | 4x4 matrix |
| `pushClipRect / RRect / RSuperellipse / Path` | `ClipShapeLayer<T>` subclasses | each takes `Clip` behaviour; `Clip.none` not allowed |
| `pushOpacity(alpha, offset)` | `OpacityLayer` | 8-bit alpha |
| `pushColorFilter` | `ColorFilterLayer` | |
| `pushImageFilter(filter, offset)` | `ImageFilterLayer` | blur, matrix, compose, etc. |
| `pushBackdropFilter(filter, blendMode, backdropId)` | `BackdropFilterLayer` | reads "as far back as the most recent save layer" (compositing.dart:416-418) |
| `pushShaderMask(shader, maskRect, blendMode)` | `ShaderMaskLayer` | |
| `addPicture(offset, picture, isComplexHint, willChangeHint)` | `DisplayListLayer` | the only leaf with vector content |
| `addTexture`, `addPlatformView`, `addPerformanceOverlay` | `TextureLayer`, `PlatformViewLayer` | external content |
| `addRetained(engineLayer)` | (reuses previous frame's subtree) | |

- No physical-shape / elevation layer any more. `PhysicalModelLayer`
  was deprecated and framework usage removed in PR #102274 (Jonah
  Williams, opened 2022-04-21, landed 2022-04-26; deprecated "after
  v2.13.0-0.0.pre"). Stated reason: clips need not be composited; fewer
  layers, more work folded into pictures, so the raster cache can cache
  more per picture; author reported ~20% better frame times on the new
  gallery benchmark (2022-04-27). Sources:
  https://github.com/flutter/flutter/pull/102274 ,
  https://flutter.googlesource.com/mirrors/flutter/+/fba9214d11ee73e235a9d995557478b03efefe87%5E%21
  Engine `physical_shape_layer.*` no longer exists in `eng/flow/layers/`
  (directory listing). A vestigial `debugDisablePhysicalShapeLayers`
  flag remains (`fw/rendering/debug.dart:256`).
- No hole-punch op. Platform views are the only "foreign content"
  mechanism; they carry a mutator stack (below).
- Framework `Layer` classes mirror this 1:1 (`fw/rendering/layer.dart`:
  `PictureLayer` 824, `TextureLayer` 952, `PlatformViewLayer` 1005,
  `OffsetLayer` 1458, `ClipRectLayer` 1600, `ClipRRectLayer` 1692,
  `ClipRSuperellipseLayer` 1781, `ClipPathLayer` 1867,
  `ColorFilterLayer` 1948, `ImageFilterLayer` 1988, `TransformLayer`
  2033, `OpacityLayer` 2133, `ShaderMaskLayer` 2213,
  `BackdropFilterLayer` 2317), plus framework-only `LeaderLayer` /
  `FollowerLayer` (emit transforms) and `AnnotatedRegionLayer`.
- `OpacityLayer` at alpha 255 emits `pushOffset` instead of
  `pushOpacity`, and switching to/from 255 discards the engine layer
  (type changes) (`layer.dart:2146-2196`).

## 2. Widgets: which make layers, which paint into a picture

| Widget / render object | Result | Source |
|---|---|---|
| `Opacity` / `RenderOpacity` | OpacityLayer whenever alpha > 0 and has child; is a repaint boundary, so changing opacity calls `markNeedsCompositedLayerUpdate` (layer property update, no child repaint) | `fw/rendering/proxy_box.dart:888-960` |
| `FadeTransition`, `AnimatedOpacity` | `RenderAnimatedOpacity`: repaint boundary while alpha > 0; animation updates layer alpha only | `proxy_box.dart:996-1075`, `fw/widgets/transitions.dart:588-621` |
| `ClipRect/RRect/RSuperellipse/Oval/Path` | Layer only if `needsCompositing` (some descendant composites); otherwise `canvas.clip*` inside the parent's picture | `fw/rendering/object.dart:618-644` (`pushClipRRect`) |
| `Transform` | Pure translation: painted at offset, no layer. Otherwise TransformLayer only if compositing needed, else canvas transform. With `filterQuality` set: ImageFilterLayer with a matrix filter (always composited) | `proxy_box.dart:2600, 2730-2770` |
| `ImageFiltered` | ImageFilterLayer; repaint boundary; filter change is a composited-layer update (no child repaint) | `fw/widgets/image_filter.dart:70-110` |
| `ColorFiltered` | ColorFilterLayer, always composited | `fw/widgets/color_filter.dart:71` |
| `ShaderMask` | ShaderMaskLayer, always composited (not a repaint boundary) | `proxy_box.dart:1143-1200` |
| `BackdropFilter` | BackdropFilterLayer, always composited, not a repaint boundary (filter change = `markNeedsPaint`) | `proxy_box.dart:1214-1360` |
| `PhysicalModel` / `PhysicalShape` / `Material` | Shadow drawn into the picture with `canvas.drawShadow`, fill with `drawRRect`, then `pushClipRRect`/`pushClipPath` (layer only if compositing) | `proxy_box.dart:2194-2260, 2339-2350`; `fw/material/material.dart:502-530, 920` |
| `BoxShadow` (`BoxDecoration`) | Drawn into picture with `MaskFilter.blur`; docs point to `Canvas.drawShadow` as more efficient | `fw/painting/box_shadow.dart:26, 72` |
| `RepaintBoundary` | OffsetLayer; separate picture | `fw/widgets/basic.dart:7594-7640` |
| `CustomPaint(isComplex, willChange)` | hints forwarded to `addPicture` | `basic.dart:817-905` |

- `Material` keeps a "fast path" for rectangular canvas material to
  skip `saveLayer` "until the saveLayer performance issue is resolved"
  (`material.dart:502-510`).
- `Clip.antiAliasWithSaveLayer` is the only clip mode that allocates a
  layer; it exists to avoid the AA bleeding-edge artefact of
  flutter/flutter#18057 (`proxy_box.dart:2245-2250`;
  `eng/flow/layers/clip_shape_layer.h:108-110`).
- New since ~2025 (date from memory, not verified): `ImageFilterConfig`
  lets a backdrop filter be resolved at paint time with the widget's
  bounds, enabling a "bounded blur" that does not sample outside the
  bounds (`fw/rendering/image_filter_config.dart:1-71`;
  `eng/lib/ui/painting.dart:4345-4353`). This is the frosted-glass
  panel case as an explicit special form.
- `BackdropGroup` + `BackdropFilter.grouped`: framework shares a
  `BackdropKey` -> `backdropId` so sibling backdrop filters reuse one
  captured backdrop (`basic.dart:471-480`; `layer.dart:2300-2380`).
  Engine side (Impeller only): PR flutter/engine#55701, Jonah Williams,
  2024-10-18: shared backdrop input and, when filters are identical,
  one filter pass reused; removes a second saveLayer per backdrop
  filter. Motivating issue flutter/flutter#131568. No numbers in the
  commit. https://dart.googlesource.com/external/github.com/flutter/engine/+/ad9e4fef451a73427285826455db5fbdde502bd7%5E%21/

## 3. Repaint boundaries and what is re-recorded

- `markNeedsPaint` re-records the picture of the nearest ancestor
  repaint boundary, all descendants in that layer included
  (`basic.dart:7600-7620`; `object.dart:3325`).
- Repaint boundaries: explicit `RepaintBoundary`; implicitly
  `RenderOpacity`/`RenderAnimatedOpacity` (alpha > 0),
  `ImageFiltered`; every sliver list child by default
  (`addRepaintBoundaries = true`, `fw/widgets/sliver.dart:217` and
  others); route pages (`fw/widgets/routes.dart:1203, 1228`).
- `markNeedsCompositedLayerUpdate` (`object.dart:3385-3405`): a
  repaint boundary may change its own layer's properties (opacity,
  image filter) without repainting children. This is the framework's
  "animate a node property without re-recording" path; it exists for
  opacity and image filter, not for clip, shader mask or backdrop.
- Unchanged layer subtrees go to the engine via `addRetained`
  (`layer.dart:697-716`), so the engine sees the same `Layer` objects
  (same `unique_id`) across frames. Changed layers pass `oldLayer`, which
  propagates `original_layer_id` for diffing
  (`eng/lib/ui/compositing/scene_builder.cc:45-229`;
  `eng/flow/layers/layer.h:130-140`).

## 4. Documented cost guidance

- `Opacity`: values other than 0 and 1 paint into an intermediate
  buffer, "relatively expensive"; prefer colour alpha on single
  images/colours, and `AnimatedOpacity`/`FadeTransition` for animation
  (`basic.dart:240-300`). An intermediate buffer also changes what a
  descendant `BackdropFilter` sees (`basic.dart:250-254`).
- `BackdropFilter`: relatively expensive, especially non-local filters
  like blur; prefer `ImageFiltered` when blurring a single sibling
  (`basic.dart:597-640`). Measured (flar gist, Moto G4, undated): about
  29 ms/frame with BackdropFilter vs about 6 ms with ImageFiltered.
  https://gist.github.com/flar/1cafb43533652e8e16ea224d93c8a1ec
- `ClipPath`: "Clipping to a path is expensive"; prefer rect, oval,
  rrect (`basic.dart:1290-1296`).
- docs.flutter.dev best practices (page says Flutter 3.50, updated
  2026-11-23): saveLayer allocates an offscreen and forces render
  target switches, "particularly disruptive" on mobile GPUs; ShaderMask,
  ColorFilter, Chip (disabled alpha), Text with overflow shader may
  saveLayer; clipping does not saveLayer unless
  `antiAliasWithSaveLayer` but is still costly; use `borderRadius`
  rather than a clip for rounded corners; avoid clipping during
  animation. https://docs.flutter.dev/perf/best-practices
- iPhone 13 Pro backdrop-blur issue benchmarks six sigma=1 backdrops to
  separate render-pass overhead from blur cost; found MSAA backdrop
  handling hurt (flutter/flutter#131567, via search summary; not read
  in full).

## 5. Engine compositor (flow) optimizations

### Opacity and attribute inheritance ("peephole")
- `LayerStateStack` defers opacity, colour filter and image filter
  down the tree and only issues a `saveLayer` when it reaches content
  that cannot absorb them (`eng/flow/layers/layer_state_stack.h:11-90`).
- A `DisplayList` accepts group opacity only if its ops do not overlap
  (cheap bounds-accumulation test); any text marks it incompatible,
  because glyph overlap cannot be known
  (`eng/display_list/dl_builder.cc:1853-1858`;
  `display_list/utils/dl_accumulation_rect.h:13-19`).
- Container children inherit only if their paint bounds form a
  non-overlapping sequence; grids fail (`container_layer.cc:146-152`,
  citing flutter/flutter#93899, flar, 2021-11-18).
- Clip-with-saveLayer, image filter and backdrop filter layers absorb
  opacity/colour filter into their own saveLayer
  (`layer.h:118-121`; `image_filter_layer.cc:74-79`).
- A raster-cached picture can always take opacity (image draw with
  alpha) (`display_list_raster_cache_item.cc:118-121`).

### Partial repaint / damage (`eng/flow/diff_context.*`)
- Layer tree diffed against the previous frame; retained subtrees are
  skipped and their old paint region reused
  (`container_layer.cc:80-95`). Pictures compared by identity, then
  op count / bytes / bounds, then deep `Equals` if under 10,000 bytes
  (`display_list_layer.cc` `Compare`; `display_list_layer.h:20`).
- Any property change on opacity, clip, image filter, backdrop filter
  marks the whole old subtree region dirty (`opacity_layer.cc:19-27`,
  `clip_shape_layer.h:25-34`, `image_filter_layer.cc:21-29`).
- Image filters widen every child rect via a pushed bounds-adjust
  function (`image_filter_layer.cc:36-47`).
- Backdrop filter: paint bounds = whole cull rect; it registers a
  readback region (filter input bounds). If damage touches either the
  readback or the paint rect, both are added to damage
  (`backdrop_filter_layer.cc:25-36`; `diff_context.cc:110-118`). So
  damage under a backdrop blur depends on content beneath it.
- Impeller only does a partial repaint when damage is at most 70% of
  width or height (`kImpellerRepaintRatio = 0.7`), because it needs a
  large resolve texture and a final blit
  (`eng/flow/compositor_context.cc:199-224`). Metal Impeller enables
  partial repaint by default, disable via `FLTDisablePartialRepaint`
  Info.plist (`eng/shell/gpu/gpu_surface_metal_impeller.mm:33-38,
  209-217`; header default false at `.h:45`). Engine PR #161626
  switched Impeller partial repaint to a full-size onscreen, trading
  peak memory for fewer renderer bugs (search summary,
  https://dart.googlesource.com/monorepo//+/7bbeba2f9bda397642d9dc3c684398c0e6dd6d93 ;
  date not established).

### Platform views
- A platform view's effects travel as a fixed `MutatorsStack`:
  clip rect / rrect / rsuperellipse / path, transform, opacity,
  backdrop filter, backdrop clip rect / rrect / rse / path
  (`eng/flow/embedded_views.h:35-47`). This is the set the native
  compositor must reproduce; anything else (colour filter, shader mask,
  arbitrary image filter) over a platform view is not represented.
- Content above a platform view is sliced into overlay layers
  (`eng/flow/view_slicer.h:14-16`); raster cache draws preserve the
  picture's R-tree as multiple rect blits so overlay sizing and hit
  testing still work (`raster_cache.cc:51-71`).
- iOS backdrop blur over platform views is implemented by mining
  `UIVisualEffectView`'s private Gaussian `CAFilter` and setting its
  radius; fails gracefully if Apple changes it
  (`eng/shell/platform/darwin/ios/framework/Source/PlatformViewFilter.swift:8-57`).
- Android Hybrid Composition keeps parent alpha at 1 so SurfaceView
  hole punching is not promoted to an offscreen layer (test comment,
  `eng/shell/platform/android/test/.../PlatformViewsControllerTest.java:1938-1939`);
  this is the only hole-punch reference found.
- Layer raster caching is disabled for any subtree containing a
  platform view or texture (`layer_raster_cache_item.cc:52-55`).

## Retention

| What | Kept as | Keyed by | Invalidated by | Source |
|---|---|---|---|---|
| Picture (DisplayList) | the recorded op list, reused when the repaint boundary is clean | object identity | `markNeedsPaint` in that boundary | `layer.dart:697-716` |
| Layer subtree | engine `Layer` objects via `addRetained` | engine layer identity | `markNeedsAddToScene` on any property change | `layer.dart:358-410` |
| Raster cache, picture entry (Skia only) | rasterized `SkImage` | DisplayList `unique_id` + CTM with integer translation stripped | not seen in a frame (evicted the next frame); any scale/rotate/sub-pixel change gives a new key | `raster_cache_key.h:76-125`, `raster_cache.cc:215-233` |
| Raster cache, layer entry (Skia only) | image of the layer's output, or of its children | layer `unique_id`, or list of child ids (`kLayerChildren`) + CTM | same | `layer_raster_cache_item.cc` |
| Backdrop capture (Impeller) | captured backdrop and optionally the filtered result, within one frame | `backdropId` | per frame (no cross-frame retention seen) | engine PR #55701 |
| Diff state | previous layer tree and per-layer paint regions | `original_layer_id` | each frame | `diff_context.h`, `compositor_context.cc:13-44` |

Raster-cache heuristics (Skia backend):
- Picture: cached only after being seen visible more than
  `access_threshold` (3) frames; only if not `willChange`; and either
  `isComplex` or complexity score > 200,000 ("threshold at 1ms") for
  both GL and Metal calculators; at most 3 new picture entries per
  frame to spread cost; not cached if an ancestor is cached
  (`raster_cache.h:140-143`; `raster_cache_util.h:21`;
  `display_list_raster_cache_item.cc:24-50, 103-125, 147-160`;
  `eng/display_list/benchmarking/dl_complexity_metal.h:23-26`,
  `dl_complexity_gl.h:23-26`).
- Filter layers (ImageFilter, ColorFilter, ShaderMask): first cache
  the children (so a changing filter is reapplied to cached children),
  and after 3 stable renders cache the filtered output
  (`raster_cache_util.h:23-37`; `layer_raster_cache_item.cc:57-77`;
  `image_filter_layer.cc:88-143`). This is the "blur radius animates
  but content does not" path.
- OpacityLayer never caches itself (threshold INT_MAX), only its
  children, and only when they cannot take opacity directly
  (`opacity_layer.cc:12-17, 61-67`). So opacity animates over a cached
  child image.
- Clip layers cache children only for `antiAliasWithSaveLayer`
  (`clip_shape_layer.h:47-54`).
- Any layer that could be cached forces integral-translation snapping
  of the CTM even when not cached, to avoid a visible jump when caching
  starts (`raster_cache_util.h:68-80`).
- The `dart:ui` docs themselves say the hints are mostly useless
  (`compositing.dart:518-530`).

Cache removed or restricted:
- Impeller has no raster cache: every Impeller surface returns
  `EnableRasterCache() == false` (`eng/shell/gpu/gpu_surface_metal_impeller.mm:372-374`,
  `gpu_surface_gl_impeller.cc:170-172`,
  `gpu_surface_vulkan_impeller.cc:288-290`; default true in
  `eng/flow/surface.cc:25-27`), and the whole cache is compiled out in
  `SLIMPELLER` builds (`raster_cache.h:8`, `eng/common/config.gni:66-67`).
- Stated reasons (flutter/flutter#131206, Jonah Williams, 2023-07-24):
  the team had already decided not to port the raster cache to
  Impeller; the complexity heuristic does not weigh texture-sampling or
  video-memory cost, makes performance unpredictable (smooth then
  janky), and rests on one-off-script weights. Experiment disabling it
  on Skia: complex-layout scroll regressed about 2.5 ms, textfield
  benchmark improved about 325 ms; gallery unchanged. 2024-02-26: plan
  is to remove complexity scoring when Impeller is turned on.
  https://github.com/flutter/flutter/issues/131206
- dnfield, 2023-03-21: Impeller does not use a raster cache; docs
  should stop referring to it. https://github.com/flutter/flutter/pull/122787
- Earlier: Fuchsia enablement PR found simply turning the raster cache
  on caused serious performance problems there (flutter/engine#17753,
  via search summary, not read). Raster-cache key moved from raw
  pointer to layer unique id because Fuchsia's async Vulkan surface
  exposed address reuse (`docs/releases/archive/Commits-Between-1.2.1-and-1.5.4.md:1923`).
- Consequence reported by users: under Impeller repaint boundaries and
  `isComplex` do not avoid redrawing heavy static pictures every frame
  (third-party issue promops/flutter_pretty_qr#74 and
  flutter/flutter#166184, 2025-03-29, no team explanation in thread).

## Looked for and not found

- Any data on how often real Flutter apps use each effect (opacity,
  clips, backdrop blur, shader mask). None found in the checkout, docs
  or a targeted search.
- A design doc giving the original rationale for leaving the raster
  cache out of Impeller; only the issue/PR comments above.
- Hole-punch support for video or protected content in the layer tree:
  none (textures go through `TextureLayer`; platform views through
  mutators).
- Cross-frame caching of backdrop blur results: none found.
- A dated Impeller-vs-Skia measurement of saveLayer cost: not chased
  (belongs to impeller-speed).

## Contradictions between sources

- The `dart:ui` `addPicture` docs still describe raster-cache hints
  (`compositing.dart:518-530`) while the default engine on iOS and
  modern Android (Impeller) ignores them.
- `RepaintBoundary` docs still say the engine may cache the subtree's
  pixels (`basic.dart:7626-7631`); true only for the Skia backend.
- Material keeps a saveLayer-avoidance workaround described as
  temporary (`material.dart:502-510`); the best-practices page treats
  saveLayer cost as current guidance (2026-11).

## Leads for other areas

- impeller-design: backdrop id sharing / fusion (engine PR #55701,
  issue #131568); bounded blur (`painting.dart:4345`); how Impeller
  draws `drawShadow` (all Material elevation goes through it).
- impeller-speed: #131206 benchmark numbers; #131567 (six backdrops,
  MSAA cost on iPhone 13 Pro); partial repaint ratio and resolve
  texture cost (`compositor_context.cc:199-224`).
- skia-layers: `DisplayListComplexityCalculator` weights
  (`eng/display_list/benchmarking/`) encode Skia per-op cost estimates.
- fuchsia: flutter/engine#17753 (raster cache on Fuchsia caused
  regressions); Fuchsia is where layer unique ids originated.
- chrome / android: the platform-view `MutatorsStack` list is a
  compact statement of which effects must survive into an OS compositor.

## Where I stopped

Covered, and judged complete for round 1: the layer vocabulary
(`dart:ui` SceneBuilder and framework `Layer` classes); which widgets
make layers and which paint into a picture; repaint boundaries and
composited-layer updates; documented cost guidance (API docs and
docs.flutter.dev); the engine's raster cache, its heuristics and why
Impeller has none (#131206, #122787); opacity and attribute
inheritance; partial repaint and diffing, including backdrop
readback; platform-view mutators and iOS backdrop blur; backdrop-id
sharing (engine PR #55701).

Not done; possible follow-ups:
- `eng/flow/layers/shader_mask_layer.cc`, `color_filter_layer.cc`,
  `transform_layer.cc` were not read line by line. Their caching
  threshold (3) was confirmed from the constructors.
- Read flutter/flutter#131568 and #131567 in full: the backdrop
  blur cost and MSAA findings.
- flutter/engine#17753: raster cache on Fuchsia.
- Engine PR #161626 (Impeller partial repaint): its date.
- Find out which platforms ship `SLIMPELLER` builds.
- `eng/flow/view_slicer.cc`: how overlays are chosen for platform
  views.
- Look for usage evidence in the DevTools or Impeller team's app
  surveys; none was found so far.
