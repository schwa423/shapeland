# impeller-design: gatherer notes

Area: Impeller's architecture, its effect coverage against Skia, what it
traded away, and what it retains from frame to frame. Gathered 2026-12-22.

Abbreviations:
- `IMP` = `FLUTTER/engine/src/flutter/impeller`
- `DL` = `FLUTTER/engine/src/flutter/display_list`
- `UI` = `FLUTTER/engine/src/flutter/lib/ui`
- `FDOCS` = `FLUTTER/docs/engine/impeller`

The checkout is a shallow clone of 2026-12-22 with no git history. Line
numbers refer to that tree.

## 1. Architecture

### From display list to GPU

| Fact | Source |
|---|---|
| Flutter records a `DisplayList`, its renderer-neutral IR. Impeller reads it through a `DlOpReceiver` dispatcher (`DlDispatcherBase` / `CanvasDlDispatcher`). The Skia backend has its own dispatcher. | FDOCS/docs/faq.md:91-95; IMP/display_list/dl_dispatcher.cc |
| Each frame makes two passes over the display list. First, `FirstPassDispatcher` registers every text frame with the `LazyGlyphAtlas`, so the atlas is built before drawing. It also counts backdrop filters by `backdrop_id`. Second, `CanvasDlDispatcher` drives `Canvas`. | dl_dispatcher.cc:1000-1210 |
| `Canvas` is immediate-mode. Each draw becomes an `Entity`: transform, blend mode, clip depth and `Contents`. The entity is encoded into the current render pass at once. There is no retained entity tree. | IMP/display_list/canvas.cc:2480-2576 |
| (memory) This immediate-mode `Canvas` replaced a retained per-frame `EntityPass` tree around 2024. Evidence in the tree: `DrawOrderResolver`, which sorts opaque draws front-to-back, is still present but only its unittest calls it. The README still describes a "pass-rewriting framework". | IMP/entity/draw_order_resolver.h; IMP/README.md:78-83 |
| `Contents` subclasses are the per-draw shader programs. They cover: solid colour, tiled texture, the four gradient types, runtime effect, text, atlas, vertices, circle, rrect and rsuperellipse blur, shadow vertices, UberSDF, framebuffer blend and clip. Image filters are `FilterContents` subclasses. | `ls` IMP/entity/contents, IMP/entity/contents/filters |
| A `Geometry` returns a vertex buffer and a mode: kNormal, kNonZero, kEvenOdd or kPreventOverdraw. The mode decides between a direct draw and stencil-then-cover. | IMP/entity/geometry/geometry.h:22-41; IMP/entity/contents/color_source_contents.h:116-195 |
| An opaque `kSrcOver` draw is downgraded to `kSrc`. A full-target solid draw at the start of a pass is folded into the clear colour. | canvas.cc:2489-2515 |
| Anti-aliasing is 4x MSAA on offscreen passes wherever offscreen MSAA is supported. Metal always enables it. | IMP/entity/contents/content_context.cc:539-541; IMP/renderer/backend/metal/context_mtl.mm:97 |
| An experimental SDF mode exists: `--impeller-use-sdfs` (`Flags::use_sdfs`, default false). See the details below. | IMP/base/flags.h:11; shell/common/switch_defs.h:295-297; canvas.cc:1079-1105, 2339-2389, 2822-2868, 284-363 |

Details of the experimental SDF mode:
- It draws analytically: rects, rrects with circular corners, ovals, circles, rsuperellipses and lines.
- A solid colour, or a linear or radial gradient, renders directly.
- Any other colour source is drawn as a white SDF mask, composited with `kSrcIn`.
- It falls back to the normal path for: mask blur, perspective, and the blend modes Clear, Src, SrcIn, DstIn, SrcOut, DstATop, Plus and Modulate.

### How paths become triangles

