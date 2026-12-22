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

Continued by a second gatherer on 2026-12-22. GitHub pages were read
through a summarizing fetch tool, so quotations from them are as that
tool relayed them; check the wording before quoting them further. `ISSUE
#n` = github.com/flutter/flutter/issues/n; `PR #n` =
github.com/flutter/flutter/pull/n; `EPR #n` =
github.com/flutter-team-archive/engine/pull/n.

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
| An SDF mode exists: `--impeller-use-sdfs`. The struct default is false, but every desktop embedder turns it on (macOS, Windows, Linux). iOS (`FLTEnableSDFs`) and Android (`EnableSDFs`) are opt-in. It adds to 4x MSAA rather than replacing it. See the details below. | IMP/base/flags.h:11; shell/platform/darwin/macos/framework/Source/FlutterDartProject.mm:102-104; shell/platform/windows/flutter_windows_engine.cc:316-323; shell/platform/linux/fl_engine.cc:849-850; shell/platform/darwin/ios/framework/Source/FlutterDartProject.mm:190-191; canvas.cc:1079-1105, 2339-2389, 2822-2868, 284-363 |
| Why the defaults differ: SDFs load the GPU more, and Flutter supports old phones; desktop pixels are larger, so aliasing shows more. | docs.flutter.dev/perf/antialiasing (updated 2026-08-21) |

Details of the SDF mode:
- It draws analytically: rects, rrects with circular corners, ovals, circles, rsuperellipses and lines.
- A solid colour, or a linear or radial gradient, renders directly.
- Any other colour source is drawn as a white SDF mask, composited with `kSrcIn`.
- It falls back to the normal path for: paints with anti-aliasing off, mask blur, perspective, and the blend modes Clear, Src, SrcIn, DstIn, SrcOut, DstATop, Plus and Modulate.

### How paths become triangles

