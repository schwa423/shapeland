# Notes: skia-layers

Gatherer area: Skia layers, image filters, clips, backdrop, shadows,
draw calls that are effects in disguise; Ganesh against Graphite.
Source: `SKIA`, shallow clone at commit `152a82566e29`
(2026-12-22). Paths below are relative to that checkout. Web sources are
marked with a URL. "(memory)" marks anything not checked here.
"(inference)" marks a conclusion drawn from code rather than stated in it.

## 1. saveLayer: the record and its fields

| Field / flag | What it does | Source |
|---|---|---|
| `fBounds` | Documented as a hint ("suggests but does not define"). In code, when the restore is trivial it acts as a **hard clip** on the layer, the CSS "filter region". It is ignored when the restore reads prior content (backdrop, or init-with-previous plus any filter, colour filter, blender or alpha) or when a colour filter or blender affects transparent black | `include/core/SkCanvas.h:612,786`; `src/core/SkCanvas.cpp:663-670` (the "hard clip" comment), `:970-1012` |
| `fPaint` | Only alpha, colour filter, image filter and blender survive. Style, path effect and mask filter are stripped; AA is forced on so non-axis-aligned layer edges are smoothed | `SkCanvas.cpp:952-960` |
| `fFilters` (FilterSpan) | Side list of up to `kMaxFiltersPerLayer = 16` image filters, each applied to the same layer content and drawn in turn. It excludes a paint image filter: you get one or the other | `SkCanvas.h:691-694,838-841`; `SkCanvas.cpp:963-966,912-931` |
| `fBackdrop` | Image filter applied to the **parent's** current content, clipped. The result initialises the new layer. It implies init-with-previous | `SkCanvas.h:793-799`; `SkCanvas.cpp:1100,1139-1159` |
| `fBackdropTileMode` | Edge mode used when the backdrop filter samples outside the available parent pixels. Default clamp | `SkCanvas.h:801-806`; `SkCanvas.cpp:1158` |
| `fExperimentalBackdropScale` | Private and experimental. It sets the resolution of the backdrop input relative to the device (downscaled backdrop). Reached through `SkCanvasPriv::ScaledBackdropLayer` | `SkCanvas.h:844-846`; `src/core/SkCanvasPriv.h:74-101`; `SkCanvas.cpp:807,1147-1157` |
| `fColorSpace` | The layer is allocated in this colour space; backdrop and restore paint are applied in it, then converted to the parent's on restore | `SkCanvas.h:808-813`; `SkCanvas.cpp:1084-1090` |
| `kPreserveLCDText_SaveLayerFlag` | The layer keeps the surface's pixel geometry so LCD text survives; otherwise geometry is unknown and LCD text is lost | `SkCanvas.h:686`; `SkCanvas.cpp:1092-1094` |
| `kInitWithPrevious_SaveLayerFlag` | Copies the parent into the layer. Combined with a filter, colour filter, blender or alpha, it is treated like a backdrop filter for sizing. A TODO says Chrome must clip these layers explicitly (b/314968012) | `SkCanvas.h:687`; `SkCanvas.cpp:974-981` |
| `kF16ColorType` | Allocates the layer as RGBA F16 instead of matching the parent | `SkCanvas.h:688-689`; `SkCanvas.cpp:1080-1082` |
| Coverage-as-alpha | No longer a public flag. Its successor is the private `coverageOnly` layer: a mask filter is turned into an image filter over an **A8** layer, the draw is rendered white into it, and the shading moves to the restore paint (`drawCoverageMask`) | `SkCanvas.cpp:936-938,1077-1078,915-926`; `src/core/SkCanvasPriv.cpp:254-298` |
| `saveLayerAlphaf(alpha >= 1)` | Collapses to a plain `saveLayer` with no paint | `SkCanvas.cpp:1165-1173` |

### Layer sizing and elision (`internalSaveLayer`, `get_layer_mapping_and_bounds`)

