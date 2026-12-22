# Notes: skia-paint

Gatherer area: Skia paint-side effects (shaders, colour filters, mask
filters, path effects, blenders and blend modes, stroke/fill, dither,
colour space on a paint), with Ganesh and Graphite implementation and
retention.

Source: Skia checkout at `SKIA`, HEAD 152a825 (2026-12-22),
shallow. `SKIA/...` is a path from that root; a bare file name with a
line is a file already named in full nearby (or in the same table).
Milestone numbers are
from `SKIA/RELEASE_NOTES.md`; calendar dates for milestones are (memory):
Skia milestones track Chrome's, roughly one every four weeks, M119 ≈
late 2023, M127 ≈ mid 2024, M146 ≈ early 2026. HEAD's notes top out at
M161.

## 0. The paint pipeline as Skia orders it

- Order of stages for one draw: path effect (CPU geometry) → stroke
  (style) → coverage (rasterize/AA) → mask filter (coverage modifier) →
  shader or paint colour → paint alpha → colour filter → dither →
  blender → coverage applied (pre-scale or lerp) into dst. All three
  backends agree on alpha *before* the colour filter: raster
  (`SKIA/src/core/SkRasterPipelineBlitter.cpp:179-185, 341-357, 406`),
  Ganesh (`SKIA/src/gpu/ganesh/SkGr.cpp:433-449, 488-518`), Graphite
  (`SKIA/src/gpu/graphite/PaintParams.cpp:359-420, 458-466`). Image filter on a paint is a layer around
  the draw. Evidence: bounds code applies path effect, then stroke
  inflation, then mask filter, then image filter
  (`SKIA/src/core/SkPaint.cpp:231-257`); `AutoLayerForImageFilter` adds an
  image-filter layer first, then a mask-filter layer inside it
  (`SKIA/src/core/SkCanvasPriv.cpp:184-207`).
- Paint colour filter sees the shader colour *before* coverage is
  multiplied in; an image-filter colour filter sees it *after*. Skia
  only folds an image-filter-that-is-a-colour-filter into the paint
  slot when no mask filter is present, for this reason
  (`SKIA/src/core/SkCanvasPriv.cpp:140-173`). So a per-paint colour
  transform and a per-layer one differ on AA edges for non-linear
  filters.
- Coverage is applied as a lerp after the blend:
  `(1-f)·D + f·blend(S,D)` (stated for kPlus in
  `SKIA/src/gpu/graphite/ContextUtils.cpp:57-66`). Partial coverage
  therefore needs a blend formula that folds coverage, dual-source
  blending, or a dst read.
- On GPU the whole paint tree (shader tree, colour-filter tree,
  blender, clip, coverage) becomes one fragment shader; each node
  contributes a function (`SKIA/site/docs/user/sksl.md:27-53`). Ganesh: a
  GrFragmentProcessor chain (`SKIA/src/gpu/ganesh/SkGr.cpp:440-530`);
  Graphite: a PaintParamsKey of code-snippet blocks
  (`SKIA/src/gpu/graphite/KeyHelpers.cpp`, `SKIA/src/gpu/graphite/BuiltInCodeSnippetID.h`).
- Paint alpha modulates shader output; the shader need not be rebuilt
  to change alpha (`SKIA/include/core/SkShader.h:26-35`). But crossing
  alpha = 1 *is* structural on the GPU: with a shader and alpha < 1
  Graphite adds a blend node to the key
  (`SKIA/src/gpu/graphite/PaintParams.cpp:369-384`), Ganesh wraps the
  FP in `ApplyPaintAlpha` (`SKIA/src/gpu/ganesh/SkGr.cpp:433-449`), and
  opaque SrcOver may be reduced to Src (`PaintParams.cpp:484-502`). So
  the first frame of a fade can need a second pipeline; the rest of the
  fade does not (inference from the keys).
- CPU backend: every stage above becomes one `SkRasterPipeline` program
  per draw (colour pipeline, blend pipeline, then a blit pipeline per
  coverage kind, built lazily on first use:
  `SKIA/src/core/SkRasterPipelineBlitter.cpp:308-341, 426-489, 529-586,
  659-697`). It lives in the draw's arena: nothing is kept between
  draws. Constant colours collapse to a memset (`:410-424, 439-474`).
  Clip shader runs first and its alpha is applied with the coverage
  (`:319-338, 513-523`). Coverage is pre-scaled into the source for
  some modes and lerped for the rest
  (`SKIA/src/core/SkBlendMode.cpp:22-47`; `SkRasterPipelineBlitter.cpp:572-583`).
  Legacy hand-written blitters remain only for N32, SrcOver, no dither
  (`SKIA/src/core/SkBlitter.cpp:658-693`).
