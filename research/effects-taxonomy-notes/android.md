# Effects taxonomy notes: android

Gatherer: android (round 1, two sittings). Abbreviations: FN =
frameworks/native, FB = frameworks/base, HI = hardware/interfaces, SF =
SurfaceFlinger, HWC = hardware composer. The `G:` prefix is
`https://android.googlesource.com/platform/`. A bare file name in FN is under
`services/surfaceflinger/` or `libs/renderengine/skia/`; in FB, `libs/hwui/`.

**Two snapshots, both read on 2026-12-22.**

- No tag: public `refs/heads/main`. It is stale: the FN head is 4f463a6b
  (2025-03-25), so these facts describe Android 16.
- `[17Q2]`: `refs/heads/android17-qpr2-release`, the newest public branch
  found (FB head 008444ab, 2026-11-02; HI head ad6c3f90, 2026-09-20). Line
  numbers are from this branch unless `main` is named.

**Flags.** Much [17Q2] code sits behind build flags. "On in cp4a" means that
the public release configuration `cp4a`, or one it inherits (cp3a, cp2a,
cp1a, bp4a), sets the flag to ENABLED
(`G:build/release/+/refs/heads/android17-qpr2-release/aconfig/`, and
`release_configs/cp4a.textproto`). That cp4a is the configuration of 17 QPR2
is an inference. Vendor builds may differ from the public values.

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
| `setBackdropRenderEffect` | "version 37.2" per reference page (Android 17 QPR2 era) | `mBackdropImageFilter`; `BackdropFilterDrawable` snapshots the destination surface subset under the node, `SkImages::MakeWithFilter`, draws back in device space | yes (snapshot of backdrop; `saveLayer` with a backdrop filter in [17Q2], see below) | RenderNode reference; FB libs/hwui/pipeline/skia/BackdropFilterDrawable.cpp (copyright 2022) |
| `setForceDarkAllowed` | 29 | per-paint colour rewrite at record/draw (see force dark below) | no | RenderNode reference; FB libs/hwui/CanvasTransform.cpp |
| stretch overscroll | 31 (EdgeEffect stretch) | `StretchEffect`: `UniformScale` behaviour → just a matrix; otherwise SkSL runtime shader sampling the layer snapshot (`ShaderHWUI` is the default behaviour) | yes whenever the stretch is not zero, `UniformScale` included (`requiresLayer()` is `!isEmpty()`, StretchEffect.h, both snapshots) | FB libs/hwui/effects/StretchEffect.cpp (2021); Properties.cpp `stretchEffectBehavior = ShaderHWUI` |
| `setProjectBackwards` / projection receiver | 29 | ripple drawn into ancestor's outline (`drawBackwardsProjectedNodes`) | no | RenderNodeDrawable.cpp |
| hole punch (`Canvas.punchHole`, hidden) | internal (~S) | records a marker; layers containing it get the region cut with `kDstOut` so a SurfaceView beneath shows through, with corner radii and alpha | n/a | RenderNodeDrawable.cpp (`hasHolePunches`); commit "Holepunch layers for SurfaceView", bug 184297961, mirrored at https://gerrit.omnirom.org/plugins/gitiles/android_frameworks_base/+/2dc632aee35ff3ae39c23baea8d080583b5bfe1e%5E%21 |

`promotedToLayer()` (RenderProperties.h) is true only if layer type is
None, the node fits in max texture size, and one of: functors need a layer;
an image filter (RenderEffect) is set; the stretch requires a layer; or
0 < alpha < 1 with overlapping rendering. The backdrop filter is not part
of the check. Functor (WebView etc.) layer forcing happens when the clip
may be complex (round-rect outline, reveal) or the matrix is not
scale/translate (`prepareForFunctorPresence`, same file).

### Backdrop filter in [17Q2]
The API flag `set_backdrop_render_effect_api` is on in cp4a. Source: FB
libs/hwui/pipeline/skia/{BackdropFilterDrawable,RenderNodeDrawable}.cpp.

