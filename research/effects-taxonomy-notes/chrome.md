# Notes: chrome (Chromium as a consumer of effects)

Gatherer: `chrome`, round 1, 2026-12-22. No local Chromium checkout;
all source read from the GitHub mirror of `chromium/chromium` at `main`
on 2026-12-22 (raw.githubusercontent.com/chromium/chromium/main/...),
cited below by tree path. Line numbers were not available from the
fetch tool; cite by file and symbol. Source was read through a
summarizing fetch tool, so wording is paraphrase; a verifier should
spot-check symbol names against source.chromium.org.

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
  (factory calls in paint_filter.cc, not read). This is the SVG
  filter-primitive graph.

### CSS-level filter list (`cc/paint/filter_operation.h`)
`FilterOperation::FilterType`: GRAYSCALE, SEPIA, SATURATE, HUE_ROTATE,
INVERT, BRIGHTNESS, CONTRAST, OPACITY, BLUR (tile mode, default
decal), DROP_SHADOW, COLOR_MATRIX (4x5), ZOOM, REFERENCE (wraps any
`PaintFilter`, i.e. an SVG filter graph), SATURATING_BRIGHTNESS,
ALPHA_THRESHOLD, OFFSET (last three "not used in CSS/SVG").
- `FilterOperations` (a linear chain, REFERENCE as the escape hatch to
  a DAG) is what EffectNode and viz render passes carry, for both
  `filters` and `backdrop_filters`.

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

## 3. Avoiding render surfaces

### Fast rounded corners
- `ShaderBasedRRect()` (property_tree_manager.cc) gives the fast path
  (`mask_filter_info`, `is_fast_rounded_corner = true`) unless: needs
  2D axis alignment; clip-path present; elliptical corner (rx != ry);
  on Mac, corners differ; transform to target not a 2D translation;
  invalid rrect. Else kRoundedCorner / kClipPath surface plus mask
  layer.
- One rounded clip per quad: nested non-surface rounded clips force
  surfaces since a SharedQuadState carries one mask filter
  (`SwitchToEffectNodeWithSynthesizedClip` comments).
- viz: SkiaRenderer `PrepareCanvas` applies an anti-aliased device-space
  `clipRRect`; gradient mask via `PrepareGradient` as `clipShader` of an
  alpha-only linear gradient
  (`components/viz/service/display/skia_renderer.cc`).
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
- SurfaceAggregator merges an embedded surface's root pass when
  `allow_merge`, opacity ~1, axis-aligned, fast-rounded-corner-only
  masks fitting inside the parent rrect, no copy requests or capture
  (`EmitSurfaceContent`, `CanPotentiallyMergePass`,
  `MaskFilterInfoExt::CanMergeMaskFilterInfo`,
  `components/viz/service/display/surface_aggregator.cc`).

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
- `AddRootReadbackPass` (surface_aggregator.cc): extra root pass when
  the root has a backdrop-filtered RPDQ; toggling fully damages root.
- Edge mode changed to mirror (blink-dev PSA 2024-07-24, ship M129):
  https://groups.google.com/a/chromium.org/g/blink-dev/c/ZtMnFCHZhMQ
- Overlays: RPDQ with backdrop filter never promoted
  (`kFailBackdropFilter`); candidates beneath one are occluded
  (`IsOccludedByFilteredQuad`, `overlay_candidate_factory.cc`). Mac
  CALayer path maps backdrop blur/saturate/brightness/contrast to Core
  Animation (`ca_layer_overlay.cc`).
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
- Compositor-animatable (`third_party/blink/renderer/core/animation/compositor_animations.cc`,
  `kCompositableProperties`): transform, translate, rotate, scale,
  opacity, filter, backdrop-filter; background-color and clip-path only
  via native paint worklets. `kFilterRelatedPropertyMayMovePixels`:
  pixel-moving filter keyframes are not composited.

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
  copy_requests (+ filters, backdrop filters on derived types).
- Caching: `cache_render_pass` from `EffectNode.cache_render_surface`
  (`RenderSurfaceImpl::ShouldCacheRenderSurface`), set by browser UI via
  `ui::Layer::SetCacheRenderSurface` (codereview 2873593002, 2017;
  also disables occlusion culling). `DirectRenderer::CanSkipRenderPass`
  (`direct_renderer.cc`) skips a non-root pass if cached or flag
  `kAllowUndamagedNonrootRenderPassToSkip` (enabled Mac and Windows
  only, `components/viz/common/features.cc`), no contributing damage,
  no copy requests, backing drawn rect == output_rect. Cached passes get
  full damage in aggregation.