| Fact | Source |
|---|---|
| Every fill path, convex or not, is flattened on the CPU at each draw into a triangle fan or strip per contour. The flattening tolerance scales with the transform's largest basis length. | IMP/entity/geometry/fill_path_geometry.cc:20-58 |
| Convex paths draw directly. Non-convex paths use stencil-then-cover: the fan is drawn into the stencil with the fill rule, then the bounding rect is drawn with a stencil test. | fill_path_geometry.cc:60-76; color_source_contents.h:122-195 |
| The FAQ credits stencil-then-cover to Skia. | faq.md:248-250 |
| A libtess-based tessellator remains, but only for the standalone C API and benchmarks. | tessellator/c/tessellator.cc; geometry/geometry_benchmarks.cc |
| Strokes are expanded on the CPU into triangle strips. The kPreventOverdraw mode uses the stencil so overlapping parts are not blended twice. Special geometry exists for lines, arcs, circles, ellipses, rects, rrects, rsuperellipses, DRRect and points. | IMP/entity/geometry/*.cc |
| The only tessellation state kept between frames is a cache of trig tables. | IMP/tessellator/tessellator.h:419-425 |
| The hardware layer supports compute passes (`ComputePass`), but rendering never uses them: there are no `.comp` files under entity/shaders. (memory) An earlier compute-based stroke experiment was removed around 2023; not verified. | IMP/renderer/compute_pass.cc |
| Text larger than 250 device px is drawn as a path. | canvas.cc:2283-2301 |

### Clips

| Fact | Source |
|---|---|
| Clips are written into the depth buffer. A clip writes a depth that marks where the content it governs ends. Later draws fail the `kGreaterEqual` depth test where they are clipped. A restore needs no draw. | IMP/entity/contents/clip_contents.cc:20-25, 70-164; canvas.cc:1415-1495, 2221-2239 |
| A non-rect clip is drawn with stencil-then-cover, then a quad writes depth. A difference clip of simple geometry writes depth directly. | clip_contents.cc:91-164 |
| An axis-aligned rect intersect clip becomes a scissor only, with no depth draw. This applies when it is not anti-aliased, or lies within 0.124 px of whole pixels; the code comment justifies this with "since we use 4x MSAA". | IMP/entity/entity_pass_clip_stack.cc:154-185 |
| Clip anti-aliasing therefore comes from MSAA. There is no analytic soft clip. | inferred from the rows above |
| Each saveLayer starts its own clip stack, bounded by the layer's coverage. When a backdrop read ends a pass, the clips are replayed into the new pass. | canvas.cc:2077-2082, 2697-2713 |

### Layers (`saveLayer`)

| Fact | Source |
|---|---|
| A saveLayer allocates an offscreen target from the `RenderTargetCache`. Its size is the layer bounds ∩ the clip ∩ the parent target, expanded by the area the image filter reads from. The size is clamped to the largest attachment the GPU allows. | canvas.cc:1850-1934; IMP/entity/save_layer_utils.cc |
| Opacity peephole: when the children can absorb the layer's alpha, the layer becomes a plain save and the alpha is multiplied into each child. | canvas.cc:1868-1874, 2056-2059, 2488 |
| Two cases grow the layer to the clip size: a destructive blend mode, or a colour filter that changes transparent black. | canvas.cc:1880-1890 |
| On restore, the layer texture is drawn into the parent as one entity. The paint's opacity, colour filter and image filter are applied there. The position is snapped to whole pixels. | canvas.cc:2125-2219 |
| A layer that ends up empty is skipped. | canvas.cc:1858-1925 |

### Filters

| Fact | Source |
|---|---|
| The display list has 8 image-filter types: Blur, Dilate, Erode, Matrix, RuntimeEffect, ColorFilter, Compose and LocalMatrix. All 8 map to Impeller. | DL/effects/dl_image_filter.h:26-35; IMP/display_list/image_filter.cc:20-152 |
| Filters form a tree of `FilterContents`. Each node renders its input to an offscreen texture (a "snapshot"), then runs its passes. | filter_contents.h:41-190 |
| Bounds are computed in both directions. Forward gives the output coverage. Inverse (`GetFilterSourceCoverage`) gives the area the filter reads, used to size layers. | filter_contents.h:147-182 |
| Colour filter types: Blend, Matrix, and sRGB↔linear. There is no table/LUT type. | DL/effects/dl_color_filter.h:19-24 |
| Colour filters are applied as cheaply as possible, in this order: (1) on the CPU, folded into the colour or gradient stops; (2) folded into the image shader; (3) as a GPU `ColorFilterContents`, which costs an offscreen pass. | canvas.cc:615-692, 2413-2464 |
| `invertColors` is implemented as a colour matrix. | IMP/display_list/color_filter.cc:15-21 |
| The only mask filter is blur, in four styles: Normal, Solid, Outer and Inner. | DL/effects/dl_mask_filter.h:22-29 |
| Gaussian blur takes three passes: downsample (by 1 to 1/16, constants taken from Skia's GrBlurUtils), then a Y pass, then an X pass. The kernel uses bilinear taps, at most 50. Sigma is clamped at 500 and adjusted by a curve fitted to Skia's output. | IMP/entity/contents/filters/gaussian_blur_filter_contents.h:57-93; .cc:28, 751-780, 1005-1030; IMP/entity/shaders/filters/gaussian.frag |
| Bounded blur (`ImageFilter.blur(bounds:)`, an iOS frosted-glass mode) treats samples outside the bounds as transparent, then renormalizes. The Skia backend ignores the bounds. | gaussian_blur_filter_contents.h:75-93; UI/painting.dart:4347-4360; DL/skia/dl_sk_conversions.cc:195-201 |
| Dilate and erode run as two one-directional passes. | filter_contents.h:53-62 |
| Other filters: matrix, local matrix, YUV→RGB, sRGB↔linear, runtime effect. | `ls` filters |

Mask blur has three routes (canvas.cc:723-934; IMP/entity/shaders/rrect_blur.frag header; IMP/entity/geometry/shadow_path_geometry.h:14-100; IMP/display_list/paint.cc:395-440):
1. A solid-colour rect, uniform rrect, circle or uniform rsuperellipse uses an analytic shader, with no offscreen pass. The shader is based on Raph Levien's "Blurred rounded rectangles" post. Outer and Inner styles add a clip; Solid style adds a second draw.
2. Any other solid filled path uses a mesh built on the CPU. Each vertex carries a gaussian weight. The sigma is scaled by an empirical 2.8.
3. Anything else takes the general route: render a mask, blur it, then composite.

### Backdrop filters

| Fact | Source |
|---|---|
| A backdrop filter ends the current pass (`FlipBackdrop`). It then starts a new pass, redraws the backdrop into it ("MSAA backdrop"), and replays the clips. With framebuffer fetch, the last backdrop filter can draw straight onscreen. | canvas.cc:1938-1990, 2589-2716 |
| If the root pass needs to read back, the whole frame is drawn offscreen and then blitted to the screen. | canvas.cc:1759-1783, 2794-2806 |
| Filters that share a `backdropId` share one captured backdrop. If their filters are equal, the filtered result is computed once over the union of their areas. This lasts for one frame only. | UI/compositing.dart:421-445; canvas.cc:1944-2041 |

### Blend modes

| Fact | Source |
|---|---|
| Impeller has the same blend modes as Skia. 14 "pipeline blends" use fixed-function blending and are essentially free. 15 "advanced blends" use a shader that reads the destination; they always composite source-over. | FDOCS/docs/blending.md |
| With framebuffer fetch (Metal on A8 and later, most Vulkan), the destination is read inside the pass, though the source still goes through a snapshot. Without it (GLES, the iOS simulator, Adreno 630 and below, PowerVR), every advanced-blend draw ends the pass, then copies the result back. | blending.md:79-99; canvas.cc:2527-2564, 2175-2207 |

### Gradients

| Fact | Source |
|---|---|
| Linear, radial, two-point conical and sweep gradients are supported. Each has three versions chosen by device: stops in an SSBO, stops in uniforms (up to 256), or a lookup texture. All are dithered. | IMP/entity/shaders/gradients/*; gradient_generator.h:47 |
| A fast path for axis-aligned linear gradients on rects uses only vertex colours. Its TODO says the path is "overly restrictive" (#148651). | IMP/entity/contents/linear_gradient_contents.cc:103-214 |

### Text and glyph atlas

| Fact | Source |
|---|---|
| Impeller does no text shaping. SkParagraph shapes the text, and Skia rasterizes each glyph on the CPU. | faq.md:58-64; IMP/typographer/backends/skia/typographer_context_skia.cc:321-330, 393-405 |
| There are two atlases: A8 for normal glyphs and colour for emoji. The atlas is 4096 px wide and grows in height. At maximum size it is rebuilt with only the current frame's glyphs. | typographer_context_skia.cc:210-260, 520-760 |
| A glyph's key is: font, scale (in steps of 1/200, at most 48x), quarter-pixel subpixel position, plus tone, colour or stroke. | IMP/typographer/text_frame.cc:48-80; font_glyph_pair.h:20-110 |
| Text with a shader, or stroked wider than 4 px, is converted to a path. Path text gets no hinting. | engine/src/flutter/txt/src/skia/paragraph_skia.cc:176-195 |
| A blur on text blurs the colour too. A TODO calls this "a hack" (#133297). | canvas.cc:2244-2281 |

### Runtime effects and pipelines

| Fact | Source |
|---|---|
| A `FragmentProgram` is GLSL compiled by `impellerc` when the app is built. At runtime its pipeline is created asynchronously on first use, then cached. | runtime_effect_contents.cc:157, 213-260, 358-370 |
| `ImageFilter.shader` works only on Impeller; the Skia backend marks it UNSUPPORTED. Under GLES, shaders must flip y themselves. | UI/painting.dart:4407-4494; dl_sk_conversions.cc:247-249 |
| Built-in shaders are GLSL 4.60. At engine build time they are compiled through SPIR-V to MSL, Vulkan SPIR-V or GLSL ES. No shader is compiled at runtime. | IMP/README.md:16-30, 120-167; faq.md:254-258 |
| The FAQ says "< 50" shaders. This tree has 47 .frag and 17 .vert files. | count via `find` |
| A pipeline variant (one combination of blend, stencil, sample count, etc.) is built when first requested, synchronously. Only one default variant per pipeline is built ahead of time. `--impeller-lazy-shader-mode` defers even the defaults. | content_context.cc:93-130, 180-215, 530-710; switch_defs.h:291-294 |
| On Vulkan, the pipeline cache is saved to disk. | pipeline_cache_vk.h:35-41 |
| Backends: Metal, Vulkan 1.1 and GLES. There is no software backend and no WebGPU backend. | faq.md:280-282, 312-353 |

## 2. Traded away and gained (paraphrased from the authors)

- **Motivation:** shader-compilation jank, which Skia could not fix after years of work. Shader warm-up, and later capture-and-bundle, were both abandoned. (faq.md:138-223)
- **Tagline:** "Impeller is ahead-of-time (AOT) mode for rendering." (faq.md:136)
- **Gained** (README:16-30; faq.md:254-278, 349):
  - a bounded set of shaders, all compiled before the app runs;
  - about 100 KB of binary (removing Skia's GPU code cut the engine by 17%);
  - caching that the engine controls explicitly;
  - use of framebuffer fetch and fixed-rate compression.
- **Traded away:**
  - every effect must fit the fixed shader set (faq.md:260-262);
  - no software backend and no web backend;
  - shaping and image codecs stay in Skia.
- **On Graphite:** it keeps Skia's general API, which "make[s] offline shader compilation impossible". As of May 2025 Flutter had no plans to use it. (faq.md:294-310)
- **Performance claim (undated):** faster on worst frame and on average. (faq.md:239-240)
- **Default status** (IMP/README.md:178-200):
  - iOS: default since 3.10, the only choice since 3.29;
  - Android: default since 3.27;
  - desktop: default since 3.47;
  - web: not available.

## 3. Effect coverage against Skia

"Design" means the gap follows from Impeller's design. "Unprioritized" means a TODO or issue exists.

| dart:ui effect | Impeller support | Cause / note | Source |
|---|---|---|---|
| Gradients, image shader, FragmentShader | Full | | see above |
| `ImageFilter.shader`, `blur(bounds:)`, rsuperellipse | Full; **Impeller only** | The Skia backend lacks these, a reversal | dl_sk_conversions.cc:195-201, 247; DL/skia/dl_sk_canvas.cc:162-165, 247-249 |
| Blur, dilate, erode, matrix and compose filters; all colour filters | Full | | image_filter.cc; color_filter.cc |
| `MaskFilter.blur` | Full, approximated | Text blur hack (#133297) | canvas.cc:723-934, 2256 |
| All 29 BlendModes | Full | Costs a pass break without framebuffer fetch | blending.md |
| saveLayer, opacity, BackdropFilter | Full, plus backdropId | | canvas.cc |
| `Canvas.drawShadow` | **Partial** | Only the spot-colour math is ported: one blurred path, offset by the elevation. There is no Skia ambient+spot pair, and `transparentOccluder` is unused. Probably design; no issue found. | IMP/display_list/dl_dispatcher.cc:845-905 |
| `FilterQuality.high` (cubic sampling) | **Partial** | Treated as mipmapped bilinear. No issue found; cause not established. | IMP/display_list/skia_conversions.cc:38-43 |
| Path effects such as dashing | Not supported (design: "does not (and will not)") | Text decorations use `DrawDashedLine`; dart:ui never exposed path effects (#126673, 2023) | paragraph_skia.cc:47-53; github.com/flutter/flutter/issues/126673 |
| Perspective | Mostly | Culling is off under perspective (TODO 131445) | dl_dispatcher.cc:823 |

The display list itself cannot express much of Skia's wider effect list (memory; to be confirmed by the skia gatherers):
- image filters: drop shadow, displacement, lighting, merge, tile, arithmetic, magnifier, convolution;
- colour filters: table/LUT, luma;
- path effects;
- Perlin noise and picture shaders.

These are missing from Flutter on both engines. DL types: DL/effects/*.h, as above.

## Retention

| Kept across frames | Key | Evicted by | Source |
|---|---|---|---|
| Pipelines and their variants | pipeline type × options | never (runtime effects: on hot reload); Vulkan also keeps a disk cache | content_context.cc; runtime_effect_contents.cc:169-176 |
| Glyph atlas | font × scale × subpixel position × properties | rebuilt with this frame's glyphs when full | typographer_context_skia.cc |
| Render targets | texture descriptor | unused for N frames; the textures are reused for allocation only, never for their **contents** | render_target_cache.h:16-18 |
| `TextShadowCache` (blurred text) | text fingerprint × scale × sigma (in steps of 1/10) × colour | unused for N frames, or LRU beyond an 8 MB budget | text_shadow_cache.h:20-69, 131-147 |
| Decoded images | DlImage pointer | cache in `ContentContext` | dl_image_impeller.cc:54-63 |
| Trig tables | division count | never | tessellator.h:419-425 |

Not kept across frames: tessellations, shadow meshes, filter results, layer contents, and backdrop snapshots (these last only one frame; canvas.cc:2799).

Removed relative to Flutter on Skia: **the raster cache**. Every Impeller surface reports `EnableRasterCache()` as false, and "slimpeller" builds compile the cache out.
- Sources: shell/gpu/gpu_surface_metal_impeller.mm:372-374; shell/common/rasterizer.cc:834-841; common/config.gni:26-31.
- The stated reason was NOT found. (memory) Possibly that re-rendering was cheap enough and the cache's heuristics caused jank. Unverified.
- Partial repaint still exists on Metal. (gpu_surface_metal_impeller.mm:34-38, 121-165)

Behaviour under animation: changing a transform or opacity re-renders the subtree, because no layer is cached. Changing blur sigma re-runs every pass. Text-shadow cache keys include sigma and scale, so animating those misses the cache.

## Looked for and not found

- An Impeller design document. Only the FAQ and operational docs exist; a tech talk (youtube gKrYWC_SDxQ) was not watched.
- A stated reason for disabling the raster cache.
- An issue for cubic sampling, or for drawShadow fidelity.
- Any use of compute in rendering.
- Analytic AA outside the SDF flag.
- Any cross-frame filter or layer cache other than text shadows.
- Behaviour on GLES devices without MSAA (not checked).

## Contradictions between sources

- The FAQ calls Android opt-in "as of 3.22"; the README says it has been the default since 3.27. The FAQ is stale.
- The README describes a pass-rewriting framework; the current Canvas is immediate-mode.
- A WebFetch summary of docs.flutter.dev (page updated 2026-08-21, reflecting 3.50) said "iOS default since 3.27". The README matrix says 3.10. Trust the README.

## Leads for other areas

- **impeller-speed:**
  - FDOCS/docs/benchmarks.md (perf dashboards comparing Skia and Impeller);
  - the undated FAQ performance claim;
  - the cost of advanced blends without framebuffer fetch;
  - the cost of building pipeline variants lazily;
  - the MSAA cost;
  - the SDF flag (default off);
  - the effect of losing the raster cache.
- **flutter-framework:** raster cache off under Impeller; the `backdropId` / BackdropGroup API; partial repaint; shader text converted to paths.
- **skia-***: confirm Skia's full list of effects. Impeller copies Skia's GrBlurUtils constants and `SkShadowUtils::ComputeTonalColors`.
- **vello:** the analytic rrect blur comes from Raph Levien's 2020 post.

## Where I stopped

Covered:
- canvas.cc in full;
- dl_dispatcher.cc (shadow, mask filter, first pass);
- image_filter.cc, color_filter.cc;
- clip_contents.cc, entity_pass_clip_stack.cc;
- fill_path_geometry.cc;
- the header of gaussian_blur_filter_contents;
- content_context.cc (pipelines);
- the typographer atlas;
- text_shadow_cache.h, render_target_cache.h;
- paragraph_skia.cc;
- FAQ, README, blending.md;
- the dart:ui painting.dart filter section;
- issue #126673.

Planned next:
1. Find the reason the raster cache was disabled under Impeller: search the flutter/flutter issues for "raster cache" with "Impeller", and the engine PR that made `EnableRasterCache` return false.
2. Check whether there is an issue for cubic sampling (FilterQuality.high under Impeller).
3. Check drawShadow fidelity issues.
4. Read the docs.flutter.dev "anti-aliasing" page and the "Can I use Impeller" page.
5. Confirm the removal of the compute tessellator (2023 engine PRs).
6. Check GLES behaviour without MSAA (search `SupportsOffscreenMSAA` in the gles backend).
7. Skim the tech talk gKrYWC_SDxQ, or a transcript, for statements of trade-offs.
8. Read blend_filter_contents.cc and paint.cc CreateMaskBlur in full.

The `gh` CLI is not installed; use WebFetch or WebSearch instead.
