# The state of the art among GPU 2D renderers: structure, speed, and a target for Spinext's Metal renderer

Date: 2026-12-16.

**Why this note exists.** Decision D-28 in `plan/decisions.md` names `vello_gpu` (formerly `vello_hybrid`) as the reference for Spinext's Metal renderer. The renderer is to be at least competitive with it on a full redraw, and faster when retained resources are reused. This note gives design/007 that reference:
- the structure of the best renderers;
- their published numbers;
- a measurement of both Vello renderers on Spinext's multi-app scenes on this machine.

No tracked file other than this one was changed.

**Tags:**
- **[V]**: read in source, or measured here.
- **[W]**: from the web, gathered by a research sub-agent and not re-read by the author.
- **[R]**: this repo's research notes.
- **[I]**: inference.

`VELLO/` is the pinned revision `9f56470`, at `~/.cargo/git/checkouts/vello-348d5f1672e79ca5/9f56470/`.

## 0. Summary

### Measured on an M1 Max

The scene is Glyph: 1280 × 800, 2223 instances of 385 fills. Times are medians. Load average was 5.4 to 8.7, with other agents active.

| Renderer, case | CPU per frame | GPU per frame | Single frame, record to completion |
|---|---|---|---|
| `vello_hybrid`, full redraw | 3.4 ms (3.0 strip generation + 0.4 render call) | 0.45 to 0.55 ms | 4.7 to 4.9 ms |
| `vello_hybrid`, 640 × 400 region, whole scene recorded | 3.3 ms | 0.37 ms | 4.7 ms |
| `vello_hybrid`, 640 × 400 region, caller culls | 1.76 ms | 0.28 to 0.37 ms | 3.1 ms |
| `vello_hybrid`, 32 × 32 region, caller culls | 0.39 ms | 0.28 ms (floor) | 1.7 ms |
| `vello_hybrid`, unchanged Scene rendered again | about 0.4 ms | 0.45 ms | not timed alone |
| `vello` (compute), full redraw | 0.85 ms (0.23 encode + 0.6 call) | 1.96 to 1.98 ms | about 3.4 ms |
| Spinext Metal, render from retained rasters, whole surface | about 2 ms | 2.80 ms | 4.76 ms |
| Spinext Metal, 640 × 400 damage | about 2.3 ms | 0.70 ms | 2.96 ms |
| Spinext Metal, rasterize the 385 fills | | | 161 ms |

The Spinext rows are preliminary s4-12 numbers, from `spinext/PROGRESS.md:438`.

### Proposed targets

These are for the Glyph scene on an M1 Max (section 4):

- **(a) From scratch:** ≤ 3 ms wall, with CPU ≤ 1 ms and GPU ≤ 2 ms. A first version may take 6 to 9 ms.
- **(b) Retained rasters, 640 × 400 damage:** ≤ 1 ms wall, with CPU ≤ 0.3 ms and GPU ≤ 0.3 ms.

## 1. Structure per frame

### 1.1 Vello, the compute renderer (`VELLO/vello`)

- **CPU per frame:**
  - Scene encoding into flat tag, point, transform and style streams (`VELLO/vello/src/scene.rs:316-326`).
  - Then `Resolver::resolve` packs everything into one scene buffer, and `RenderConfig` sizes the buffers and workgroup counts (`VELLO/vello/src/render.rs:130-208`) [V].
  - There is no per-path work on the CPU: no flattening, tiling or sorting.
- **GPU per frame:** a constant 15 to 19 compute dispatches (`render.rs:250-491`; fine at `render.rs:565` and `render.rs:601`) [V].
  - The 15 that always run: pathtag_reduce, pathtag_scan, bbox_clear, flatten, draw_reduce, draw_leaf, binning, tile_alloc, path_count_setup, path_count (indirect), backdrop, coarse, path_tiling_setup, path_tiling (indirect), and fine.
  - pathtag_reduce2 and pathtag_scan1 run only for large scenes.
  - clip_reduce and clip_leaf run only when there are clips.
  - Workgroup counts scale with tags, draws and 16 × 16 tiles (`VELLO/vello_encoding/src/config.rs:271`).