- Overlays (`overlay_candidate_factory.cc`): texture and video hole
  promotable; solid color, RPDQ, tile only under delegated compositing.
  Blockers: color matrix, opacity != 1 (non-delegated), blend not
  src/srcover, gradient mask, rounded corners if unsupported,
  non-axis-aligned transform, nearest filter, format, backdrop filter.
  Strategies kSingleOnTop, kUnderlay (negative z, transparent hole in a
  now non-opaque primary plane), kFullscreen
  (`overlay_processor_using_strategy.cc`); ranking: required/protected,
  rounded-display masks, low latency, modeled power gain from damage.
  `MaxOverlaysConsidered` 1, or 8 with kUseMultipleOverlays (default
  ChromeOS only).
- Protected video: `requires_overlay` -> kHardwareProtection; video
  hole quad is the hole punch.
- Delegated compositing: Mac `ca_layer_overlay.cc` maps quads and RPDQ
  filters (grayscale, sepia, saturate, hue-rotate, invert, brightness,
  contrast, opacity, blur, drop-shadow) to CALayers; uniform circular
  corner radius only; mostly all-or-nothing; cap 128 (300 with ≥5
  videos); fails on non-srcover blend, sorting context, copy requests,
  >30 RPDQs. Windows: `kDelegatedCompositing` disabled by default,
  mode limit_to_ui. ChromeOS/Lacros over Wayland (FOSDEM 2024 Igalia
  slides) passes rrect and clip rect to Ash.

## 8. Damage
- `cc/trees/damage_tracker.cc`: per-surface accumulation; changed
  layer/surface damages old and new rect; own opacity/transform change
  damages target's target. Filters: `Filters().MapRect` grows damage.
  Pixel-moving backdrop filter: damage beneath that intersects damages
  the whole rect; `intersects_damage_under` set.
- viz: `ExpandDamageForPixelMovingFilters` (direct_renderer.cc);
  aggregator `PrewalkRenderPass` and `ProcessPixelMovingFilters`.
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
| Render pass contents | only if cache_render_pass (UI) or undamaged-skip flag (Mac, Win) | pass id | contributing damage, copy request |
| Backdrop-filter result | not cached (none found) | | |
| Fast rounded corner | nothing (analytic per quad) | | |
| Overlay RPDQ backings | reused if unchanged (`CanSkipRenderPassOverlay`) | pass | RPDQ change |

- Animate without redoing work: transform, opacity, non-pixel-moving
  filter, backdrop-filter; background-color and clip-path via paint
  worklets. Blur radius animation is not compositable.
- Removed because it cost more than it saved: rounded-corner mask
  textures (FastBorderRadius 2019; ChromeOS 2019-06-28, including the
  overview window surface cache).

## Looked for and not found
- Cross-frame cache of backdrop-filter output.
- Rationale or date for `kAllowUndamagedNonrootRenderPassToSkip` being
  Mac/Windows only.
- Field comments for render-pass filters/backdrop_filters.
- Explicit statement that plain `filter` is not a compositing reason.
- Public data on render-surface counts on real pages.
- Date of commit 453e7d09 "Change render pass caching behaviour"
  (fetch 503; snippet: aggregator draws only subtree feeding a cached
  pass, drops cached passes not intersecting damage).
- `overlay_processor_delegated.cc` text (404).

## Contradictions between sources
- CALayer cap with kCALayerNewLimit: 1024 per `ca_layer_overlay.cc`
  summary, 512 per `features.cc` comment.
- how_cc_works.md lists subtree opacity as a surface case without the
  single-layer exception that property_tree_manager.cc implements.
- FastBorderRadius doc says "GL shader"; today SkiaRenderer uses Skia
  `clipRRect`.

## Leads for other areas
- skia-layers: `SkCanvasPriv::ScaledBackdropLayer`; `Crop` with kMirror.
- fuchsia-ca-css: Mac CALayer mapping lists effects Core Animation
  takes natively.
- Synthesis: Chrome's per-quad vocabulary (transform, rect clip, one
  rrect or gradient mask, opacity, blend) is the "small set of node
  properties"; everything else is a render pass.

## Where I stopped
Stopped early (app restart). Covered all charter topics at least once
from source. Planned next, not done: verify symbol names on
source.chromium.org; read `cc/paint/paint_filter.cc` for SkImageFilters
mapping; `components/viz/common/quads/aggregated_render_pass.h` for
filter fields; `overlay_processor_delegated.cc` (try
chromium.googlesource.com `+/HEAD/...?format=TEXT`); commit 453e7d09
date; DComp/Windows delegated compositing doc; RenderingNG "VideoNG"
and "compositor" articles for overlay/hole-punch prose; resolve the
CALayer cap contradiction.
