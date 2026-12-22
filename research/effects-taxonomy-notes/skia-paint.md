# Notes: skia-paint

Gatherer area: Skia paint-side effects (shaders, colour filters, mask
filters, path effects, blenders and blend modes, stroke/fill, dither,
colour space on a paint), with Ganesh and Graphite implementation and
retention.

Source: Skia checkout at `SKIA`, HEAD 152a825 (2026-12-22),
shallow. Paths below are relative to that root. Milestone numbers are
from `RELEASE_NOTES.md`; calendar dates for milestones are (memory):
Skia milestones track Chrome's, roughly one every four weeks, M119 ≈
late 2023, M127 ≈ mid 2024, M146 ≈ early 2026. HEAD's notes top out at
M161.

## 0. The paint pipeline as Skia orders it

- Order of stages for one draw: path effect (CPU geometry) → stroke
  (style) → coverage (rasterize/AA) → mask filter (coverage modifier) →
  shader or paint colour → colour filter → paint alpha → blender →
  coverage lerp into dst. Image filter on a paint is a layer around
  the draw. Evidence: bounds code applies path effect, then stroke
  inflation, then mask filter, then image filter
  (`src/core/SkPaint.cpp:231-257`); `AutoLayerForImageFilter` adds an
  image-filter layer first, then a mask-filter layer inside it
  (`src/core/SkCanvasPriv.cpp:184-207`).
- Paint colour filter sees the shader colour *before* coverage is
  multiplied in; an image-filter colour filter sees it *after*. Skia
  only folds an image-filter-that-is-a-colour-filter into the paint
  slot when no mask filter is present, for this reason
  (`src/core/SkCanvasPriv.cpp:140-173`). So a per-paint colour
  transform and a per-layer one differ on AA edges for non-linear
  filters.
- Coverage is applied as a lerp after the blend:
  `(1-f)·D + f·blend(S,D)` (stated for kPlus in
  `src/gpu/graphite/ContextUtils.cpp:57-66`). Partial coverage
  therefore needs a blend formula that folds coverage, dual-source
  blending, or a dst read.
- On GPU the whole paint tree (shader tree, colour-filter tree,
  blender, clip, coverage) becomes one fragment shader; each node
  contributes a function (`site/docs/user/sksl.md:27-53`). Ganesh: a
  GrFragmentProcessor chain (`src/gpu/ganesh/SkGr.cpp:440-530`);
  Graphite: a PaintParamsKey of code-snippet blocks
  (`src/gpu/graphite/KeyHelpers.cpp`, `src/gpu/graphite/BuiltInCodeSnippetID.h`).
- Paint alpha modulates shader output; the shader need not be rebuilt
  to change alpha (`include/core/SkShader.h:26-35`).
- `SkPaint::setColor(SkColor4f, SkColorSpace*)` converts the colour to
  sRGB unpremul at set time (`src/core/SkPaint.cpp:123-128`).

## 1. Paint sources (SkShader)

| Shader | Factory / source | Computes | Notes |
|---|---|---|---|
| Empty, Color | `include/core/SkShader.h:99-101` | constant | |
| Linear, Radial, TwoPointConical, Sweep gradients | `include/effects/SkGradient.h:146-202` | f(local xy) → t → stops | old `SkGradientShader.h` removed at M146 (`RELEASE_NOTES.md:272`) |
| Image, RawImage | `SkShader.h:109-120`; `include/core/SkImage.h:378-391` | texture sample | RawImage: no colour management, for data images |
| Picture shader | `include/core/SkPicture.h:249-256` | picture rasterized to a tile, tiled | offscreen raster; see Retention |
| Blend (mode or SkBlender) | `SkShader.h:102-103` | blend of two child shaders | one pass |
| CoordClamp | `SkShader.h:104` | clamp coords to subset | |
| Perlin FractalNoise, Turbulence | `include/effects/SkPerlinNoiseShader.h:45-50` | SVG feTurbulence | octaves ≤255, optional stitch tile |
| Runtime shader | `include/effects/SkRuntimeEffect.h:173-179` | SkSL `main(float2)` | §6 |
| Wrappers: local matrix, colour filter, working colour space | `SkShader.h:61-89` | | |
| Internal | `src/shaders/`: SkTransformShader (per-triangle matrix for drawVertices/drawAtlas, `SkTransformShader.h:21-23`), SkTriColorShader, SkGainmapShader, SkWorkingColorSpaceShader | | |

