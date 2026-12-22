# Notes: chrome (Chromium as a consumer of effects)

Gatherer: `chrome`. Round 1 (2026-12-22) read the source through a
summarising fetch tool. Round 2 (same day) read the raw files from
chromium.googlesource.com at HEAD
`115c3d5631f3b63e49e54fce1cd94555dae36ba2` (committed 2026-12-22 16:23
UTC). Every line number below is from that commit, fetched 2026-12-22.

How to read the citations: a path is relative to `chromium/src/`. A bare
file name (`skia_renderer.cc:2107`) is in
`chromium/src/components/viz/service/display/`. "RPDQ" is a render pass
draw quad: the quad that draws one render pass into another. A feature
flag's "default" is the default in the source; a field trial can change
it for users, and that is not visible in the source.

## 1. Paint output: `cc/paint`

### Paint ops (`cc/paint/paint_op.h`, enum `PaintOpType`, 37 values)
- Annotate, ClipPath, ClipRect, ClipRRect, Concat, CustomData, DrawArc,
  DrawArcLite, DrawColor, DrawDRRect, DrawImage, DrawImageRect,
  DrawIRect, DrawLine, DrawLineLite, DrawOval, DrawPath, DrawRecord,
  DrawRect, DrawRRect, DrawScrollingContents, DrawSkottie, DrawSlug,
  DrawTextBlob, DrawTextSlugs, DrawVertices, Noop, Restore, Rotate,
  Save, SaveLayer, SaveLayerAlpha, SaveLayerFilters, Scale, SetMatrix,
  SetNodeId, Translate.
- The op set is Skia's SkCanvas vocabulary, recorded and serialized
  (for out-of-process raster). Effects inside a picture appear only as
  PaintFlags (shader, color filter, image filter, blend mode, mask
  filter) on draw ops; SaveLayer / SaveLayerAlpha / SaveLayerFilters;
  clip ops (rect, rrect, path).
- `SaveLayerFiltersOp::IsValid`: image filter on flags or a `filters`
  list, not both, at most `kMaxFiltersPerLayer`.
- Ops needing lazy image decode (`HasDiscardableImages`): DrawImage,
  DrawImageRect, DrawRecord, DrawScrollingContents, DrawSkottie.

### PaintFilter kinds (`cc/paint/paint_filter.h`, `PaintFilter::Type`)
23 kinds plus kNullFilter: ColorFilter, Blur, DropShadow, Magnifier,
Compose, AlphaThreshold, Xfermode, Arithmetic, MatrixConvolution,
DisplacementMapEffect, Image, PaintRecord, Merge, Morphology, Offset,
Tile, Turbulence, Shader, Matrix, LightingDistant, LightingPoint,
LightingSpot.
- Each subclass builds its `sk_sp<SkImageFilter>` (`cached_sk_filter_`)
  at construction for thread safety: a 1:1 wrapper over SkImageFilters
  (factory calls below). This is the SVG filter-primitive graph.
- Factories called (`cc/paint/paint_filter.cc`): ColorFilter 337, Blur
  372, DropShadow / DropShadowOnly 416-421, Magnifier 473, Compose 504,
  Xfermode = Blend 598, Arithmetic 640, MatrixConvolution 696,
  DisplacementMap 747, Image 795, PaintRecord = Picture 875 or Image
  900, Merge 981, Dilate / Erode 1030-1034, Offset 1072, Tile 1100,
  Turbulence = Shader 1152, Shader 1209, MatrixTransform 1277, and the
  distant, point and spot lights, diffuse and specular, 1323-1456. The
  one that is composed rather than wrapped is AlphaThreshold: a cropped
  Offset plus a Blend against a Picture mask (549-562).

### CSS-level filter list (`cc/paint/filter_operation.h`)
`FilterOperation::FilterType`: GRAYSCALE, SEPIA, SATURATE, HUE_ROTATE,
INVERT, BRIGHTNESS, CONTRAST, OPACITY, BLUR (tile mode, default
decal), DROP_SHADOW, COLOR_MATRIX (4x5), ZOOM, REFERENCE (wraps any
`PaintFilter`, i.e. an SVG filter graph), SATURATING_BRIGHTNESS,
ALPHA_THRESHOLD, OFFSET (last three "not used in CSS/SVG").
- `FilterOperations` (a linear chain, REFERENCE as the escape hatch to
  a DAG) is what EffectNode and viz render passes carry, for both
  `filters` and `backdrop_filters`.
- In viz the filters are carried by the quad, not by the pass
  (`components/viz/common/quads/render_pass_draw_quad_internal.h:36-58`:
  `filters`, `backdrop_filters`, `backdrop_filter_bounds`,
  `filters_scale`, `filters_origin`, `backdrop_filter_quality`,
  `intersects_damage_under`). So a pass's pixels are stored unfiltered,
  and changing a filter need not make the pass's own pixels stale
  (inference).
- "Pixel-moving" is the dividing line used everywhere downstream
  (`cc/paint/filter_operations.cc:90-118`): BLUR, DROP_SHADOW, ZOOM,
  OFFSET, and REFERENCE always (conservatively). All others work pixel
  by pixel. The reach of a blur is 3 sigma an axis
  (`cc/paint/filter_operation.cc:334-348`); `ExpandRect` is the union of
  the forward and the reverse mapping (`filter_operations.cc:83-88`).

### PaintShader kinds (`cc/paint/paint_shader.h`, `PaintShader::Type`)
kEmpty, kColor, kLinearGradient, kRadialGradient,
kTwoPointConicalGradient, kSweepGradient, kImage, kPaintRecord,
kSkSLCommand.
- kPaintRecord: `ScalingBehavior` kRasterAtScale (picture shader) or
  kFixedScale (record rastered to an image shader).