- The filter is now a `saveLayer` with the filter as its backdrop, restored
  at once, before the node's own content. It takes the view's clips and is
  always clipped to the node's bounds.
- **A group is not a backdrop root**, unlike in CSS. If a node is composited
  from a hardware layer or an alpha `saveLayer` and contains backdrop
  filters, HWUI walks its subtree once more into the parent canvas.
  `BackdropPassCanvas` suppresses the ordinary draws, and the group alpha is
  multiplied down. Nested filters so read what is really beneath the group;
  the cost is one more traversal, not one more texture.
- Filters are skipped in the hole-punch pass.
- The node damages itself every prepared frame (RenderNode.cpp
  `prepareTreeImpl`). No code was seen that widens damage by the blur radius.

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
- Allocation, `SkiaGpuPipeline::createOrUpdateLayer` (SkiaGpuPipeline.cpp:72,
  [17Q2]): the size is rounded up to a multiple of `LAYER_SIZE`, and a
  different rounded size reallocates and damages the whole node. It is a
  budgeted Skia render target in the window's colour type and space, without
  MSAA. There is no pool in HWUI; reuse is left to Skia's resource cache.
- A layer keeps the inverse window transform from when it was allocated, to
  place the light. A layer that then moves keeps its old shadow lighting: a
  small error accepted for not re-rendering.
- `LayerDrawable.cpp` is something else: it draws TextureView and other
  external textures (nearest sampling when 1:1 and pixel aligned, otherwise
  bilinear).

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
- shadow length is the client's `shadowRadius`, unchanged
  (FrontEnd/LayerSnapshot.cpp:402). `LayerFE::prepareShadowClientComposition`
  places the light at the display's horizontal centre, in layer space.
- `skipRoundCornersWhenProtected`: a protected layer loses its corners when
  RenderEngine cannot draw protected content (LayerSnapshotBuilder.cpp:966).
- [17Q2] corner radii are per corner and elliptical. A child takes the
  parent's corners only if it overlaps one of the parent's corner regions
  (`childOverlapsParentCornerRegion`, LayerSnapshotBuilder.cpp:385). Nested
  rounded clips still collapse to one rounded rect a layer; a comment there
  admits artifacts (b/200300845).
- [17Q2] three more fixed properties, each forcing client composition
  (LayerSnapshotBuilder.cpp:1547, LayerSnapshot.cpp:681-741):
  - `borderSettings`, a stroke;
  - `boxShadowSettings`, a list of CSS-like shadows (offset, blur, spread,
    colour);
  - `postProcessShader`, one runtime shader that samples the layer, or what
    is behind it (`SampleTarget::Behind`, then treated like background blur).
- [17Q2] each property has a stated bounds growth: 2x the shadow length,
  stroke + 2, or blur kernel radius + spread + offset
  (`outsetRectForShadow`, LayerFECompositionState.h:343).
- `forceClientComposition = shadow.length > 0 || stretch || edgeExtension`.

### What forces client (GPU) composition
- Shadows, stretch, edge extension (above).
- Rounded corners: `OutputLayer::isClientCompositionForced` is true when
  the layer has rounded corners and is not "peeking through" (FN
  services/surfaceflinger/CompositionEngine/src/OutputLayer.cpp). HWC has
  no rounded-corner path in this file. In [17Q2] (OutputLayer.cpp:1178) only
  corners that SF itself must draw count; see "client-drawn corners".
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

### What the hardware composer can take over
Source: the composer3 AIDL interface, HI
graphics/composer/aidl/android/hardware/graphics/composer3/{LayerCommand,Composition,DisplayCapability}.aidl.
These three files are the same in both snapshots.