- Tile modes clamp, repeat, mirror, decal (`include/core/SkTileMode.h:13-24`).
- Gradient interpolation: premul or not; spaces kDestination (default),
  sRGBLinear, Lab, OKLab, LCH, OKLCH, sRGB, HSL, HWB, DisplayP3,
  Rec2020, ProphotoRGB, A98RGB, plus experimental gamut-mapped
  OKLab/OKLCH; hue methods (`SkGradient.h:23-79`), i.e. CSS Color 4.
- Ganesh colourizers by stop count: single/dual interval, unrolled
  binary ≤16 colours, looping binary ≤128, buffer/uniform variants,
  else 256×1 texture (`src/gpu/ganesh/gradients/GrGradientShader.cpp:79-140,
  203-204, 315-316, 453-502, 521, 630`).
- Graphite: ≤4 or ≤8 stops in uniforms; more go to a storage buffer if
  supported, else a colours+offsets texture
  (`src/gpu/graphite/KeyHelpers.h:62-119`; `KeyHelpers.cpp:170-195,
  2575-2635`). Tile mode is a uniform (`KeyHelpers.cpp:192-200`).
- Sampling: nearest/linear, mip none/nearest/linear, cubic (Mitchell,
  Catmull-Rom, any B/C), anisotropic (`include/core/SkSamplingOptions.h:16-31,
  50-60, 87`).

Part 1 properties: per paint; local (no destination read); no
offscreen except picture shader (`src/shaders/SkPictureShader.cpp:181-245`);
bounds do not grow; defined in local space so moves with transform
(picture shader's raster scale is CTM-derived, rotation-invariant,
`SkPictureShader.cpp:190-205`); commutes with paint opacity.

## 2. Colour filters

| Filter | Implementation |
|---|---|
| Compose / makeComposed | tree node, no matrix folding (`src/effects/colorfilters/SkComposeColorFilter.cpp:48-54`) |
| Blend(colour, mode) | SkBlendModeColorFilter |
| Matrix (4×5, clamp option), HSLAMatrix, Lighting | SkMatrixColorFilter (`include/core/SkColorFilter.h:95-144`) |
| LinearToSRGBGamma, SRGBToLinearGamma | SkColorSpaceXformColorFilter |
| Table, TableARGB, Table(SkColorTable) | SkTableColorFilter, unpremul (`SkColorFilter.h:110-136`) |
| Lerp, Luma, Overdraw | known runtime effects (`src/effects/colorfilters/SkRuntimeColorFilter.cpp:135-186`) |
| SkHighContrastFilter | known runtime effect (`src/effects/SkHighContrastFilter.cpp:42-43`) |
| Runtime colour filter | `SkRuntimeEffect.h:165-171` |
| makeWithWorkingColorSpace | SkWorkingFormatColorFilter (`SkColorFilter.h:66-70`) |
| Internal Gaussian | `src/effects/colorfilters/SkGaussianColorFilter.h`; used by shadow tessellation (`src/utils/SkShadowUtils.cpp:483`) |

Properties: per paint; strictly local; no offscreen; on a paint cannot
show outside geometry; commutes with transform and clip; not with
opacity unless alpha-preserving and linear (`isAlphaUnchanged`,
`SkColorFilter.h:49-50`). Ganesh folds a colour filter into a
constant paint colour on the CPU (`src/gpu/ganesh/SkGr.cpp:489-500`).

## 3. Mask filters (coverage modifiers)

- Blur: `SkMaskFilter::MakeBlur(style, sigma, respectCTM)`
  (`include/core/SkMaskFilter.h:34`); styles normal/solid/outer/inner
  (`include/core/SkBlurTypes.h:11-17`); device sigma clamped to 128
  (`src/core/SkBlurMaskFilterImpl.cpp:51, 113-138`).
- Shader MF (`include/effects/SkShaderMaskFilter.h:21`), Table MF
  (`include/effects/SkTableMaskFilter.h:29-38`): deprecated M127
  (`RELEASE_NOTES.md:711`), still present at HEAD.
- Emboss (`include/effects/SkBlurMaskFilter.h:21-32`) now behind
  `SK_SUPPORT_LEGACY_EMBOSSMASKFILTER`; image-filter form = blur of
  coverage as height → DistantLitDiffuse + ambient
  (`src/effects/SkEmbossMaskFilter.cpp:158-200`). Only paint-level 2.5D
  lighting in Skia; relevant to the 2.5D lighting synthesis.
