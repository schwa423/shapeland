# The Rive Renderer: openness, structure, and what it would mean for Spinext

Date: 2026-12-16.

**Why this note exists.** The owner asked two questions about the Rive Renderer: is it open source, and is it disclosed well enough to build a comparably fast renderer from it? `research/gpu-2d-state-of-the-art.md` section 1.4 had a few unverified lines on it, gathered from the web. This note replaces them with a reading of the source, and compares the result with design/007 and the measured Vello figures. A follow-up question about why Rive's source is hosted on Skia's Git server is answered in section 8.

No tracked file other than this one was changed. Nothing was built or run; no GPU was used.

**Tags:**
- **[S]**: read in source at the pinned commit below.
- **[W]**: read on the web at the URL given.
- **[I]**: inference by the author.
- **[U]**: could not be verified.

**Pin.** `RIVE/` is a shallow clone of `https://github.com/rive-app/rive-runtime` at commit `aa045acbd50f59f32a0f46b2cad573188050bf39` (committed 2026-12-16 22:37 UTC), in the session scratchpad. Paths below are relative to `RIVE/renderer/` unless they start with `RIVE/`.

## 0. Answers

1. **Is it open source? Yes, all of it.** The renderer, every backend (Metal included), every shader source, the shader build scripts, the test harness, the golden-image tests and the benchmarks are in one public repository under the MIT licence (section 1).
2. **Is it disclosed well enough to build a comparable renderer? Yes, as code; not as prose.**
   - The code is complete and readable, with long explanatory comments. Rive's public writing describes the approach only in a sentence or two, and the design document the code cites is a Google Doc (`include/rive/renderer/gpu.hpp:569`) that was not checked [U].
   - So a reimplementation would be a port from the code, not from a paper.
   - **No frame times are published** by Rive or by anyone found (section 4). "Comparably fast" is therefore not something the disclosures establish; it would have to be measured.

## 1. Facts: location, licence, what is open

- **Repository:** `https://github.com/rive-app/rive-runtime`. The older names `rive-app/rive-renderer` and `rive-app/rive-cpp` both redirect there (HTTP 301, checked 2026-12-16) [W].
  - GitHub reports the repository as created 2023-06-02 and its licence as MIT [W, `https://api.github.com/repos/rive-app/rive-runtime`].
  - The renderer is the directory `renderer/` inside the runtime, which also holds the `.riv` animation runtime (`RIVE/src`, `RIVE/include`) [S, `RIVE/README.md`, `README.md`].
- **Licence:** `RIVE/LICENSE` and `RIVE/renderer/LICENSE` are both the "MIT License", copyright 2020 Rive [S].
  - Two files are adapted from Skia and keep Google's BSD-style header: `src/gr_triangulator.cpp` (the interior triangulator) and `src/sk_rectanizer_skyline.cpp` (atlas packing) [S].
  - No file mentioning patents was found in the tree (searched `*.md` and `LICENSE*`) [S]. That is not a statement about whether Rive holds patents [U].
- **When it was opened:** Rive's announcement "Rive Renderer now open source and available on all platforms" is bylined 19 March 2024 [W, `https://rive.app/blog/rive-renderer-now-open-source-and-available-on-all-platforms`]. (The page's metadata also shows a later date; the byline is taken as the publication date.)
- **What is open** [S]:
  - Core: `src/render_context.cpp`, `src/draw.cpp`, `src/gpu.cpp`, `src/intersection_board.cpp`, `src/gr_triangulator.cpp`, `src/rive_renderer.cpp`.
  - Backends: `src/metal/render_context_metal_impl.mm`, plus `vulkan/`, `d3d11/`, `d3d12/`, `gl/` (including WebGL), `webgpu/`.
  - Shaders: GLSL-like sources in `src/shaders/`, compiled per API. The Metal library is generated from them at build time (`src/shaders/Makefile:54-64`, `src/shaders/metal/generate_draw_combinations.py`); no binary shader is checked in for Metal.
  - Tools and tests: `path_fiddle/` (an interactive viewer), `RIVE/tests/gm/` (golden-image tests), `RIVE/tests/goldens`, `RIVE/tests/unit_tests`, `RIVE/tests/bench/`.
  - Benchmarks: `RIVE/tests/bench/` measures CPU-side work with a null or counting render context (for example `draw_pls_path.cpp`, `artboard_frame_bench.cpp`). No GPU timing harness and no recorded results are in the tree.