- **Batching:** all paths go through the same dispatches. Prefix-scan monoids over the tag stream give each element its path index [V, shader names].
- **Ordering:** coarse writes per-tile command lists in draw order, and fine interprets them back to front. There is no key sort [R, `research/compositing-order.md:263-293`].
- **Retention:** nothing except the image atlas (`render.rs:156-176`). The default path uses fixed-size buffers and no read-back (`render.rs:94-97`). The robust path reads a bump buffer back (`render.rs:520-522`) [V].
- **Output:** a caller-owned `Rgba8Unorm` storage texture. Each `render_to_texture` call submits once (`VELLO/vello/src/lib.rs:463-500`) [V].

### 1.2 `vello_hybrid`, now `vello_gpu` (`VELLO/sparse_strips/vello_hybrid`)

- **CPU per frame:** most of the work.
  - Each `Scene::fill_path` flattens the path and generates sparse strips, 4 pixels tall with per-pixel alpha, on one thread (`src/scene.rs:344-371`) [V].
  - At render time, a scheduler plans rounds of render passes over the layer DAG (`src/schedule/mod.rs:1-120`).
  - Then the strips are uploaded with `write_buffer_with` and the alphas as textures (`src/render/wgpu/mod.rs:2572`, `mod.rs:2718-2860`) [V].
- **GPU per frame:**
  - **Without layers:** one render pass on the target holding two instanced draws (`mod.rs:3073-3145`) [V]:
    - opaque strips, front to back with depth write;
    - alpha strips, blended with a depth test.
  - **With layers:** more rounds into atlas pages. The count scales with layer nesting and atlas space, not with path count (`schedule/mod.rs:79-95`).
  - **Damage regions:** the root pass is replayed per rectangle under a scissor (`mod.rs:3093-3104`).
  - This pin culls root strips outside the region. Upstream's successor, PR #2162, does not [R, `research/renderer-damage-findings.md:31-55`].
- **Retention:** none in the renderer. A caller may keep a `Scene`, which holds the strips, and render it again; any change means recording again [R, `research/renderer-damage-findings.md:57-64`].
- **Output:** renders directly into the caller's texture.

### 1.3 Spinel [R]

Spinel was deleted from the Fuchsia tree on 2026-10-15.

- **CPU:**
  - Path data is copied into a GPU block pool.
  - Rasters are placed into compositions as handles with layer ids.
  - Styling words are written.
  - There is no CPU flattening (`research/spinel-like-renderer.md:28-47`).
- **Raster builder, per flush rather than per path:**
  - A batch of paths is rasterized together.
  - The TTRK keys carry an 11-bit cohort field that names the raster within the flush, so the batch takes one 5-pass radix sort of up to 2^20 keys (`research/radix-sort-fuchsia.md:475-500`).
  - Several flushes can be in flight.
  - The rasters are retained and refcounted (`research/spinel-like-renderer.md:36-39`).
  - The exact dispatch count per flush is not in the repo's notes. [I] It is a constant chain.
- **Seal:**
  - Placing a raster turns it into TTCK keys. One 5-pass radix sort runs over all of them, then segmentation into per-tile runs.
  - A sealed composition can be rendered again without sorting (`research/spinel-like-renderer.md:40-41`, `research/spinel-like-renderer.md:73-84`).
- **Render:**
  - One dispatch, with one subgroup per tile, front to back by layer, running a styling VM (`research/compositing-order.md:86-105`).
  - A tile-aligned clip limits the dispatch.
