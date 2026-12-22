# Effects taxonomy notes: android

Gatherer: android (round 1, partial; stopped early on request). All AOSP
sources read on 2026-12-22 from `android.googlesource.com` at
`refs/heads/main` (Gitiles shows no line numbers in the fetched text, so
citations give file and function). Abbreviations: FN = frameworks/native,
FB = frameworks/base. `G:` prefix = `https://android.googlesource.com/platform/`.

## 1. App toolkit: RenderNode property set

| Property / API | API level | What it maps to in HWUI | Offscreen? | Source |
|---|---|---|---|---|
| alpha + `setHasOverlappingRendering` | 29 (public RenderNode) | `setViewProperties`: layer node → alpha on layer paint; non-layer with `!hasOverlappingRendering` → per-draw alpha via `AlphaFilterCanvas`; non-layer overlapping → `saveLayerAlpha` (clip folded into savelayer bounds) | only when overlapping | G:frameworks/base/+/refs/heads/main/libs/hwui/pipeline/skia/RenderNodeDrawable.cpp; RenderNode reference doc says non-overlapping is a fast path avoiding the offscreen buffer, and the default is non-overlapping (https://developer.android.com/reference/android/graphics/RenderNode) |
| transform (translation, scale, rotation XYZ, pivot, camera distance) | 29 | matrix concatenated at draw; no re-record | no | RenderNode reference doc; FB libs/hwui/RenderProperties.h |
| clipToBounds / clipRect | 29 | `pendingClip` rect, quick-reject | no | RenderNodeDrawable.cpp |
| outline clip (`setClipToOutline`) | 29 | `clipOutline`: round rect → `clipRRect` (rect if r=0); other outlines → `clipPath` | no (AA clip) | RenderNodeDrawable.cpp |
| reveal clip (circular reveal) | internal | `clipPath`, takes precedence over outline | no | RenderNodeDrawable.cpp |
| elevation / translationZ, ambient + spot shadow colour | 29 (colours 28 on View) | Z-sorted inside reorder barriers; shadow drawn just before caster via `SkShadowUtils::DrawShadow` | no | FB libs/hwui/pipeline/skia/ReorderBarrierDrawables.cpp |
| `setUseCompositingLayer(force, paint)` | 29 | forces intermediate buffer; paint supplies blend mode, alpha, ColorFilter; implies clipToBounds | yes | RenderNode reference doc |
| layer type (View `setLayerType`) NONE / SOFTWARE / HARDWARE | 11 | `LayerType::{None,Software,RenderLayer}` | HARDWARE: retained texture | RenderProperties.h; https://developer.android.com/develop/ui/views/graphics/hardware-accel |
| `setRenderEffect` | 31 | `mImageFilter` (SkImageFilter); forces layer promotion | yes | RenderProperties.h `promotedToLayer`; RenderEffect reference |
| `setBackdropRenderEffect` | "version 37.2" per reference page (Android 17 QPR2 era) | `mBackdropImageFilter`; `BackdropFilterDrawable` snapshots the destination surface subset under the node, `SkImages::MakeWithFilter`, draws back in device space | yes (snapshot of backdrop) | RenderNode reference; FB libs/hwui/pipeline/skia/BackdropFilterDrawable.cpp (copyright 2022) |
| `setForceDarkAllowed` | 29 | per-paint colour rewrite at record/draw (see force dark below) | no | RenderNode reference; FB libs/hwui/CanvasTransform.cpp |
| stretch overscroll | 31 (EdgeEffect stretch) | `StretchEffect`: `UniformScale` behaviour → just a matrix; otherwise SkSL runtime shader sampling the layer snapshot (`ShaderHWUI` is the default behaviour) | yes when `requiresLayer()` | FB libs/hwui/effects/StretchEffect.cpp (2021); Properties.cpp `stretchEffectBehavior = ShaderHWUI` |
| `setProjectBackwards` / projection receiver | 29 | ripple drawn into ancestor's outline (`drawBackwardsProjectedNodes`) | no | RenderNodeDrawable.cpp |
| hole punch (`Canvas.punchHole`, hidden) | internal (~S) | records a marker; layers containing it get the region cut with `kDstOut` so a SurfaceView beneath shows through, with corner radii and alpha | n/a | RenderNodeDrawable.cpp (`hasHolePunches`); commit "Holepunch layers for SurfaceView", bug 184297961, mirrored at https://gerrit.omnirom.org/plugins/gitiles/android_frameworks_base/+/2dc632aee35ff3ae39c23baea8d080583b5bfe1e%5E%21 |

`promotedToLayer()` (RenderProperties.h) is true only if layer type is
None, the node fits in max texture size, and one of: functors need a layer;
an image filter (RenderEffect) is set; the stretch requires a layer; or
0 < alpha < 1 with overlapping rendering. The backdrop filter is not part
of the check. Functor (WebView etc.) layer forcing happens when the clip
may be complex (round-rect outline, reveal) or the matrix is not
scale/translate (`prepareForFunctorPresence`, same file).

### RenderEffect variants (all API 31 unless noted)
Source: https://developer.android.com/reference/android/graphics/RenderEffect
- `createBlurEffect(rx, ry, [input], TileMode)`
- `createBitmapEffect(bitmap, [src, dst])`
- `createColorFilterEffect(filter, [input])`
- `createOffsetEffect(dx, dy, [input])`
- `createBlendModeEffect(dst, src, BlendMode)`
- `createShaderEffect(shader)`
- `createChainEffect(outer, inner)`
- `createRuntimeShaderEffect(RuntimeShader, uniformName)`, API 33 (AGSL)

This is a DAG of Skia image filters exposed nearly 1:1 (memory: RenderEffect
wraps SkImageFilter nodes; consistent with `mImageFilter` being an
`sk_sp<SkImageFilter>` in RenderProperties.h). Applied only at the node
boundary, never per-draw.

### Canvas/Paint under hardware acceleration
From https://developer.android.com/develop/ui/views/graphics/hardware-accel
(table, first API with HW support): `setMaskFilter` never (✗);
`setLinearText` never; `setShadowLayer` (non-text) 28; `setPathEffect`
(lines) 28; framebuffer DARKEN/LIGHTEN/OVERLAY 28; nested ComposeShader 28;
`drawVertices` 29; `drawPicture` 23; `clipPath`/`clipRegion`/non-rect clip
ops 18. Complex shapes and `drawPath` scale correctly only from 28 (before,
rasterized at scale 1 as texture masks; doc tip "Don't modify shapes too
often: ... the hardware pipeline creates a new mask"). Doc says that
before 28 these were "textures drawn at scale 1.0". The 28 cut-over
coincides with HWUI moving to Skia (memory: Android 9 Pie made the Skia
pipeline default).

Doc guidance: alpha on a large view "doubles the required fill-rate";
hardware layers recommended only for the duration of an animation because
they "consume video memory".

### Force dark
FB libs/hwui/CanvasTransform.cpp (2018): rewrites paint colours in Lab
(`L' = min(110 − L, 100)`, applied only if it darkens), rebuilds linear
gradients stop by stop, rewrites single-colour-mode colour filters, and
inverts bitmaps only when a palette classification (light/dark) disagrees
with the target. Other shaders are untouched. A per-paint colour transform,
not a layer effect.

### Jetpack Compose `graphicsLayer`
- Docs (https://developer.android.com/develop/ui/compose/graphics/draw/modifiers):
  properties scale, translation, rotation XYZ, transformOrigin, alpha,
  shape + clip, shadowElevation, renderEffect, ambient/spot colours,
  compositingStrategy (Auto, Offscreen, ModulateAlpha; since Compose
  1.4.0-alpha02), blendMode/colorFilter, outsets (LayerOutsets, 1.12.0-alpha01).
  Auto: offscreen if alpha < 1 or RenderEffect; RenderEffect or overscroll
  always offscreen. ModulateAlpha: per-draw alpha, no buffer. Default
  graphicsLayer is isolation only (re-recording boundary), not
  rasterization.
- Mapping (G:platform/frameworks/support/+/refs/heads/androidx-main/compose/ui/ui-graphics/src/androidMain/kotlin/androidx/compose/ui/graphics/layer/GraphicsLayerV29.android.kt):
  1:1 onto RenderNode setters; blendMode and colorFilter go in a layer
  `Paint` passed to `setUseCompositingLayer`; strategy Offscreen →
  `setUseCompositingLayer(true)` + overlapping; ModulateAlpha →
  `setHasOverlappingRendering(false)`; Auto → overlapping true. A layer is
  forced when blendMode ≠ SrcOver, a colour filter is set, or a RenderEffect
  is set. RenderEffect applied only on API ≥ 31. `shadowElevation` →
  `RenderNode.elevation`. clip with outline → `clipToOutline`, else
  `clipToBounds`.

So Compose exposes the same fixed property set as Views, with no new
effects beyond what RenderNode offers.

## 2. HWUI pipeline (Skia)

- Display lists recorded on UI thread, drawn on RenderThread; only
  invalidated views re-record; property changes (alpha, transform) update
  only the parent's draw of the child (hardware-accel doc, "Hardware
  accelerated drawing model").
- Damage: `DamageAccumulator` in `RenderNode::prepareTreeImpl` (FB
  libs/hwui/RenderNode.cpp) pushes each node's transform; property changes
  damage old and new bounds; display-list changes damage before/after
  sync; a node hit twice damages everything. Nodes with a backdrop filter
  always `damageSelf`.
- Partial update: `CanvasContext::computeDirtyRect` (FB
  libs/hwui/renderthread/CanvasContext.cpp) uses buffer age; dirty =
  this frame's damage ∪ damage of the previous `bufferAge − 1` frames from
  `mSwapHistory`; full redraw on new surface, size change, age 0 or age
  beyond history. Undrawn frames record full-screen damage. Properties.cpp
  defaults: `useBufferAge = true`, `enablePartialUpdates = true`,
  `skipEmptyFrames = true`.
- Frame draw (`SkiaPipeline::renderFrameImpl`, FB
  libs/hwui/pipeline/skia/SkiaPipeline.cpp): device clip restriction to the
  dirty rect; layers rendered first.
- Hardware layers: `RenderNode::pushLayerUpdate` creates/updates via
  `createOrUpdateLayer`, enqueues the layer with its accumulated dirty rect;
  `SkiaPipeline::renderLayerImpl` sets the layer canvas clip restriction to
  the layer damage and replays the node. Layer released when the node stops
  being a render layer, becomes unrenderable, or exceeds max texture size.
  `buildLayer` can prefetch a layer; unused prefetched layers are freed with
  a warning.

### Shadows (HWUI)
- ReorderBarrierDrawables.cpp: caster path = outline (clipped to clip
  bounds if needed, intersected with reveal clip); casterAlpha = node alpha
  × outline alpha; ambient/spot alpha = global `LightingInfo` alphas ×
  casterAlpha; z-plane = (0,0,Z) or from the 3D matrix under perspective;
  light centre and radius global (one light per window); flag
  `kTransparentOccluder` if casterAlpha < 1. Casters within 0.1 Z of each
  other have shadows drawn together before either caster.
- Skia side (local checkout `SKIA` at 152a82566e, 2026-12-22):
  Ganesh `SurfaceDrawContext::drawFastShadow`
  (src/gpu/ganesh/SurfaceDrawContext.cpp ~1125-1165) draws an analytic
  `ShadowRRectOp` when the caster is a rect, circle, or simple circular
  rrect, the z-plane is untilted, and the matrix is a similarity. Otherwise
  `SkDevice::drawShadow` (src/utils/SkShadowUtils.cpp ~612-740): tessellated
  ambient/spot meshes cached in `SkResourceCache` (`CachedTessellations`,
  keyed by path, reusable under translation); uncached if path is volatile
  or z-plane tilted; blur fallback for concave paths with
  `kConcaveBlurOnly`. So the usual Material case (rounded-rect outline)
  is a single analytic draw, no blur, no offscreen.

## 3. System compositor: SurfaceFlinger + RenderEngine

### Layer state that is an effect
From FN services/surfaceflinger/FrontEnd/LayerSnapshotBuilder.cpp:
- alpha: multiplied down the hierarchy (`color.a = parent.a × requested.a`).
- colour transform: 4x4, composed parent × child.
- corner radius: `updateRoundedCorner`: one rounded-corner state per layer
  (crop rect + radius); parent's state inherited (mapped by the inverse
  local transform, radius scaled) and wins only if strictly inside the
  child's crop. A rounded-corner layer is never `isOpaque`.
- background blur radius: scaled by the parent's accumulated alpha; zero
  if `supportsBlur` is false. Blur regions: per-region alpha × layer alpha.
- shadow: `shadowSettings` (length, ambient/spot colour, global light
  position and radius), colours × alpha, caster translucent if not opaque
  or alpha < 1.
- stretch and edge extension: inherited from parent if not set.
- `forceClientComposition = shadow.length > 0 || stretch || edgeExtension`.

### What forces client (GPU) composition
- Shadows, stretch, edge extension (above).
- Rounded corners: `OutputLayer::isClientCompositionForced` is true when
  the layer has rounded corners and is not "peeking through" (FN
  services/surfaceflinger/CompositionEngine/src/OutputLayer.cpp). HWC has
  no rounded-corner path in this file.
- Background blur: `Output::findLayerRequestingBackgroundComposition`
  finds the blur layer; every layer up to and including it is forced to
  client composition (FN .../CompositionEngine/src/Output.cpp). Blur is
  disabled entirely under a sideband stream (tunnelled video) or protected
  content RenderEngine cannot render.
- Unsupported colour transform (HWC returns UNSUPPORTED), dataspace not
  supported by the colour profile, LUTs the HWC lacks, secure layer on a
  non-secure output, invalid buffer transform (OutputLayer.cpp).
- Solid-colour layers go to HWC as `SOLID_COLOR`; dimming is sent per layer
  via `setBrightness` (HWC can dim) (OutputLayer.cpp).

### RenderEngine (Skia) implementation
FN libs/renderengine/skia/SkiaRenderEngine.cpp, `drawLayersInternal`:
- Every client-composited frame redraws all client layers into the client
  target (cleared to transparent); no per-layer cache inside RenderEngine
  apart from imported-buffer textures (`mTextureCache`) and runtime effects.
- Rounded corners are geometry, not a shader: `getBoundsAndClip` turns
  crop + radius into a drawn `SkRRect` and/or AA `clipRRect`;
  `intersectionIsRoundRect` tries to express crop ∩ rrect as one rrect.
- Colour transform, HDR tonemapping, linear-space dimming, stretch, edge
  extension, LUTs all fold into one runtime-effect shader chain on the
  layer's image shader (`createRuntimeEffectShader`; `LinearEffect`
  cached by key in `mRuntimeEffects`). Gamma-space dimming uses a colour
  matrix. Dither when dimming ratio ≤ 0.9.
- Shadows: `SkShadowUtils::DrawShadow` with the rrect caster at
  z = length/2, global light; same analytic path as HWUI.
- Background blur: layers below the first blur layer are drawn into an
  offscreen surface; at the blur layer `blurInput = makeImageSnapshot()`;
  `mBlurFilter->generate(radius, blurInput, blurRect)` once per radius per
  layer (`cachedBlurs` local to the layer; not across layers or frames);
  drawn by `BlurFilter::drawBlurRegion` clipped by the layer's rrect, or
  per blur-region rrect with its alpha.
- Blur algorithms (FN libs/renderengine/skia/filters/): `BlurFilter.h`
  `kInputScale = 0.25` (input downsampled 4x "to improve performance");
  below `maxCrossFadeRadius` (default 10) the upscaled blur is mixed with
  the sharp input by radius/10 to hide downsampling. Three
  implementations selected at construction: `GaussianBlurFilter`,
  `KawaseBlurFilter` (2021: ping-pong passes, 5 taps, pass count from
  radius/2, capped), `KawaseBlurDualFilter` (2024: dual-filter
  down/upsample, ≤ 2 levels at 1x/2x/4x of the 0.25 base, 8-tap heptagon
  kernel, radius scaled by 1/√3 to match Skia's blur, first upsample pass
  weighted 0 "for performance"). Intermediate surfaces are per-call, not
  cached across frames.
- Platform docs: https://source.android.com/docs/core/display/window-blurs
  : public APIs Android 12 (`Window#setBackgroundBlurRadius`,
  `FLAG_BLUR_BEHIND` + `setBlurBehindRadius`); "expensive", opt-in per
  device via `ro.surface_flinger.supports_background_blur` until Android 17
  QPR2, when the property was removed and all devices support blur but the
  system can disable it at runtime (battery saver, some video, tunnelling).
  Guidance: ~20 px blur-behind, ~80 px background blur, avoid > 150 px.

### Layer caching (the Planner / Flattener)
FN services/surfaceflinger/CompositionEngine/src/planner/{Flattener,CachedSet,Planner}.cpp
and include/.../planner/Flattener.h:
- Purpose: merge a run of consecutive inactive layers into one GPU-rendered
  buffer (a CachedSet) handed to HWC as a single DEVICE layer, so HWC needs
  fewer planes and client composition is avoided on later frames.
- Inactive = not updated for `mActiveLayerTimeout` (default 150 ms), or a
  single-layer set at ≤ 1 fps. Runs need > 1 set unless a hole punch is
  needed. `findBestRun` just takes the first run (TODO b/181192467).
- Exclusions: caching hint Disabled; protected layers anywhere in the stack
  stop building (TODO b/191997217 calls this aggressive); known colour
  shift (HDR, dimming disabled, BT601_625); a blur-behind layer can join
  only a run that starts at the bottom layer.
- Blur: if the run starts at the bottom and the first active layer above
  it has background blur, that layer is added as a "blur only" layer, so
  the blurred backdrop is baked into the cached buffer; the live layer then
  has `disableBackgroundBlur` (blur regions still drawn).
- Hole punch (`mEnableHolePunch`, default true, sysprop
  `debug.sf.enable_hole_punch_pip`): if the first active layer above the
  run is a single buffer layer with rounded corners, blend mode NONE, no
  colour shift, not forced client, then the cached set draws a clear
  rounded rect (`disableBlending`, black α 0) where it would be, over an
  opaque backdrop; the live layer is sent to HWC beneath the cached buffer
  as a "peek-through" layer and exempted from the rounded-corner client
  rule. Use case: PIP / video with rounded corners stays on an overlay.
  A later fix let a run start with a solid-colour layer so a game's
  SurfaceView behind one could still be hole-punched (bug 208780233;
  mirror https://gerrit.omnirom.org/plugins/gitiles/android_frameworks_native/+/028676ae8621c7860f036ec05238a1019f14023b%5E%21).
- Rendering is scheduled after present: `renderCachedSets` estimates 1.5 ms
  (`cachedSetRenderDuration`) and defers if it would miss the deadline, up
  to 240 attempts, then renders anyway.
- Invalidation: any geometry hash change or stack change (layer ids, any
  state field) resets everything; a set whose member updates a buffer is
  decomposed back into layers; a pending set is dropped if its first layer
  updates. Flag `cache_when_source_crop_layer_only_moved` exempts
  source-crop moves of equal size.
- The Planner's Predictor (composition-strategy prediction) is off by
  default (`debug.sf.enable_planner_prediction` false).
- SurfaceFlinger itself has no partial composition: `composeSurfaces` is
  called with `INVALID_REGION`; the dirty region only decides whether to
  recompose (Output.cpp).

## Fast path, restriction, frequency (summary)

| Effect | Fast path | Restriction that makes it fast | Usage evidence |
|---|---|---|---|
| group opacity | per-draw alpha modulation | `hasOverlappingRendering=false` (RenderNode default) or Compose ModulateAlpha | none quantitative; doc warns alpha doubles fill-rate |
| rounded clip (app) | AA `clipRRect`; outline is the shadow caster too | outline is a rrect | ubiquitous in Material (memory) |
| rounded corners (SF) | rrect geometry in RE; overlay via hole punch | single buffer layer, opaque blend, cached run beneath | none found |
| elevation shadow | analytic rrect shadow op, no blur | rrect/circle caster, untilted plane, similarity matrix, one global light | Material elevation everywhere (memory) |
| content blur (RenderEffect) | none; layer + image filter, cached snapshot | content and filter unchanged | none found |
| backdrop blur (window) | ¼-res Kawase/dual-filter; baked into cached set if beneath is static | per-device opt-in until 17 QPR2; runtime kill switch | notifications shade, dialogs on Pixel (memory) |
| stretch overscroll | UniformScale matrix; else runtime shader over layer | scrolling container only | every scrolling list on 12+ (memory) |
| colour transform (display) | HWC colour matrix | HWC support | accessibility, night light (memory) |
| dimming | HWC `setBrightness` per layer | HWC support | HDR / SDR mixing |

## Retention

| What | Kept across frames | Keyed by | Invalidated by | Source |
|---|---|---|---|---|
| Display lists | per RenderNode | node | `invalidate()` / re-record | hardware-accel doc |
| Hardware layer texture | per node with layer type HARDWARE or promoted | node | display-list damage (only damaged rect re-rendered), size, layer type change, removal | RenderNode.cpp, SkiaPipeline.cpp |
| RenderEffect output | `mSnapshotResult` filtered image | layer surface generation id, filter pointer, clip bounds | any of those; cleared when filter removed | RenderNode.cpp `updateSnapshotIfRequired`; `enableRenderEffectCache` default true |
| Backdrop filter output | not kept | n/a | recomputed every draw | BackdropFilterDrawable.cpp |
| Shadow tessellations | Skia `SkResourceCache` | path (+ params), reusable under translation | volatile path, tilted plane; analytic rrect path needs no cache | SkShadowUtils.cpp |
| Stretch shader | runtime effect compiled once; shader rebuilt per draw | n/a | n/a | StretchEffect.cpp |
| SF blur | not kept in RenderEngine; baked into a CachedSet when the blur layer sits on a cached bottom run | cached-set membership | any change below | SkiaRenderEngine.cpp, Flattener.cpp |
| SF CachedSet | flattened buffer of ≥2 inactive layers | layer ids, geometry hash | buffer update of a member, any state change, protected content | Flattener.cpp, CachedSet.cpp |
| RE runtime effects | `mRuntimeEffects` | LinearEffect key | none | SkiaRenderEngine.cpp |
| RE imported textures | `mTextureCache` | buffer id | buffer unmapped | SkiaRenderEngine.cpp |

Animates without redoing work: alpha, translation, scale, rotation, pivot
on a hardware layer (doc list in hardware-accel page); elevation and
translationZ re-draw the shadow but via the analytic op (cheap). Blur
radius, RenderEffect parameters, stretch amount: redo the filter each
change. In SF, any state change of a cached layer (including alpha) breaks
the cached set.

Caches restricted or removed:
- RenderEffect snapshot cache: the non-cached path exists because caching
  the snapshot on some GL drivers caused an unmatched
  `Fence::waitForever` → ANRs (b/193145089, b/197263715);
  `Properties::enableRenderEffectCache` gates it (RenderNode­Drawable.cpp).
- Planner: protected content stops flattening entirely (b/191997217
  "aggressive"); HDR layers are not cached to avoid double dimming
  (OutputLayer.cpp comment); render scheduling defers cached-set renders to
  protect frame deadlines.
- Pre-28 HWUI: path masks re-generated on every shape change (doc tip);
  the old OpenGL renderer's caches (memory: TessellationCache, PathCache,
  shadow tessellation in HWUI) were dropped with the move to Skia; not
  verified from source here.

## Looked for and not found
- Quantitative usage of any effect in real Android apps (no telemetry or
  study found; usage column above is memory).
- `createOrUpdateLayer` and layer-surface pooling (not in SkiaPipeline.cpp;
  likely `SkiaOpenGLPipeline`/`SkiaVulkanPipeline` or `LayerDrawable`).
- `requiresLayer` conditions for StretchEffect (in StretchEffect.h, not read).
- Value of `KawaseBlurFilter` `kMaxPasses` (in its header, not read).
- Where SF shadow radius becomes `shadowSettings.length` (not in
  LayerSnapshotBuilder.cpp).
- Whether any HWC composition type supports rounded corners or blur (only
  DISPLAY_DECORATION for screen corners exists, memory; not verified).

## Contradictions between sources
- The RenderNodeDrawable.cpp comment says complex outlines "fail silently",
  but the code clips to the outline path when one exists.
- Compose docs say Auto renders offscreen when alpha < 1; the mapping sets
  `hasOverlappingRendering(true)` and leaves promotion to HWUI's
  `promotedToLayer`, which agrees. Fetcher noted the Compose `renderEffect`
  setter may not re-run `updateLayerProperties()` (possible lag); unverified.

## Leads for other areas
- skia-layers: Ganesh `ShadowRRectOp` conditions and `SkShadowUtils`
  tessellation cache are the shadow fast path both HWUI and SF rely on.
- chrome / fuchsia: SF's hole punch is the same idea as Flatland hole
  punch; SF requires single opaque-blend buffer layer + rounded corners.
- vello / synthesis: SF bakes backdrop blur into a static cached set:
  backdrop blur is retained only when everything beneath is static.

## Where I stopped
Covered: RenderNode/RenderEffect/Compose mapping, HWUI layers, damage,
shadows, backdrop and stretch; SF snapshot effects, client-composition
triggers, RenderEngine blur/rrect/shadow, Planner/Flattener/CachedSet.
Planned next: FB libs/hwui/pipeline/skia/LayerDrawable.cpp and
SkiaOpenGLPipeline.cpp (layer allocation, `createOrUpdateLayer`);
FB libs/hwui/effects/StretchEffect.h (`requiresLayer`);
FN libs/renderengine/skia/filters/KawaseBlurFilter.h (`kMaxPasses`);
FN services/surfaceflinger/Layer.cpp or LayerFE.cpp (shadow radius →
length, `prepareClientComposition`); HWC AIDL `Composition` enum
(hardware/interfaces/graphics/composer/aidl) for DISPLAY_DECORATION; usage
evidence searches (Android Developers blog on blur/stretch adoption,
Material 3 elevation removal of shadows in favour of tonal colour, which
would bear on shadow frequency); old HWUI caches removed in Android 9
(git log of FB libs/hwui around 2018).