- skia.org's paint overview lists the effect kinds but states no overall
  order; it is stale (still lists SkRasterizer)
  (https://skia.org/docs/user/api/skpaint_overview/, read 2026-12-22).
- `SkPaint::setColor(SkColor4f, SkColorSpace*)` converts the colour to
  sRGB unpremul at set time (`SKIA/src/core/SkPaint.cpp:123-128`).

## 1. Paint sources (SkShader)

| Shader | Factory / source | Computes | Notes |
|---|---|---|---|
| Empty, Color | `SKIA/include/core/SkShader.h:99-101` | constant | |
| Linear, Radial, TwoPointConical, Sweep gradients | `SKIA/include/effects/SkGradient.h:146-202` | f(local xy) → t → stops | old `SkGradientShader.h` removed at M146 (`SKIA/RELEASE_NOTES.md:272`) |
| Image, RawImage | `SkShader.h:109-120`; `SKIA/include/core/SkImage.h:378-391` | texture sample | RawImage: no colour management, for data images |
| Picture shader | `SKIA/include/core/SkPicture.h:249-256` | picture rasterized to a tile, tiled | offscreen raster; see Retention |
| Blend (mode or SkBlender) | `SkShader.h:102-103` | blend of two child shaders | one pass |
| CoordClamp | `SkShader.h:104` | clamp coords to subset | |
| Perlin FractalNoise, Turbulence | `SKIA/include/effects/SkPerlinNoiseShader.h:45-50` | SVG feTurbulence | octaves ≤255, optional stitch tile |
| Runtime shader | `SKIA/include/effects/SkRuntimeEffect.h:173-179` | SkSL `main(float2)` | §6 |
| Wrappers: local matrix, colour filter, working colour space | `SkShader.h:61-89` | | |
| Internal | `SKIA/src/shaders/`: SkTransformShader (per-triangle matrix for drawVertices/drawAtlas, `SkTransformShader.h:21-23`), SkTriColorShader, SkGainmapShader, SkWorkingColorSpaceShader | | |

- Tile modes clamp, repeat, mirror, decal (`SKIA/include/core/SkTileMode.h:13-24`).
- Gradient interpolation: premul or not; spaces kDestination (default),
  sRGBLinear, Lab, OKLab, LCH, OKLCH, sRGB, HSL, HWB, DisplayP3,
  Rec2020, ProphotoRGB, A98RGB, plus experimental gamut-mapped
  OKLab/OKLCH; hue methods (`SkGradient.h:23-79`), i.e. CSS Color 4.
- Ganesh colourizers by stop count: single/dual interval, unrolled
  binary ≤16 colours, looping binary ≤128, buffer/uniform variants,
  else 256×1 texture (`SKIA/src/gpu/ganesh/gradients/GrGradientShader.cpp:79-140,
  203-204, 315-316, 453-502, 521, 630`).
- Graphite: ≤4 or ≤8 stops in uniforms; more go to a storage buffer if
  supported, else a colours+offsets texture
  (`SKIA/src/gpu/graphite/KeyHelpers.h:62-119`; `KeyHelpers.cpp:170-195,
  2575-2635`). Tile mode is a uniform (`KeyHelpers.cpp:192-200`).
- Sampling: nearest/linear, mip none/nearest/linear, cubic (Mitchell,
  Catmull-Rom, any B/C), anisotropic (`SKIA/include/core/SkSamplingOptions.h:16-31,
  50-60, 87`).

Part 1 properties: per paint; local (no destination read); no
offscreen except picture shader (`SKIA/src/shaders/SkPictureShader.cpp:181-245`);
bounds do not grow; defined in local space so moves with transform
(picture shader's raster scale is CTM-derived, rotation-invariant,
`SkPictureShader.cpp:190-205`); commutes with paint opacity.

## 2. Colour filters

| Filter | Implementation |
|---|---|
| Compose / makeComposed | tree node, no matrix folding (`SKIA/src/effects/colorfilters/SkComposeColorFilter.cpp:48-54`) |
| Blend(colour, mode) | SkBlendModeColorFilter |
| Matrix (4×5, clamp option), HSLAMatrix, Lighting | SkMatrixColorFilter (`SKIA/include/core/SkColorFilter.h:95-144`) |
| LinearToSRGBGamma, SRGBToLinearGamma | SkColorSpaceXformColorFilter |
| Table, TableARGB, Table(SkColorTable) | SkTableColorFilter, unpremul (`SkColorFilter.h:110-136`) |
| Lerp, Luma, Overdraw | known runtime effects (`SKIA/src/effects/colorfilters/SkRuntimeColorFilter.cpp:135-186`) |
| SkHighContrastFilter | known runtime effect (`SKIA/src/effects/SkHighContrastFilter.cpp:42-43`) |
| Runtime colour filter | `SkRuntimeEffect.h:165-171` |
| makeWithWorkingColorSpace | SkWorkingFormatColorFilter (`SkColorFilter.h:66-70`) |
| Internal Gaussian | `SKIA/src/effects/colorfilters/SkGaussianColorFilter.h`; used by shadow tessellation (`SKIA/src/utils/SkShadowUtils.cpp:483`) |

Properties: per paint; strictly local; no offscreen; on a paint cannot
show outside geometry; commutes with transform and clip; not with
opacity unless alpha-preserving and linear (`isAlphaUnchanged`,
`SkColorFilter.h:49-50`). Ganesh folds a colour filter into a
constant paint colour on the CPU (`SKIA/src/gpu/ganesh/SkGr.cpp:489-500`).

## 3. Mask filters (coverage modifiers)

- Blur: `SkMaskFilter::MakeBlur(style, sigma, respectCTM)`
  (`SKIA/include/core/SkMaskFilter.h:34`); styles normal/solid/outer/inner
  (`SKIA/include/core/SkBlurTypes.h:11-17`); device sigma clamped to 128
  (`SKIA/src/core/SkBlurMaskFilterImpl.cpp:51, 113-138`).
- Shader MF (`SKIA/include/effects/SkShaderMaskFilter.h:21`), Table MF
  (`SKIA/include/effects/SkTableMaskFilter.h:29-38`): deprecated M127
  (`SKIA/RELEASE_NOTES.md:711`), still present at HEAD.
- Emboss (`SKIA/include/effects/SkBlurMaskFilter.h:21-32`) now behind
  `SK_SUPPORT_LEGACY_EMBOSSMASKFILTER`; image-filter form = blur of
  coverage as height → DistantLitDiffuse + ambient
  (`SKIA/src/effects/SkEmbossMaskFilter.cpp:158-200`). Only paint-level 2.5D
  lighting in Skia; relevant to the 2.5D lighting synthesis.
- SkDrawLooper removed M125 (`SKIA/RELEASE_NOTES.md:771`);
  `approximateFilteredBounds` removed M133 (`:572`).
- Graphite (and canvas generally when
  `useDrawCoverageMaskForMaskFilters`, `SKIA/src/gpu/graphite/Device.h:184`):
  mask filter = alpha-only offscreen layer, restored through the MF's
  image-filter equivalent with shading moved to the restore paint
  (`SKIA/src/core/SkCanvasPriv.cpp:254-280`). Blur styles map to Blur + Blend
  kDstIn/kSrcOver/kDstOut (`SkBlurMaskFilterImpl.cpp:77-111`); shader
  MF → Shader + kDstIn (`SKIA/src/effects/SkShaderMaskFilterImpl.cpp:98-102`);
  table MF → TableARGB on alpha (`SKIA/src/effects/SkTableMaskFilter.cpp:142-149`).
- Fast path first: rect/rrect fill with normal blur, no path effect →
  `drawBlurredRRect` (`SKIA/src/core/SkCanvas.cpp:2082-2151`); Graphite draws
  an analytic one-pass geometry with a shared CDF LUT, circles via a
  Rice-distribution profile (`SKIA/src/gpu/graphite/Device.cpp:2673-2723`;
  `SKIA/src/gpu/graphite/geom/AnalyticRRectBlurMask.cpp:28-70, 202-225`);
  bounds outset ceil(3σ) (`AnalyticRRectBlurMask.h`, drawPadX/Y).
- Ganesh: analytic FPs for rect, circle, rrect (`SKIA/src/gpu/ganesh/GrBlurUtils.cpp:516,
  598, 918, 1083-1134`); else GPU or software filtered mask, drawn as
  textured coverage (`GrBlurUtils.cpp:1440-1500`).
- Ganesh: only the *shader* mask filter becomes a coverage fragment
  processor (alpha of the shader multiplies coverage, no offscreen);
  blur, emboss, SDF and table do not
  (`SKIA/src/gpu/ganesh/GrFragmentProcessors.cpp:109-153`;
  `SKIA/src/gpu/ganesh/SkGr.cpp:503-507`). Graphite sends the same
  filter through an alpha layer: a one-pass effect became an offscreen
  one in exchange for a single mask-filter path.
- Raster: CPU blur (`SKIA/src/core/SkBlurMask.cpp`, `SkMaskBlurFilter.cpp`)
  with nine-patch shortcuts (`SkBlurMaskFilterImpl.cpp:281-460`).

Properties (blur MF): per geometry, coverage only; neighbourhood;
bounds +~3σ (`SKIA/src/core/SkPaint.cpp:248-250`); offscreen alpha surface
in general, none for rect/rrect/circle; with respectCTM commutes with
similarity transforms; skew/perspective inexact (comment
`SkBlurMaskFilterImpl.cpp:79-92`); commutes with paint opacity.

## 4. Path effects (all CPU geometry)

| Effect | Factory | Bounds |
|---|---|---|
| Dash | `SKIA/include/effects/SkDashPathEffect.h:40` | unchanged (`SKIA/src/effects/SkDashImpl.h:34`) |
| Corner | `SKIA/include/effects/SkCornerPathEffect.h:27` | unchanged (`SKIA/src/effects/SkCornerPathEffect.cpp:153-157`) |
| Discrete | `SKIA/include/effects/SkDiscretePathEffect.h:32` | outset by deviation (`SKIA/src/effects/SkDiscretePathEffect.cpp:145-151`) |
| Path1D (translate/rotate/morph) | `SKIA/include/effects/Sk1DPathEffect.h:20-35` | not computable, no quick reject (`SKIA/src/effects/Sk1DPathEffect.cpp:69`) |
| Line2D, Path2D | `SKIA/include/effects/Sk2DPathEffect.h:21-28` | not computable (`SKIA/src/effects/Sk2DPathEffect.cpp:111`) |
| Trim | `SKIA/include/effects/SkTrimPathEffect.h:19-42` | `SKIA/src/effects/SkTrimPE.h:26` |
| Sum, Compose | `SKIA/include/core/SkPathEffect.h:43-51` | chained (`SKIA/src/core/SkPathEffect.cpp:111-115, 169-173`) |

- Removed M119: Merge, Matrix, Stroke, StrokeAndFill path effects
  (`SKIA/RELEASE_NOTES.md:1031-1034`). No runtime path effect.
- Runs before stroking, may rewrite the SkStrokeRec
  (`SKIA/src/core/SkPathEffectBase.h:101`); no `onNeedsCTM` override exists,
  so all are local-space; Graphite passes a res scale
  (`SKIA/src/gpu/graphite/Device.cpp:1666-1676`).
- Dash GPU special cases: Ganesh dashed lines (DashOp,
  `SKIA/src/gpu/ganesh/ops/DashLinePathRenderer.cpp:29-59`) and dashed
  circles (`SKIA/src/gpu/ganesh/ops/GrOvalOpFactory.cpp:3425`); raster dashed
  lines as points (`SKIA/src/core/SkDraw.cpp:1295`). Graphite: all on CPU,
  GPU dash a TODO b/238757903 (`Device.cpp:1650-1664`).
- Dash gives up past 1,000,000 segments (`SKIA/src/utils/SkDashPathPriv.h:32-34`;
  `SKIA/src/utils/SkDashPath.cpp:400-411`, crbug.com/165432).
- Ganesh tessellator refuses shapes with path effects
  (`SKIA/src/gpu/ganesh/ops/TessellationPathRenderer.cpp:155-160`).

## 5. Stroke and fill

- Fill/stroke/stroke-and-fill, hairline (width 0), caps, joins, miter
  (`SKIA/include/core/SkPaint.h:192-392`); bounds inflate by
  `SkStrokeRec::GetInflationRadius` (`SKIA/src/core/SkPaint.cpp:245-246`).
- CPU stroker `SKIA/src/core/SkStroke.cpp` (raster, fallbacks).
- Graphite: any stroke/hairline → HW stroke tessellator with any paint,
  depth test prevents double blend, "Unlike in Ganesh"
  (`Device.cpp:2412-2417`); arcs and rrects analytic (`:2300-2345`).
- Ganesh tessellation: no stroke-and-fill, no inverse strokes, none
  wider than 10,000 device px (`TessellationPathRenderer.cpp:152-174`).
  Self-overlap: a stroke whose blend depends on dst is drawn twice,
  first marking stencil then filling with test-and-reset, and such
  strokes never batch
  (`SKIA/src/gpu/ganesh/ops/StrokeTessellateOp.cpp:84, 99-101, 149-209`).
  Graphite's depth test removes the second pass.

## 6. Runtime effects (SkSL)

- Kinds: shader `main(float2)`, colour filter `main(half4)`, blender
  `main(half4 src, half4 dst)` (`SKIA/include/effects/SkRuntimeEffect.h:157-186`).
- May: uniforms (incl. `layout(color)`, `:77-95`); evaluate child
  shaders at arbitrary coords, child CFs and blenders
  (`SKIA/site/docs/user/sksl.md:57-80`); `sk_FragCoord` in shaders
  (`SKIA/src/sksl/sksl_rt_shader.sksl:1`).
- May not: read dst except as a blender's input; read neighbouring dst
  pixels; ES3 features (strict ES2 unless internal option,
  `SkRuntimeEffect.h:142-147`): constant-bounded loops only
  (`SKIA/src/sksl/analysis/SkSLGetLoopUnrollInfo.cpp:172-250`), no do-while
  (`SKIA/src/sksl/ir/SkSLDoStatement.cpp:24-25`), restricted indexing
  (`SKIA/src/sksl/SkSLCompiler.cpp:425-430`), size cap
  (`SKIA/src/sksl/SkSLParser.cpp:444`).
- Neighbourhood route = runtime shader as image filter with max sample
  radius (`SKIA/RELEASE_NOTES.md:1118`), needs offscreen input.
- Known runtime effects (blurs, Blend, Decal, Displacement, Lighting,
  morphology, Magnifier, matrix conv, Normal, Arithmetic, HighContrast,
  Lerp, Luma, Overdraw): `SKIA/src/core/SkKnownRuntimeEffects.h:33-66`;
  user-defined known effects for pipeline keys (`SKIA/RELEASE_NOTES.md:505-522`).
- Colour rules: shader inputs arrive premultiplied in the working space,
  which the SkSL cannot name; `toLinearSrgb`/`fromLinearSrgb` for maths
  that needs a fixed space; raw image shaders skip colour management and
  bicubic (https://skia.org/docs/user/sksl/, read 2026-12-22).
- `SkRuntimeEffect::MakeFor*` compiles on every call; the only SkSL-text
  cache is an internal one of 11 entries for Skia's own callers
  (`SKIA/src/core/SkRuntimeEffect.cpp:700-737`). Clients must hold the
  effect object and vary uniforms.

## 7. Blenders and blend modes

- 29 modes (`SKIA/include/core/SkBlendMode.h:38-74`): coefficient (Clear …
  Screen, ≤ kLastCoeffMode); separable advanced (Overlay … Multiply,
  ≤ kLastSeparableMode); non-separable Hue, Saturation, Color,
  Luminosity. Coefficient table `SKIA/src/gpu/BlendFormula.cpp:103-177`.
- `SkBlender::Mode` (`SKIA/include/core/SkBlender.h:23`);
  `SkBlenders::Arithmetic` (`SKIA/include/effects/SkBlenders.h:21`), output
  clamped (`SKIA/RELEASE_NOTES.md:1115`); runtime blenders.
- Graphite dst-read rule (`SKIA/src/gpu/graphite/ContextUtils.cpp:44-80`;
  `SKIA/src/gpu/graphite/PaintParams.cpp:60-100`): any SkBlender always;
  advanced modes unless HW advanced blend; kPlus with coverage in some
  cases; LCD with non-SrcOver; coefficient modes needing a second output
  with coverage (`BlendFormula.cpp:122-140`) without dual-source.
- Strategy: framebuffer fetch if supported, else texture copy of draw
  bounds (`SKIA/src/gpu/graphite/Caps.cpp:430-438`;
  `SKIA/src/gpu/graphite/ResourceTypes.h:59-67`; `SKIA/src/gpu/graphite/Renderer.cpp:75-100`).
  Metal on Apple GPUs: FB fetch and dual-source on
  (`SKIA/src/gpu/graphite/mtl/MtlCaps.mm:165-174`), so on M1 every blend and
  runtime blender is single pass, no copy.
- Ganesh: KHR advanced equations if available, else dst read
  (`SKIA/src/gpu/ganesh/effects/GrCustomXfermode.cpp:64-128`;
  `SKIA/src/gpu/ganesh/SurfaceDrawContext.cpp:2019, 2066-2122`).
- Ganesh runtime blender: becomes a colour fragment processor whose dst
  input is `SurfaceColor()`, with fixed-function blending forced to Src
  (`SKIA/src/gpu/ganesh/SkGr.cpp:530-541`;
  `SKIA/src/gpu/ganesh/GrFragmentProcessors.cpp:223-260`). Without
  in-shader dst read it needs a dst texture
  (`SKIA/src/gpu/ganesh/GrProcessorAnalysis.cpp:52-54`); on Metal,
  in-shader read = framebuffer fetch
  (`SKIA/src/gpu/ganesh/mtl/GrMtlCaps.mm:543-561`).
- Graphite on Dawn (Chrome's configuration) has framebuffer fetch and
  dual-source only if the Dawn device exposes those features
  (`SKIA/src/gpu/graphite/dawn/DawnCaps.cpp:496-503`), so the "no copy on
  M1" statement above is for the native Metal backend.
- Graphite pipeline splitting: coefficient modes share one snippet with
  uniform coefficients; HSLC share one; other advanced modes each fixed;
  HW final blend is in the pipeline key
  (`BuiltInCodeSnippetID.h:139-158`; `KeyHelpers.cpp:2774-2790`).
- Properties: per paint; reads only the pixel beneath; non-SrcOver
  modes act only within coverage on a paint (on a layer, the whole
  layer: skia-layers); not opacity-commuting for non-linear modes.

## 8. Dither and colour space

- Dither only if requested and paint non-constant, or always for
  565/4444 (`SKIA/src/core/SkPaintPriv.cpp:113-131`);
  `kAlwaysDither_Flag` per surface (`SKIA/include/core/SkSurfaceProps.h:62`;
  `SKIA/RELEASE_NOTES.md:1262`). Amplitude 1/(2^bits−1), none for float
  formats (`SKIA/src/gpu/DitherUtils.cpp:20-70`); Graphite shared LUT
  (`KeyHelpers.cpp:2790-2803`); Ganesh `SkGr.cpp:512-516`.
- Shading in dst colour space by default; working-space wrappers
  (`SkShader.h:69-89`; `SkColorFilter.h:66-70`); Graphite
  ColorSpaceTransform block (`KeyHelpers.cpp:2560-2573`); colour-space
  specialization pushes test builds' pipeline cache from 512 to 8192
  (b/391403921, `SKIA/src/gpu/graphite/GlobalCache.cpp:39-48`).

## Retention

| What | Where | Key | Invalidated by | Redo when |
|---|---|---|---|---|
| CPU blurred rrect nine-patch | `SKIA/src/core/SkMaskCache.cpp:35-115`; `SkBlurMaskFilterImpl.cpp:240-256` | sigma, style, small rrect | SkResourceCache LRU, 32 MB (`SKIA/src/core/SkResourceCache.cpp:54`) | sigma, radii, scale; free: translation, edge length |
| CPU blurred rects | `SkMaskCache.cpp:120-160` | sigma, style, rect sizes, sub-pixel offset | same | sigma, size |
| Ganesh mask-filtered path masks | `GrBlurUtils.cpp:1160-1230` (GrThreadSafeCache) | shape key, exact 2×2 matrix, 8-bit sub-pixel offset, style | budget; `SK_DISABLE_MASKFILTERED_MASK_CACHING` | any scale/rotation; cached only for axis-aligned matrices ("to prevent overloading the cache ... during animations"), keyed shapes, >50% visible |
| Ganesh analytic blur profiles | `GrBlurUtils.cpp:485-512, 561-591, 742-910` | circle sigma/radius; rect sigma; rrect ceil sigma + 8 int radii | GrThreadSafeCache | sigma, radii |
| Graphite rrect blur LUT | `AnalyticRRectBlurMask.cpp:202-215` | one global key | ProxyCache | never: sigma, radii, size, affine all animate free |
| Graphite legacy blur tables | `SKIA/src/gpu/graphite/geom/AnalyticBlurMask.cpp:158-165, 208, 259-274, 375-391` | rect table; circle profile (sigma snapped 1/32); rrect nine-patch params | ProxyCache | params |
| Graphite blur on general paths | layer + image filter (`SkCanvasPriv.cpp:254`) | no paint-path cache found | | every draw |
| Ganesh gradient textures | `GrGradientShader.cpp:83-97`; `GrGradientBitmapCache.cpp:155-200` | stops, colours, positions, types, interpolation, dst CS; 32 entries | LRU | stop changes (many-stop only) |
| Graphite gradient texture | `KeyHelpers.cpp:2590-2612` | bitmap on the shader object | shader death | new shader object (>8 stops, no storage buffers) |
| Picture shader tile, raster/Ganesh | `SkPictureShader.cpp:48-110, 258-300`; `SKIA/src/gpu/ganesh/GrFragmentProcessors.cpp:737-770` | picture ID, dst CS, colour type, tile, tile *scale*, props | picture death purge (`SKIA/src/core/SkPicture.cpp:70-71`); LRU | scale (≤2048² tile, `SkPictureShader.cpp:206-212`); free: translate, rotate |
| Picture shader, Graphite | `KeyHelpers.cpp:2422-2435` | none, "explicitly not caching" | | every use |
| Perlin tables, Graphite | `KeyHelpers.cpp:2361-2389` | bitmap gen ID | | new bitmaps each time the paint is keyed (`SKIA/src/shaders/SkPerlinNoiseShaderImpl.h:77-85, 256-258`), so the gen ID differs and the cache can only miss (inference): two small uploads a draw. Ganesh the same (`SKIA/src/gpu/ganesh/GrFragmentProcessors.cpp:669-685`) |
| Graphite raster path atlas | `SKIA/src/gpu/graphite/RasterPathAtlas.cpp:55-122`; `RasterPathUtils.cpp:139-177` | mask size/origin, sub-pixel, style, shape key | ProxyCache | path-effect output marked volatile (`Device.cpp:1680-1681`) → never cached |
| Ganesh styled-shape keys | `SKIA/src/gpu/ganesh/GrStyle.cpp:18-75` | dash intervals/phase/scale; stroke params | | generic path effect → no key → no downstream caching; >512 dash intervals uncached |
| Graphite runtime-effect snippets | `ShaderCodeDictionary.cpp:962-1010` | stable key or {SkSL hash, uniform size} | context lifetime | new SkSL |
| Graphite pipelines | `SKIA/src/gpu/graphite/GlobalCache.h:51-71, 190-199`; 512 (`GlobalCache.cpp:47`) | PaintParamsKey structure + render step + pass | LRU, time purge | structural change only; uniforms (colours, sigma, tile mode, coeff blend) free |
| Ganesh programs | `SKIA/include/gpu/ganesh/GrContextOptions.h:186` (256) | GrProgramDesc | LRU | |
| Ganesh persistent cache (disk) | `SKIA/include/gpu/ganesh/GrContextOptions.h:46-71`; see below | GrProgramDesc bytes; one extra entry for the VkPipelineCache blob | client; version and device checks | program structure |
| Graphite persistent storage (disk) | `SKIA/include/gpu/graphite/PersistentPipelineStorage.h:18-36` | one blob | vendor, device, cache UUID | **Vulkan only** |
| Ganesh raster-image textures | `SKIA/src/gpu/ganesh/SkGr.cpp:62-74, 195-259` | pixel-ref generation ID + subset | listener on ID change or pixel death; budget LRU | new pixels; first mipped use copies into a mipped texture that takes over the key |
| Ganesh lazy (codec, picture) images | `SKIA/src/gpu/ganesh/image/GrImageUtils.cpp:279-335` | image unique ID + size | same | new image object |
| Ganesh triangulated paths | `SKIA/src/gpu/ganesh/ops/TriangulatingPathRenderer.cpp:107-160, 203-256, 662-679` | shape key, plus clip bounds if inverse | path ID change | object-space triangles: reused under any transform while the stored tolerance is < 3× the needed one. Not cached for coverage AA |
| Ganesh software path masks | `SKIA/src/gpu/ganesh/ops/SoftwarePathRenderer.cpp:302-375` | 2×2 matrix, 8-bit sub-pixel offset, bounds, shape key | budget; path ID | any scale or rotation; not cached off-axis, inverse, or < 50% visible. Android build ignores sub-pixel offset |
| Ganesh small-path atlas | `SKIA/src/gpu/ganesh/ops/SmallPathShapeData.cpp:21-59` | distance field: shape + size bucket; bitmap: exact 2×2 + sub-pixel | atlas plot eviction | distance-field entries survive transforms |
| Ganesh MSAA path atlas | `SKIA/src/gpu/ganesh/ops/AtlasPathRenderer.cpp:245-287, 470-472` | matrix + path | **reset each flush** | every frame; only shares within a frame |
| Graphite clip masks | `SKIA/src/gpu/graphite/ClipAtlasManager.cpp:100-155` | path key, else clip save-record ID | plot eviction; ProxyCache | see skia-layers |
| Graphite Recording | `SKIA/include/gpu/graphite/GraphiteTypes.h:136-144, 159-164` | client-held | client | replays with an integer translation and a clip; no other parameter may change |
| Paint programs, CPU | `SKIA/src/core/SkRasterPipelineBlitter.cpp:298-306` | none | | every draw |
| Graphite raster images | `SKIA/include/gpu/graphite/ImageProvider.h:17-40`; default returns null (`SKIA/src/gpu/graphite/Recorder.cpp:86-99`) | client-defined | client | retention pushed to client |

Restricted/removed caches: Ganesh mask caching limited to axis-aligned
matrices (`GrBlurUtils.cpp:1176-1179`); Graphite does not cache picture
tiles (`KeyHelpers.cpp:2426-2428`); Graphite replaced per-parameter
rrect-blur textures with one parameter-free LUT (legacy behind
`SK_SUPPORT_LEGACY_GRAPHITE_RRECT_BLUR`, `Device.cpp:2702-2716`).

### What animates free, per effect (from the keys above)

| Effect | Free to animate (uniforms or transform) | Causes work |
|---|---|---|
| Solid colour, matrix CF, runtime-effect uniforms | all values | new SkSL; alpha crossing 1 with a shader |
| Gradient | geometry, colours and positions while the stop count stays in its class (≤4, ≤8, more) | stop-count class; interpolation space is itself a uniform (`KeyHelpers.cpp:224-226`), but can change the class of the colour-space step composed after it (`:2530-2572`); > 8 stops re-uploads |
| Image | matrix; tile mode when a uniform | new pixels; adding cubic or a different colour-space class |
| Picture shader | translate, rotate (raster, Ganesh) | scale; on Graphite, always re-rendered |
| Blur mask filter | rrect on Graphite: everything. Ganesh analytic: translation, size where not keyed | Ganesh: sigma, radii. General path on Graphite: re-blurred every draw |
| Path effect (dash phase, trim, corner) | paint only | any parameter: CPU geometry again. Even *unanimated*, a Graphite path-effect result is volatile and is redone every draw |
| Stroke width | tessellated: all, incl. width | coverage-atlas paths: new mask per width, scale or rotation |
| Blend mode | coefficient modes among themselves when shader-blended (one snippet) | fixed-function modes: mode is in the pipeline |

### Pipeline-compile jank: Ganesh's answers

- Runtime cache of 256 programs (`GrContextOptions.h:186`); a miss
  compiles inline in the flush.
- `PersistentCache`: a client-implemented key/value store. What is
  stored depends on the strategy (SkSL, backend source, backend binary;
  default binary, `GrContextOptions.h:38-42, 161-168`) and backend:
  - GL: program binary if the driver supports it, else GLSL
    (`SKIA/src/gpu/ganesh/gl/builders/GrGLProgramBuilder.cpp:173-222`).
    A hit still rebuilds the SkSL (`:77-84`); a rejected binary falls
    back to compiling from source (`:278-309`).
  - Vulkan: shaders per program plus the whole VkPipelineCache under one
    key, stored when the client asks, size-capped, and rejected if
    vendor, device or UUID differ
    (`SKIA/src/gpu/ganesh/vk/GrVkResourceProvider.cpp:52-99, 559-591`).
  - Metal: **MSL or SkSL text only**, never binaries
    (`SKIA/src/gpu/ganesh/mtl/GrMtlPipelineStateBuilder.mm:65-84,
    559-604`); so on Apple a warm cache saves SkSL→MSL but not Apple's
    MSL compile or pipeline creation (the system may keep its own
    shader cache: (memory)). No MTLBinaryArchive use in Skia.
- `precompileShader(key, data)`: ship SkSL blobs recorded from a training
  run and compile them at startup. Guaranteed only for a context created
  the same way; "different device or driver" undefined
  (`SKIA/include/gpu/ganesh/GrDirectContext.h:925-942`). On Metal it
  makes the libraries ahead, and the pipeline state at first use
  (`SKIA/src/gpu/ganesh/mtl/GrMtlResourceProvider.mm:259-280`). This is a
  recording of observed draws, not a description of possible ones.
- `fReducedShaderVariations`: fewer special-case shaders, at a stated
  steady-state cost (`GrContextOptions.h`, field comment); it turns off
  the circle, rect-stroke and similar special ops
  (`SKIA/src/gpu/ganesh/SurfaceDrawContext.cpp:604, 750, 1391, 1786`).

### Pipeline-compile jank: Graphite's answers

- Fewer pipelines by construction: a small fixed set of renderers
  (`SKIA/src/gpu/graphite/RendererProvider.h:77-84`), key = render step,
  paint ID, render pass, write swizzle
  (`SKIA/src/gpu/graphite/mtl/MtlCaps.mm:363-382`), clip mostly out of the
  key, colour-space steps generalized to 10 semi-specializations for
  simple paints (`SKIA/src/gpu/graphite/KeyHelpers.cpp:1249-1271`).
- **Precompile** (`SKIA/include/gpu/graphite/precompile/`): `PaintOptions`
  mirrors SkPaint, each slot holding a *set* of options; `Precompile()`
  compiles the cross product, for given draw types (shape classes) and
  render-pass properties (depth/stencil, colour type, colour space, MSAA)
  (`PaintOptions.h:38-49`; `Precompile.h:26-55`;
  `SKIA/include/gpu/graphite/GraphiteTypes.h:282-348`). The API is a
  precise list of what is *structure* and what is *data*:
  - elided as data: colours, matrices, arithmetic k1..k4, blur sigma and
    style, noise parameters, runtime-effect uniforms
    (`PrecompileShader.h:97-109, 190-193`; `PrecompileBlender.h:42-45`;
    `PrecompileMaskFilter.h:39-42`; `PrecompileRuntimeEffect.h:26-41`);
  - kept as structure: paint opaque or not (`PaintOptions.h:138-141`),
    gradient stop class and interpolation (`PrecompileShader.h:195-218`),
    cubic, alpha-only, colour info and tile modes for shader-sampled
    images (`:111-147`), perspective local matrix (`:232`), image-filter
    DAG shape (no options allowed inside a DAG,
    `PrecompileImageFilter.h:73-74`), dither, analytic clip.
  - Gaps: only the blur mask filter has a precompile form
    (`PrecompileMaskFilter.h:37-44`); the picture-shader form does not
    cover the picture's own paints (`PrecompileShader.h:220-225`).
- Alternatively **replay serialized keys**: a callback reports every
  pipeline added or found, with label, hash, whether it came from
  precompile, and a serialized key; `PrecompileContext::precompile(key)`
  rebuilds it (`SKIA/include/gpu/graphite/ContextOptions.h:159-188`;
  `SKIA/src/gpu/graphite/PrecompileContext.cpp:60-92`). Versioned, so a
  Skia update can invalidate it
  (`SKIA/src/gpu/graphite/SerializationUtils.cpp:24-57`). Not
  serializable if it holds an *unregistered* runtime effect: a client's
  effects must be registered at context creation, in a fixed order
  (`SKIA/src/gpu/graphite/PaintParamsKey.cpp:519-531, 575-590`;
  `ContextOptions.h:199-212`).
- Threading: with a client executor, ordinary compiles go to a
  high-priority list and precompiles to a low one; a needed precompile is
  promoted (`SKIA/src/gpu/graphite/PipelineManager.cpp:20-27, 82-128`).
  Compiles start when the recording is snapped and are only waited on at
  insertRecording (`SKIA/src/gpu/graphite/draw/DrawPass.cpp:45-56,
  95-104`; `PipelineManager.cpp:229-245`); the waiting thread compiles an
  unstarted task itself (`:349-357`). With no executor they are
  inline (`:220-226`). **A missing pipeline blocks; no fallback shader is
  drawn and no draw is skipped for it** (only a *failed* compile drops
  the pass).
- `PersistentPipelineStorage` (new in M143, stated then to matter only
  for native Vulkan, `SKIA/RELEASE_NOTES.md:330-341`): a disk blob, still
  implemented by the Vulkan backend alone; the base method is empty and
  neither Metal nor Dawn overrides it
  (`SKIA/src/gpu/graphite/SharedContext.h:96`;
  `SKIA/src/gpu/graphite/vk/VulkanSharedContext.cpp:135-239`). The native
  Metal backend compiles MSL text at run time each launch
  (`SKIA/src/gpu/graphite/mtl/MtlGraphicsPipeline.mm:267-291, 427-430`;
  `SKIA/src/gpu/graphite/mtl/MtlGraphiteUtils.mm:83`).
- In practice:
  - Chrome: 38 hand-written precompile cases, kept in step with a Skia
    test (chromium `gpu/command_buffer/service/graphite_precompile.cc`
    at ee57f575, https://chromium.googlesource.com/chromium/src/+/ee57f57504a32463eca94fac09fc4788dacb7bd2/gpu/command_buffer/service/graphite_precompile.cc,
    copyright 2025). The Skia test tracks some 250 pipelines observed in
    Chrome and asks only that more than 40% of what each case generates
    is used, so over-generation up to 60% is accepted
    (`SKIA/tests/graphite/precompile/ChromePrecompileTest.cpp:202,
    1022-1038`).
  - Android: over 300 pipelines gathered from main user journeys, many
    of them runtime effects for HDR tone mapping and blur
    (`SKIA/tests/graphite/precompile/AndroidPrecompileTest.cpp:37-75`).
  - The Chromium team (2025-07-08) blames Ganesh's many specialized
    pipelines for jank as effects and animations meet new ones, and says
    consolidation lets Chrome compile at startup; ~15% on MotionMark 1.3
    (M3 MacBook Pro); no pipeline counts or compile times given
    (https://blog.google/chromium/introducing-skia-graphite-chromes/).
- Consequence for retention: the pipeline cache is the one cache whose
  key is the *shape of the paint graph*. An API with open-ended graphs
  and client SkSL cannot be precompiled from a list; Skia needs the
  client to declare its effects and combinations in advance.

## Looked for and not found

- A Graphite path from "pipeline not ready" to a generic fallback
  pipeline: none in `PipelineManager` or `DrawPass`.
- Published compile-time or hit-rate numbers for Graphite precompile or
  for Ganesh's persistent cache: none found (web search, 2026-12-22).
- MTLBinaryArchive in either Metal backend: none.

- Runtime path effect or mask filter: none.
- Path effect overriding `onNeedsCTM`: none.
- Matrix∘matrix folding in colour-filter compose: none.
- Graphite cache for blurred arbitrary-path masks: none in paint path.
- Usage frequency in real UIs: nothing in source.
- Release note for gating Emboss: not found. Shallow clone: no history.

## Contradictions between sources

- Shader/Table mask filters "to be removed in an upcoming release"
  (M127, `SKIA/RELEASE_NOTES.md:711`) but present at M161.
- Same picture-shader API: cached on raster/Ganesh, re-rendered per use
  on Graphite.
- Corrected here: these notes first had paint alpha *after* the colour
  filter; the code in all three backends applies it before (§0).
- Resolved: Graphite's comment that stroke tessellation works with any
  paint "unlike in Ganesh" (`Device.cpp:2414`). Ganesh does accept any
  paint, but pays a stencil pass for dst-dependent ones (§5).
- `GrContextOptions.h` says binaries are cached by default; the Metal
  backend only ever stores text, and the class comment names GL program
  binaries only, though Vulkan stores data too.

## Leads for other areas

- skia-layers: MFs as alpha layers + image filters
  (`SkCanvasPriv.cpp:184-280`); shadow utils = tessellated geometry +
  Gaussian CF (`SKIA/src/utils/SkShadowUtils.cpp:483`).
- vello: Graphite compute path atlas (`kComputeAnalyticAA`,
  `Device.cpp:2355-2365`) and CPU sparse strips (`SK_ENABLE_SPARSE_STRIPS`,
  `Device.cpp:2385-2394`); confirm Vello lineage.
- Synthesis (2.5D lighting): Emboss MF; Lighting/Normal known effects.
- Synthesis (M1): with FB fetch, only non-rrect mask blurs and picture
  shaders force offscreen work at the paint level.

## Not established

- Real compile times, pipeline counts per frame, or cache hit rates, on
  any backend (nothing published found; nothing run here).
- When Chrome runs its precompile and on which thread, and whether Dawn's
  own blob cache fills the gap left by `PersistentPipelineStorage` on
  Metal (chrome area).
- How often UIs use each paint effect: only indirect evidence, the Chrome
  and Android pipeline lists above. Those lists could be tallied by
  effect; that was not done.
- History of caches added and removed: the clone is shallow; only the
  restrictions visible in comments are recorded.