- **Paint draws nothing** (`paint.nothingToDraw()`, unless the surface preserves transparent draws): there is no layer. The call becomes `save()` plus an empty clip. `SkCanvas.cpp:516-519,1675-1677`.
- **Clip already empty**: early out. `SkCanvas.cpp:944-947`.
- **Base bounds** are the parent's device clip bounds mapped into layer space, intersected with `fBounds` when the restore is trivial. With filters, the bounds are the union over filters of `getInputBounds(mapping, targetOutput, contentBounds)`. A blur therefore grows the input region it needs, read backward from the clip. `SkCanvas.cpp:662-678`.
- **Filter needs no source** (layer bounds empty): no layer is allocated. The filter output is drawn immediately into the parent and inner draws are clipped out. `SkCanvas.cpp:1026-1050`.
- **Size cap**: the largest dimension is max(2 × target dimension, 2048). Above that, the layer matrix is scaled down, so the layer is rendered at lower resolution under extreme perspective or skew. A filter's ideal input can raise the cap. `SkCanvas.cpp:652-711`.
- **Padding**: filtered layers get a `kLayerPadding = 2` px transparent border. The border is clipped out so later sampling can clamp instead of running decal in a shader. `SkCanvas.cpp:1052-1070,1117-1126`; `src/core/SkImageFilterTypes.h:70`.
- **Layer colour type**: formats of 4 bytes or fewer that are not 8888 are upgraded to N32 for filter quality. `SkCanvas.cpp:716-728`.
- **Allocation failure or no-layer strategy**: an `SkNoPixelsDevice` stands in, keeping clip and matrix state while discarding draws. Recording canvases return a no-layer strategy. `SkCanvas.cpp:1101-1115`; `SkPictureRecord.cpp:74`.
- **CTM decomposition**: `Mapping::decomposeCTM` splits the CTM into a parameter-to-layer part, which the filters see, and a layer-to-device part, applied when the result is drawn. How much of the CTM the filters see depends on the minimum `MatrixCapability` over the filters: `kTranslate`, `kScaleTranslate` (the default for `SkImageFilter_Base`) or `kComplex`. For example, a blurred layer under rotation is filtered axis-aligned at scale and then drawn rotated and resampled. `src/core/SkImageFilterTypes.h:566-607`; `src/core/SkImageFilter_Base.h:231-232`; `SkCanvas.cpp:614-623`.
- **Restore**: without filters, `dstDev->drawDevice(layer, paint)`, a plain textured draw. With filters, `internalDrawDeviceWithFilter`. Alpha and colour filter are folded into the filter result as a deferred colour filter (kDstIn blend for alpha), and the blender is applied in the final draw, so they add no pass. `SkCanvas.cpp:1251-1281,730-745,928-929`.
- **Automatic layers per draw**: a paint with an image filter or mask filter gets 0, 1 or 2 internal layers (`AutoLayerForImageFilter`). An image filter that reduces to a colour filter is folded into the paint and needs no layer (`SkCanvasPriv::ImageToColorFilter`). `src/core/SkCanvasPriv.cpp:175-207`.
- **Picture-time elision**: `SkRecordOpts` turns SaveLayer, one draw, Restore into a single draw with the layer alpha folded into its paint, and folds an opacity layer into a nested filter layer. It does not apply to layers with a backdrop or filters. `src/core/SkRecordOpts.cpp:154-201,208-256,269-283`.
- **saveBehind** (private, Android): snapshots a device rect, clears it, and draws it back with kDstOver on restore. `SkCanvas.cpp:528-542,1175-1218,1240-1249`.

## 2. Image filters

### Factories (`include/effects/SkImageFilters.h`)

Arithmetic (:88), Blend(mode | blender) (:100,:111), Blur (:125), ColorFilter (:139), Compose (:148), Crop (:164), DisplacementMap (:184), DropShadow and DropShadowOnly (:202,:231), Empty (:250), Image (:262), Magnifier (:292), MatrixConvolution (:317), MatrixTransform (:332), Merge (:344), Offset (:365), Picture (:377), RuntimeShader (:403), Shader (:528), Tile (:540), Dilate and Erode (:553,:565), and six lighting filters: Distant, Point and Spot, each Diffuse or Specular (:583-676).