- SkDrawLooper removed M125 (`RELEASE_NOTES.md:771`);
  `approximateFilteredBounds` removed M133 (`:572`).
- Graphite (and canvas generally when
  `useDrawCoverageMaskForMaskFilters`, `src/gpu/graphite/Device.h:184`):
  mask filter = alpha-only offscreen layer, restored through the MF's
  image-filter equivalent with shading moved to the restore paint
  (`src/core/SkCanvasPriv.cpp:254-280`). Blur styles map to Blur + Blend
  kDstIn/kSrcOver/kDstOut (`SkBlurMaskFilterImpl.cpp:77-111`); shader
  MF → Shader + kDstIn (`src/effects/SkShaderMaskFilterImpl.cpp:98-102`);
  table MF → TableARGB on alpha (`src/effects/SkTableMaskFilter.cpp:142-149`).
- Fast path first: rect/rrect fill with normal blur, no path effect →
  `drawBlurredRRect` (`src/core/SkCanvas.cpp:2082-2151`); Graphite draws
  an analytic one-pass geometry with a shared CDF LUT, circles via a
  Rice-distribution profile (`src/gpu/graphite/Device.cpp:2673-2723`;
  `src/gpu/graphite/geom/AnalyticRRectBlurMask.cpp:28-70, 202-225`);
  bounds outset ceil(3σ) (`AnalyticRRectBlurMask.h`, drawPadX/Y).
- Ganesh: analytic FPs for rect, circle, rrect (`src/gpu/ganesh/GrBlurUtils.cpp:516,
  598, 918, 1083-1134`); else GPU or software filtered mask, drawn as
  textured coverage (`GrBlurUtils.cpp:1440-1500`).
- Raster: CPU blur (`src/core/SkBlurMask.cpp`, `SkMaskBlurFilter.cpp`)
  with nine-patch shortcuts (`SkBlurMaskFilterImpl.cpp:281-460`).

Properties (blur MF): per geometry, coverage only; neighbourhood;
bounds +~3σ (`src/core/SkPaint.cpp:248-250`); offscreen alpha surface
in general, none for rect/rrect/circle; with respectCTM commutes with
similarity transforms; skew/perspective inexact (comment
`SkBlurMaskFilterImpl.cpp:79-92`); commutes with paint opacity.

## 4. Path effects (all CPU geometry)

| Effect | Factory | Bounds |
|---|---|---|
| Dash | `include/effects/SkDashPathEffect.h:40` | unchanged (`src/effects/SkDashImpl.h:34`) |
| Corner | `include/effects/SkCornerPathEffect.h:27` | unchanged (`src/effects/SkCornerPathEffect.cpp:153-157`) |
| Discrete | `include/effects/SkDiscretePathEffect.h:32` | outset by deviation (`src/effects/SkDiscretePathEffect.cpp:145-151`) |
| Path1D (translate/rotate/morph) | `include/effects/Sk1DPathEffect.h:20-35` | not computable, no quick reject (`src/effects/Sk1DPathEffect.cpp:69`) |
| Line2D, Path2D | `include/effects/Sk2DPathEffect.h:21-28` | not computable (`src/effects/Sk2DPathEffect.cpp:111`) |
| Trim | `include/effects/SkTrimPathEffect.h:19-42` | `src/effects/SkTrimPE.h:26` |
| Sum, Compose | `include/core/SkPathEffect.h:43-51` | chained (`src/core/SkPathEffect.cpp:111-115, 169-173`) |

- Removed M119: Merge, Matrix, Stroke, StrokeAndFill path effects
  (`RELEASE_NOTES.md:1031-1034`). No runtime path effect.
- Runs before stroking, may rewrite the SkStrokeRec
  (`src/core/SkPathEffectBase.h:101`); no `onNeedsCTM` override exists,
  so all are local-space; Graphite passes a res scale
  (`src/gpu/graphite/Device.cpp:1666-1676`).
- Dash GPU special cases: Ganesh dashed lines (DashOp,
  `src/gpu/ganesh/ops/DashLinePathRenderer.cpp:29-59`) and dashed
  circles (`src/gpu/ganesh/ops/GrOvalOpFactory.cpp:3425`); raster dashed
  lines as points (`src/core/SkDraw.cpp:1295`). Graphite: all on CPU,
  GPU dash a TODO b/238757903 (`Device.cpp:1650-1664`).