- **Third-party dependencies** (HarfBuzz, libpng, Yoga and others) are cloned from GitHub at build time by `RIVE/build/dependency.lua` [S].

## 2. The pipeline as written

### 2.1 Vocabulary

- **Draw:** one high-level object (a path with a paint, an image rect, an image mesh) [S, `include/rive/renderer/draw.hpp:30-33`].
- **Logical flush:** a set of draws that fits the per-flush limits; a frame holds one or more, and all are submitted together at the end of the frame [S, `src/render_context.cpp:900-912`].
- **Interlock mode:** how overlapping fragments are ordered at a pixel. Four exist: `rasterOrdering`, `atomics`, `clockwise`, `depthStencil` [S, `include/rive/renderer/gpu.hpp:1097-1107`].
- **Pixel local storage (PLS):** per-pixel planes beside the colour: a coverage plane, a clip plane and a scratch colour plane [S, `src/shaders/draw_raster_order_path.frag:7-12`].

### 2.2 CPU, per frame and per path

1. **Recording.** `RiveRenderer` implements Rive's `Renderer` interface (save, restore, transform, `drawPath`, `clipPath`) and turns each call into one or more `Draw`s [S, `src/rive_renderer.cpp:254-520`].
   - Axis-aligned rectangle clips become an analytic clip rect in the shader; other clips become clip draws into the clip plane, emitted lazily when a later draw needs them [S, `src/rive_renderer.cpp:522-560`, and the clip-stack walk around `:1121`].
   - Inner and outer strokes are expressed as clips plus a fill or a wider stroke [S, `src/rive_renderer.cpp:304-360`].
2. **Admission to a flush.** `LogicalFlush::pushDraws` sums each draw's resource counts and refuses the batch if it exceeds a limit (path ids, contour ids, tessellation vertices, reorderable passes). The caller then starts a new logical flush and retries [S, `src/render_context.cpp:619-716`; `src/rive_renderer.cpp:1126-1139`].
3. **Per path, in `src/draw.cpp`:**
   - For every curve under the current matrix, Wang's formula gives the number of parametric segments (`draw.cpp:33-36`). Strokes are chopped at cusps and inflections, and polar segments are counted for joins, caps and curvature (`draw.cpp:151-270`, `:532-560`).
   - The result is counted twice in effect: once to size buffers, then again to write records.
   - The CPU writes per-path records (`PathData`, paint and matrix), per-contour records (`ContourData`) and per-curve "tessellation spans" that say where each curve's vertices go [S, `include/rive/renderer/gpu.hpp:2070-2170`; `src/render_context.cpp:3349-3620`].
   - The CPU does **not** compute vertex positions; the GPU does (2.3).