Several are graph sugar rather than primitives:
- `Empty` = `Crop(empty)`.
- `Tile` = `Crop(src, repeat)` then `Crop(dst, decal)`. `src/effects/imagefilters/SkCropImageFilter.cpp:110-124`.
- `Offset` = `MatrixTransform(translate, nearest)` plus an optional Crop. `SkMatrixTransformImageFilter.cpp:88-103`.
- `DropShadow` = ColorFilter(Blur(Offset(input))) **Merged** with the input; Blend is behind a legacy define. Merge draws each child separately instead of one shader over the union. `SkDropShadowImageFilter.cpp:60-76`.
- Each factory's `CropRect` argument equals wrapping the output in `Crop(rect, decal)`. `SkImageFilters.h:150-158`.

### Graph model and bounds

- The graph is a DAG of `SkImageFilter` nodes. A null input means the dynamic source (the layer content). Compose sets the inner output as the outer's source. `SkImageFilters.h:39-43,142-148`; `SkImageFilterTypes.h:1216-1221`.
- Bounds are computed in both directions. `getInputBounds` maps the desired output back to the input required (blur outsets by 3σ). `getOutputBounds` maps forward. The header notes the two are not inverses of each other. `src/core/SkImageFilter_Base.h:60-118`. Each node is also told whether it **affects transparent black**: shader, lighting, non-decal crop, and some blends and runtime filters do. That makes the output unbounded, filling the clip. `SkImageFilter_Base.h:120,240`; e.g. `SkShaderImageFilter.cpp:49`, `SkLightingImageFilter.cpp:184`, `SkCropImageFilter.cpp:51`.
- Evaluation is pull-based. Each `onFilterImage` receives a `Context` holding the desired output in layer space, the source, the colour space and the backend. `SkImageFilterTypes.h:1176-1248`.

### One pass or intermediates: `skif::FilterResult` (lazy image)

A FilterResult is a backing image plus deferred metadata: sampling, tile mode, a layer-space transform, a colour filter, and crop to layer bounds. These compose in that fixed order without rendering. An operation that cannot be reordered into the sequence forces a `resolve()` to a new image. `SkImageFilterTypes.h:685-731,999-1018`. (The comment at :728-731 still says tile modes and colour filters are unimplemented; the members and `applyColorFilter` exist, so it is stale.)

| Filter | Implementation | New offscreen? | Source |
|---|---|---|---|
| ColorFilter | `applyColorFilter`, deferred | No, unless a later step needs a resolve | `SkColorFilterImageFilter.cpp:118` |
| Crop / Tile / Empty | `applyCrop`, metadata | No (shader tiling only if needed) | `SkCropImageFilter.cpp:172` |
| MatrixTransform / Offset | `applyTransform`, metadata | No, while sampling is compatible | `SkMatrixTransformImageFilter.cpp:155` |
| Blend / Arithmetic | `Builder::eval`: one shader samples all inputs | One pass | `SkBlendImageFilter.cpp:312-315` |
| Merge | `Builder::merge`: src-over draws of each input | One surface | `SkMergeImageFilter.cpp:86-90` |
| DisplacementMap | `eval`; constant displacement reduces to `applyTransform` | One pass or none | `SkDisplacementMapImageFilter.cpp:247-260` |
| MatrixConvolution, Lighting | `eval` with `kSampledRepeatedly` (input resolved first when it carries a deferred colour filter or colour space conversion) | 1 or 2 | `SkMatrixConvolutionImageFilter.cpp:414-418`; `SkLightingImageFilter.cpp:569-571` |
| Magnifier | `eval`, or a transform plus crop fast path | 0 or 1 | `SkMagnifierImageFilter.cpp:256-275` |
| Morphology (Dilate/Erode) | Separable X then Y; each axis loops in passes of radius ≤ 14 (`kMaxLinearRadius`) | ≥ 2 | `SkMorphologyImageFilter.cpp:131,172-208` |
| RuntimeShader | `eval`. Capability `kTranslate`, so scale and rotation are applied after the filter | 1 | `SkRuntimeImageFilter.cpp:74,286-304` |
| Shader / Image / Picture | `MakeFromShader`, `MakeFromImage` (no render if pixel-aligned), `MakeFromPicture` (renders the picture each evaluation) | 0 or 1 | `SkShaderImageFilter.cpp:121`; `SkImageImageFilter.cpp:144`; `SkPictureImageFilter.cpp:104` |
| Blur | `Builder::blur`, below | ≥ 1 (2 for separable) | `SkBlurImageFilter.cpp:155-196` |