| Fact | Source |
|---|---|
| Every fill path, convex or not, is flattened on the CPU at each draw into a triangle fan or strip per contour. The flattening tolerance scales with the transform's largest basis length. | IMP/entity/geometry/fill_path_geometry.cc:20-58 |
| Convex paths draw directly. Non-convex paths use stencil-then-cover: the fan is drawn into the stencil with the fill rule, then the bounding rect is drawn with a stencil test. | fill_path_geometry.cc:60-76; color_source_contents.h:122-195 |
| The FAQ credits stencil-then-cover to Skia. | faq.md:248-250 |
| A libtess-based tessellator remains, but only for the standalone C API and benchmarks. | tessellator/c/tessellator.cc; geometry/geometry_benchmarks.cc |
| Strokes are expanded on the CPU into triangle strips. The kPreventOverdraw mode uses the stencil so overlapping parts are not blended twice. Special geometry exists for lines, arcs, circles, ellipses, rects, rrects, rsuperellipses, DRRect and points. | IMP/entity/geometry/*.cc |
| The only tessellation state kept between frames is a cache of trig tables. | IMP/tessellator/tessellator.h:419-425 |
| The hardware layer supports compute passes (`ComputePass`), but rendering never uses them: there are no `.comp` files under entity/shaders. A compute tessellator existed and was removed; see below. | IMP/renderer/compute_pass.cc |
| Text larger than 250 device px is drawn as a path. | canvas.cc:2283-2301 |

History of the tessellation choice:

| Date | Event | Source |
|---|---|---|
| 2023-02-28 | Compute shaders for cubic-to-quad, polyline and stroke expansion merged. The PR says they were used only in tests; caps, joins and multiple contours were still to come. | EPR #39543 |
| 2023-05-09 | libtess2 was chosen first because it was easy to start with and could render everything Flutter supports. The team was not committed to it. | ISSUE #123671, J. Williams |
| 2023-05-10 | Skia's scheme seemed to need analytic AA; the reply was that Impeller defers AA to the MSAA resolve, so AA did not block stencil-then-cover. The real obstacle was that clips used up the stencil bits. | ISSUE #123671, B. DeRosier |
| 2023-09-17 | libtess2 named as the bottleneck for complex animated geometry; it does not parallelize well. | ISSUE #123671, J. Williams |
| 2023-11 to 2024-03 | Clip replay landed, then clips moved to the depth buffer, which freed the stencil. Stencil-then-cover was enabled in March 2024 and shipped in 3.22. | ISSUES #123671, #134432, #143077 |
| 2024-04-02 | Effect on one Rive scene (iPhone 12 mini, raster time): 43.7 ms before, 10.6 ms after, Skia 5.1 ms. | ISSUE #134432, B. DeRosier |
| 2024-05-06 | **The compute tessellator was removed.** It worked, but there were no near-term plans to use it, and it "can easily run out of memory": its allocation would need a full rework. The commit does not mention speed. | EPR #52584; flutter.googlesource.com/mirrors/engine/+/4cb9e02c06ce02209ed49026091eb4efac17004a |

So the stated reasons are unbounded output memory and no plan to use it.
That stencil-then-cover, landed two months before, had removed the need is
inference from the dates.

### Clips

| Fact | Source |
|---|---|
| Clips are written into the depth buffer. A clip writes a depth that marks where the content it governs ends. Later draws fail the `kGreaterEqual` depth test where they are clipped. A restore needs no draw. | IMP/entity/contents/clip_contents.cc:20-25, 70-164; canvas.cc:1415-1495, 2221-2239 |
| A non-rect clip is drawn with stencil-then-cover, then a quad writes depth. A difference clip of simple geometry writes depth directly. | clip_contents.cc:91-164 |
| An axis-aligned rect intersect clip becomes a scissor only, with no depth draw. This applies when it is not anti-aliased, or lies within 0.124 px of whole pixels; the code comment justifies this with "since we use 4x MSAA". | IMP/entity/entity_pass_clip_stack.cc:154-185 |
| Clip anti-aliasing therefore comes from MSAA. There is no analytic soft clip. | inferred from the rows above |
| Each saveLayer starts its own clip stack, bounded by the layer's coverage. When a backdrop read ends a pass, the clips are replayed into the new pass. | canvas.cc:2077-2082, 2697-2713 |

### GLES, and devices without MSAA

| Fact | Source |
|---|---|
| On Android, Impeller tries Vulkan first and falls back to its own GLES backend. | shell/platform/android/android_context_dynamic_impeller.cc:60-150 |
| Skia is used on Android only below API 29, on Vivante GPUs, or when Impeller is turned off. **MSAA support is not part of this choice.** "Slimpeller" builds have no Skia path. | shell/platform/android/flutter_main.cc:34, 268-303 |
| Offscreen MSAA on GLES counts as supported in two cases, both needing at least 4 samples: (1) both `EXT_multisampled_render_to_texture` and `..._texture2`; (2) no such extension, but ES 3.0 or later. A device with the first extension and not the second gets none, even on ES 3. | IMP/renderer/backend/gles/capabilities_gles.cc:221-234 |
| Case 1 resolves implicitly, in tile memory on tile-based GPUs. Case 2 uses separate multisample storage and an explicit resolve. | IMP/renderer/render_target.cc:473-483; IMP/renderer/backend/gles/render_pass_gles.cc:804-830 |
| Case 2 merged 2025-03-10, titled for "desktop/web devices", so that CI goldens would be anti-aliased. Two months earlier its author noted that ARM and Qualcomm guides advise against this method on mobile. The capability test does not exclude mobile. | PR #163939; ISSUE #158360 (J. Williams, 2025-01-17); capabilities_gles.cc:230-234 |
| An outside report blames that explicit resolve for a severe slowdown on Adreno 506. No team member had confirmed it on that page. | ISSUE #187009 (comment 2026-11-29) |
| Without offscreen MSAA, `CreateRenderTarget` allocates a single-sample target and draws the same geometry with the same shaders. **There is no substitute for the lost AA**: path, clip and stroke edges are aliased. Glyphs from the atlas keep their AA. The SDF mode, where on, still smooths the basic shapes. (The last three sentences are read from the code, not observed.) | canvas.cc:192-250, 2822-2868 |
| Onscreen (Android): EGL asks for a 4-sample config on ES 3, then on ES 2, then a single-sample one, with a logged warning. The comment calls the last step a fallback for the emulator. | shell/platform/android/android_context_gl_impeller.cc:127-155 |
| Backdrop reads take another route: a single-sample target is never flipped. The pass is reloaded with `kLoad`, and the redraw of the backdrop is skipped. | IMP/entity/entity_pass_target.cc:20-32; canvas.cc:2660-2690 |
| That route was broken until 2026-09-26: the pass sampled its own target, so a `BackdropFilter` erased what lay beneath (ES 2.0 under ANGLE at D3D feature level 10_0). Skia drew the scene correctly there. | ISSUE #192918; PR #193306 |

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

The general route in full (paint.cc:388-443). A solid colour needs one
gaussian blur of the coloured shape, with colour filters done on the CPU.
Any other source needs a white mask of the shape, a blur of the mask, the
source drawn over the blurred bounds, any GPU colour filter, and a
`kSrcIn` blend. The colour source is therefore not blurred. Text is the
exception: see ISSUE #133297 in section 3.

Route 2 landed 2025-12-23 for convex paths, based on Skia's
`SkShadowTessellator` (PR #178370).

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

Blends inside a filter graph (`BlendFilterContents`) are separate from
blends against the canvas (blend_filter_contents.cc:682-935, 971-1016):
- One input plus a constant colour, with a pipeline mode, is a single draw with a dedicated Porter-Duff shader.
- Other pipeline modes draw both inputs into a subpass.
- Advanced modes draw the two inputs into a new subpass and use framebuffer fetch there if present. Otherwise a shader samples both as textures.
- Each input is first made into a texture. No fusing of adjacent colour stages into one shader was seen; the peepholes listed under Filters are the merging that was found.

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

## 1b. By platform: desktop against mobile, Metal, Vulkan, GLES

`VK` = IMP/renderer/backend/vulkan, `GL` = IMP/renderer/backend/gles,
`MTL` = IMP/renderer/backend/metal.

### What each backend gives the effects

| | Metal | Vulkan | GLES |
|---|---|---|---|
| Offscreen MSAA | always (MTL/context_mtl.mm:97) | always (VK/capabilities_vk.cc:732-734) | by capability (section 1, GLES) |
| How MSAA is resolved | the pass's resolve attachment | the pass's resolve attachment; no `VK_EXT_multisampled_render_to_single_sampled` anywhere in the backend | implicit with the `EXT` pair; otherwise an explicit resolve |
| Transient (on-tile) MSAA and depth | always reported available (context_mtl.mm:108) | only if the device has lazily allocated memory (VK/capabilities_vk.cc:618; allocator_vk.cc:25-40, 239, 286) | no such storage mode; implicit MSAA plays the part |
| Destination read for advanced blends | framebuffer fetch on Apple GPU family 2 and up, which includes A8; not the iOS simulator (context_mtl.mm:27-37) | input attachment with a subpass self-dependency; on unless the driver is listed as broken (VK/capabilities_vk.cc:752, 927; workarounds_vk.cc:14-26) | `EXT_shader_framebuffer_fetch` if present (GL/capabilities_gles.cc:209), else a pass break and copy |
| Read the resolve texture while the next pass resolves to it | yes (context_mtl.mm:107) | no, so a second texture is swapped in (VK/capabilities_vk.cc:769-771; IMP/entity/entity_pass_target.cc:34-66) | no; same swap |
| Fixed-rate compression of resolve targets | yes (MTL/allocator_mtl.mm:179) | with `VK_EXT_image_compression_control`, asking for 4 bits a channel (VK/capabilities_vk.cc:675-680, 860-906) | not seen |
| Partial repaint | yes | **no**: the surface never sets it (shell/gpu/gpu_surface_vulkan_impeller.cc:77, 132, 254) | **no** on Android (shell/platform/android/android_surface_gl_impeller.cc:252); Skia's GL surface asks EGL for it (android_surface_gl_skia.cc:138) |

### Mobile tile-based GPUs

| Fact | Backend, device | Source |
|---|---|---|
| Passes load nothing and store only the 1x resolve; depth and stencil are never stored. MSAA samples therefore need not leave the tile. | all, with MSAA | IMP/entity/inline_pass_context.cc:110-140; canvas.cc:192-250 |
| The price is paid at each interruption: a new pass cannot reload the samples, so it redraws the resolved backdrop as a full-target quad and replays the clips. The code calls this faster and much lighter than storing and loading MSAA. AA edges are flattened to one colour at that point. (last sentence: inference) | all, with MSAA | canvas.cc:2660-2715 |
| Counter-evidence from an outside contributor: with six backdrop blurs on an iPhone 13 Pro these redraws were about 80% of frame time; storing and reloading MSAA, with texture reuse, gave under 8 ms against about 12 ms. A team member could not reproduce the numbers. | Metal, 2023-07/08 | ISSUE #131567 |
| So one backdrop blur costs, beyond the pass it interrupts: three blur passes (single-sample, no depth or stencil; gaussian_blur_filter_contents.cc:464-467, 545-548, 615-621) and a restarted main pass with a full-target redraw. Whole-frame readback used to add a final blit; since 2024-10-22 the last backdrop filter lets the frame continue onscreen (about 2.8 ms to 2.1 ms, device not stated). That shortcut needs framebuffer fetch if advanced blends follow. (The pass count is read from the code.) | Metal devices, Vulkan, some GLES | canvas.cc:1938-1990, 2589-2716; EPR #55983 |
| Without lazily allocated memory, MSAA and depth attachments take real memory. The answer was to share one onscreen MSAA texture and one depth texture across all swapchain images; Vulkan then beat GLES on average frame time on a Samsung SM-A025V. | Vulkan, low-end mobile, 2024-03 | ISSUE #144617; VK/swapchain/swapchain_transients_vk.cc:18-33 |
| Three blurs on one screen took about 1.4 GB of graphics memory on a PowerVR BXM-8-256, against 76 MB with Skia and about 300 MB with Impeller GLES. The cause was not confirmed. That GPU family is now blocked from Vulkan. | Vulkan, 2026-08 | ISSUE #191457; VK/driver_info_vk.cc:436 |
| GLES uses more memory than Vulkan where both work: production medians rose from 10-16 MB to 78-132 MB on two Samsung models when a gate moved them to GLES. A team member said GLES will always use more, and that fixing this is not a goal. | Mali-G52, 2026-09 to 11 | ISSUE #193148 |

### Desktop-class GPUs

| Fact | Backend | Source |
|---|---|---|
| 4x MSAA is a real allocation here: a one-window app at 4K used about 434 MiB with it, 210 MiB with one sample, 206 MiB on Skia (RTX 4080 SUPER, Flutter 3.50.3). The report asks for a way to turn it off, noting that with SDFs only general paths still need MSAA. | GLES on Linux, 2026-12-20, open | ISSUE #199083 |
| Each backdrop read on Vulkan also allocates an unused MSAA colour and depth pair, about 158-237 MiB at 2880x1800. On Android tilers these are lazy, so the cost is minimal. Open; a team member agrees with the fix. | Vulkan, 2026-12-11 | ISSUE #198455; IMP/entity/entity_pass_target.cc:42-50 |
| SDF shapes are on by default as well as MSAA (section 1). | all three desktops | see section 1 |

### Destination reads on Vulkan

- The render pass always declares its colour attachment as an input attachment, with a by-region self-dependency. A pipeline barrier goes before every draw that reads it (VK/render_pass_builder_vk.cc:200-298; render_pass_vk.cc:652-655). Colour attachments therefore stay in the GENERAL layout for all passes, whether they blend or not. Whether that costs compression on some GPUs was not established.
- `VK_EXT_rasterization_order_attachment_access`, the coherent form, is not used.
- The target is multisampled, so the shader reads `subpassInputMS`. It runs once per pixel and averages the samples that the primitive covers. Metal and GLES get one value from the hardware's fetch. (IMP/entity/shaders/blending/framebuffer_blend.frag:21-45)
- Before that averaging, `difference` and `exclusion` left thin lines on Vulkan only (ISSUE #179547, 2025-12-07; closed by 2026-11).
- Where it is broken: Adreno 630 and below, and all PowerVR (VK/workarounds_vk.cc:14-26). Adreno through 650 is now refused Vulkan altogether, so in practice the pass-break path on Android Vulkan is left to PowerVR.
- The team tried disabling the fetch on such devices and gave up: the workarounds caused other failures, so Adreno 640 and 650 went to GLES (ISSUE #178498, C. Garde, 2025-11-17 and 19).

### Pipelines on Vulkan

- Shaders ship as SPIR-V, so nothing compiles from source on the device. The **driver** still compiles each pipeline to machine code there. "No runtime shader compilation" means none of Skia's kind.
- Default pipelines are requested asynchronously at startup. A missing variant is built on the raster thread, which waits (IMP/entity/contents/content_context.cc:129-220).
- Since 2024-04-28 variants are built on the calling thread, not handed to a worker, because the raster thread had to wait anyway and paid for scheduling too (EPR #52375).
- The pipeline cache goes to disk on a worker thread, checked every 50 frames and only if something was added (VK/pipeline_library_vk.cc:289-309).
- Not used: `VK_EXT_graphics_pipeline_library`, shader objects, dynamic rendering (no match in the backend).

### What falls back to GLES on Android, and why

| Condition | Reason given | Source |
|---|---|---|
| Emulator | known emulators avoided | shell/platform/android/android_context_dynamic_impeller.cc |
| Huawei devices; Maleoon GPUs | hardware-buffer imports unreliable; driver bugs (#156623) | same; VK/driver_info_vk.cc |
| MediaTek with vendor API level below 31 | crashes importing hardware buffers | same (constant at :89) |
| Listed SoCs: many Exynos, RK30 | graphical errors | same, :25-45 |
| Adreno 650 and below | would need workarounds, such as no framebuffer fetch | VK/driver_info_vk.cc:391-401 |
| Mali-G72 | external textures and platform views render wrongly | :403-411 |
| Samsung Xclipse, Vulkan below 1.3 | first-generation driver bugs | :418-429 |
| PowerVR before CXT; Pixel 10 with an old driver | driver bugs | :382-389, 431-438 |
| Vulkan below 1.1 or a missing extension | requirements | FDOCS/docs/android.md:20-75 |

Most entries are driver defects and imports of external buffers. Only the
Adreno entry comes from how an effect is done (destination reads).
(inference from the table)

What this means for an effect's cost (inference): on current Android
Vulkan, a pipeline blend is free, an advanced blend is a snapshot plus an
in-pass read, and a backdrop filter always breaks the pass. On the GLES
devices, which are the older and slower ones, an advanced blend breaks the
pass too unless the fetch extension is there. The weakest hardware thus
gets the most passes.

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
- **Anti-aliasing:** 4x MSAA, resolved at the end of the pass, instead of analytic coverage; AA is then independent of the geometry (ISSUE #123671, 2023-05-10). Mobile GPUs have hardware for it (docs.flutter.dev/perf/antialiasing). Cost: bandwidth when multisample data must leave the tile; the GLES work was designed never to store multisample colour for this reason (ISSUE #130045, 2023-07-05). Desktop later added SDF shapes for quality.
- **Static against specialized shaders:** the 2021 proposal states the trade: a smooth start from a static set, against "the long-term sustained performance benefits of specialized shaders". It suggested compiling specialized shaders in the background later; the shipped design has no runtime generation. (ISSUE #77412, I. Hickson, 2021-03-05; closed 2023-05-18)
- **Caching derived geometry:** Skia's lead on static paths was put down to cached path artifacts, which Impeller does not keep (ISSUE #143077, B. DeRosier, 2024-02-10). The team chose to make the uncached path fast. See Retention.
- **Motivation, limits of:** the FAQ says other performance problems existed, but Impeller would not have been approved without shader jank. (faq.md:138-242)
- **Relation to Skia:** the FAQ declines to call Impeller better than Skia, and recommends Skia for most rendering needs. (faq.md:243-252)
- **Default status** (IMP/README.md:178-200):
  - iOS: default since 3.10, the only choice since 3.29;
  - Android: default since 3.27;
  - desktop: default since 3.47;
  - web: not available.

## 3. Effect coverage against Skia

"Design" means the gap follows from Impeller's design. "Unprioritized" means a TODO or issue exists. The next table gives the evidence for each gap.

| dart:ui effect | Impeller support | Cause / note | Source |
|---|---|---|---|
| Gradients, image shader, FragmentShader | Full | | see above |
| `ImageFilter.shader`, `blur(bounds:)`, rsuperellipse | Full; **Impeller only** | The Skia backend lacks these, a reversal | dl_sk_conversions.cc:195-201, 247; DL/skia/dl_sk_canvas.cc:162-165, 247-249 |
| Blur, dilate, erode, matrix and compose filters; all colour filters | Full | | image_filter.cc; color_filter.cc |
| `MaskFilter.blur` | Full, approximated | Text blur hack (#133297) | canvas.cc:723-934, 2256 |
| All 29 BlendModes | Full | Costs a pass break without framebuffer fetch | blending.md |
| saveLayer, opacity, BackdropFilter | Full, plus backdropId | | canvas.cc |
| `Canvas.drawShadow` | **Partial** | Only the spot-colour math is ported: one blurred path, offset by the elevation. There is no Skia ambient+spot pair, and `transparentOccluder` is unused. A deliberate approximation, not a design limit. | IMP/display_list/dl_dispatcher.cc:868-930 |
| `FilterQuality.high` (cubic sampling) | **Partial** | Treated as mipmapped bilinear. Known since 2022 (ISSUE #115794); unprioritized. | IMP/display_list/skia_conversions.cc:38-43 |
| Path effects such as dashing | Not supported (a decision of scope: "does not (and will not)") | Text decorations use `DrawDashedLine`; dart:ui never exposed path effects (#126673, 2023) | engine/src/flutter/txt/src/skia/paragraph_skia.cc:47-53; github.com/flutter/flutter/issues/126673 |
| Perspective | Mostly | Culling is off under perspective (TODO 131445) | dl_dispatcher.cc:823 |

### Is each gap fundamental?

| Gap | Verdict | Evidence |
|---|---|---|
| `drawShadow` has no ambient part | **Chosen approximation** | The PR that added it (B. DeRosier, merged 2022-08-17) leaves out ambient, which has "a comparatively tiny impact on the shadow color" (EPR #35426). Skia's side uses alpha 0.039 for ambient and 0.25 for spot (DL/skia/dl_sk_dispatcher.cc:332-357). A second blurred draw would supply it, so nothing in the design prevents it (inference). |
| No shadow visible at the top edge of a Material | **Unprioritized** | ISSUE #149757, filed by engine member gaaclarke 2024-06-05, open, P2, still reproducing 2025-04-15; it raises accessibility. Skia shows a hairline there. The missing ambient part would explain it (inference; the issue gives no cause). |
| `drawShadow` spot blur uses a smaller light radius than the Skia backend | **Looks like a slip** | `constexpr Scalar kLightRadius = 800 / 600` divides integers, giving 1, where the Skia side passes 800.0/600.0 = 1.33 (dl_dispatcher.cc:910; DL/dl_canvas.h:215-216; dl_sk_dispatcher.cc:355). No issue found. Read from the code, not measured; Skia also converts radius to blur in its own way. |
| `transparentOccluder` ignored | **Probably harmless** | Impeller always draws the whole shadow, so nothing is cut out beneath the occluder. (inference from dl_dispatcher.cc:868-930) |
| Cubic sampling | **Unprioritized** | ISSUE #115794 (B. DeRosier, 2022-11-21; open, P2, unassigned) names cubic resampling as the exception among sampling options both engines support. No reason is given and no plan was found. The Skia backend uses a Mitchell cubic (DL/skia/dl_sk_conversions.h:66-67). Cubic needs several taps in a shader, not a sampler setting; one more fixed shader would fit the design (inference). |
| Path effects (dash, corner, trim, 1D/2D path) | **Scope, not architecture** | A code comment says Impeller "does not (and will not)" support them. The reason given is that dart:ui exposes no general dashing, so only straight decoration lines matter (ISSUE #126673, J. Williams, 2023-08-16). Strokes are already expanded on the CPU, so dashing would fit there (inference). |
| Blurred text with a non-solid source | **Unprioritized** | ISSUE #133297 (2023-08-25; open, P3). Drawing glyphs as paths is the accepted workaround; marked low priority 2023-09-01. |
| Runtime-generated shaders (SkSL-style fusing of arbitrary colour, blend and shader stages) | **Fundamental** | The design rests on a fixed set compiled ahead of time (faq.md:254-262). On sampling options, a team member calls runtime shader generation a poor fit for static shaders (ISSUE #115794, 2023-09-27). User shaders exist, but are compiled at app build. Longer effect chains pay in passes instead. |
| Analytic AA on arbitrary paths; path AA without MSAA | **Follows from the chosen pipeline** (inference) | Path coverage comes only from MSAA samples. The docs say not all paths are guaranteed SDF rendering (docs.flutter.dev/perf/antialiasing). |
| Software rendering | **Chosen** | Use a software Vulkan or GL driver instead. (faq.md:280-282) |
| Table/LUT filters, displacement, lighting, picture shaders, noise | **Not an Impeller limit** | The display list has no such ops, on either engine (below). `ImageFilter.shader` and `FragmentShader` can express some of them on Impeller (inference). |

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
- **The decision and its reasons are on record in outline.** ISSUE #131206 (J. Williams, 2023-07-24), after listing the cache's faults: "we've previously decided not to port the raster cache to Impeller."
- The faults it lists, for picture-complexity caching:
  - the heuristics ignore what sampling the cached texture costs in GPU time and memory;
  - performance swings unpredictably;
  - the heuristics cannot be maintained.
- Its numbers, from turning those heuristics off in the **Skia** backend (EPR #43897, opened 2023-07-21; a revert, EPR #44026, was opened 2023-07-26):
  - the complex-layout scroll benchmark got 2.5 ms worse, from CPU command encoding;
  - the worst frame of the textfield benchmark got 325 ms better;
  - gallery benchmarks did not change; GPU captures showed less GPU time and memory.
- By 2024-02-26 the team did not expect to have time for it on Skia, and meant to remove the scoring when Impeller is turned on. The issue is closed.
- Earlier intent: work was under way "to make the raster cache less necessary with Impeller" (ISSUE #106839, D. Field, 2022-06-30). In the same thread J. Graham says the cache is poor at predicting what is worth caching.
- Its bookkeeping still cost time under Impeller until it was made lazy (ISSUE #133377; EPR #45211, 2023-08-31).
- ISSUE #111691, "Document the stance on caching", links an internal page, go/impeller-raster-cache. J. Williams, 2025-01-30: "The stance is flexible and we can discuss specific instances of it".
- The original change that made `EnableRasterCache` false was not located.
- Partial repaint still exists on Metal (gpu_surface_metal_impeller.mm:34-38, 121-165), but not on Vulkan or Android GLES (section 1b). On Android, then, every frame redraws everything.

Other caches tried, restricted or refused:

| Cache | Outcome | Source |
|---|---|---|
| Polyline and tessellation, on the path object | iPhone 13 Pro, static-path benchmark: 6.35 ms to 0.67 ms (Skia without raster cache: 0.51 ms). **Not merged**; closed 2023-11-02 by its author as stale and not robust enough: a repaint could invalidate it though the path had not changed. A reviewer feared performance cliffs from implicit caching. | EPR #44390 |
| Tessellation, second attempt | **Not merged**; closed 2024-03-14. C. Garde wanted to wait for stencil-then-cover, citing the cliff when paths animate. Hashing path contents was ruled out as too expensive. | EPR #50503 |
| Text shadows in the glyph atlas, as Skia appears to do | Judged not feasible, because the shadow is a gaussian blur (2024-08-08). | ISSUE #126106 |
| `TextShadowCache` | Opened 2025-03-30 (PR #166228). It has needed repeated key fixes: colour (PR #177140, 2025-10) and the position of single glyphs (PR #191325, 2026-08). Entries were once evicted after one unused frame; now after 240 frames, with an 8 MB budget (ISSUE #194773, 2026-10). Its header says it avoids a severe slowdown but is not substantially faster than Skia. | text_shadow_cache.h:52-69, 127-135 |

The pattern (inference from the rows above): Impeller keeps what has a
stable identity (pipelines, glyphs, images). It has avoided caches whose
hits depend on content staying still, because a miss is a cliff. Text
shadows are the exception.

Behaviour under animation: changing a transform or opacity re-renders the subtree, because no layer is cached. Changing blur sigma re-runs every pass. Text-shadow cache keys include sigma and scale, so animating those misses the cache.

## Looked for and not found

- A public Impeller design document, beyond the FAQ, the README and the operational docs. The caching rationale points to an internal page.
- Talk content. "What is Impeller?" (youtube gKrYWC_SDxQ) and the I/O 2023 talk "Introducing Impeller" (youtube vd5NqS01rlA) have no transcript that could be fetched.
- The engine change that first made `EnableRasterCache` return false.
- A team statement on why cubic sampling is missing, beyond noting that it is.
- An issue about `kLightRadius` or about the missing ambient part by name.
- Any use of compute in rendering.
- Any cross-frame filter or layer cache other than text shadows.
- A team statement on what GLES devices without MSAA should look like, or on how many there are.

## Contradictions between sources

- The FAQ calls Android opt-in "as of 3.22"; the README says it has been the default since 3.27. The FAQ is stale.
- The README describes a pass-rewriting framework; the current Canvas is immediate-mode.
- A WebFetch summary of docs.flutter.dev (page updated 2026-08-21, reflecting 3.50) said "iOS default since 3.27". The README matrix says 3.10. Trust the README.

- The first pass of these notes called the SDF mode experimental and off by default. That holds only for mobile: all three desktop embedders enable it. Corrected in section 1.
- The first pass called the `drawShadow` gap "probably design". The PR that added it shows a chosen approximation. Corrected in section 3.
- paragraph_skia.cc says Impeller will not support path effects, citing ISSUE #126673. No such statement was found in the issue: it says the API was not implemented, and that general dashing is not needed.
- FDOCS/docs/android.md says that in the preview period the fallback is Skia's GLES backend, and that Vulkan is chosen from API, version and extensions alone. The code falls back to Impeller GLES at API 29 and up, and has a long device list. The document is stale.
- blending.md lists Adreno 630 and below among Vulkan devices without framebuffer fetch; the code no longer runs Vulkan on Adreno 650 or below.
- docs.flutter.dev says Impeller falls back to "the legacy OpenGL renderer" on old Android versions or without Vulkan. The code has two fallbacks: Skia GL below API 29, and Impeller GLES at 29 and up without Vulkan (flutter_main.cc:294-299).
- docs.flutter.dev says all pipeline state objects are built upfront. The code builds one default variant per pipeline and the rest on demand (section 1, Runtime effects and pipelines).
- android_context_gl_impeller.cc calls the single-sample config an emulator fallback; ISSUE #192918 concerns a configuration without offscreen MSAA (reproduced under a forced feature level, not on old hardware).

## Leads for other areas

- **impeller-speed:**
  - FDOCS/docs/benchmarks.md (perf dashboards comparing Skia and Impeller);
  - the undated FAQ performance claim;
  - the cost of advanced blends without framebuffer fetch;
  - the cost of building pipeline variants lazily;
  - the MSAA cost;
  - the SDF flag (on for desktop, off for mobile);
  - ISSUES #192147 (GLES re-issues all state per draw), #192994 (a FragmentShader rect: 3 passes, 2 MSAA resolves, on Windows), #187009 (Adreno 506), #143077 and #134432 (paths against Skia, with dates);
  - the effect of losing the raster cache.
- **flutter-framework:** raster cache off under Impeller; the `backdropId` / BackdropGroup API; partial repaint; shader text converted to paths.
- **android, chrome:** no Vulkan or GLES partial repaint in Impeller; compare HWUI and cc.
- **skia-***: confirm Skia's full list of effects. Impeller copies Skia's GrBlurUtils constants and `SkShadowUtils::ComputeTonalColors`.
- **vello:** the analytic rrect blur comes from Raph Levien's 2020 post.

## Not established

- Measured cost of a render pass, a self-dependency read or a resolve in Impeller, by GPU family. Only the scattered figures in section 1b were found.
- Whether variant builds cause visible jank on Android Vulkan; no report or measurement was found.
- Whether keeping colour attachments in the GENERAL layout costs bandwidth compression.
- Any team statement on `VK_EXT_multisampled_render_to_single_sampled`.
- Why there is no partial repaint on Vulkan.

- The full reasoning for having no raster cache under Impeller: the page that holds it is internal, and the engine change was not found.
- Why cubic sampling was never added.
- Whether the integer division in `kLightRadius` is intended, and how far the shadows differ in pixels.
- What share of Android devices run Impeller GLES, and how many of those lack offscreen MSAA.
- What the two talks say about trade-offs (no transcript).
- Whether the explicit-resolve MSAA path is meant to run on mobile GLES 3 devices, as the capability test allows.