**The HAL can express, for each layer:** buffer and damage, or a solid
colour; blend mode (none, premultiplied, coverage); plane alpha; display
frame and source crop (so scale and translation); flips and 90-degree
rotations; z order; visible and blocking regions; dataspace, 4x4 colour
matrix, brightness, HDR metadata, tone-mapping LUTs and picture profile.

**It cannot express** a corner radius, a non-rectangular clip, a shadow, a
blur, an arbitrary transform, or a shader. There is no field and no capability
bit for any of them. The device may also refuse what it was offered:
`validateDisplay` answers with the layers it wants as CLIENT.

| Composition type | Use |
|---|---|
| DEVICE | an ordinary overlay plane |
| SOLID_COLOR | a plane without a buffer |
| CURSOR | position can change without a full frame |
| SIDEBAND | tunnelled video |
| DISPLAY_DECORATION | the display's own corners and cutout: a single-channel alpha mask, not a property of a layer |
| REFRESH_RATE_INDICATOR | debug overlay |
| CLIENT | drawn by RenderEngine into the client target, itself one plane |

DISPLAY_DECORATION needs `DisplayDecorationSupport`; SystemUI's
ScreenDecorHwcLayer.kt requires format R_8 and passes the transparent part as
the blocking region.

**So the GPU is not used for composition at all when** every visible layer is
within the first list, the planes suffice, and none has SF-drawn corners,
shadow, blur, stretch, border or shader. Google asks devices for at least four
overlays (status bar, system bar, app, wallpaper) and advises GLES composition
when the screen is static
(https://source.android.com/docs/core/graphics/implement-hwc).

**Three ways a rounded layer still avoids the GPU:**
1. Hole punch through a cached set (see layer caching below).
2. **Client-drawn corners** [17Q2], flag `set_client_drawn_corner_radii`, on
   from cp2a. SF tells the app its radii. HWUI clips its root node to a
   rounded outline (`ThreadedRenderer.setCornerRadius`) and the app reports
   back the radii and bounds it drew (ViewRootImpl
   `prepareCornerRadiiForDraw`). When both match, SF sets its own radii to
   zero (`shouldDisableCornerRounding`, LayerSnapshotBuilder.cpp:455), and
   the layer can be DEVICE.
   The price: the buffer is no longer opaque, so it blends and does not
   occlude. During transitions `eRoundedCornerOptDisabled` gives the corners
   back to SF for that subtree, so animation costs the app no redraw.
3. Not inheriting corners that do not touch the layer [17Q2].

No counterpart was found for shadows.

### RenderEngine (Skia) implementation
FN libs/renderengine/skia/SkiaRenderEngine.cpp, `drawLayersInternal`:
- Redrawing a client target draws all its client layers (cleared to
  transparent). But an identical request is not redrawn:
  `ClientCompositionRequestCache` keeps, for each client-target buffer, the
  display settings and all layer settings, compared by buffer id, frame number
  and settings, never by pixels. A match reuses the buffer with no GPU work
  (CompositionEngine/src/Output.cpp:1369 in main, :1473 in [17Q2]; created at
  DisplayDevice.cpp:82 unless disabled).
- There is no per-layer cache inside RenderEngine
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
  `KawaseBlurFilter` caps at `kMaxPasses` = 4 with two ping-pong surfaces.
- [17Q2] the default is `KawaseBlurDualFilterV2` (`chooseBlurAlgorithm`,
  SurfaceFlinger.cpp:1022). It works at 4x, 8x, 16x and 32x below full
  resolution, with at most three steps down and three up: a 4-tap downsample
  to a quarter, then 5-sample half-size downsamples. Kernels are fixed on the
  way down; the radius acts only on the way up, so an animated radius is
  smooth. Hence at most about seven small passes whatever the radius.
- [17Q2] blur regions of the same radius share one blurred image, and a region
  may be a path (`blur_outline_regions`).
- [17Q2] limits: past 10 blur requests from non-privileged layers the rest are
  ignored (Output.cpp:820; compression side channel, b/399120953); the blur is
  clipped to the layer's bounds for security (SkiaRenderEngine.cpp:1472); the
  GPU clock is raised for a frame with blur (Output.cpp:1488).
- [17Q2] **throttled blur** (`lower_blur_fps`, on in cp4a). A client may set
  `blurThrottlingTargetFps`. The blurred copy is then reused until the interval
  has passed, *even if what is beneath changed*. Key: display, layer id,
  radius, and the same rect. Dropped 100 ms after its last update; at most 50
  entries (SkiaRenderEngine.cpp:121, 472, 1509-1600).
- [17Q2] **pipelined blur** (`kawase2_off_critical_path`; no value file, so
  apparently off). The frame draws the *previous* frame's blur, and the blur
  passes run after submission: one frame late, off the deadline. The first
  frame is synchronous (LayerSwapChain.h; SkiaRenderEngine.cpp:2116-2150;
  KawaseBlurDualFilterV2.cpp:383-410). Its surfaces go after 90 s idle for a
  layer, 5 min for a display.
- [17Q2] **box shadows** draw in one pass with no offscreen: a mesh and a
  runtime shader over a 256x1 table of 0.5 erfc by distance (BoxShadowUtils.cpp).
- [17Q2] **out-of-process rendering** (libgui flag `out_of_process_rendering`;
  no value file found, experimental). HWUI's `SkiaIpcPipeline` attaches a
  command buffer to the layer instead of pixels, and RenderEngine draws it in
  SF. Always client composition.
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
- **Off unless the device sets `ro.surface_flinger.enable_layer_caching`**
  (`value_or(false)`, SurfaceFlinger.cpp:566 [17Q2]). Pixels do: it is in
  `device.mk` of `gs101`, `gs201`, `zuma` and `zumapro`
  (https://android.googlesource.com/device/google/zumapro/+/refs/heads/main/device.mk;
  Tensor G1 to G4, main of March 2025).
- A cached set caches *finished composition* of a run of layers, not an
  effect. The member layers get an `overrideInfo`: the first is sent to HWC
  with the cached buffer, the others are skipped (OutputLayer.cpp
  `writeStateToHWC`, Output.cpp `writeCompositionState`).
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
- **What counts as a change** (planner/LayerState.h): id, name, display frame,
  source crop, buffer transform, blend mode, alpha, metadata, visible region,
  dataspace, pixel format, colour transform, composition type, sideband
  stream, solid colour, background blur radius, blur regions, protection,
  caching hint, dimming; [17Q2] adds "blurs disabled" and "samples behind".
  Corner radius, shadow, stretch, border and box shadow are **not** in the
  list; what happens when only one of those changes was not established.
- [17Q2] relaxes the all-or-nothing reset:
  - `layer_caching_geometry_changes` (on from cp3a): a moving layer is hashed
    by id only and treated as active, so its neighbours stay cached
    (Planner.cpp:172, Flattener.cpp:55).
  - `exempt_cursor_layer_caching` (on from cp3a).
  - `layer_caching_allow_excluded_protected_layers` (on in cp4a, but its
    tunable defaults to false, Flattener.h:84).
  - `layer_caching_new_layer_exclusion` (on in cp4a, duration 0 ms, so inert).
  - `layer_caching_defer_low_priority` (trunk_staging only).
- [17Q2] a set's own blur is always synchronous (`skipBlurTracking`,
  CachedSet.cpp:215).