Per-evaluation stats count visited nodes, cache hits, offscreen surfaces, shader-clamped draws and shader-tiled draws. `SkImageFilterTypes.h:1157-1169`.

### Blur

- Sigma is clamped to `kMaxSigma = 532` in layer space. `SkBlurImageFilter.cpp:151`.
- GPU path (Ganesh and Graphite): `SkShaderBlurAlgorithm` built from runtime effects. `maxSigma() = kMaxLinearSigma = 4` (a TODO says it could be 9; it is kept at 4 to isolate perf changes, b/297393474). If the 2D kernel area is ≤ `kMaxSamples = 28`, a single 2D pass is used; otherwise two 1D passes that use bilinear taps. `src/core/SkBlurEngine.h:134-201`; `SkBlurEngine.cpp:1688-1735`.
- **Downscaling**: if σ > maxSigma, `FilterResult::rescale` downsamples in repeated ½× steps (the last step may lie between ½ and 1, or be dropped if it is near identity). It blurs at low resolution with σ' ≤ 4 and leaves the upscale deferred in the result's transform, which is applied when the result is drawn. Repeat and mirror tiling is deferred past the blur. `SkImageFilterTypes.cpp:1950-1972,2113-2280,2613-2700`. (inference) So on GPU every blur with σ > 4 costs log₂(σ/4) downsample passes plus 1–2 blur passes plus the upsampling draw, on a buffer that shrinks with σ.
- Raster path: A8 uses a box-blur Gauss pass with max σ 135; 8888 uses a tent pass with max σ 135 under the rescale path. `SkBlurEngine.cpp:1160-1250`.
- Mask-filter blurs of rects, rrects and circles have analytic GPU paths: Ganesh `GrBlurUtils` keeps cached profile textures, and Graphite has `AnalyticBlurMask` and `AnalyticRRectBlurMask`. Those belong to skia-paint; noted only because the shadow fallback uses them. `src/gpu/ganesh/GrBlurUtils.cpp:485-512`; `src/gpu/graphite/geom/AnalyticRRectBlurMask.h:26`; `src/gpu/graphite/Device.cpp:2291`.

### Backdrop filters

- Implemented as: snap the parent device's pixels (`snapSpecial`, which may copy), optionally scaled by the backdrop scale, then filter into the new layer. Tile mode is set by `fBackdropTileMode`. `SkCanvas.cpp:747-934` (src = parent, dst = layer, per the comment at :756-758), `:1139-1159`.
- The new layer is sized to the clip and is **not** reduced by `fBounds`, because the restore is non-trivial. `SkCanvas.cpp:973,1010`.
- The required input is everything under the clip plus the filter's outset. (inference) Damage under any backdrop region is therefore anything beneath its clip expanded by the kernel.

## 3. Clips

- **API**: `clipRect`, `clipRRect`, `clipPath`, `clipRegion` (device space), `clipShader`, and the private `resetClip`. `SkCanvas.h:1021-1153`; `SkCanvasPriv.h:60-62`. Only two ops exist: `kIntersect` and `kDifference`; the expanding ops are gone. `include/core/SkClipOp.h`. AA is a per-call bool. Shader clips intersect: Graphite folds several as `Blend(kSrcIn)`. `src/gpu/graphite/ClipStack.cpp:1000-1010`.
- **Raster**: `SkRasterClip`, with RLE coverage in `SkAAClip`. `src/core/SkRasterClip.*`, `SkAAClip.*`. (Not read in detail.)

### Ganesh (`src/gpu/ganesh/ClipStack.cpp`)

Per draw, the elements are walked newest first. `ClipStack::apply`, `:1395-1603`, tries in this order:
1. The op clips its own geometry (`op->clipToShape`).
2. Scissor for pixel-aligned rects, and window rectangles to exclude the inner bounds of difference ops.
3. Up to `kMaxAnalyticFPs = 4` analytic coverage fragment processors: `GrRRectEffect`, `GrConvexPolyEffect`, then an **atlas** coverage FP from `AtlasPathRenderer`. `:256-298,1186-1188,1506-1519`.
4. Remaining elements are flattened into **one** mask: a cached software A8 mask (`GetSWMaskFP`) when non-MSAA AA is needed or stencil is unavailable, else the **stencil** buffer (`render_stencil_mask`). `:1554-1594`.