- Dash gives up past 1,000,000 segments (`src/utils/SkDashPathPriv.h:32-34`;
  `src/utils/SkDashPath.cpp:400-411`, crbug.com/165432).
- Ganesh tessellator refuses shapes with path effects
  (`src/gpu/ganesh/ops/TessellationPathRenderer.cpp:155-160`).

## 5. Stroke and fill

- Fill/stroke/stroke-and-fill, hairline (width 0), caps, joins, miter
  (`include/core/SkPaint.h:192-392`); bounds inflate by
  `SkStrokeRec::GetInflationRadius` (`src/core/SkPaint.cpp:245-246`).
- CPU stroker `src/core/SkStroke.cpp` (raster, fallbacks).
- Graphite: any stroke/hairline → HW stroke tessellator with any paint,
  depth test prevents double blend, "Unlike in Ganesh"
  (`Device.cpp:2412-2417`); arcs and rrects analytic (`:2300-2345`).
- Ganesh tessellation: no stroke-and-fill, no inverse strokes, none
  wider than 10,000 device px (`TessellationPathRenderer.cpp:152-174`).

## 6. Runtime effects (SkSL)

- Kinds: shader `main(float2)`, colour filter `main(half4)`, blender
  `main(half4 src, half4 dst)` (`include/effects/SkRuntimeEffect.h:157-186`).
- May: uniforms (incl. `layout(color)`, `:77-95`); evaluate child
  shaders at arbitrary coords, child CFs and blenders
  (`site/docs/user/sksl.md:57-80`); `sk_FragCoord` in shaders
  (`src/sksl/sksl_rt_shader.sksl:1`).
- May not: read dst except as a blender's input; read neighbouring dst
  pixels; ES3 features (strict ES2 unless internal option,
  `SkRuntimeEffect.h:142-147`): constant-bounded loops only
  (`src/sksl/analysis/SkSLGetLoopUnrollInfo.cpp:172-250`), no do-while
  (`src/sksl/ir/SkSLDoStatement.cpp:24-25`), restricted indexing
  (`src/sksl/SkSLCompiler.cpp:425-430`), size cap
  (`src/sksl/SkSLParser.cpp:444`).
- Neighbourhood route = runtime shader as image filter with max sample
  radius (`RELEASE_NOTES.md:1118`), needs offscreen input.
- Known runtime effects (blurs, Blend, Decal, Displacement, Lighting,
  morphology, Magnifier, matrix conv, Normal, Arithmetic, HighContrast,
  Lerp, Luma, Overdraw): `src/core/SkKnownRuntimeEffects.h:33-66`;
  user-defined known effects for pipeline keys (`RELEASE_NOTES.md:505-522`).

## 7. Blenders and blend modes

- 29 modes (`include/core/SkBlendMode.h:38-74`): coefficient (Clear …
  Screen, ≤ kLastCoeffMode); separable advanced (Overlay … Multiply,
  ≤ kLastSeparableMode); non-separable Hue, Saturation, Color,
  Luminosity. Coefficient table `src/gpu/BlendFormula.cpp:103-177`.
- `SkBlender::Mode` (`include/core/SkBlender.h:23`);
  `SkBlenders::Arithmetic` (`include/effects/SkBlenders.h:21`), output
  clamped (`RELEASE_NOTES.md:1115`); runtime blenders.
- Graphite dst-read rule (`src/gpu/graphite/ContextUtils.cpp:44-80`;
  `src/gpu/graphite/PaintParams.cpp:60-100`): any SkBlender always;
  advanced modes unless HW advanced blend; kPlus with coverage in some
  cases; LCD with non-SrcOver; coefficient modes needing a second output
  with coverage (`BlendFormula.cpp:122-140`) without dual-source.
- Strategy: framebuffer fetch if supported, else texture copy of draw
  bounds (`src/gpu/graphite/Caps.cpp:430-438`;
  `src/gpu/graphite/ResourceTypes.h:59-67`; `src/gpu/graphite/Renderer.cpp:75-100`).
  Metal on Apple GPUs: FB fetch and dual-source on
  (`src/gpu/graphite/mtl/MtlCaps.mm:165-174`), so on M1 every blend and
  runtime blender is single pass, no copy.
- Ganesh: KHR advanced equations if available, else dst read
  (`src/gpu/ganesh/effects/GrCustomXfermode.cpp:64-128`;
  `src/gpu/ganesh/SurfaceDrawContext.cpp:2019, 2066-2122`).