- The Planner's Predictor (composition-strategy prediction) is off by
  default (`debug.sf.enable_planner_prediction` false).
- SurfaceFlinger itself has no partial composition: `composeSurfaces` is
  called with `INVALID_REGION`; the dirty region only decides whether to
  recompose (Output.cpp).

## 4. Vulkan and mobile tile-based GPUs

Everything here is Android. Nothing in this section was measured by the
gatherer; numbers are quoted from source comments and are undated.

### Which backend

| Component | [17Q2] rule | What it means |
|---|---|---|
| HWUI | Ganesh only. `ro.hwui.use_vulkan`, set by the build from `TARGET_USES_VULKAN` (G:build core/sysprop_config.mk:122); unset means GL. With `vulkan_default_and_fallback` it would be Vulkan by default and GL if Vulkan fails to start (Properties.cpp:211-263), but no value file sets that flag | per device: **Ganesh Vulkan on Pixels** (`TARGET_USES_VULKAN = true` in the four `device.mk` files above), Ganesh GL where a vendor sets nothing |
| RenderEngine | default is **Ganesh GL, on its own thread** (RenderEngine.h:484-486). Graphite Vulkan needs a device property, or a rollout flag and an opt-in property (`isDeviceConfiguredForGraphite`, SurfaceFlinger.cpp:967) | `graphite_renderengine_preview_rollout` is on (read-only) from cp3a and `zumapro` (Tensor G4) opts in: by public values, **Graphite Vulkan there**. Second-wave flag is in trunk_staging only. A separate desktop flag is on from cp2a |