The shader clip becomes a coverage FP. `:1359`.

### Graphite (`src/gpu/graphite/ClipStack.cpp`)

Per draw (`:1805-1905`), it tries in this order:
1. Intersect the clip geometrically into the draw.
2. Scissor for near-integral rects.
3. **One** analytic rect or rrect clip in the shader (rrects with circular corners, or corners made circular by a folded y-scale). `:1668-1760`.
4. Remaining elements are kept as "effective elements". With MSAA they are drawn later as **depth-only draws**. Each element is drawn once, after all the draws it affects, with z = 1 + the largest z it clips, and an inverse fill for intersect. Draws then fail the depth test where they are clipped. `:600-670`; `ClipStack.h:111-130,233-255`.
5. Without MSAA (`PathRendererStrategy::kRasterAtlas`), remaining elements are CPU-rasterised into a **clip atlas** (`ClipAtlasManager`). `AtlasProvider.cpp:31-41`; `ClipStack.cpp:1878-1903`.

Shader clips stay a per-draw shader and add a pipeline variation; a TODO weighs drawing them into depth or resolving them to a mask. `:1612-1625`.

Draw ordering: `PaintersDepth` (the depth test, GREATER), `CompressedPaintersOrder` (which draws may be reordered) and `DisjointStencilIndex`. `src/gpu/graphite/draw/DrawOrder.h:52-108`.

## 4. Shadows (`SkShadowUtils`)

- **API**: `DrawShadow(canvas, path, zPlaneParams, lightPos, lightRadius, ambientColor, spotColor, flags)`. Flags: `kTransparentOccluder`, `kGeometricOnly`, `kDirectionalLight`, `kConcaveBlurOnly`. `include/utils/SkShadowUtils.h` (flags in `include/private/SkShadowFlags.h:23-35`). `ComputeTonalColors` and `GetLocalBounds` are helpers. `SkShadowUtils.cpp:497,591`.
- **Generic path** (`SkDevice::drawShadow`, `SkShadowUtils.cpp:612-800+`). Ambient and spot are each one of:
  - (a) a **tessellated** umbra/penumbra mesh (`SkShadowTessellator::MakeAmbient` / `MakeSpot`), drawn as `drawVertices` with a Gaussian colour filter on vertex alpha;
  - (b) if tessellation fails or a concave path asks for blur only, a stroke-and-fill outset path with a **blur mask filter**, whose σ is derived from the tessellator's metrics (:697-745).
- **Ganesh fast path**: `drawFastShadow` → `ShadowRRectOp`, an analytic shader. It needs rects, circles or simple circular rrects, an untilted z-plane, no `kGeometricOnly`, and a similarity matrix. `src/gpu/ganesh/Device.cpp:1083-1095`; `SurfaceDrawContext.cpp:1122-1208`.
- **Graphite has no drawShadow override** and uses the generic path. `grep` finds no `drawShadow` in `src/gpu/graphite`.
- **Tessellation cache**: stored in the global `SkResourceCache` (category "tessellated shadow masks"). The key is the path's unstyled `GrStyledShape` key, which includes the gen ID, and exists **only when `SK_GANESH` is defined**; otherwise `keyBytes() = -1` and nothing is cached. (inference: in Graphite-only builds shadow meshes are re-tessellated every draw.) `SkShadowUtils.cpp:352-388,423-470`.
  - Each key holds up to 4 ambient and 4 spot entries, replaced at random. An entry is reused when the occluder height, light z and radius and the occluder type match, and the matrix's 2×2 matches. The **translation is free**, applied as an offset, except for a partial-umbra opaque spot. `:72-178,211-271`.
  - Invalidation: an `SkIDChangeListener` on the path's gen ID purges the entry. `:394-415,467`. Volatile paths and tilted z-planes skip the cache. `:643`.

## 5. Draw calls that are effects in disguise