- Graphite pipeline splitting: coefficient modes share one snippet with
  uniform coefficients; HSLC share one; other advanced modes each fixed;
  HW final blend is in the pipeline key
  (`BuiltInCodeSnippetID.h:139-158`; `KeyHelpers.cpp:2774-2790`).
- Properties: per paint; reads only the pixel beneath; non-SrcOver
  modes act only within coverage on a paint (on a layer, the whole
  layer: skia-layers); not opacity-commuting for non-linear modes.

## 8. Dither and colour space

- Dither only if requested and paint non-constant, or always for
  565/4444 (`src/core/SkPaintPriv.cpp:113-131`);
  `kAlwaysDither_Flag` per surface (`include/core/SkSurfaceProps.h:62`;
  `RELEASE_NOTES.md:1262`). Amplitude 1/(2^bits−1), none for float
  formats (`src/gpu/DitherUtils.cpp:20-70`); Graphite shared LUT
  (`KeyHelpers.cpp:2790-2803`); Ganesh `SkGr.cpp:512-516`.
- Shading in dst colour space by default; working-space wrappers
  (`SkShader.h:69-89`; `SkColorFilter.h:66-70`); Graphite
  ColorSpaceTransform block (`KeyHelpers.cpp:2560-2573`); colour-space
  specialization pushes test builds' pipeline cache from 512 to 8192
  (b/391403921, `src/gpu/graphite/GlobalCache.cpp:39-48`).

## Retention

| What | Where | Key | Invalidated by | Redo when |
|---|---|---|---|---|
| CPU blurred rrect nine-patch | `src/core/SkMaskCache.cpp:35-115`; `SkBlurMaskFilterImpl.cpp:240-256` | sigma, style, small rrect | SkResourceCache LRU, 32 MB (`src/core/SkResourceCache.cpp:54`) | sigma, radii, scale; free: translation, edge length |
| CPU blurred rects | `SkMaskCache.cpp:120-160` | sigma, style, rect sizes, sub-pixel offset | same | sigma, size |
| Ganesh mask-filtered path masks | `GrBlurUtils.cpp:1160-1230` (GrThreadSafeCache) | shape key, exact 2×2 matrix, 8-bit sub-pixel offset, style | budget; `SK_DISABLE_MASKFILTERED_MASK_CACHING` | any scale/rotation; cached only for axis-aligned matrices ("to prevent overloading the cache ... during animations"), keyed shapes, >50% visible |
| Ganesh analytic blur profiles | `GrBlurUtils.cpp:485-512, 561-591, 742-910` | circle sigma/radius; rect sigma; rrect ceil sigma + 8 int radii | GrThreadSafeCache | sigma, radii |
| Graphite rrect blur LUT | `AnalyticRRectBlurMask.cpp:202-215` | one global key | ProxyCache | never: sigma, radii, size, affine all animate free |
| Graphite legacy blur tables | `src/gpu/graphite/geom/AnalyticBlurMask.cpp:158-165, 208, 259-274, 375-391` | rect table; circle profile (sigma snapped 1/32); rrect nine-patch params | ProxyCache | params |
| Graphite blur on general paths | layer + image filter (`SkCanvasPriv.cpp:254`) | no paint-path cache found | | every draw |
| Ganesh gradient textures | `GrGradientShader.cpp:83-97`; `GrGradientBitmapCache.cpp:155-200` | stops, colours, positions, types, interpolation, dst CS; 32 entries | LRU | stop changes (many-stop only) |
| Graphite gradient texture | `KeyHelpers.cpp:2590-2612` | bitmap on the shader object | shader death | new shader object (>8 stops, no storage buffers) |
| Picture shader tile, raster/Ganesh | `SkPictureShader.cpp:48-110, 258-300`; `src/gpu/ganesh/GrFragmentProcessors.cpp:737-770` | picture ID, dst CS, colour type, tile, tile *scale*, props | picture death purge (`src/core/SkPicture.cpp:70-71`); LRU | scale (≤2048² tile, `SkPictureShader.cpp:206-212`); free: translate, rotate |
| Picture shader, Graphite | `KeyHelpers.cpp:2422-2435` | none, "explicitly not caching" | | every use |
| Perlin tables, Graphite | `KeyHelpers.cpp:2361-2389` | bitmap gen ID | | (inference) new bitmaps per key generation (`src/shaders/SkPerlinNoiseShaderImpl.h:77-85, 256-258`) → upload per draw; tiny |
| Graphite raster path atlas | `src/gpu/graphite/RasterPathAtlas.cpp:55-122`; `RasterPathUtils.cpp:139-177` | mask size/origin, sub-pixel, style, shape key | ProxyCache | path-effect output marked volatile (`Device.cpp:1680-1681`) → never cached |
| Ganesh styled-shape keys | `src/gpu/ganesh/GrStyle.cpp:18-75` | dash intervals/phase/scale; stroke params | | generic path effect → no key → no downstream caching; >512 dash intervals uncached |
| Graphite runtime-effect snippets | `ShaderCodeDictionary.cpp:962-1010` | stable key or {SkSL hash, uniform size} | context lifetime | new SkSL |
| Graphite pipelines | `src/gpu/graphite/GlobalCache.h:51-71, 190-199`; 512 (`GlobalCache.cpp:47`) | PaintParamsKey structure + render step + pass | LRU, time purge | structural change only; uniforms (colours, sigma, tile mode, coeff blend) free |
| Ganesh programs | `include/gpu/ganesh/GrContextOptions.h:186` (256) | GrProgramDesc | LRU | |
| Graphite raster images | `include/gpu/graphite/ImageProvider.h:17-40`; default returns null (`src/gpu/graphite/Recorder.cpp:86-99`) | client-defined | client | retention pushed to client |