- So on one phone the apps can draw with Ganesh Vulkan while the compositor
  draws with Graphite Vulkan. Graphite for HWUI was not found.
- Google calls Vulkan the preferred GPU interface, and plans GLES only through
  ANGLE on most new devices by 2028
  (https://developer.android.com/games/develop/vulkan/overview, read
  2026-12-22; the page says 85% of active devices have Vulkan).
- Required levels: Vulkan 1.1 for all Vulkan devices from Android 14; 1.3 for
  devices launching with 13; 1.4 for devices launching with 16
  (https://source.android.com/docs/core/graphics/implement-vulkan).
- Feature floor, October 2025: Android Vulkan Profile 2021 on 95.5% of active
  Vulkan devices, 2022 on 86.5%, 2025 on 80.1%
  (https://developer.android.com/ndk/guides/graphics/android-vulkan-profile).

### What is done for tilers

- **MSAA is avoided in the compositor.** RenderEngine sets Graphite's internal
  sample count to 1 and relies on analytic clips, to avoid the allocations
  and extra pipelines
  (compat/GraphiteGpuContext.cpp:50-52 [17Q2]). HWUI layers have no MSAA
  either. This is the opposite of drawing paths with MSAA by default.
- **Where Skia does use MSAA on Vulkan**, Ganesh prefers memoryless
  (discardable) attachments. Its comment reports about 50-60% average gain on
  ARM and mostly regressions on Adreno, so Adreno is left out
  (SKIA/src/gpu/ganesh/vk/GrVkCaps.cpp:400-428).
- **Loads cost more than clears** on tilers, so Ganesh prefers full-target
  clears (same file, just after, `is_tiler_gpu`).
- **Destination reads on Vulkan are input attachments.** Graphite's Vulkan
  backend has no framebuffer fetch and always returns `kReadFromInput`
  (SKIA/src/gpu/graphite/vk/VulkanCaps.cpp:1439). Reads are taken as coherent,
  with no barrier, on ARM and Imagination, or with the rasterization-order
  extension; on ARM a needless subpass self-dependency has a cost (same file,
  :290-301). Ganesh uses an input attachment with a barrier, but not for a
  multisampled target that resolves (GrVkCaps.cpp, `onGetDstSampleFlagsForProxy`).
- **A destination read helps only at the same pixel.** Backdrop blur needs
  neighbours, so it must end the pass, store, and sample. RenderEngine does
  this once: layers below the first blur go to an offscreen that is then
  drawn to the target. The blur passes themselves are at 1/16 of the pixels
  or fewer.
- **Overdraw under shadows.** RenderEngine writes the opaque interior of a
  box-shadowed layer first, unblended, so that Mali's forward pixel kill can
  drop what is beneath. Comment: four Chrome windows on a Mali-G710 MP7 went
  from 16 ms to 10 ms of GPU work period (BoxShadowUtils.cpp). Enabled only on
  **GL with an ARM GPU** (SkiaGLRenderEngine.cpp:327); no Vulkan backend
  overrides the default of false.
- **Rounded corners are analytic coverage in the draw.** The slow case is a
  rotated rounded clip on GL: "can take 1-10ms", as Ganesh builds the mask on
  the CPU (SkiaGLRenderEngine.cpp:321). RenderEngine turns that antialiasing
  off there.

### Pipeline compilation

**HWUI** [17Q2] keeps one disk cache per app and precompiles nothing that was
found.
- `ShaderCache` stores Skia's shaders and the Vulkan pipeline cache blob. The
  store is validated against the driver version. Writes wait 4 s after a
  change (ShaderCache.h).
- Limits are 2 MiB a value and 4 MiB in all, raised to 8 and 16 MiB by
  `bigger_shader_cache` (on from cp3a) (ShaderCache.cpp:44-52).
- `PersistentGraphicsCache` would move the pipeline blob to its own file, for
  flag `separate_pipeline_cache`; no value file sets it.
- So the first run of an app compiles its pipelines when it first needs them.

**RenderEngine** can precompile, because its set of effects is closed.
- *Ganesh*: at boot `Cache::primeShaderCache` draws sample layers of each
  kind (images by dataspace, dimmed, clipped, shadows, blur, hole punch, PIP,
  edge extension, HDR). The list was gathered by recording shader compiles in
  use (Cache.cpp:844-855). SkSL and EGL blobs are also kept on disk. The
  context sets `fReducedShaderVariations` (compat/GaneshGpuContext.cpp:47), so
  that fewer, more general shaders exist.
- *Graphite*: a hand-kept list of 24 paint combinations, each with its draw
  types and render-pass formats, compiled on a background thread
  (compat/GraphitePipelineManager.cpp:826). Skia keeps a copy as a test
  (SKIA/tests/graphite/precompile/AndroidPaintOptions.cpp). Prewarming by
  drawing still runs as well.
- *Graphite, later boots*: the keys of the pipelines really used are saved,
  tied to the driver version, and precompiled in place of the list
  (GraphiteVkRenderEngine.cpp:93-120, 175-200).

## Fast path, restriction, frequency (summary)

| Effect | Fast path | Restriction that makes it fast | Usage evidence |
|---|---|---|---|
| group opacity | per-draw alpha modulation | `hasOverlappingRendering=false` (RenderNode default) or Compose ModulateAlpha | none quantitative; doc warns alpha doubles fill-rate |
| rounded clip (app) | AA `clipRRect`; outline is the shadow caster too | outline is a rrect | ubiquitous in Material (memory) |
| rounded corners (SF) | rrect geometry in RE; overlay via hole punch, or drawn by the app [17Q2] | hole punch: single buffer layer, opaque blend, cached run beneath; app-drawn: radii match, no transition | none found |
| box shadow (SF) [17Q2] | one pass, error-function table | rounded rect caster | none found; desktop windows are the case in the source comment |
| elevation shadow | analytic rrect shadow op, no blur | rrect/circle caster, untilted plane, similarity matrix, one global light | none measured; Material 3 defaults suggest less than before, see below |
| content blur (RenderEffect) | none; layer + image filter, cached snapshot | content and filter unchanged | none found |
| backdrop blur (window) | 1/4-res dual filter; baked into cached set if beneath is static; reused stale or a frame late [17Q2] | per-device opt-in until 17 QPR2; runtime kill switch; at most 10 for ordinary apps | shade, quick settings, notifications, recents in Material 3 Expressive (sources below); no measurement |
| stretch overscroll | UniformScale matrix; else runtime shader over layer | scrolling container only | every scrolling list on 12+ (memory) |
| colour transform (display) | HWC colour matrix | HWC support | accessibility, night light (memory) |
| dimming | HWC `setBrightness` per layer | HWC support | HDR / SDR mixing |

**Usage: no measurement was found** of how often real apps use any of these
(four searches). What there is instead:
- *Shadows.* Material 3's Compose defaults use few of them at rest: Surface
  shadow elevation 0 dp; filled button and card 0 dp, 1 dp on hover; elevated
  card 1 dp; menu and navigation bar tokens 3 dp; dialog 6 dp
  (G:frameworks/support androidx-main
  compose/material3/.../material3/{Surface.kt,tokens/*Tokens.kt}). Whether a
  token drives a shadow or only a tone was not checked per component. Surface
  colour was separated from elevation in March 2023
  (https://material.io/blog/tone-based-surface-color-m3).
- *Blur.* Google made background blur part of the system look in Material 3
  Expressive, May 2025
  (https://blog.google/products/android/material-3-expressive-android-wearos-launch/,
  https://9to5google.com/2025/05/13/android-16-material-3-expressive-redesign/).
- SF's `--timestats` counts composition-strategy changes, so a device could be
  measured.

## Retention

| What | Kept across frames | Keyed by | Invalidated by | Source |
|---|---|---|---|---|
| Display lists | per RenderNode | node | `invalidate()` / re-record | hardware-accel doc |
| Hardware layer texture | per node with layer type HARDWARE or promoted | node | display-list damage (only damaged rect re-rendered), size, layer type change, removal | RenderNode.cpp, SkiaPipeline.cpp |
| RenderEffect output | `mSnapshotResult` filtered image | layer surface generation id, filter pointer, clip bounds | any of those; cleared when filter removed | RenderNode.cpp `updateSnapshotIfRequired`; `enableRenderEffectCache` default true |
| Backdrop filter output | not kept, in either snapshot | n/a | recomputed every draw | BackdropFilterDrawable.cpp |
| Shadow tessellations | Skia `SkResourceCache` | path (+ params), reusable under translation | volatile path, tilted plane; analytic rrect path needs no cache | SkShadowUtils.cpp |
| Stretch shader | runtime effect compiled once; shader rebuilt per draw | n/a | n/a | StretchEffect.cpp |
| SF blur | not kept in RenderEngine; baked into a CachedSet when the blur layer sits on a cached bottom run | cached-set membership | any change below | SkiaRenderEngine.cpp, Flattener.cpp |
| SF whole client target | per target buffer | display settings and all layer settings | any difference; not a pixel compare | ClientCompositionRequestCache.cpp |
| SF throttled blur [17Q2] | blurred copy, may be stale | display, layer id, radius, rect | target interval; 100 ms unused; 50 entries | SkiaRenderEngine.cpp |
| SF pipelined blur [17Q2], apparently off | previous frame's blur | layer | each frame, one late; 90 s idle | LayerSwapChain.h |
| Corners drawn by the app [17Q2] | in the app's own buffer | radii and bounds | mismatch, or a transition | LayerSnapshotBuilder.cpp |
| HWUI shaders, Vulkan pipelines | on disk per app | driver version, Skia key | driver change, size limit | ShaderCache.cpp |
| RE shaders, Graphite pipeline keys | on disk | driver version | driver change | Cache.cpp, GraphiteVkRenderEngine.cpp |
| SF CachedSet | flattened buffer of ≥2 inactive layers | layer ids, geometry hash | buffer update of a member, any state change, protected content | Flattener.cpp, CachedSet.cpp |
| RE runtime effects | `mRuntimeEffects` | LinearEffect key | none | SkiaRenderEngine.cpp |
| RE imported textures | `mTextureCache` | buffer id | buffer unmapped | SkiaRenderEngine.cpp |

Animates without redoing work: alpha, translation, scale, rotation, pivot
on a hardware layer (doc list in hardware-accel page); elevation and
translationZ re-draw the shadow but via the analytic op (cheap). Blur
radius, RenderEffect parameters, stretch amount: redo the filter each
change. In SF, a change to any compared field of a cached layer (alpha
included) breaks the cached set; in [17Q2] a pure move breaks less.

Caches restricted or removed:
- RenderEffect snapshot cache: the non-cached path exists because caching
  the snapshot on some GL drivers caused an unmatched
  `Fence::waitForever` → ANRs (b/193145089, b/197263715);
  `Properties::enableRenderEffectCache` gates it (RenderNode­Drawable.cpp).
- Planner: protected content stops flattening entirely (b/191997217
  "aggressive"); HDR layers are not cached to avoid double dimming
  (OutputLayer.cpp comment); render scheduling defers cached-set renders to
  protect frame deadlines.
- Pre-28 HWUI: path masks re-generated on every shape change (doc tip).
- **HWUI's old effect caches.** `oreo-release` had GradientCache, PatchCache,
  PathCache, TessellationCache, TextDropShadowCache, FboCache and others. All
  are still in `pie-release`, but unused by default, as
  `Properties::getRenderPipelineType` defaults to `skiagl` there. They are gone
  from `main`. TessellationCache keyed rounded rects by size, radii, scale and
  stroke, and shadows by path pointer and 4x4 matrix, so a moving caster
  missed every frame. No commit stating why they went was found.

## Looked for and not found
- Quantitative usage of any effect in real Android apps (no telemetry or
  study found; usage column above is memory).
- Any HAL field or capability for corner radius, blur or shadow (none exists).
- Power or frame-time figures for client-drawn corners or the layer cache.
- The commit that removed HWUI's old caches.
- A precompile list for HWUI.

## Contradictions between sources
Corrections to the first sitting:
- `main` was taken as current; it is about 20 months old. Its facts are
  Android 16 facts, and the blur, corner and cache parts have since changed.
- "Every client-composited frame redraws all client layers" ignored
  `ClientCompositionRequestCache`.
- `UniformScale` stretch was called "just a matrix"; it still needs a layer.
- The layer cache was described as if always on; it is a device opt-in.
- HWUI's old caches were said to be dropped with the move to Skia; Pie still
  had them, unused by default.

Between or within sources:
- For a shadowed layer, `main` grows the visible region by 1x the shadow
  length (Output.cpp:636) but the display frame by 2x (OutputLayer.cpp:233);
  [17Q2] uses 2x for both.
- `developer.android.com` cites a skia.org page for "the UI framework uses
  Vulkan"; that page does not say so. The device files above do.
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
- synthesis: client-drawn corners are a third choice beside "compositor draws
  it" and "compositor caches it": the compositor hands a *static* effect to
  the layer's producer, and takes it back to animate.
- synthesis: SF keeps adding fixed properties (border, box shadow), each with
  its own bounds rule and fast path. Its one general hook is a single shader a
  layer, not a graph. For blur it accepts a stale or late result.
- synthesis: a closed set of effects is what lets RenderEngine precompile its
  pipelines. HWUI, with open content, only has a disk cache.
- synthesis: out-of-process rendering is the nearest thing in Android to a
  vector scene graph in the compositor.

## Not established
- How often real apps use each effect.
- Whether vendor HWCs do corners by private means, outside the public HAL.
- What layer caching or client-drawn corners save, and which non-Pixel devices
  enable layer caching.
- What a cached set does when only corner radius, shadow or stretch changes.
- Whether shipped builds match the public flag values; above all, whether
  Graphite is live in RenderEngine on Tensor G4 phones, and which backend
  non-Pixel devices use for HWUI and RenderEngine.
- Who sets `blurThrottlingTargetFps`.
- Whether a backdrop filter repaints when content changes outside its bounds
  but within the blur radius.
- GPU time of blur, shadow or rounded corners by GPU and backend. The only
  figures found are the source comments quoted in section 4.