| Call | Ganesh | Graphite | Source |
|---|---|---|---|
| `drawVertices` / `drawMesh` | Native ops | Native renderers | `src/gpu/ganesh/Device.cpp:1022,1055`; `src/gpu/graphite/Device.cpp:963,1033` |
| `drawPatch` | Generic: CPU tessellation of the Coons patch to `SkVertices`, level of detail from the CTM | Same | `src/core/SkDevice.cpp:154-163` |
| `drawAtlas` | Native op | A loop of per-sprite image draws with an RSXform matrix | `ganesh/Device.cpp:1102`; `graphite/Device.cpp:1126-1150` |
| `drawImageLattice` (nine-patch) | Native lattice op | One non-AA `EdgeAAQuad` per fixed-colour cell, `drawEdgeAAImageSet` per image cell | `ganesh/Device.cpp:1003`; `graphite/Device.cpp:1098-1123`; generic `SkDevice.cpp:165` |

## 6. Ganesh against Graphite

- **Filters**: shared code in both backends. Both evaluate filters with `skif::FilterResult` and plug in a backend with `makeDevice` (approximately fit, budgeted scratch) and the shader blur algorithm. `src/gpu/ganesh/image/GrImageUtils.cpp:739-772`; `src/gpu/graphite/TextureUtils.cpp:739-770`.
- **Layers**: both allocate `SkBackingFit::kApprox` devices. Sizes round up to a power of two at or below 1024 px and in half-power-of-two steps above, to improve scratch reuse. `src/gpu/graphite/Device.cpp:688-712`; `src/gpu/SkBackingFit.cpp:17-40`. (inference) In Graphite each layer is its own Device and DrawContext, so its own render pass.
- **Clips**: see §3. Ganesh combines stencil, SW mask, analytic FPs and an atlas. Graphite uses geometric clipping, scissor, one analytic shape, then depth-only draws (MSAA) or a CPU clip atlas.
- **Destination reads**:
  - Graphite picks framebuffer fetch when available, otherwise a texture copy (`Caps::getDstReadStrategy`, with a TODO for direct sampling). Vulkan uses input attachments (`kReadFromInput`). `src/gpu/graphite/Caps.cpp:431-438`; `ResourceTypes.h:59-67`; `vk/VulkanCaps.cpp:1445`.
  - **A texture-copy dst read forces a flush of the pending draw list**, which ends reordering at that draw. `graphite/Device.cpp:2509-2525`.
  - Ganesh sets up a dst proxy per op: texture barrier, copy, or fetch. `ganesh/SurfaceDrawContext.cpp:2019,2066-2167`.