4. **Large fills: interior triangulation.** A fill whose area is at least 512² pixels and that has at most 256 verbs may be split into a CPU-triangulated interior (non-overlapping triangles) plus GPU-tessellated "outer curve" patches. A controller keeps the frame's triangulation CPU time near a 2 ms budget, and a path's triangulation is cached on the path from its second sighting, independent of transform and fill rule [S, `include/rive/renderer/triangulation_controller.hpp`; `src/rive_render_path.hpp:55-72`].
5. **Gradients.** Two-stop gradients become one-texel-wide ramps; others become spans of a 512-texel row of a gradient texture. Identical gradients are de-duplicated within a flush [S, `include/rive/renderer/gpu.hpp:136-140`; `src/render_context.cpp:718-812`, `:1665-1745`].
6. **Images.** An image paint either samples in the path's shader or, where unsupported, is drawn as an image rect clipped to the path [S, `src/rive_renderer.cpp:395-460`].
7. **Reordering and batching.** At write time each draw's pass is given a 64-bit sort key [S, `src/render_context.cpp:1850-1880`]:
   - the highest field is a "draw group" from an **intersection board**: a grid of 255-pixel tiles that returns, for a draw's bounding box (padded by one pixel), one more than the highest group of any earlier draw it overlaps (`src/intersection_board.hpp`, `src/render_context.cpp:1985-2005`);
   - then draw type, texture hash, scissor id, blend mode, draw contents and subpass index.
   - The keys are sorted with `std::sort` (`:2070`), and consecutive compatible passes are spliced into one `DrawBatch` (`:4243-4600`).
   - Effect: non-overlapping draws of the same kind become one instanced draw call, whatever their submission order; overlapping draws keep painter's order.
   - This reordering is skipped only in `rasterOrdering` mode on backends without clip scissor (`:1805-1822`). Metal has clip scissor (`src/metal/render_context_metal_impl.mm:637`), so Metal reorders too.
   - The draw count per flush is capped at 32767 reordered passes because the group index is a signed 16-bit value (`src/render_context.cpp:105-107`).
8. **Upload.** All logical flushes are laid out, buffers grown by 25% when short and trimmed every 5 seconds to recent use, then mapped and written once per frame into ring buffers of depth 3 [S, `src/render_context.cpp:914-1236`; `include/rive/renderer/gpu.hpp:89`].

### 2.3 GPU passes of one logical flush on Metal

From `src/metal/render_context_metal_impl.mm:1845-2620` [S]:

| Pass | When | Work |
|---|---|---|
| Gradient ramps | any gradient | One render pass into the gradient texture, one instanced draw of gradient spans. |
| Tessellation | always when there are paths | One render pass into a 2048-wide tessellation texture: each span is a 1-pixel-tall rectangle and the fragment shader computes one curve vertex per texel (`src/shaders/tessellate.glsl:13`, `:192-230`). |
| Feather atlas | large or atlas-forced feathers | One render pass into an offscreen coverage atlas. |
| Mipmaps | images that need them | Blit. |
| Main | always | One render pass with the PLS planes; one draw call per `DrawBatch`. |

- **The pass count is constant per logical flush (2 to 5).** The number of draw calls in the main pass grows with the number of distinct batches after sorting (draw type, texture, scissor, blend, and overlaps that force a new group), not with the number of paths [S]. The number of logical flushes grows only when a per-flush limit is exceeded (2.6).
- **Even on Metal, which has compute (`supportsCompute = true`, `.mm:641`), tessellation runs as a render pass into a texture.** A compute path writing a buffer exists (`TessellationTarget::buffer`, `include/rive/renderer/gpu.hpp:120-127`); it was not traced which backends select it [U].
- **Main-pass geometry:** a path's contours are drawn as instanced "patches": each instance covers 8 tessellation segments of a contour and is a fan of triangles to the contour's midpoint, plus a thin antialiasing ramp along the edge [S, `include/rive/renderer/gpu.hpp:569-665`]. The vertex shader fetches tessellated vertices from the texture by instance and vertex id [S, `src/shaders/draw_path.vert`].

### 2.4 Coverage and winding per pixel

**`rasterOrdering` (the mode Metal uses on Apple silicon):**
- Selection: Metal enables raster ordering when the GPU is in `MTLGPUFamilyApple1` or later and framebuffer reads are not disabled; on macOS atomic mode is also available as a fallback [S, `.mm:599-635`; `src/render_context.cpp:459-486`].
- **Framebuffer fetch is the mechanism.** The PLS planes are extra colour attachments read with `[[color(n)]]` ("programmable blending") [S, `src/shaders/metal.glsl:529-548`; `.mm:445-452`].
  - The coverage and clip planes are `R32Uint`; the scratch plane has the target's format.
  - All three are `MTLStorageModeMemoryless`, so they live only in tile memory and are never written to DRAM [S, `.mm:874-928`].