- **Output:** Spinel renders to its own buffer, then copies the full extent to the caller's image on every submit (`research/renderer-damage-findings.md:358-386`).
- **Numbers:** none published [W, https://fuchsia.googlesource.com/fuchsia/+/4305907/src/graphics/lib/compute/spinel/].

### 1.4 Other renderers [W]

These were collected from the web; the URLs are as found, and none was re-verified by the author.

- **Rive Renderer**
  - CPU: per flush, lays out gradient, tessellation and path records with incrementing path ids.
  - GPU: one tessellation-texture pass, then one main pass of instanced patches. The draw count scales with changes of draw type, not with the number of paths.
  - Ordering: pixel local storage or raster-ordered views on Apple GPUs; otherwise atomics keyed by path id, or MSAA with an intersection board.
  - Numbers: none published.
  - Sources: https://skia.googlesource.com/external/github.com/rive-app/rive-cpp/+/8030252ed8dff87563393cb88aac45f9597b07e5/renderer/src/render_context.cpp ; https://rive.app/renderer
- **Skia Graphite (2025)**
  - Recorders run on worker threads.
  - Each draw gets a depth value equal to its painter's order. Opaque draws are reordered under the depth test.
  - Paths use MSAA, or a cached path atlas. A Vello-based compute atlas uses one compute pass per page.
  - Numbers: MotionMark only, about 15% over Ganesh on an M3.
  - Sources: https://blog.google/chromium/introducing-skia-graphite-chromes/ ; https://skia.googlesource.com/skia/+/main/src/gpu/graphite/ComputePathAtlas.cpp
- **Pathfinder 3**
  - CPU (or, in D3D11 mode, compute) tiles paths into 16 × 16 tiles.
  - Three GPU passes:
    - edge coverage into a mask texture;
    - solid tiles with occlusion culling;
    - masked tiles.
  - Retention: none.
  - Sources: https://github.com/servo/pathfinder ; https://nical.github.io/posts/a-look-at-pathfinder.html
- **piet-gpu (2020), Vello's predecessor**
  - Four compute kernels: bin, per-tile segments with backdrop, per-tile command lists, fine.
  - Sources: https://raphlinus.github.io/rust/graphics/gpu/2020/06/01/piet-gpu-progress.html ; https://raphlinus.github.io/rust/graphics/gpu/2020/06/13/fast-2d-rendering.html
- **Forma**
  - Stages: flatten, rasterize to pixel segments, sort, paint tiles. Backends: CPU with SIMD, and GPU with wgpu.
  - Retention: a per-tile cache skips unchanged tiles.
  - Sources: https://github.com/google/forma ; `research/renderer-damage-findings.md:245-336`.
- **Slug**
  - One quad per glyph. Curve and band data are retained; coverage is computed in the fragment shader.
  - Numbers: none seen.
  - Source: https://terathon.com/blog/decade-slug.html
- **Windfoil (arXiv, 2026)**
  - Instanced quads with per-shape row bands, in painter's order.
  - Numbers: relative to Slug only.
  - Source: https://arxiv.org/html/2610.02468v1
- **mindbrix Rasterizer**
  - Third party. It rewrites everything every frame into shared memory.
  - Its numbers are in section 2.
  - Source: https://github.com/mindbrix/Rasterizer
- **MPVG (Ganacim et al., 2014)** and **Li et al. (2016, scanline rasterization)**
  - These are the academic baselines of this line of work; their per-scene times were not retrieved.
  - Sources: http://w3.impa.br/~diego/projects/GanEtAl14/ ; https://history.siggraph.org/?p=210555

### 1.5 Further renderers and papers, 2014 to 2026 [W]

These come from a follow-up web search. Only HTML pages were read, no PDFs.

- **Euler-spiral flattening and stroke expansion** (Levien; blog posts 2019 and 2021; Levien and Uguray, HPG 2024, https://arxiv.org/html/2405.00127v2)
  - Pipeline: one compute thread per segment produces an unordered line soup, which Vello then bins into 16 × 16 tiles.
  - Times: M1 Max numbers are in section 2.
- **Li, Hou, Zhou 2016**, "Efficient GPU Path Rendering Using Scanline Rasterization" (ACM TOG 35(6); https://history.siggraph.org/?p=210555)
  - Pipeline: GPU scanline spans. Interior pixels are filled in bulk, so winding is computed only near boundaries.
  - Times: the abstract claims a 10× speedup on animated input. No per-scene ms were found.
- **Ganacim et al. 2014, MPVG** (http://w3.impa.br/~diego/projects/GanEtAl14/)
  - Pipeline: a shortcut-tree acceleration structure is rebuilt in parallel each frame, then each sample is evaluated in parallel.
  - Times: tiger precomputation 31 ms, as cited at https://raphlinus.github.io/rust/graphics/gpu/2020/06/01/piet-gpu-progress.html
- **Blend2D**, CPU (https://blend2d.com/performance.html)
  - It is the CPU speed leader. Linebender's M1 Pro comparison has `vello_cpu` often second (https://linebender.org/blog/tmil-19/).
  - Times: calls per ms on a Ryzen 7950X only. No tiger or Paris frame times.
- **ThorVG**, GL and WebGPU backends (https://www.thorvg.org/post/thorvg-v1-1-rising-the-standard)
  - Pipeline:
    - CPU transform and geometry preprocessing;
    - stencil-and-cover with tessellation;
    - batched draws and merged stencil tasks;
    - textures cached across frames.
  - Times: relative only. WebGPU is about 1.8× faster than GL on an M1.
- **Impeller**, Flutter (https://github.com/flutter/flutter/issues/123671)
  - Pipeline: CPU tessellation with convex fast paths. Stencil-then-cover was considered for concave paths. A compute tessellator exists in source.
  - Times: none.
- **WebRender**, Firefox (https://firefox-source-docs.mozilla.org/gfx/RenderingOverview.html)
  - Pipeline: paths are rasterized on the CPU by Skia into 256 × 256 blob tiles, which are retained. Picture caching retains slices across frames. The GPU only composites.
  - Times: none comparable.
- **NanoVG and NV_path_rendering**: stencil-then-cover, two GPU steps per path (https://github.com/memononen/nanovg ; https://developer.nvidia.com/gpu-accelerated-path-rendering).
  - Times: none extractable.
- **Gio compute renderer**: a port of piet-gpu's compute pipeline, opt-in (https://gioui.org/commit/d23514fd582516b).
  - Its own commits call it more expensive on low-end GPUs.
  - Current status unverified; no numbers.
- **Not covered:** no 2023 to 2025 HPG, EGSR or Eurographics paper on tile-based compute or sparse-strip 2D rasterizers was found.

**Bottom line.** No independent, like-for-like benchmark across GPU 2D renderers exists. Every cross-renderer table comes from an interested party.

**Ideas this renderer could adopt [I]:**
- WebRender's retained raster tiles and picture caching: the same bet as Spinext's retained rasters.
- Li et al.'s bulk filling of interior spans: comparable to Spinel's prefix keys (TTPK) for runs of covered tiles.
- Euler-spiral flattening, if curve quality or segment count matters.

## 2. Published speed [W]

| Renderer | Scene | Hardware, resolution | Time | Includes | Source |
|---|---|---|---|---|---|
| Vello (compute) | tiger | M1 Max, 2088 × 1600 | 1.69 ms | GPU timestamps, mean of 3000 | https://arxiv.org/html/2405.00127v2 |
| Vello | waves / mmark-120k | same | 3.09 / 19.86 ms GPU; 0.198 / 4.28 ms CPU encode | same | same |
| Vello | Paris-30k | M1 Max, 1600 × 1600 | about 5.6 ms | not stated | https://github.com/pathscale/ps-vello |
| Vello / Graphite / Rasterizer | Paris-30k | M4 Air, 2048² | 28 / 34.6 / 4.9 ms wall | not stated | https://github.com/mindbrix/Rasterizer |
| Vello / Graphite / Rasterizer | tiger | M4 Air, 2048² | 1.43 / 0.86 / 1.35 ms wall | not stated | same |
| piet-gpu | paper-1 (dense text) | Intel HD 630, 2048 × 1536 | 7.6 ms | GPU only | https://raphlinus.github.io/rust/graphics/gpu/2020/06/13/fast-2d-rendering.html |
| Pathfinder 3 | tiger / paper-1 / Paris-30k | GTX 1060 | 2.3 / 7.3 / 83 ms total (0.7 / 1.1 / 15.5 ms GPU) | includes CPU tiling | https://raphlinus.github.io/rust/graphics/gpu/2020/06/01/piet-gpu-progress.html |
| `vello_hybrid` | bunnymark, 10k images | not stated | 26 to 36 ms (Classic: 14 ms) | not stated | https://github.com/linebender/vello/issues/1427 |

**Not available:**
- Rive, Spinel, GPU Forma and Pathfinder publish no frame times of their own; Graphite publishes only MotionMark.
- No source gives an Apple-silicon time for a text-heavy UI scene.
- The Paris-30k figures for Vello disagree by about 5×. That is why section 3 measures our own scenes.

**Fastest by published evidence:**
- On complex scenes: Vello (compute) and the third-party Rasterizer.
- On simple scenes: Graphite.
- The evidence is thin, and partly self-reported by third parties [I].

## 3. Measurement on this machine

### 3.1 Setup

- **Program:** a scratch cargo package outside the repository, in the session scratchpad (`sota/hybrid-timing/`).
  - It has a copied lockfile and its own target directory, and was built with `--release --offline`.
  - Path dependencies: `spinext-core` and `spinext-testkit`.
  - Git dependencies: `vello_hybrid`, `vello_common` and `vello`, all at the pin, plus wgpu 29.
- **One workaround:** `vello`'s `wgpu` feature needs `futures-intrusive`, which is not in the local registry. A local stand-in providing only the oneshot channel was patched in. Only Vello's async robust path uses that channel, and the program never calls it.
- **Scenes:** the six multi-app scenes at 1280 × 800.
  - They are translated exactly as `spinext/crates/spinext-simd/examples/timing.rs:418-671` translates them for `vello_cpu`.
  - The output was checked by eye for both renderers; bytes were not compared.
- **Timing:** 3 warm-up frames, then medians of 20, over two runs each under the GPU lock.
  - Load average was 5.4 to 5.8 for the quoted runs and 7.2 to 8.7 for earlier ones.

### 3.2 Columns

- **build:**
  - `vello_hybrid`: `Scene::reset` plus all drawing calls, which includes CPU strip generation.
  - `vello`: reset plus encoding.
- **render call:**
  - `vello_hybrid`: `Renderer::render` into a new encoder, plus `finish` and `submit`.
  - `vello`: `render_to_texture`.
- **single-frame wall:**
  - Measured from the start of build until `device.poll(wait)` returns.
  - It includes the submit-to-completion latency of a GPU that was idle during the CPU work: about 200 µs warm and 740 µs after idle, per `research/spinext-metal-cost-audit.md:35`.
  - A pipelined loop would hide that latency.
- **GPU per frame:** wgpu timestamps were unusable for this.
  - `write_timestamp` gave zeros.
  - Compute-pass timestamps bracketing the frame gave 26 to 170 µs. Passes with no dependency between them may overlap, so those values were not trusted.
  - Instead, GPU time was taken from throughput:
    - `vello_hybrid`: N renders were pre-encoded and submitted together; GPU time is (T16 − T1)/15, median of 7.
    - `vello`: N calls were timed back to back. The CPU share per call (0.6 ms) is below the result, so the slope is GPU-bound.
  - Both GPU figures include a fixed cost per command buffer.

### 3.3 Results: `vello_hybrid`

All times are in µs; each cell is the range over two runs.

| Scene | Case | build | render call | CPU | wall | GPU per frame |
|---|---|---|---|---|---|---|
| Glyph | full | 2971 to 2978 | 377 to 470 | 3364 to 3431 | 4713 to 4859 | 458 to 555 |
| Glyph | 640 × 400 region | 2974 | 406 to 456 | 3359 to 3454 | 4732 to 4811 | 368 to 370 |
| Glyph | 640 × 400 region, culled | 1340 to 1383 | 359 to 430 | 1757 to 1768 | 3128 to 3157 | 283 to 368 |
| Glyph | 32 × 32 region | 2951 to 2961 | 359 to 442 | 3324 to 3352 | 4677 to 4743 | 276 to 277 |
| Glyph | 32 × 32 region, culled | 39 to 44 | 304 to 345 | 354 to 385 | 1648 to 1718 | 279 to 283 |
| Line | full | 2947 to 2973 | 415 to 427 | 3372 to 3391 | 4678 to 4731 | 392 to 544 |
| Paragraph | full | 2974 to 3001 | 333 to 378 | 3320 to 3420 | 4664 to 4705 | 450 to 454 |
| Glyph rounded (3 layers) | full | 3041 to 3058 | 638 to 689 | 3716 to 3730 | 6430 to 6504 | 947 to 951 |
| Glyph rounded | 640 × 400, culled | 1422 to 1432 | 690 to 723 | 2104 to 2159 | 4701 to 4746 | 767 to 779 |

- **Damage rectangles:** they are `timing.rs`'s: 640 × 400 at (427, 267), and 32 × 32.
- **"Culled":** the caller records only the instances that meet the rectangle, all under `push_clip_rect`.

Observations:

1. **A full redraw is CPU-bound:** 3.0 ms of single-threaded strip generation against about 0.5 ms of GPU.
   - The build time is the same for 2223, 209 or 194 drawing calls, so it scales with the outline geometry drawn.
   - Every glyph instance is re-flattened every frame. Spinext's rasterize-once, place-many split is what avoids this.
2. **A region alone saves only about 0.1 ms of GPU,** and none of the CPU time.
3. **Fixed floors:** about 0.28 ms of GPU and 0.3 to 0.35 ms of CPU per frame, however small the frame.
4. **Clip layers double the GPU time.**

### 3.4 Results: compute Vello, full redraw

All times are in µs.

| Scene | encode | render call | CPU | wall | GPU per frame |
|---|---|---|---|---|---|
| Glyph | 227 to 228 | 602 to 616 | 829 to 876 | 6892 to 7390 (min 4471) | 1955 to 1983 |
| Line | 191 to 200 | 566 to 573 | 747 to 781 | 3320 to 3386 | 1203 to 1213 |
| Paragraph | 200 to 206 | 616 to 618 | 810 to 817 | 3369 to 3427 | 1258 to 1265 |
| Glyph rounded | 228 to 235 | 594 to 648 | 837 to 874 | 3487 to 3572 | 2041 to 2089 |
| Line rounded | 195 to 199 | 602 to 609 | 791 to 812 | 3386 to 3423 | 1351 to 1364 |

- **Plain Glyph wall is an outlier.** Its wall time was 4.5 to 7.4 ms, while Glyph rounded took 3.5 ms. Plain Glyph is the first scene measured. [I] It most likely still includes warm-up; its GPU figure is stable.
- **GPU time scales with path count:** 2223 paths take 2.0 ms against 1.2 ms for 209 paths.

### 3.5 What the numbers do and do not say

**They say:**
- How the reference D-28 names performs, at our pin, on our scenes.
- How compute Vello performs at the same revision.

**They do not say:**
- How today's upstream `vello_gpu` performs. It is moving coverage computation to compute shaders [W, https://linebender.org/blog/tmil-24/], and has dropped this pin's culling.
- How either Vello does on strokes, large paths or deep nesting.
- Quiet-machine values: CPU times may fall 10 to 30% on an idle machine [I].
- Anything about presentation to a surface.

## 4. Targets for Spinext's Metal renderer

The scene is Glyph, 1280 × 800, on an M1 Max.

### (a) From scratch: all 385 fills rasterized, 2223 instances composited

- **The references:**
  - `vello_hybrid`: about 4.7 ms waited (3.4 ms CPU, 0.5 ms GPU).
  - Vello: about 3.4 ms (0.85 ms CPU, 2.0 ms GPU).
- **Target: ≤ 3 ms wall, CPU ≤ 1 ms, GPU ≤ 2 ms.** A first version within 2 to 3× would be 6 to 9 ms; today's rasterize alone takes 161 ms.
- **Why this is plausible [I]:**
  - Spinext rasterizes 385 fills, not 2223 paths.
  - Compute Vello flattens, bins and composites 2223 paths in 2 ms of GPU.
- **Uncertainty: ±50%.** Spinext adds a radix sort over 5k to 17k composition keys.

### (b) Retained rasters, 640 × 400 damage

- **The references:**
  - `vello_hybrid` with the caller culling: 3.1 ms waited (1.76 ms CPU).
  - `vello_hybrid` re-rendering an unchanged Scene: about 0.4 ms CPU plus 0.45 ms GPU.
- **Target: ≤ 1 ms wall, CPU ≤ 0.3 ms, GPU ≤ 0.3 ms.** Today: 2.96 ms wall, 0.70 ms GPU.
- **Why this is plausible [I]:**
  - The audit's fixed costs are 3.4 µs per dependent pass and 1.5 µs per dispatch (`research/spinext-metal-cost-audit.md:35-40`).
  - So a constant chain of 10 to 15 dispatches in one command buffer costs under 0.1 ms.
  - The rest is the sort and composite over about a quarter of the tiles.
- **Uncertainty: ±2×.** The unknowns are the sort's fixed cost and the latency of a waited command buffer.
- **Stretch goal:** a 32 × 32 damage in ≤ 0.3 ms of GPU, which beats `vello_hybrid`'s 0.28 ms floor.

### Structural rules the best implementations follow and Spinext breaks

Spinext's figures are from `research/spinext-metal-cost-audit.md:23-40`.

1. **A constant dispatch or pass count per frame, whatever the path count.**
   - Vello: 15 to 19 dispatches.
   - `vello_hybrid`: one pass and two draws per round.
   - Spinel: one chain per flush.
   - Pathfinder: 3 passes.
   - Spinext: 48 dispatches per fill, and 45 per render.
2. **Paths are batched with their identity carried in the data:** a monoid-scanned path index in Vello, the cohort bits in Spinel's sort key.
   - Spinext: a chain of dispatches per fill.
3. **No CPU waits or read-backs in the middle of a frame;** indirect dispatches are sized from GPU-made counts.
   - Spinext: 4 read-backs per fill, and a wait per pass.
4. **Output goes directly into the caller's texture.**
   - Spinext: copies the whole 4 MB target every render (161 µs).
5. **Buffers are persistent, and uploads track what changed.**
   - Spinext: 14 new buffers per render, re-uploaded tables, and the whole pool re-uploaded after any raster change.
6. **Few encoders and command buffers.**
   - Spinext: one encoder per dispatch.
7. **Not a rule: the opportunity.** Neither Vello renderer retains rasters. Retained rasters plus damage-bounded place, sort and composite can beat both, but only if rules 1 to 6 keep the fixed cost per frame under about 0.2 ms.

**Ideas worth adopting from the others [I]:**
- Spinel's cohort field: batch rasterization of all fills in one sort.
- Vello's single recording with indirect dispatches.
- `vello_hybrid`'s front-to-back opaque occlusion.
- Graphite's and `vello_hybrid`'s depth-ordered opaque culling.