Restricted/removed caches: Ganesh mask caching limited to axis-aligned
matrices (`GrBlurUtils.cpp:1176-1179`); Graphite does not cache picture
tiles (`KeyHelpers.cpp:2426-2428`); Graphite replaced per-parameter
rrect-blur textures with one parameter-free LUT (legacy behind
`SK_SUPPORT_LEGACY_GRAPHITE_RRECT_BLUR`, `Device.cpp:2702-2716`).

## Looked for and not found

- Runtime path effect or mask filter: none.
- Path effect overriding `onNeedsCTM`: none.
- Matrix∘matrix folding in colour-filter compose: none.
- Graphite cache for blurred arbitrary-path masks: none in paint path.
- Usage frequency in real UIs: nothing in source.
- Release note for gating Emboss: not found. Shallow clone: no history.

## Contradictions between sources

- Shader/Table mask filters "to be removed in an upcoming release"
  (M127, `RELEASE_NOTES.md:711`) but present at M161.
- Same picture-shader API: cached on raster/Ganesh, re-rendered per use
  on Graphite.
- Graphite says stroke tessellation with any paint is "unlike Ganesh"
  (`Device.cpp:2414`); the Ganesh canDraw read here has no opacity test,
  so that restriction lives elsewhere (not traced).

## Leads for other areas

- skia-layers: MFs as alpha layers + image filters
  (`SkCanvasPriv.cpp:184-280`); shadow utils = tessellated geometry +
  Gaussian CF (`src/utils/SkShadowUtils.cpp:483`).
- vello: Graphite compute path atlas (`kComputeAnalyticAA`,
  `Device.cpp:2355-2365`) and CPU sparse strips (`SK_ENABLE_SPARSE_STRIPS`,
  `Device.cpp:2385-2394`); confirm Vello lineage.
- Synthesis (2.5D lighting): Emboss MF; Lighting/Normal known effects.
- Synthesis (M1): with FB fetch, only non-rrect mask blurs and picture
  shaders force offscreen work at the paint level.

## Where I stopped

Covered: everything above, from the checkout only. Not yet done:
- skia.org docs (e.g. https://skia.org/docs/user/api/skpaint_overview/,
  https://skia.org/docs/user/sksl/) to cross-check order and
  restrictions.
- Ganesh runtime blender path (`src/gpu/ganesh/effects/GrSkSLFP.cpp`,
  `GrBlendFragmentProcessor`), Ganesh shader-mask-filter FP
  (`GrFragmentProcessors::Make(maskFilter...)`).
- Where Ganesh restricts transparent strokes (search
  `src/gpu/ganesh/ops/StrokeTessellateOp.cpp`, `SurfaceDrawContext.cpp`).
- Raster pipeline details (`src/core/SkRasterPipeline*`, `SkDraw.cpp`)
  for CPU implementation of each paint stage.
- Graphite precompile API (`include/gpu/graphite/precompile/`) as the
  answer to pipeline-compile jank; Ganesh persistent cache
  (`GrContextOptions::fPersistentCache`).
- Image upload caching in Ganesh (`GrMakeCachedImageProxyView`).