- **Path rendering strategies (Graphite)**: tessellation with MSAA; tessellation plus a small-path CPU atlas; full raster atlas; and experimental compute strategies (`kComputeAnalyticAA`, `kComputeMSAA16/8`, built on Vello compute steps) plus `kCPUSparseStripsMSAA8`. **Clips always use tessellation (MSAA) except under the raster-atlas strategy.** `src/gpu/graphite/RendererProvider.h:41-73`; `src/gpu/graphite/compute/VelloComputeSteps.*`; `third_party/vello`.
- **Precompilation**: `include/gpu/graphite/precompile/` mirrors the SkImageFilters factories (`PrecompileImageFilter.h:70-110`). Variation is not allowed inside a filter's internals or in the DAG structure (comment at :73-74). Image filters create their own pipelines rather than contributing to the paint key (:52-54).
- **Stated goals** (Ludwig and Sachanandani, Chromium blog, 2025-07-08, https://blog.google/chromium/introducing-skia-graphite-chromes/):
  - each draw gets a z value, so the depth test cuts overdraw and opaque draws can be reordered (Ganesh followed painter's order strictly);
  - pipelines are consolidated so the set is small enough to compile at startup, removing compile jank and the performance cliffs of mixed content;
  - clips are depth-only draws, so a draw's shader does not depend on clip-stack state;
  - Recorders build Recordings on several threads, with Dawn underneath;
  - result: about +15% MotionMark 1.3 on a MacBook Pro M3, M133 → M134.

## Retention

| What | Kept where; key; invalidated by | Source |
|---|---|---|
| **Layers** (saveLayer content) | **Not retained by Skia across frames.** Each frame re-renders the layer into a scratch texture. Only the *allocation* is reused, through the GPU resource cache's scratch keys (approx-fit size, format), with LRU and budget purging | `SkCanvas.cpp:1072-1098`; `SkBackingFit.cpp:17`; `graphite/ResourceCache.h:52-63,141,193-199` |
| **Image filter results, raster** | Global `SkImageFilterCache`, 128 MB (2 MB on iOS). Key: filter unique ID, layer matrix, desired output rect, source image generation ID and subset. Purged when the filter is destroyed or explicitly. (inference) The source ID is a fresh layer snapshot each frame, so cross-frame hits are limited to nodes that do not use the source, or to callers reusing the same SkImage via `makeWithFilter` | `src/core/SkImageFilter.cpp:239-271,172,396-400`; `SkImageFilterCache.h:24-48`; `SkImageFilterCache.cpp:25-28`; `SkImageFilterTypes.cpp:380` |
| **Image filter results, Ganesh and Graphite** | A **new transient 32 MB cache per evaluation** (`kDefaultTransientSize`). It serves only reuse inside one DAG (shared subgraphs) and is dropped afterwards. **No cross-frame filter result cache on GPU** | `GrImageUtils.cpp:749`; `graphite/TextureUtils.cpp:748`; `SkImageFilterCache.h:60` |
| **Filter internal data** (e.g. lookup bitmaps) | `getCachedBitmap`: Ganesh thread-safe cache keyed by bitmap generation ID and subset; Graphite `ProxyCache` per Recorder | `GrImageUtils.cpp:780-800`; `graphite/TextureUtils.cpp:776-787`; `graphite/ProxyCache.h:33-61` |
| **Clip masks, Ganesh** | SW mask textures under a `UniqueKey` ("clip_mask"): save-record gen ID plus draw bounds. A mask is reused for any draw whose bounds it contains under the same gen ID. Invalidated when the save record is popped or the clip changes. Stencil clip: re-rendered unless the render target's last stencil clip has the same gen ID and bounds (`mustRenderClip`) | `ganesh/ClipStack.cpp:798-830,918-925,1230-1236`; `StencilMaskHelper.cpp:370-374` |
| **Clip masks, Graphite (raster-atlas strategy)** | Two atlases. One is keyed by the elements' **path keys**, so masks can survive across frames for the same geometry. The other is keyed by **save-record ID** (transient, smaller, half size), "never used again" once the record pops. Plot eviction invalidates its entries | `graphite/ClipAtlasManager.h:54-116`; `ClipAtlasManager.cpp:36-45,104-138,158-173` |
| **Depth-only clips, Graphite** | Not cached; recorded per pass with usage bounds | `graphite/ClipStack.cpp:621-670` |
| **Shadow meshes** | Described in §4: global `SkResourceCache` keyed by shape key; reuse ignores translation; invalidated by path gen ID; only with `SK_GANESH` | `SkShadowUtils.cpp` |
| **Analytic blur profiles** (rrect and circle shadows and blurs) | Ganesh thread-safe cache, keyed by profile parameters | `GrBlurUtils.cpp:180-260,485-512` |
| **Pipelines** | Graphite precompile API plus a pipeline cache; Ganesh compiles on demand (memory for Ganesh's persistent shader cache) | `include/gpu/graphite/precompile/*` |

What animates cheaply:
- Translation of a shadow caster: mesh reused with an offset.
- Layer opacity and colour filter: folded into the restore draw, no extra pass, though the layer content is still re-rendered each frame.

What forces work:
- Blur σ changes the downscale depth and the kernel.
- A CTM scale change for kScaleTranslate filters changes the cache key and the layer resolution.

Caches removed or restricted:
- GPU image filter results moved from the global cache to a per-evaluation transient cache (the code shows the current state; the history and reason are not in this checkout).
- (memory) Ganesh once had layer hoisting (`GrLayerHoister`, `GrLayerCache`) that pre-rendered picture saveLayers, removed around 2016. Not verifiable in this shallow clone.

## Looked for and not found

- Any Skia-side cache of rendered layer content across frames. There is none in current code; layer retention is the client's job (Flutter raster cache, Chrome cc).
- A Graphite override of `drawShadow`, or an analytic shadow fast path in Graphite. None found (Graphite has analytic *mask-filter* rrect blurs, which the blur fallback may reach).
- A Graphite design doc in the checkout. No `*.md` under `src/gpu/graphite`; `site/docs` mentions Graphite only in a style guide. The blog post was used instead.
- Why the GPU image filter cache became per-evaluation: no comment explains it, and history is unavailable in the shallow clone.
- The exact Ganesh resource cache default budget (`kDefaultMaxSize` was not opened).
- The SkAAClip and raster clip internals: not read.

## Contradictions between sources

- `SkCanvas.h:612,636` say saveLayer bounds only "suggest" the layer size. `SkCanvas.cpp:663-666` makes them a hard clip, the filter region, when the restore is trivial.
- `SkImageFilterTypes.h:728-731` says FilterResult tile modes and colour filters are unimplemented; the same class implements both (:781-805,1005-1013).
- The blog says Graphite has no clip stack and uses depth-only draws. The code keeps a `ClipStack` with save records, and uses depth-only draws only for elements that are not handled geometrically, by scissor or by one analytic shape. Without MSAA it uses a CPU clip atlas instead (`graphite/ClipStack.cpp:1805-1903`).
- `SkImageFilters.h:120-121` has a TODO saying blur's kMirror tile mode is unsupported; `Builder::blur` defers repeat and mirror tiling explicitly (`SkImageFilterTypes.cpp:2677-2681`). Mirror may now be supported; not tested.

## Leads for other areas

- **vello**: Skia vendors Vello (`third_party/vello`, `src/gpu/graphite/compute/VelloComputeSteps.*`) as an experimental Graphite path renderer, and has a `kCPUSparseStripsMSAA8` strategy. Clips in those modes still go through tessellation. It is worth checking which Vello version is vendored and why clips were excluded.
- **chrome**:
  - `kInitWithPrevious` sizing TODO (b/314968012; `SkCanvas.cpp:977-978`).
  - Ganesh `kMaxAnalyticFPs = 4` was set from Blink's clip patterns (`ganesh/ClipStack.cpp:1183-1186`).
  - Graphite clip atlas sizing came from the "top 20 or so webpages" (`ClipAtlasManager.cpp:40`).
- **flutter / impeller**: `fExperimentalBackdropScale` (downscaled backdrop) is probably for Flutter's backdrop blur (not verified). Impeller's handling of backdrop downsampling is worth comparing.
- **android**: `saveBehind` and `DrawBehind` are Android-only private APIs (`SkCanvasPriv.h:52-57`). `SkShadowUtils` is the HWUI elevation-shadow implementation (memory; verify in the android area).
- **synthesis**:
  - Skia's own model is "arbitrary nested effects": layers plus DAGs, with up to 16 filters per layer and backdrop filters.
  - Its machinery spends most of its effort on not materialising: lazy FilterResult, layer elision, alpha and colour filters folded into the restore, mask filters as A8 coverage layers.
  - It also bounds damage backward from the clip through `getInputBounds`.
  - It keeps nothing across frames except allocations, small clip and shadow caches, and pipelines.

## Where I stopped

Covered: everything in the brief. That is the saveLayer record and its flags, layer sizing and elision, every image filter factory, the graph and bounds model, single-pass versus intermediate filters, blur, backdrop filters, clips (Ganesh and Graphite), shadows, the draw calls that are effects in disguise, the Ganesh/Graphite comparison, the Graphite blog, and retention.

Planned next, all optional gap-fills:
- `GrResourceCache.h` `kDefaultMaxSize`, for Ganesh's default budget.
- `src/core/SkAAClip.cpp` and `SkRasterClip.cpp`, for raster clip internals.
- Who calls `SkCanvasPriv::ScaledBackdropLayer`, searched in `FLUTTER`.
- Web history for why the GPU image filter cache became per-evaluation (skia-review.googlesource.com, query "kDefaultTransientSize").
- Web history for the removal of `GrLayerHoister` (memory says about 2016).

Leads are listed under "Leads for other areas" above.