- kSkSLCommand: runtime-effect shader, trusted (browser-serialized)
  only; GPU service refuses SkSL from renderers (`MakeSkSLCommand`
  comment).
- Skia objects cached on the shader (`sk_cached_picture_`,
  `sk_cached_image_`).

## 2. Property trees and the effect node

- Four trees: transform, clip, effect, scroll; each paint chunk has a
  4-tuple property state (RenderingNG data structures,
  https://developer.chrome.com/docs/chromium/renderingng-data-structures,
  undated; `docs/how_cc_works.md` "Property Trees"). Updates scale with
  interesting nodes, not layers; layer tree becomes a flat layer list.
- Effect tree: opacity, filters, masks, blend modes, clip-path.

### EffectNode fields (`cc/trees/effect_node.h`)
opacity, screen_space_opacity; `filters`, `backdrop_filters`,
`backdrop_filter_bounds` (optional SkPath), `backdrop_filter_quality`;
`blend_mode`; `mask_filter_info` (rrect plus optional linear gradient,
in the node's transform space); `is_fast_rounded_corner`;
`backdrop_mask_element_id`; `has_masking_child` (child uses kDstIn);
has_potential_{opacity,filter,backdrop_filter}_animation;
`render_surface_reason`; `cache_render_surface`; `target_id`;
copy-request and capture fields; view-transition ids;
`lcd_text_disallowed_by_filter` / `_by_backdrop_filter`;
`may_have_backdrop_effect`; private `effect_changed_` and
`damage_reasons_`.

### RenderSurfaceReason (complete, `cc/trees/effect_node.h`; strings in `effect_node.cc`)
kNone, kRoot, k3dTransformFlattening, kBackdropScope, kBlendMode,
kBlendModeDstIn, kOpacity, kOpacityAnimation, kFilter,
kFilterAnimation, kBackdropFilter, kBackdropFilterAnimation,
kRoundedCorner, kClipPath, kClipAxisAlignment, kMask, kCache,
kCopyRequest, kMirrored, kSubtreeIsBeingCaptured,
kViewTransitionParticipant, kGradientMask,
k2DScaleTransformWithCompositedDescendants, kUnboundedElement, kTest.
Verified complete, in this order, against `cc/trees/effect_node.h:35-64`.

### How reasons are chosen (`third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc`)
- `RenderSurfaceReasonForEffect`: unconditional first (filter, backdrop
  filter, their animations, non-srcover blend, view transition,
  unbounded element, 3D flattening, capture); else
  `ConditionalRenderSurfaceReasonForEffect`: kBlendModeDstIn, kOpacity,
  kOpacityAnimation.
- `UpdateConditionalRenderSurfaceReasons` (after layerization) counts
  layers each effect controls (child surface counts one); under two,
  the conditional reason becomes kNone. So group opacity over a single
  layer is folded into SharedQuadState.opacity, no surface. kDstIn kept
  if it has a child surface or is a fast rounded corner.
- Lines: conditional set 407-415; `ConditionalRenderSurfaceReasonForEffect`
  1368-1378; `RenderSurfaceReasonForEffect` 1380-1419;
  `UpdateConditionalRenderSurfaceReasons` 1460-1539. will-change filter
  and will-change backdrop-filter count as filter and backdrop filter.
- The same function can also ADD a surface to save raster:
  k2DScaleTransformWithCompositedDescendants, when a 2D-scaled effect
  controls at least 2 layers, none text or video, some not canvas
  (1496-1502). Its content rasters at the ceiling of the scale and the
  remainder becomes a draw transform, to hide seams between layers
  (`cc/trees/property_tree.cc:1292-1303`).
- kClipAxisAlignment (1172-1189): a rect clip that may not be axis
  aligned in its target gets its own surface, so that inside it the clip
  is a scissor again.
- A backdrop filter first leaves the synthetic clip effects around it,
  moves up to the outermost of them and forces kBackdropScope on the
  parent (1090-1130, 1245-1254). One node never has both a filter and a
  backdrop filter (1435).

## 3. Avoiding render surfaces

### Fast rounded corners
- `ShaderBasedRRect()` (property_tree_manager.cc) gives the fast path
  (`mask_filter_info`, `is_fast_rounded_corner = true`) unless: needs
  2D axis alignment; clip-path present; elliptical corner (rx != ry);
  on Mac, corners differ; transform to target not a 2D translation;
  invalid rrect. Else kRoundedCorner / kClipPath surface plus mask
  layer.
- Exact disqualifiers (`property_tree_manager.cc:1036-1088`): (1) the
  clip needs the axis-alignment surface; (2) a clip-path is present; (3)
  any corner with rx != ry; (4) on Mac only, any corner unlike the
  others, because such a clip would leave the CALayer path, which is
  judged worth more than the avoided mask surface; (5) the projection
  from clip space to the effect's transform is neither the identity nor
  a 2D translation; (6) the rrect is invalid. On failure: reason
  kRoundedCorner if the clip rect is rounded, else kClipPath
  (1236-1241), and a kDstIn mask layer (`EmitClipMaskLayer` 738-798).
  Android and the other platforms do not have test (4).
- One rounded clip per quad: nested non-surface rounded clips force
  surfaces since a SharedQuadState carries one mask filter
  (`SwitchToEffectNodeWithSynthesizedClip` comments).
  In detail: all but the innermost are forced to surfaces (1220-1235);
  a layer with its own mask info under an inherited one (a rounded
  scrollbar thumb, say) gets an isolating surface (896-952).
- viz: SkiaRenderer `PrepareCanvas` applies an anti-aliased device-space
  `clipRRect`; gradient mask via `PrepareGradient` as `clipShader` of an
  alpha-only linear gradient (`skia_renderer.cc:1717-1742` and 1808).
- FastBorderRadius design doc (Google Doc
  1bYuKa_X9faxHTs6B5OjE4n92ytP8CrEToeuBE4Mr7hI, undated; Finch on
  M76/M77, mid-2019): replaced mask texture + kDstIn with a shader
  rrect. Mask costs listed: texture memory, layer explosion, extra
  surfaces, complex Blink code. Stable results: tiling GPU memory p99
  -2.98% Android, -3.17% Win, -4.38% Mac; p99 scroll latency -1.37%
  (Android touch), -4.29% (Mac wheel).
- ChromeOS UI: commit d49590e3 (2019-06-28) removed
  `ShouldUseShaderRoundedCorner` and all mask-layer paths, including
  `WindowSurfaceCacheObserver` and a 10-window mask limit in overview.
- Extended to backdrop-filter and mix-blend-mode when the transform
  difference is a 2D translation (2024, crbug 328339028; WPT PR 45764;
  https://bugzilla.mozilla.org/show_bug.cgi?id=1892079).
- Overdraw: large rounded quads occlude only by inscribed rect; commit
  c8978c89 (2025-04-24) adds rrect complex occluders, off by default,
  aimed at ChromeOS.

### Gradient masks
- `gfx::LinearGradient` in `MaskFilterInfo`, commit 93a0e962
  (2022-03-31), for the ChromeOS scrollable shelf fade; used by
  `ash/controls/scroll_view_gradient_helper.cc`. kGradientMask is the
  fallback surface reason.

### Mask layers
- No parent, owned by masked layer, tiled normally, quads via
  RenderSurfaceImpl (`docs/how_cc_works.md` "Mask Layers").
- Blink: clip-path (always) and non-fast rrects become a synthetic
  effect with a kDstIn child and a `SynthesizedClip` PictureLayer
  (`EmitClipMaskLayer`). CSS `mask` is a kDstIn effect.
- clip-path and mask alone do not force compositing; their will-change
  reasons are "auxiliary" (`third_party/blink/renderer/platform/graphics/compositing_reasons.h`).

### Pass bypass and merging in viz
- `CanPassBeDrawnDirectly` / `CalculateBypassParams` (skia_renderer.cc):
  one-quad pass, Porter-Duff blend, no rrect/gradient/mask, child RPDQ
  2D scale/translate and unfiltered: drawn into the parent with opacity
  multiplied (kSkip, kDrawTransparentQuad, kDrawBypassQuad).
  Exact conditions (`skia_renderer.cc:2107-2210`): the pass is empty or
  has exactly one quad; that quad is not a debug border or picture quad,
  is not nearest-neighbour, has an invertible transform, a Porter-Duff
  blend, no rounded corner and no gradient mask; if it is itself an RPDQ,
  then no mask, no filters, no backdrop filters and only 2D scale and
  translate; on Windows the pass is not a scanout one.
- A filter that reduces to a colour filter is applied as a colour filter
  on the paint, with no image-filter layer (`skia_renderer.cc:3189-3196`).
- SurfaceAggregator merges an embedded surface's root pass when
  `allow_merge`, opacity ~1, axis-aligned, fast-rounded-corner-only
  masks fitting inside the parent rrect, no copy requests or capture
  (`EmitSurfaceContent`, `CanPotentiallyMergePass`,
  `MaskFilterInfoExt::CanMergeMaskFilterInfo`,
  `components/viz/service/display/surface_aggregator.cc`).
  Lines 622-627 and 881-900; also blocked by `prevent_merge` and by a
  surface that is both reflected and scaled. Capture is a hint, to stop
  the layout flipping between merged and unmerged.

## 4. Painted against composited effects
- `paint_chunks_to_cc_layer.cc` `ConversionContext::StartEffect`:
  opacity only -> SaveLayerAlphaOp; blend/mask -> SaveLayerOp with
  flags; filter -> SaveLayerOp with image filter; backdrop filter ->
  SaveLayerFiltersOp then clear outside bounds; clips ->
  ClipRect/ClipRRect/ClipPath. Bounds mapped through the filter
  (`UpdateSaveLayerBounds`); reference filters seed with
  `FilterOutputBounds`.
- Effect compositing reasons (`compositing_reasons.h`): kBackdropFilter
  (always), kBackdropFilterMask, active opacity/filter/backdrop-filter
  animations, will-change transform/opacity/filter/backdrop-filter/
  mix-blend-mode. Plain `filter` or `mix-blend-mode` is not a direct
  reason (inferred from the list).
  Now read directly for `filter`:
  `third_party/blink/renderer/core/paint/compositing/compositing_reason_finder.cc`
  tests `HasBackdropFilter()` (271, 494), will-change (125-132) and
  current animations (647-659), and never a plain `filter`. The comment
  at 650-656 says why a backdrop-filter animation whose value cannot
  change is not composited: it would cost surfaces for the element and
  for its backdrop root.
- So a static blur is usually rastered into tiles; composited or
  animated ones are applied by viz on a render pass each drawn frame.

## 5. Backdrop-filter
- Explainer https://github.com/mfreed7/backdrop-filter-feature: shipped
  M76 (2019); EffectNode -> render pass -> renderer reads back the
  destination, filters, clips to the border rrect, draws before the
  element's contents. Backdrop root limits readback to the nearest
  ancestor surface for performance. Blink sets kBackdropScope and
  hoists the backdrop effect above synthetic clip effects.
- viz (`skia_renderer.cc`): `CalculateRPDQParams` clips to
  `backdrop_filter_bounds` ∩ pass output, composes `Crop` with kMirror
  when the filter needs outside pixels; `PrepareCanvasForRPDQ` uses
  `saveLayer` with `SkCanvasPriv::ScaledBackdropLayer` and
  `backdrop_filter_quality` (Skia does the readback);
  `ClearOutsideBackdropBounds` erases outside the rrect.
  Lines: 3200-3309 (parameters), 1811-1849 (canvas). The clip is set
  before the `saveLayer`, so only the needed part of the backdrop is
  filtered.
- `AddRootReadbackPass` (`surface_aggregator.cc:1191-1238`): an extra
  root pass, by the renderer's `ExtraPassForReadbackOption` (none, as
  needed, always), when the root holds an RPDQ with any backdrop filter,
  pixel-moving or not. Turning it on or off damages the whole root.
  `Display` picks the option (`display.cc:543-551`): none by default, as
  needed when the root is a Vulkan secondary command buffer. That is
  Android WebView on Vulkan: it draws inside the app's own render pass
  and cannot read that target back, so one backdrop filter costs a
  full-screen intermediate pass there.
- Edge mode changed to mirror (blink-dev PSA 2024-07-24, ship M129):
  https://groups.google.com/a/chromium.org/g/blink-dev/c/ZtMnFCHZhMQ
- Overlays: an RPDQ with a backdrop filter is never promoted by
  `overlay_candidate_factory.cc` (559, `kFailBackdropFilter`), and
  candidates beneath one are refused (`IsOccludedByFilteredQuad`
  280-301): hardware planes meet only in the display controller, so the
  GPU cannot read them back (`overlay_strategy_underlay.cc:55-64`). A
  required (protected) overlay is promoted all the same.
- Mac hands some backdrop filters to Core Animation: see section 7,
  "Delegated compositing". Android and Windows hand over none.
- No cross-frame cache of the filtered backdrop found.

## 6. Tiling, raster, compositor-only animation
- PictureLayer: one PictureLayerTiling per raster scale, sparse tile
  grid (`cc/tiles/picture_layer_tiling.h`). Tiles ~256² software,
  ~viewport width × ¼ height GPU (`docs/how_cc_works.md`).
- Invalidation: Blink raster invalidation ->
  `PictureLayerTiling::Invalidate`; tiles shared pending/active outside
  it (`TakeTilesAndPropertiesFrom`). New scale = new tiling.
- `cc/layers/picture_layer_impl.cc`: transform animation rasters at
  max animation scale (capped to viewport area); `will-change:
  transform` freezes scale; pinch steps 2×; `CleanUpTilingsOnActiveLayer`
  drops out-of-range tilings. LCD text disallowed by will-change
  transform, transform animation, filter/backdrop filter, fractional
  translation, non-opaque contents/background.
- Scale rules, verified (`picture_layer_impl.cc:53-79, 1247-1375,
  1574-1595`): a pinch re-rasters when the raster scale is above the
  ideal or more than 2x below it, snapping to an existing tiling within
  1.2x. A running transform animation keeps its scale unless the ideal
  exceeds it by 1.5x. A will-change layer keeps its scale while it is at
  least the native scale, or a quarter of the ideal when the ideal is
  under a quarter of native.
- Partial raster: a tile invalidated in part records the invalid rect
  and the old tile's id (`picture_layer_tiling.cc:287-337`), and only
  the invalid part is rastered into the old resource. Not with MSAA,
  because the resolve ignores the clip
  (`cc/tiles/tile_manager.cc:1984-1991`).
- GPU tile height is a quarter of the viewport, or a half or the whole
  for layers at most a half or a quarter as wide as the base tile;
  layers wider than a tile use half-width tiles
  (`cc/layers/tile_size_calculator.cc:63-168`).
- Compositor-animatable (`third_party/blink/renderer/core/animation/compositor_animations.cc`,
  `kCompositableProperties`): transform, translate, rotate, scale,
  opacity, filter, backdrop-filter; background-color and clip-path only
  via native paint worklets (84-90). `filter` keyframes with a
  pixel-moving operation (blur, drop-shadow) are NOT composited
  (`kFilterRelatedPropertyMayMovePixels`, 451-457). `backdrop-filter`
  keyframes with a blur ARE, since the element's bounds do not change;
  only reference filters are refused there (459-468).

## 7. viz
- `DrawQuad::Material` (`components/viz/common/quads/draw_quad.h`):
  kDebugBorder, kPictureContent, kCompositorRenderPass,
  kAggregatedRenderPass, kSolidColor, kSharedElement, kSurfaceContent,
  kTextureContent, kTiledContent, kVideoHole.
- SharedQuadState (`shared_quad_state.h`): quad_to_target_transform,
  quad_layer_rect, visible_quad_layer_rect, mask_filter_info,
  clip_rect, are_contents_opaque, opacity, blend_mode,
  sorting_context_id, layer_id, is_fast_rounded_corner,
  overlay_damage_index, offset_tag. Per-quad effect vocabulary:
  transform, rect clip, one rrect or gradient mask, opacity, blend.
- Render pass (`render_pass_internal.h`): output_rect, damage_rect,
  transform_to_root_target, has_transparent_background,
  cache_render_pass, has_damage_from_contributing_content,
  copy_requests. No filter fields: those are on the RPDQ (section 1).
- Caching. `cache_render_pass` comes from
  `EffectNode.cache_render_surface` (`cc/layers/render_surface_impl.cc:165`),
  set by browser UI through `ui::Layer`'s
  `AddCacheRenderSurfaceRequest` (`ui/compositor/layer.h:613-618`; it also
  disables occlusion culling; codereview 2873593002, 2017).
  - Whole-pass skip, `DirectRenderer::CanSkipRenderPass`
    (`direct_renderer.cc:877-903`): not the root; cached, or the flag
    `kAllowUndamagedNonrootRenderPassToSkip` (default on for Mac and
    Windows only, `components/viz/common/features.cc:259-264`); no damage
    from contributing content; no copy request; the backing was drawn for
    the same output rect.
  - Partial redraw, on EVERY platform (1136-1175): a non-root pass whose
    backing was drawn for the same rect is redrawn only inside its
    damage rect, and an empty scissor ends the pass early (784-788). So
    retained pass contents are the normal case, not a UI special case.
  - `has_damage_from_contributing_content` leaves out changes to the
    surface's own opacity or transform
    (`cc/trees/damage_tracker.cc:465-489`), so a surface can move or fade
    without its pass being redrawn.
  - Backing kept by pass id. Dropped when the pass is absent from the
    frame, or when size, format, alpha type, colour space or scanout kind
    no longer fits (`skia_renderer.cc:590-606, 3616-3703`). Sizes are
    rounded up to 64 px so a growing effect does not reallocate each
    frame (`direct_renderer.cc:1188-1214`).
  - Full redraw is forced when the parent's clip grows, when a pass
    becomes merged or unmerged, or for a copy request
    (`surface_aggregator.cc:291-359`). A cached pass takes full damage in
    aggregation, and so does any pass inside a pixel-moving filter,
    transitively (1684-1694, 1895-1898, 1952-1956).
  - Commit 453e7d09 (kylechar, 2021-09-17, main@{#922578}, bug 1194082).
    Before: one cached pass anywhere stopped the aggregator dropping
    undamaged quads for the whole frame. After: only the subtree feeding
    a cached pass is exempt, and a cached pass outside the frame's damage
    may be dropped too, since its contents have not changed.

### Overlays: what a quad must be
`overlay_candidate_factory.cc`, `FromDrawQuad` 142-208 and the helpers it
calls. A quad is refused when:
- an output colour matrix is set (148);
- opacity is not 1, unless delegated (157);
- blend is neither Src nor SrcOver (164);
- it has a gradient mask (169);
- it is a solid colour, tile or RPDQ, unless delegated (177-205);
- its resource is not marked as an overlay candidate (344), or the
  format is not in the short overlay list, unless delegated (361);
- it is a texture with priority hint kNone (636), nearest-neighbour
  filtering (647) or a background colour that is not transparent
  (657-666; black behind opaque content is allowed);
- its transform is not axis aligned, unless arbitrary transforms are
  supported (520-554), or it combines such a transform with a clip
  (440-444);
- a rounded corner touches it and the strategy has no mask support
  (458-464).

Strategies (the vocabulary is shared by Android and ChromeOS; Mac and
Windows have their own processors):
- Single on top (`overlay_strategy_single_on_top.cc`): z = 1. No mask
  filter; nothing visible above it; `visible_rect` must equal `rect`
  (`IsOccluded` 304-337). The quad is removed from the pass.
- Underlay, i.e. hole punch (`overlay_strategy_underlay.cc:26-134`): z =
  -1. The quad is replaced by transparent black with SrcOver, or, with
  rounded corners, by black with kDstOut, so the hole itself carries the
  anti-aliased rounded edge. The primary plane must then be non-opaque
  and blend. Refused beneath a backdrop filter unless required. Content
  above it is allowed: that is the point of an underlay.
- Fullscreen (`overlay_strategy_fullscreen.cc:56-156`): the front quad is
  opaque, has no mask filter and covers the display (or the rest is
  black); every quad is then dropped, the primary plane with them.
- Selection (`overlay_processor_using_strategy.cc`): one overlay a frame
  by default (`features.cc:144-150, 600-606`; up to 8 on ChromeOS).
  Ranked by required, rounded-display masks, low latency, then modelled
  power gain (670-723); a candidate must be changing and must gain power
  (640-668). A copy request on the root blocks overlays for 10 frames
  (`overlay_processor_using_strategy.h:95`), against flicker. A required
  overlay that fails is retried with less downscale, by clipping
  (770-805).
- Protected video (hardware protected, priority kRequired, or a video
  hole quad, `overlay_candidate.cc:80-94`) is a required overlay. It
  still goes through the factory, but it is promoted even under a
  backdrop filter, and its clip and 2x chroma alignment are baked in
  rather than being grounds for refusal (`overlay_candidate_factory.cc:705-798`).

### Overlays on Android
- Two processors (`overlay_processor_interface.cc:130-147`).
  `OverlayProcessorSurfaceControl` when the renderer allocates its own
  buffers, the normal case. `OverlayProcessorAndroid` is the older path:
  the video is already in its own SurfaceView, only the underlay strategy
  exists, and the opacity of the video is not checked because it cannot
  be known (`overlay_processor_android.cc:52-60`).
- SurfaceControl needs Android 10 (11 on Samsung,
  `ui/gfx/android/android_surface_control_compat.cc:759-768`), is not used
  on a short list of devices or where only one AImageReader image can be
  held, and is on by default in Chrome, off in WebView except on TV
  (`gpu/config/gpu_finch_features.cc:159-172, 742-796`).
- Strategies there (`overlay_processor_surface_control.cc:45-65`):
  underlay first, transparent candidates allowed; then single on top
  (default on). Tried in that order, not sorted by power gain, because
  the underlay path is the more mature; the "changing" and power
  thresholds are off, because overlay damage is not tracked reliably.
- Extra disqualifiers there (`CheckOverlaySupportImpl`, 77-160):
  - HDR content, unless protected or on a TV. Off since 2026-09-03
    (commit 6781600f772f): SurfaceFlinger's tone mapping differs from
    Skia's, so the video changed colour as controls came and went, and no
    power was saved when SurfaceFlinger had to tone map on the GPU. TV
    was re-enabled 2026-10-21 (commit bac399144196);
  - a colour space SurfaceControl cannot name;
  - any transform but none or vertical flip, after the display's own
    rotation is removed;
  - a clipped rect left empty; positions are clipped to be non-negative.
- What crosses to SurfaceFlinger
  (`ui/gl/gl_surface_egl_surface_control.cc:342-493`): a buffer with its
  fence, z order, source and destination rect, transform, an opaque flag,
  damage, colour space with HDR data and brightness ratio, frame rate, a
  secure flag. NOT passed: opacity, rounded corners, blur, shadow. The
  plane data carries `rounded_corners` and `opacity`, but this function
  reads neither. So on Android viz hands the system NO effect at all:
  only buffers. The hole punch, drawn by Skia, does the rounding.
- Delegated compositing does not apply: neither Android processor turns
  on the delegated mode of the candidate factory, so solid colours,
  tiles and render passes always go through Skia. A tile or effect never
  becomes a SurfaceFlinger layer. SurfaceFlinger can blur and round
  layers itself (see the Android notes); viz does not ask it to.

### Delegated compositing
- Mac (`ca_layer_overlay.cc`, `ProcessForCALayerOverlays` 656-736).
  All or nothing for the root pass: any failing quad clears the list and
  Skia draws the root. It fails on:
  - remote layer API absent; video capture; copy requests;
  - too many quads in the root pass: 128, or 300 with 5 or more videos
    (75-98, 663, 721-726). Core Animation slows down, and can corrupt,
    above that. `kCALayerNewLimit` would raise both to 1024 and is off by
    default;
  - more than 30 RPDQs (94), as each is a second blit;
  - any blend but SrcOver (471); a mask rrect Core Animation cannot
    express (486-491): corners must share one circular radius, or be
    zero (the zero case since 2026-08-11, commit 87ee371b779c);
  - a picture, surface or debug-border quad; a resource that is not an
    overlay candidate;
  - an RPDQ in a 3D sorting context, with an unsupported foreground
    filter (supported: grayscale, sepia, saturate, hue-rotate, invert,
    brightness, contrast, opacity, blur, drop-shadow, 109-125), or with a
    clip or mask under a non-axis-aligned transform;
  - different clip rects inside one 3D sorting context (599-616).
- Foreground filters and an RPDQ's opacity are NOT given to Core
  Animation: Skia draws the filtered result into the layer's IOSurface
  (comment 393-395). Only the result is a CALayer.
- Backdrop filters can be (`ExtractBackdropFilter` 181-348), new in
  November 2026 (commits 5e754a072ced and d93d4d327401 of 2026-11-09,
  e2d17b692af0 of 2026-11-11, bug 558556742), through the private
  `CABackdropLayer` and `CAFilter` classes, and OFF by default
  (`kCoreAnimationBackdropFilter`,
  `ui/base/cocoa/ca_backdrop_filter_api.mm`). Accepted: one blur, then
  saturate, brightness and contrast folded into one colour matrix.
  Refused: any foreground filter; a mask or gradient mask; opacity other
  than 1; non-uniform scale with a blur; a colour step before the blur; a
  second blur; bounds that are not a rect, oval or rrect.
  - Why opacity is refused
    (`ui/accelerated_widget_mac/ca_renderer_layer_tree.mm:496-508`): CSS
    opacity covers backdrop and content as one group; two sibling layers
    cannot fade as a group, and wrapping them in a group stops
    `CABackdropLayer` seeing what is behind it.
  - Core Animation has no mirror edge mode, so pixels near the edge of a
    blur differ from Skia's (comment in the same .mm).
- When the whole-pass path fails on Mac, protected and HDR video still go
  below the primary plane by hole punch
  (`PutForcedOverlayContentIntoUnderlays` 618-654).
- Windows. Video alone (`dc_layer_overlay.cc`): refused for a blend other
  than SrcOver, a non-axis-aligned transform (199), a backdrop filter in
  front that intersects (204-208), too many YUV planes, or colour-space
  and vendor limits; hardware-protected video always passes. Rounded
  corners or occlusion force an underlay (231-274), and an underlay needs
  an opaque quad unless it is rounded (221-228). If several clear videos
  are present and not all fit, none is promoted (938-946). On-top is
  tried first, as underlays cost more (1077).
- Windows delegated (`overlay_processor_win.cc:496-596`):
  `kDelegatedCompositing` is off by default (`features.cc:153-180`; mode
  limit-to-UI on Windows, full elsewhere). Fails on capture, more than
  2048 quads, more than 256 quads with rounded corners, or any quad the
  factory refuses. In UI mode each web page keeps its own pass, and its
  video is placed around that pass, inheriting its clip and corners
  (816-951).
- ChromeOS/Lacros over Wayland (FOSDEM 2024 Igalia slides) passes rrect
  and clip rect to Ash.

### Mobile and tile-based GPUs
No rule in cc or viz that I read is written as "for a tile-based GPU".
The tuning shows in defaults and driver lists.
- Which backend rasters and composites on Android:
  - Graphite is off by default on Android, on for Apple and Windows
    (`gpu/config/gpu_finch_features.cc:403-413`). When on, it runs over
    Dawn's Vulkan, and only on devices already allowed Vulkan (583-589).
  - So the default is Ganesh, over Vulkan where the device passes a list
    and over GL elsewhere. The Vulkan flag is on by default for Android
    (`ui/gl/gl_switches.cc:413-425`), but `CheckVulkanCompatibilities`
    (749-863) is strict. Adreno: only the Adreno 630 with a new driver;
    the comment says Vulkan otherwise did no better than GL there. Mali:
    not Utgard, Midgard or G31, G51, G52 (too slow), G57 only with a new
    driver, MediaTek parts only past a 2022 conformance level. PowerVR:
    only the C, D and E series names. Intel, Broadcom and software
    devices: no.
  - WebView composites into the app's frame with whatever HWUI uses, and
    takes Vulkan only when HWUI's draw functor does.
- MSAA for tiles (`cc/trees/layer_tree_host_impl.cc:2216-2231,
  3644-3737`): only when a tile's display list has enough "slow paths"
  (the counter's name for costly paths), none asks for no anti-aliasing, and the driver
  is not marked slow. 4 samples at 2x density or on low-end devices, else
  8. On Windows, Linux and Android the tile is drawn with Skia's dynamic
  MSAA (`cc/raster/gpu_raster_buffer_provider.cc:108-114`); Graphite
  always is (`gpu/command_buffer/service/raster_decoder.cc:2599-2605`).
- MSAA driver history on Android: Mali-G720 has it disabled for Ganesh
  (`gpu/config/gpu_driver_bug_list.json`, id 517: repeated MSAA tiles
  with large display lists time out in the driver); Intel is marked slow
  (id 241); Android is limited to 4 samples (id 268). PowerVR on Vulkan
  has MSAA on, while lazily allocated attachments resolved inside the
  pass are off (`gpu_finch_features.cc:934-947`): the tile-memory form of
  MSAA exists and is not trusted yet there.
- Render passes in viz are never multisampled
  (`components/viz/service/display_embedder/skia_output_surface_impl_on_gpu.cc:652-658`):
  so quad edges and rounded clips are anti-aliased in the shader
  (inference).
- Android buffers are created with the Vulkan input-attachment usage
  (`gpu/command_buffer/service/shared_image/ahardwarebuffer_image_backing_factory.cc:197-203`),
  so a destination read inside the render pass is possible; whether one
  is used is Skia's choice (see the Skia notes).
- A backdrop blur has no mobile variant: same code, same `saveLayer`
  readback on Android as on desktop.
- The whole-pass skip flag is off on Android, but partial redraw still
  applies there, which matters more on a tiler: an untouched pass has no
  work, a partly damaged one still loads and stores its tiles
  (inference, not stated in the source).
- Compositing runs on its own GPU thread on Android
  (`kEnableDrDc`, default on there, `gpu_finch_features.cc:296-306`), so
  tile raster does not block a frame.
- A smaller raster area for memory (10 MiB or more saved on Android) was
  turned off in April 2024: it showed blank areas on scrolling
  (`cc/base/features.cc:44-50`).

## 8. Damage
- Damage is one accumulated bounding rect a surface
  (`cc/trees/damage_tracker.cc`), not a region, so two far-apart changes
  damage everything between.
- Foreground filter: the surface's own damage is mapped forward through
  `Filters().MapRect` (248-254). A changed filter, or other property that
  alters the surface, damages its whole content rect (260-263). A new or
  moved surface damages its old and new rects in its target (533-546).
- Backdrop filter, in draw order: when the filter is pixel-moving and its
  rect intersects the damage accumulated BENEATH it so far, its whole
  rect is added (520-531). Damage from removed layers is known only at
  the end, so it is tested afterwards against the same surfaces
  (199-226). A colour-only backdrop filter does not widen damage.
- Example: a 1-px change under a 400 x 300 blurred bar damages the bar's
  whole 400 x 300; the same change under a brightness-only bar damages 1
  px. Damage drawn above the bar does not widen it.
- viz repeats the rule across surfaces
  (`surface_aggregator.cc:1672-1970`): a pixel-moving backdrop RPDQ that
  intersects damage from below, from its parent or from its own surface
  adds its full rect; a TODO notes that the backdrop bounds would be
  tighter. `ProcessPixelMovingFilters` (444-506) adds the same rects to
  the list used for overlays.
- The renderer widens the root scissor the same way
  (`ExpandDamageForPixelMovingFilters`, `direct_renderer.cc:1044-1085`):
  the backdrop quad's whole rect, or the foreground's expanded rect cut
  by its clip. Metrics PartialSwap.RootDamage, TotalDamage and ExtraDamage
  record what this costs in the field; no public values found.
- A clip around a pixel-moving filter is expanded, so that content
  outside the clip that blurs into it is still drawn
  (`cc/layers/render_surface_impl.cc:239-296`).
- Overlays reduce damage (`overlay_processor_using_strategy.cc:416-588`):
  in steady state the overlay's own damage is taken out of the root, so a
  playing video costs no GPU composite. The overlay's rect is damaged in
  full on promotion to an underlay or a transparent overlay, on
  demotion, on a switch from on-top to underlay, on opaque becoming
  transparent, and when a mask filter is added or removed.
- Damage drives partial swap and overlays (how_cc_works.md "Damage").

## 9. Usage (https://chromestatus.com/data/csspopularity, 2026-12-20, % of page loads)
opacity 86.6, border-radius 85.9, transform 85.1, box-shadow 81.9,
filter 56.9, clip-path 48.6, text-shadow 45.4, will-change 43.3,
backdrop-filter 40.4, mask-image 33.1 (-webkit- alias 31.6),
isolation 27.8, mask 25.7 (-webkit- alias 19.5), -webkit-clip-path
alias 13.6, mix-blend-mode 12.4, background-blend-mode 4.4.
Counts stylesheet use, not rendered or composited use.

## Retention

| Item | Kept | Keyed by | Invalidated by |
|---|---|---|---|
| Tiles | rasterized pixels | layer, raster scale, tile index | raster invalidation; scale change; LCD-text change |
| Effects painted into a picture | inside tiles | as tiles | repaint; blur radius change re-rasters |
| Composited EffectNode | parameters only; viz reapplies per drawn frame | element id | property change -> damage |
| Render pass backing | allocation reused | pass id | pass absent or too small |
| Render pass contents, whole-pass skip | if cache_render_pass (UI), or undamaged-skip flag (Mac, Win) | pass id | contributing damage, copy request, other output rect |
| Render pass contents, partial redraw | all platforms; only the damage rect is redrawn | pass id | output rect change, merge change, parent clip growth, being inside a pixel-moving filter |
| Backdrop-filter result | not cached (none found) | | |
| Fast rounded corner | nothing (analytic per quad) | | |
| Overlay RPDQ backings (filter output, Mac and Windows) | reused if the pass was skipped and the RPDQ equals last frame's (`skia_renderer.cc:3866-3934`) | pass | any RPDQ or shared-state change |

- Animate without redoing work: transform, opacity, non-pixel-moving
  filter, backdrop-filter; background-color and clip-path via paint
  worklets. Blur radius animation runs on the compositor for
  `backdrop-filter`, not for `filter` (section 6).
- The filtered result of a foreground filter is kept only in the overlay
  case above; otherwise the pass is kept and the filter is run again
  whenever its area is redrawn.
- Removed because it cost more than it saved: rounded-corner mask
  textures (FastBorderRadius 2019; ChromeOS 2019-06-28, including the
  overview window surface cache).

## Looked for and not found
- Cross-frame cache of backdrop-filter output.
- Rationale or date for `kAllowUndamagedNonrootRenderPassToSkip` being
  Mac/Windows only.
- Public data on render-surface counts on real pages.
- Any use by Chrome of SurfaceFlinger's blur, rounded corners or alpha.
- Any cc or viz rule stated in terms of tile-based GPUs.
- Hole-punch detail in the VideoNG article
  (https://developer.chrome.com/docs/chromium/videong): it describes
  overlays in general and reports full-screen video power halved on macOS.

## Contradictions between sources
- RESOLVED: CALayer cap with kCALayerNewLimit. The code uses 1024
  (`ca_layer_overlay.cc:79, 87`); the 512 in the comment at
  `components/viz/common/features.cc:233-240` is stale. The flag is off
  by default, so the caps in force are 128 and 300.
- CORRECTED from round 1: "blur radius animation is not compositable"
  holds for `filter` only.
- CORRECTED: Mac foreground filters are drawn by Skia into the layer, not
  mapped to Core Animation; backdrop filters can be, behind a flag that
  is off by default.
- CORRECTED: retained pass contents are not limited to cached passes and
  the Mac/Windows flag; partial redraw applies everywhere.
- CORRECTED: `overlay_processor_delegated.cc` no longer exists;
  `overlay_processor_delegated_support.cc` replaced it and maps each
  refusal to a status for the metric Viz.DelegatedCompositing.Status.
- CORRECTED: filters are on the RPDQ, not on the render pass.
- CORRECTED: `ui::Layer`'s cache request is now a counted
  `AddCacheRenderSurfaceRequest`, not `SetCacheRenderSurface`.
- Blink and viz disagree on Mac corners: viz now accepts corners that are
  one radius or zero; Blink still demands four equal ones
  (`property_tree_manager.cc:1064`), so a tab-shaped rounding still
  makes a mask surface.
- how_cc_works.md lists subtree opacity as a surface case without the
  single-layer exception that property_tree_manager.cc implements.
- FastBorderRadius doc says "GL shader"; today SkiaRenderer uses Skia
  `clipRRect`.

## Leads for other areas
- skia-layers: `SkCanvasPriv::ScaledBackdropLayer`; `Crop` with kMirror.
- fuchsia-ca-css: `ExtractBackdropFilter` and its refusal list show
  where Core Animation's group model and CSS's differ (opacity with a
  backdrop; no mirror edge mode).
- android: Chrome asks SurfaceFlinger for no effects; check whether HWUI
  or launcher code does, and at what cost.
- skia-layers: Ganesh against Vulkan on Adreno, and dynamic MSAA on
  tile-based GPUs, are Skia's side of the driver lists in section 7.
- Synthesis: Chrome's per-quad vocabulary (transform, rect clip, one
  rrect or gradient mask, opacity, blend) is the "small set of node
  properties"; everything else is a render pass.

## Not established
- What users run: field trials can override every flag default above
  (Graphite and Vulkan on Android, SurfaceControl, the Mac backdrop
  layer, Windows delegation).
- Any measured cost of a render pass, a backdrop readback or an MSAA
  resolve on a mobile GPU: the source gives lists and thresholds, no
  numbers.
- Whether Skia, inside viz, reads the destination by input attachment or
  by a copy on Android Vulkan.
- The slow-path count that turns on MSAA (`kMinNumberOfSlowPathsForMSAA`:
  the definition was not found in the files read).
- The Windows delegated-compositing design document was not found; the
  account above is from source only.