- **Per fragment of a path** [S, `src/shaders/draw_raster_order_path.frag:39-221`]:
  - The coverage plane holds an fp16 coverage and an fp16 path id. If the stored id differs from this path's id, coverage restarts from zero, so the plane never needs clearing between paths.
  - Fill fragments add a signed coverage (sign from triangle winding, so the fan's overlaps cancel); strokes take the maximum (`src/shaders/draw_path.vert:442-459`).
  - Coverage becomes alpha by absolute value for non-zero fills, by a triangle-wave fold for even-odd, and is capped at 1.
  - Clip id and clip coverage are tested; the clip rect is applied analytically.
  - On the first fragment of a path at a pixel, the destination colour is saved to the scratch plane; every later fragment of the same path re-blends from that saved colour. The colour plane therefore always holds the path's result so far, and the path is composited exactly once per pixel.
- **Ordering between overlapping fragments** is the fragment-shader ordering that framebuffer reads imply on Apple GPUs. Interior-triangle draws skip the ordering macro because their triangles do not overlap (`draw_raster_order_path.frag:38-41`).
- **Path-id limit:** ids are packed as fp16, so a flush holds at most 30719 path ids on Apple silicon, and 2943 on older iOS GPUs where ids are spaced by 8 for precision [S, `include/rive/renderer/gpu.hpp:90-111`; `src/render_context.cpp:187`; `.mm:612-617`]. (The arithmetic from those lines is the author's.)

**`atomics` (macOS fallback, and other APIs):**
- The PLS planes are device buffers. On Apple silicon these are declared with `raster_order_group(0)` because Apple GPUs lack fragment-to-fragment memory barriers [S, `src/shaders/metal.glsl:432-465`; `.mm:676-696`].
- The coverage word holds the path id in its high bits and the coverage in the low bits. An atomic max both detects the first fragment of a new path (which then resolves the previous path's colour into the framebuffer) and accumulates stroke coverage [S, `src/shaders/atomic_draw.glsl:804-840`].
- Overlapping draws must be separated by barriers, which is why the reordering in 2.2 matters most here [S, `include/rive/renderer/gpu.hpp:1489-1497`].

**`clockwise`:** overrides every fill rule with "positive winding only", implemented with raster ordering. It is enabled on Vulkan (with fragment-shader interlock), WebGPU and some GL paths, **not on Metal**; the Metal `flush` asserts it never sees it [S, `.mm:1847`; `src/vulkan/render_context_vulkan_impl.cpp:1235`]. No mode named "clockwiseAtomic" exists at this commit [S].

**`depthStencil`:** MSAA with stencil-then-cover or a single-pass "borrowed coverage" variant, used when MSAA or "inkbleed" antialiasing is requested or no PLS mode is available [S, `src/render_context.cpp:459-486`; `include/rive/renderer/gpu.hpp:810-884`].

### 2.5 Clips, blends, strokes, feathers

- **Clips:** clip paths are drawn into the clip plane with a clip id (nested clips intersect with the outer one); later draws compare ids [S, `draw_raster_order_path.frag:85-151`]. The clip plane is not preserved across logical flushes, so clips are re-drawn after each [S, `src/render_context.cpp:900-907`].
- **Blend modes:** all advanced blend modes are computed in the shader from the fetched destination colour, so they cost no extra pass on Metal [S, `draw_raster_order_path.frag:192-205`; `src/shaders/advanced_blend.glsl`].
- **Strokes:** tessellated on the GPU with parametric and polar segments, joins and caps; stroke coverage combines by maximum, so self-overlap does not double [S, as above].
- **Feathering** (blurred edges, Rive's "Vector Feathering"): evaluated analytically per fragment with a Gaussian-integral lookup texture, or rendered into the feather atlas for large feathers [S, `src/metal/render_context_metal_impl.mm:1929`, `:1959-2076`; `src/render_context.cpp:814-883`].
- **Dither:** optional per-pixel noise [S, `include/rive/renderer/render_context.hpp:127`].

### 2.6 What is retained, and the limits

- **Retained between frames** [S]: GPU buffers and textures (sized to recent use), compiled pipelines, the intersection board's memory, and per-path interior triangulations. **No coverage, raster or colour is retained;** every frame re-tessellates and redraws every draw.
- **No damage tracking.** The words "damage" and "dirty rect" do not appear in the renderer's own code. A caller could preserve the target (`LoadAction::preserveRenderTarget`) and redraw a clipped region [S, `include/rive/renderer/render_context.hpp:110-148`]; the renderer itself does nothing toward it [I].
- **Per-flush limits** [S, `src/render_context.cpp:40-107`; `include/rive/renderer/gpu.hpp:115`]:
  - path ids: 30719 on Apple silicon;
  - contour ids: 65535;
  - tessellation vertices: 2048 × 2048 (a 2048-row texture);
  - reordered passes: 32767;
  - feather atlas: up to 4096 square (`include/rive/renderer/render_context.hpp:442-446`).
- **Virtual tiles** (splitting a frame into render passes for pre-emption) exist only on Vulkan [S, `include/rive/renderer/render_context.hpp:130-141`].

### 2.7 Corrections to `gpu-2d-state-of-the-art.md` section 1.4

The earlier lines were broadly right. Three refinements:
- There can also be a gradient pass and a feather-atlas pass before the main pass.
- Reordering happens in raster-ordering mode on Metal too, not only in atomics and MSAA.
- The "pixel local storage or raster-ordered views on Apple GPUs" line is, on Metal, framebuffer fetch into memoryless attachments (raster ordering), with buffers under raster order groups as the macOS fallback.

## 3. Pipeline in five lines

1. CPU: each `drawPath` becomes a Draw; Wang's formula counts segments per curve under the matrix; records and spans are written; large fills may get a cached CPU interior triangulation.
2. CPU: draws are given sort keys whose top field is an overlap group from a tiled intersection board, sorted, and merged into instanced batches.
3. GPU pass 1 (and 0): gradient ramps; then curve vertices computed by a fragment shader into a 2048-wide texture.
4. GPU main pass: instanced 8-segment fan patches with antialiasing ramps; each fragment does a read-modify-write of fp16 coverage keyed by fp16 path id, in memoryless tile planes via framebuffer fetch.
5. The colour plane holds the composite so far; a path blends once per pixel from a saved destination; nothing is retained across frames but caches.

## 4. Performance evidence

- **Published by Rive:** qualitative only. The announcement claims 120 fps animation with antialiasing, including full-screen vector graphics and text [W, the announcement URL in section 1]. The renderer page gives no benchmarks [W, `https://rive.app/renderer`]. The docs page on choosing a renderer gives none either, and says Apple runtimes use only the Rive Renderer [W, `https://rive.app/docs/runtimes/choose-a-renderer/overview`].
- **Third parties:** none found. One search surfaced a GitHub gist with frame-duration percentiles for an app using Rive, without a baseline or a scene description; it is not usable as a renderer measurement [W, `https://gist.github.com/theapache64/e6ab87ab5646a88a49f0d490d0e614b8`, not read in full] [U].
- **In the tree:** CPU-only benchmarks, no recorded results [S, `RIVE/tests/bench/`].
- **Plainly: there is no published frame time for the Rive Renderer on any hardware.**

### 4.1 Expected cost on a text-heavy scene [I]

The scene: 1280 × 800, about 2,000 glyph instances of about 400 distinct paths. Everything here is inference from the structure, not measurement.

- **CPU.** Rive has no notion of one path placed many times: each of the 2,000 instances is its own `drawPath`, and Wang's formula, chopping and record writing run per instance and per curve under that instance's matrix (2.2). With tens of curves per glyph that is tens of thousands of curves per frame.
  - Per curve this is a few arithmetic operations and a record write, far less than `vello_hybrid`'s per-instance flattening and strip generation, which measured 3.0 ms on Glyph.
  - Order of magnitude: a few hundred µs to about 1 ms of CPU for recording, sorting 2,000 keys and writing buffers.
  - Interior triangulation would not trigger: glyphs are far below 512² pixels.
- **GPU.** Two or three passes; main-pass draw calls few, because glyphs rarely overlap and share draw type and paint kind.
  - Tessellation: of order 10⁵ vertices, i.e. under a hundred rows of the 2048-wide texture; cheap.
  - Main pass: fragment work is the sum of each glyph's fan area, roughly 1.5 to 3 times its filled area (fans overdraw), plus edge ramps. Each fragment does a tile-memory read-modify-write of two or three planes. For text covering a modest fraction of 1 Mpixel, this is of order 10⁶ fragments, which on an M1 Max suggests a few hundred µs.
  - No sort, no tile binning and no compute dispatch chain on the GPU.
- **Against the measured references** (Glyph, M1 Max): `vello_hybrid` about 3.4 ms CPU plus 0.5 ms GPU; compute Vello about 0.85 ms CPU plus 2.0 ms GPU.
  - Structurally, Rive moves the per-instance geometric work to the GPU (like compute Vello) but keeps the composite in fixed-function rasterization and tile memory (unlike both Vellos). Its frame would plausibly be of the same order as compute Vello's or below, with CPU between the two Vellos [I].
  - What would make it worse: path counts that split flushes (not reached here), many overlapping layers (more draw groups and batches), and the fan overdraw on large paths with many curves.
- **Against design/007.** Spinext rasterizes each of the 385 fills once and places rasters; a frame with retained rasters costs place, sort and composite, bounded by damage. Rive redoes geometry for all 2,000 instances every frame and cannot limit work to damage by itself. On a full redraw from scratch Rive's structure is likely faster than design/007's target path [I]; on a small damage with retained rasters, design/007's structure does strictly less work [I].

## 5. Building a comparable renderer here

### 5.1 Main components, and which are hard

1. **Recording and per-instance segment counting** (Wang's formula, stroke chopping, polar segments). Moderate; well-known math, and the code is a reference.
2. **GPU tessellation of curves into vertices** (parametric and polar, joins, caps), as a compute kernel or a render pass. Hard to get right at the edges (cusps, degenerate curves, round joins); Rive's `tessellate.glsl` and `tessellate_common.glsl` are about 1,100 lines.
3. **Patch geometry:** midpoint fans with antialiasing ramps, and the sign conventions for winding. Hard; the patch tables in `gpu.cpp` and `draw_path.vert` are intricate.
4. **The PLS fragment shader:** coverage keyed by path id, save-and-reblend of the destination, clip planes, even-odd fold, advanced blends. Moderate once 3 works.
5. **Overlap grouping and batch sorting** (the intersection board). Moderate; a self-contained CPU data structure.
6. **Interior triangulation for big fills.** Hard, but optional and adaptable from Skia's triangulator.

### 5.2 Apple-specific dependencies

- Raster-ordered framebuffer reads into memoryless attachments are the whole reason the main pass is one pass. They are a Metal render-pipeline feature (tile memory); they are **not available from compute kernels** [I, from the Metal feature model].
- The atomic fallback relies on raster order groups on Apple silicon [S, 2.4].
- So a Rive-style renderer here would be a **Metal render-pipeline renderer, not a compute renderer.** That is a change of family for Spinext, whose design is compute kernels.

### 5.3 What it would give up

- **Retained rasters and damage-limited frames:** the approach redraws everything each frame and has no built-in damage notion (2.6). Damage could be bolted on with a preserved target and a clip, but each frame would still re-tessellate every intersecting instance [I].
- **Byte-identical CPU and GPU output:** coverage is fp16, accumulated in hardware rasterization order with GPU interpolation of ramps. Rive itself tests against golden images with a tolerance (`RIVE/tests/diff.py:49`, default threshold 0.06) [S]. Matching a CPU model byte for byte would mean reproducing the GPU's rasterization rules and fp16 rounding in `cpu`; this is impractical [I].
- **Portability to Fuchsia's Forma-shaped boundary:** the design depends on fixed-function rasterization plus framebuffer fetch, which Forma's compute model does not have [I].

### 5.4 What it might gain [I]

- Lower full-redraw cost when many instances are new or transformed every frame (animation), because no raster is built or kept.
- One main pass with no GPU sort, and composite work proportional to covered area, not to tiles times layers.
- Advanced blends and clips at no extra pass.

## 6. Ideas Spinext could adopt without changing families [I]

1. **Path-id-keyed accumulation instead of clearing.** Storing an owner id beside a partial accumulator, and restarting when the id changes, removes clears between items. In a compute composite this applies to per-tile scratch state.
2. **Counting segments on the CPU, computing vertices on the GPU.** Rive's CPU does only Wang's formula and record writes; positions are produced on the GPU. Spinext's deferred rasterize could likewise send curves and counts, not flattened segments.
3. **Overlap grouping for batching.** The intersection board assigns each item the smallest group after everything it overlaps. Spinext could use the same idea to group fills for one batched rasterize, or to find composition items that need no ordering.
4. **Sort keys that pack only the varying fields,** chosen by priority (`src/sort_key_builder.hpp`). design/007 already packs keys into the bits a frame uses; Rive's builder is a compact example.
5. **Buffer sizing with 25% growth and a 5-second trim** (`src/render_context.cpp:1024-1140`). design/007 already wants persistent buffers; this is a simple policy for it.
6. **A per-frame CPU budget for expensive optional work,** live-tuned and cached on the object from its second sighting (the triangulation controller). The same pattern fits deciding which fills to rasterize this frame.

## 7. Measuring Rive on this machine (not done; needs the owner's approval)

- **Build requirements on macOS** [S]:
  - Xcode with the Metal toolchain (`xcrun metal`) to build the metallib from `src/shaders/Makefile`.
  - `premake5` (the repository's CI uses 5.0.0-beta2, `RIVE/.github/workflows/tests.yml:52`), and `make` or `ninja`.
  - `python3` with the `ply` package for the shader minifier (`src/shaders/minify.py:56`).
  - Network access at build time: `RIVE/build/dependency.lua` clones dependencies from GitHub.
  - The entry is `RIVE/build/build_rive.sh` run in `RIVE/renderer` (`README.md`).
- **Feeding Spinext's scenes:** write a small Objective-C++ program outside the repository that:
  - creates a context with `RenderContextMetalImpl::MakeContext(device)` and a target with `makeRenderTarget` (`include/rive/renderer/metal/render_context_metal_impl.h:119-139`);
  - for each fill, builds a `RenderPath` from the scene's move, line and cubic verbs once, and a `RenderPaint` per colour;
  - per frame: `beginFrame`, then for each instance `save`, `transform`, `drawPath`, `restore`, then `flush` with an `MTLCommandBuffer` (`include/rive/renderer/render_context.hpp:273-288`);
  - times CPU around recording and flush, and GPU from the command buffer's `GPUStartTime`/`GPUEndTime`.
- **Exporting the scenes:** the same translation that `spinext/crates/spinext-simd/examples/timing.rs:418-671` does for `vello_cpu` could write the six scenes to a simple file (verbs, points, colours, instance matrices) for the C++ program to read.
- **Comparability caveats:** Rive's antialiasing and fill rules differ from `cpu` in detail, so output would be compared by eye, as was done for Vello. The GPU is shared with other agents, so runs need the GPU lock.

## 8. Why Rive's source is on Skia's Git host

The question: `research/gpu-2d-state-of-the-art.md` cites `https://skia.googlesource.com/external/github.com/rive-app/rive-cpp/+/8030252ed8dff87563393cb88aac45f9597b07e5/renderer/src/render_context.cpp`. Does Skia use Rive's renderer, is it evaluating it, or is this something else?

**Established:**
1. **What the `external/github.com/...` repositories are.** The Skia host lists 28 repositories under `external/` [W, `https://skia.googlesource.com/?format=TEXT`]. The host's metadata for this one says it is mirrored from `https://github.com/rive-app/rive-cpp.git` [W, `https://skia.googlesource.com/external/github.com/rive-app/rive-cpp/?format=JSON`].
   - Most of the others are Skia's build dependencies; Skia's `DEPS` fetches several from these mirrors, for example brotli, imgui, wuffs and `linebender/vello` [W, `https://skia.googlesource.com/skia/+/refs/heads/main/DEPS`].
   - What caused this particular mirror to be created is not stated anywhere found [U].
2. **The mirror is current.** Its `main` is `d3e62f364ebb` (2026-12-16 22:08 UTC); GitHub's compare API reports GitHub's `main` (`aa045acbd50f`) as 2 commits ahead of it and 0 behind [W, `https://api.github.com/repos/rive-app/rive-runtime/compare/d3e62f36...aa045acb`]. Its `master` branch is an old branch, last changed 2024-08-22.
3. **The cited commit is Rive's own code.** `8030252ed8df` (2025-10-07, "Update tests.yml") is a commit on GitHub's `rive-runtime` too [W, GitHub commits API].
   - At that commit the repository is both the `.riv` animation runtime and the GPU renderer; it also has a `skia/` directory with a Skia-backed renderer for Rive content and a `cg_renderer/` [W, the mirror's tree at that commit].
   - Its README describes both the runtime and the GPU renderer [W, `README.md` at that commit].
   - `renderer/src/render_context.cpp` at that commit is the GPU renderer's `RenderContext` (2,911 lines; it uses `InterlockMode` throughout); it is an earlier version of the file this note reads [W].
4. **Skia's main branch does not reference rive-cpp.** Today's `DEPS` and top-level `BUILD.gn` contain no reference to Rive. No directory or file named for Rive exists in `modules/`, `tools/`, `tools/viewer/`, `gm/`, `bench/`, `resources/`, `experimental/` or `third_party/` [W, Skia main through Gitiles, 2026-12-16].
5. **Skia once had its own Rive file reader, not Rive's code.** A May 2024 snapshot of Skia (branch `android/next-release`) contains:
   - `experimental/skrive/`, a module copyrighted Google 2020 that parses Rive (then "Flare") files and draws them with Skia; it depends only on Skia;
   - `tools/viewer/SkRiveSlide.cpp`, a viewer slide behind `SK_ENABLE_SKRIVE`;
   - a viewer flag reading "Rive (Flare) files" from a directory.
   [W, `https://skia.googlesource.com/skia/+/android/next-release/experimental/skrive/BUILD.gn`, `.../tools/viewer/SkRiveSlide.cpp`, `.../tools/viewer/Viewer.cpp:78-79,174`]. None of these exist on Skia main today. When they were removed could not be found: Gitiles history pages require sign-in [U].
6. **No public statement was found** of Skia or Chrome using or evaluating the Rive Renderer. Searches surfaced only the mirror itself and Chrome's Graphite announcement, which does not mention Rive [W, `https://blog.google/chromium/introducing-skia-graphite-chromes/`].
7. **Rive used Skia before its own renderer.** Rive's announcement says it previously relied on existing renderers such as Skia and the HTML canvas [W, the announcement URL in section 1].

**Inference:**
- The mirror is most plausibly there because of the shared history between the projects (Rive's earlier Skia-based runtime, Skia's own `skrive` experiment, and possibly use of Rive files as test content), not because Skia builds or ships Rive's renderer today. Nothing in Skia's current tree consumes it.
- So the answer to "is this the renderer, or something that plays Rive animations?" is: **the cited file is Rive's GPU renderer**, in a repository that also contains the animation runtime; the repository's presence on Skia's host shows a mirror, not adoption.

## Sources not consulted

- The Google Doc cited at `include/rive/renderer/gpu.hpp:569` (patch geometry) [U].
- Any talks by Rive engineers on the renderer; none was found in the searches made.
