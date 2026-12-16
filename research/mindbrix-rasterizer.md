# mindbrix Rasterizer: how it works, how far its speed table goes, and what it means for Spinext

Date: 2026-12-16.

**Why this note exists.** The owner had not known of Rasterizer and found its published numbers impressive (Paris-30k in 4.9 ms on an M4 Air at 2048², against 28 ms for Vello and 34.6 ms for Skia Graphite). `research/gpu-2d-state-of-the-art.md` sections 1.4 and 2 had only a few lines on it, copied from its README. This note reads the source and the benchmark harness, says what the table does and does not establish, and compares the design with design/007.

No tracked file other than this one was changed. Nothing was built or run; no GPU was used.

**Tags:**
- **[S]**: read in source at the pinned commit below.
- **[W]**: read on the web at the URL given.
- **[I]**: inference by the author.
- **[U]**: could not be verified.

**Pin.** `RA/` is a shallow clone of `https://github.com/mindbrix/Rasterizer` at commit `2be4bc165fb9b04cfc4f8d792ba3b5e071bda3e3` (committed 2026-10-15 19:04 UTC, "Mutable scenes"), in the session scratchpad. Paths below are relative to `RA/`. `CORE/` stands for `RA/Package/Sources/RasterizerCpp/include/`.

## 0. Answers

1. **Licence: MIT, and everything is open.** Renderer, shaders, demo apps, PDF and SVG loaders, test scenes and the benchmark harness are in one repository (section 1). The MIT licence is recent: until 2026-10-10 it was a "personal use" zlib-style licence.
2. **What it is.** A *CPU-binned, raster-pipeline* renderer. The CPU, on all cores, flattens and transforms every large path each frame, bins its segments into 16-pixel-high bands, sorts them by x, and computes the winding at each span boundary. The GPU only evaluates coverage inside edge cells (instanced quads with additive blending into a float texture) and then fills cells with colour, using the depth buffer to cull overdraw under opaque interiors. Nothing is retained on the GPU; geometry pre-quantization is retained on the CPU (section 2).
3. **The table.** It is a real, reproducible, self-contained harness, which is more than most published comparisons. But it reports *wall time of serialized frames* on a 10-core laptop where Rasterizer uses every CPU core and the competitors' CPU work is single-threaded; it reports no GPU-only comparison; the author ran it; and it was not reproduced independently. Its Vello figures are roughly consistent with Vello's own M1 Max figure once GPU size and resolution are allowed for [I] (section 4).
4. **For Spinext.** It is a different family (CPU binning plus fragment-shader coverage, no GPU sort, no retained rasters, approximate coverage). Two ideas transfer: rejecting covered interiors as solid spans before any per-pixel work, and front-to-back early rejection under opaque content. It gives up everything Spinext requires beyond raw full-redraw speed: retained rasters, damage-limited frames, and a byte-exact CPU reference (section 5).

## 1. Facts: location, licence, what is open

- **Repository:** `https://github.com/mindbrix/Rasterizer`, author Nigel Timothy Barber (copyright lines in every file, e.g. `CORE/Rasterizer.hpp:2`) [S].
  - GitHub reports it created 2018-10-16, last pushed 2026-11-19, about 7,640 commits on the default branch, 351 stars, 8 forks [W, `https://api.github.com/repos/mindbrix/Rasterizer`, read 2026-12-16].
  - The last commit on the default branch is 2026-10-15, and the README benchmark table was switched to M4 Air numbers that day ("Use M4 Air benchmark numbers") [W, `https://api.github.com/repos/mindbrix/Rasterizer/commits`].
- **Licence:** `LICENSE.txt` is the MIT License, copyright 2025 Nigel Timothy Barber [S]. Its history: added 2025-08-20, changed to a "personal use zlib" licence 2025-08-24, changed to MIT 2026-10-10 [W, commits API with `path=LICENSE.txt`]; `CHANGELOG.md` records the same change under 0.1.0 [S].
  - Bundled third-party code: NanoSVG (`CORE/nanosvg.h`) and xxHash (`CORE/xxhash.h`), each under its own permissive licence [S, README "Credits"]. No patent statement was found [U as to patents].
- **What is in the repository** [S]:
  - Renderer core, header-only C++17: `CORE/Rasterizer.hpp` (2,099 lines: scene model, CPU binning, buffer layout), `CORE/Rasterizer.h` (constants), `CORE/RasterizerRenderer.hpp` (118 lines: per-frame threading), `CORE/Shaders.metal` (855 lines: all GPU code).
  - Metal encoder and API: `Package/Sources/RasterizerObjC/RasterizerLayer.mm` (535 lines: pipelines and render passes), `RasterizerAPI.mm`, `RasterizerView.mm`; Swift helpers in `Package/Sources/RasterizerSwift/`.
  - Loaders: an own PDF parser `CORE/RasterizerPDF.hpp` (3,885 lines, multithreaded), SVG via NanoSVG (`CORE/RasterizerSVG.hpp`), Core Text (`CORE/RasterizerCoreText.hpp`), Core Graphics reference renderer (`CORE/RasterizerCG.hpp`).
  - Demo apps: macOS (`Rasterizer/`, `Rasterizer.xcworkspace`) and iOS (`RasterizeriOS/`).
  - Test scenes: 20 files in `TestFiles/` (tiger, Paris 30K, london-rail, spoorkaart, 6000-DRG, pathological and others, SVG and PDF), up to 11 MB each.
  - Benchmark: `Benchmarks/bench.sh` (one 2,200-line zsh script that writes the harness sources, Rust and Objective-C++, into `Benchmarks/build/`) and `Benchmarks/README.md` with the reference results.
  - No unit tests and no golden-image tests were found; the harness has a "quality pass" that diffs each library's PNG against Rasterizer's (`Benchmarks/bench.sh:1438-1449`, `rsdcompare`) [S].
- **Dependencies:** Metal, Foundation, QuartzCore, Core Graphics and Core Text; macOS 14 or iOS 13 (README badge) [S]. Images need tier 2 argument buffers and clip paths and blend modes need framebuffer fetch, so Apple GPUs (`RasterizerLayer.mm:143-150, 318-331`) [S].
- **Author's public writing:** the README's "How it works" section (about ten lines) and a Show HN thread, "Rasterizer: A GPU-accelerated 2D vector graphics engine in ~4k LOC", posted by `mindbrix` on 2025-09-01, 169 points, 56 comments [W, `https://hacker-news.firebaseio.com/v0/item/45090553.json`; thread at `https://news.ycombinator.com/item?id=45090553`, read via `https://hn.svelte.dev/item/45090553`].
  - In that thread the author says he chose the traditional raster pipeline over compute for portability, solves quadratics in fragment shaders, uses the depth buffer for opaque interiors, and has worked on it on and off for over ten years [W]. No talk, paper or blog post was found [U].
  - No third-party benchmark or analysis of it was found by web search [W, searches 2026-12-16].

## 2. The pipeline as written

### 2.1 Scene model and what is retained (CPU only)

- A `Scene` is a list of `Draw`s (path, transform, paint, stroke width, flags, optional clip rect and clip path, blend mode); a `SceneList` holds scenes with their own transforms and clips (`CORE/Rasterizer.hpp:543-818`) [S].
- `Geometry::cubicTo`/`quadTo` demote nearly flat curves to lines and nearly quadratic cubics to quadratics as the path is built (`Rasterizer.hpp:315-345`) [S].
- **Prepare, once per scene change** (`Scene::Scratch::prepare`, `Rasterizer.hpp:613-770`) [S]:
  - Draws are validated, each fill's geometry is hashed with xxHash, and identical geometries are deduplicated, in parallel by hash bucket.
  - For each unique fill geometry it writes "P16s": the path flattened to quadratics in its own bounding box, quantized to 16-bit coordinates (0 to 32767), plus per-4-segment counts (`P16Writer`, `Rasterizer.hpp:1700-1754`; `Point16`, `:257-263`).
  - It also writes per-draw cumulative cost weights used to split the next frames across threads.
  - Changing only a draw's transform, colour, width or blend mode does not re-prepare (`Scene::update`, `Rasterizer.hpp:594-606`).
- **Nothing is retained on the GPU.** The README says so explicitly and the code agrees: each frame rewrites one shared-storage `MTLBuffer` (double-buffered) and creates a new colour texture (`RasterizerLayer.mm:285-300`; `RasterizerRenderer.hpp:10-37`) [S]. The only GPU-side caches are image textures and the images argument buffer (`RasterizerLayer.mm:10-66, 336-363`).
- Text: Core Text glyph outlines become paths, shared per glyph within a load (`GlyphCache`, `RasterizerCoreText.hpp:16, 105`), then deduplicated by prepare. There is no glyph raster atlas [S].

### 2.2 CPU, per frame

`RasterizerRenderer::renderList` (`CORE/RasterizerRenderer.hpp:50-87`) [S]:

1. **Threads.** It keeps one `Context` per online CPU (`sysconf(_SC_NPROCESSORS_ONLN)`, `:41-44`), so 10 on an M1 Max or a 10-core M4 Air. Each frame uses enough of them for about 100 µs of work each, judged from the previous frame, at least 2 and all on the first frame (`:46-52`).
2. **Split.** The draw list is cut into contiguous ranges of equal prepared weight (`writeDivisions`, `:89-109`); `dispatch_apply` runs `Context::drawList` on each range in parallel (`:60-64`).
3. **Per draw, in `Context::drawList`** (`Rasterizer.hpp:951-1083`) [S]:
   - Concatenate transforms, compute device bounds, cull against the viewport and the clip rect; skip invisible draws.
   - Write the draw's premultiplied colour into a colour table (one texel per path) and a `PathData` record (transform, clip inverse, gradient or image transform, width).
   - **Strokes** (width ≠ 0): the `Outliner` flattens the path into line and quadratic pieces in device space, one GPU instance per piece with links to its neighbours for joins; strokes wider than 4 px that are opaque and unclipped also emit opaque interior quads (`:1044-1060`, `:1756-1810`).
   - **Small fills ("molecules")**: when device area per path element is below 256 px (`kMoleculesPixelsPerEdge`), the draw emits one instance whose cell is its device bounding box, allocated in the accumulation atlas, and the GPU transforms the retained P16s itself. The CPU cost is per draw, not per segment (`:1061-1070`).
   - **Large fills**: the `CurveIndexer` transforms and flattens the whole path into device-space lines, or monotone quadratics when curvature is large enough, clipped vertically to the clip (`:1071-1078`, `:1517-1595`). Each segment is split into 16-pixel-high "fat lines" (`kfh = 16`, `Rasterizer.h`), giving per-band samples (x range and signed vertical cover).
   - `writeSegmentInstances` (`:1175-1237`) then, per band: radix-sorts the samples by x (`radixSort`, `:1149-1173`), sweeps them accumulating winding, and at every gap where the winding is integral emits either an **edge cell** (an x range holding segments, with the winding entering it from the left, allocated in the accumulation atlas) or a **solid cell** (an interior span the fill rule says is covered). Solid cells of opaque, unclipped, normal-blend fills go to a separate opaque list.
   - Clip paths are binned the same way into clip-mask cells (`writeClipMask`, `:1110-1127`).
4. **Atlas allocation.** Edge cells are packed into horizontal strips of heights 8, 16, 32 and so on in an accumulation texture the size of the drawable; when it fills, a new "pass" begins (`Allocator`, `:901-931`). Passes from all threads are grouped so that each group's rows fit in the texture, with at most 200,000 edge instances per group (`coalescePasses`, `:1911-1930`).
5. **Write.** After sizing (`resizeBuffer`, `:1861-1883`), the opaque list, gradient strips, *all P16s of all scenes* and each context's segments, edge records and instances are copied into the shared buffer, again in parallel per context (`writeContextToBuffer`, `:1959-2097`), with a list of typed entries for the encoder (`writeEntries`, `:1932-1957`).

**Per-frame upload size** [S for the record sizes, I for totals]: segments are 16 bytes, edge records 8 bytes (one per two segments, or per four P16 segments), instances 32 bytes, opaque cells 28 bytes, `PathData` 84 bytes per path, a colour texel per path, 256 bytes per gradient, plus every scene's P16s at 4 bytes per point whether or not visible. For a 50,000-path document that is several MB per frame [I; not measured].

### 2.3 GPU passes

All GPU work is vertex and fragment work in render passes; there are no compute kernels (`RasterizerLayer.mm:111-239`, `CORE/Shaders.metal`) [S]. Per frame (`RasterizerLayer.mm:249-535`):

1. **Drawable pass, opaques.** Opaque solid cells (and wide opaque stroke interiors) are drawn as instanced quads in reverse draw order with depth write on and depth test "greater"; each path's depth is its index over the path count (`:132-141, 437-456`; `Shaders.metal:208-290`). Later (higher) content therefore occludes earlier content and fragments under opaque interiors are rejected by the depth test.
2. **Per group: an edges pass, then instances.** The edges pass targets an `R32Float` accumulation texture with additive blending (one, one), limited to the rows the group uses (`:214-236, 380-389, 457-487`).
   - Four pipelines: `fast_edges` and `quad_edges` (two device-space segments per instance, lines or monotone quadratics), `fast_molecules` (four P16 lines per instance, transformed in the vertex shader) and `quad_molecules` (one P16 quadratic per instance) (`Shaders.metal:293-512`).
   - Each instance is a quad from the leftmost x of its segments to the right edge of its cell; each fragment adds the signed coverage of its segments for that pixel (`lineWinding`, `monotoneQuadraticWinding`).
   - Then a drawable pass draws the group's instances: edge cells sample the accumulation texture, add the entering winding, apply non-zero or even-odd, and multiply by the paint; solid cells return coverage 1; stroke pieces compute coverage from distance (`instances_vertex_main`, `fillCoverage`, `instanceColor`, `Shaders.metal:526-745`). These use hardware premultiplied source-over blending with depth test on and depth write off, so translucent content under later opaque interiors is also rejected.
3. **Pass count** depends on the number of atlas groups, which depends on total edge-cell area and edge count, plus switches for clip masks; each edges pass forces a render-pass switch with a store and reload of the drawable, depth and clip attachments (`RasterizerLayer.mm:396-410`) [S]. Small scenes need one edges pass and two drawable passes [I].

### 2.4 Coverage, curves and precision

- **Coverage is approximate, not exact area.** `awinding` (`Shaders.metal:144-159`, comment and function) computes a signed-area inverse lerp of the segment across the pixel's vertical window and then applies a slope-dependent filter; the comment describes it as compensating for corner distance by line slope [S]. `dwinding` (a distance variant, `:136-142`) is defined but has no caller in the file [S]. For a single straight edge this is close to box-filter area, but it is not exact area coverage and there is no claim that it is [I].
- **Curves:** quadratics are kept as curves to the GPU when curvature times scale is large enough; the edge fragment shader solves the quadratic for the pixel's window (`monotoneQuadraticWinding`). Cubics are converted to quadratics on the CPU (`GeometryWriter::Cubic`, `Rasterizer.hpp:1253-1279`). Strokes on curves compute distance to the quadratic with a closed-form cubic solve per fragment (`sqBezier`, `Shaders.metal:105-133`, adapted from a cited Shadertoy).
- **Strokes** are not converted to fills: each line or quadratic piece is an instance whose quad is expanded by width and miter in the vertex shader, and the fragment computes a distance-based coverage with caps and joins (`Shaders.metal:549-664, 684-730`) [S]. Overlapping pieces of one stroke blend over each other [I: the join logic trims overlap at shared endpoints, but self-overlap of a stroke is not unioned, so translucent self-overlapping strokes can double-blend; not tested].
- **Output precision:** the drawable is `BGRA8Unorm` with no colour space set (`RasterizerLayer.mm:119-121`), and every draw blends into it in fixed-function 8-bit blending [S]. Per-draw rounding therefore accumulates across overlapping layers; winding is accumulated in 32-bit float [S]. Gradients are 64-entry lookup strips (`kColorTextureWidth`, `Rasterizer.hpp:439-480`) [S].
- **Clipping:** rectangular clips are analytic, soft-edged in the fragment shader via an inverse clip transform (`instanceColor`, `Shaders.metal:731-733`); clip paths are rendered into an `R8Unorm` mask attachment within the drawable pass and read back with framebuffer fetch (`:745-756, 846-855`; `RasterizerLayer.mm:152-212`) [S].
- **Blend modes:** all Core Graphics modes, in the shader via framebuffer fetch (`Shaders.metal:758-838`) [S].
- **Limits** [S]: 20-bit path index per frame (`kPathIndexMask = 0xFFFFF`, about one million draws); 20-bit segment indices per edge record within a context; P16 quantization to 1/32767 of a molecule's bounding box (only used for small device areas); radix sort used for bands of 33 to 65,535 samples, `std::sort` otherwise.

### 2.5 Five-line summary

1. Prepare (on change): hash and dedupe fill geometry; pre-flatten each to 16-bit quadratics.
2. Per frame, CPU on all cores: transform, cull, flatten every large fill and stroke; bin fill segments into 16-px bands, radix-sort by x, sweep winding into edge cells and solid spans.
3. Copy everything (plus all P16s) into one shared buffer; no GPU-resident state.
4. GPU: opaque spans front-to-back with depth; edge cells accumulate float winding additively in an atlas texture; then cells are filled and blended in draw order with depth rejection.
5. 8-bit output, approximate analytic coverage, curves solved in fragment shaders.

## 3. What explains its speed [I unless marked]

- **Most of the binning work is moved to the CPU, and the CPU work is parallel across all cores.** Vello's coarse stages (binning, tile allocation, path-to-tile, backdrop) run on the GPU; here the equivalent band sort and backdrop sweep run in C++ on 10 threads with cache-friendly per-band radix sorts [S for the threading; I for the comparison].
- **Interior spans never reach per-pixel coverage work.** A band's covered interior becomes one solid cell; only edge cells are rasterized into the accumulation texture. For maps and drawings, most pixels are interior or empty.
- **Opaque interiors kill overdraw early.** Opaque solid cells are drawn first, front to back, with depth writes; every later fragment underneath (edge cells, translucent cells, strokes) is rejected by early depth test. Large documents with many stacked opaque fills (maps, CAD) benefit most. The author names this in the HN thread [W].
- **Small paths cost the CPU almost nothing per segment.** Glyph-sized fills reuse pre-quantized, deduplicated P16 geometry; the GPU transforms it in the vertex shader.
- **Tile-based GPU features.** Fixed-function blending, depth testing on Apple's tile memory, framebuffer fetch for clip masks and blend modes. These are strengths of the raster pipeline on Apple GPUs that compute renderers forgo.
- **Coarse curves.** Quadratics solved per fragment mean fewer segments to bin than full flattening to lines.

## 4. The speed claims

### 4.1 What the table measures [S]

- **Scenes:** the 20 files in `TestFiles/`. Each is loaded by Rasterizer's own SVG or PDF parser, then exported as a neutral binary dump ("RSD") that the Vello and Skia harnesses replay, so all libraries draw the same parsed geometry (`Benchmarks/bench.sh:91-110, 1469-1580`).
- **Hardware and size:** MacBook Air M4, 2048 × 2048, offscreen (`Benchmarks/README.md`, "Reference results (2026-10-15 ...)"). GPU core count of that Air is not stated [U]; M4 Air models have 8 or 10 GPU cores [I].
- **Timing:** frames are serialized: build, submit, wait for completion. "Wall" is from the start of the frame's CPU work to GPU completion. 3 warm-up frames, then 30 timed frames per run (`FRAMES=30`, `bench.sh:44`), 3 rounds interleaving libraries; the table reports the best of the three round medians (`bench.sh:25-33`; `Benchmarks/README.md`).
  - Rasterizer also records Metal GPU time (`GPUEndTime - GPUStartTime`, `bench.sh:885`), but the README reports wall only.
- **What wall includes:**
  - Rasterizer: `renderList` (CPU binning on up to all cores) plus encoding plus GPU. It *excludes* `SceneList::prepare` (hashing, dedupe, P16 generation), which is done once before timing (`bench.sh:860-862`).
  - Vello (0.11, compute, area AA, wgpu on Metal): per frame, a single-threaded rebuild of the `vello::Scene` from the dump with CPU culling, then `render_to_texture`, then `device.poll(wait)` (`bench.sh:1640-1660`). "Vello retained" encodes once and only appends with a transform per frame.
  - Skia Ganesh and Graphite (skia-safe 0.153.3, prebuilt binaries, analytic AA, no MSAA by default): per frame recording plus flush and submit and wait (`bench.sh:1725-2020`). The README says Skia's frames are dominated by single-threaded CPU recording.
- **Vello was modified:** `vello_encoding` 0.11.0 is patched to make its fixed GPU buffer sizes 16 times larger (`bench.sh:2120-2142`), because the stock sizes overflow on the large PDFs. Whether larger buffers cost Vello GPU time is not established [U].
- **Reproducibility:** good in principle. The script pins Rust 1.99.0, checksums the Vello crate, downloads prebuilt Skia, compiles the shaders from the checkout, and records machine and versions in `info.txt`. Results directories are gitignored, so the raw `runs.jsonl` behind the README table is not in the repository [S]. Nobody else is known to have run it [W, search found nothing].

### 4.2 Is its Vello figure representative?

- Vello's own README gives Paris-30k at about 177 fps (about 5.6 ms) at 1600 × 1600 on an M1 Max [W, `https://github.com/linebender/vello`; also `research/gpu-2d-state-of-the-art.md` section 2]. Vello's HPG 2024 paper gives tiger at 1.69 ms GPU on an M1 Max at 2088 × 1600 [W, `https://arxiv.org/html/2405.00127v2`].
- Scaling [I]: 2048² has 1.64 times the pixels of 1600²; an M1 Max has 32 GPU cores against 8 or 10 on the Air; an M4 core is faster than an M1 core by some factor not checked here [U]. That puts an expected Paris-30k time on the Air in the high teens to high twenties of ms, so the table's 24.6 ms (retained) to 28.1 ms (rebuilt) is **plausible, not obviously sandbagged**.
- Tiger at 1.43 ms on the Air against 1.69 ms GPU on an M1 Max is, if anything, generous to Vello [I], suggesting tiger is dominated by fixed costs on both.
- The author's own M4 Max geometric means (Vello 3.42×, Skia Graphite 4.83×) are wider than on the Air (`Benchmarks/README.md`) [S]. He attributes this to Rasterizer doing more of its work on the GPU; equally, on the Max all of its CPU threads are faster performance cores [I].

### 4.3 Established, inferred, uncheckable

- **Established [S]:** the harness exists, is complete, replays identical geometry, and its method is as described above. Rasterizer is designed to do the heavy coarse work on many CPU threads, and the comparison is wall time, so it includes that advantage.
- **Inferred [I]:**
  - The comparison measures *systems*, not GPU renderers: Rasterizer with all CPU cores against libraries whose CPU work is single-threaded. On a frame that is GPU-bound for Vello (Paris on the Air) the large ratio is likely real; on CPU-bound frames the ratio partly reflects threading.
  - Excluding `prepare` is fair against Vello retained (which also excludes its build) but not against rebuilt Vello; the gap between Vello and Vello retained is small on the big files (28.1 against 24.6 ms on Paris), so this does not change the picture.
  - Serialized frames with 30 samples at short durations are sensitive to GPU clock ramping, which the README itself warns about (2 to 3 times slower with other GPU work).
  - Output quality is not equal: Rasterizer's coverage is an approximation and 8-bit; Vello's area AA is exact-area-like per segment. The harness diffs images but the README table does not report the differences.
- **Cannot be checked without running it [U]:** the numbers themselves; GPU-only times for each library; the effect of the 16× Vello buffers; how it behaves on an M1 Max with 8 performance and 2 efficiency cores; and its times on Spinext's scenes.

### 4.4 Why tiger is different [I]

- Tiger is 301 draws, many of them strokes and large curved fills, at 2048².
- Rasterizer has fixed per-frame costs that do not shrink with the scene: at least two `dispatch_apply` rounds over at least two threads, a new colour texture, a buffer copy, at least three render passes (opaques, edges, instances) each storing and reloading attachments, and a serialized command buffer.
- Its per-segment costs land on the CPU for every large fill (flattening, banding, sorting each frame) and on the fragment shader for curved strokes (a cubic solve per fragment in `sqBezier`). Tiger's large fills are not molecules, so none of the P16 shortcut applies.
- Its scaling advantages (threads, interior spans, depth culling, molecule reuse) grow with path count. With 301 paths they cannot amortize the floor, so Graphite, which caches and batches well on small scenes, wins (0.86 ms), and Vello and Rasterizer are level (1.43 against 1.35 ms).
- On Paris-30k and larger, the per-path work dominates; Rasterizer spreads it across cores and culls hidden pixels, while Vello's GPU coarse stages and Skia's single-threaded recording scale with path count.

## 5. What it means for Spinext

### 5.1 Same or different family?

**Different family [I].** Spinext (design/007) is Spinel-shaped: retained rasters, per-tile keys, a GPU radix sort, and a per-pixel composite kernel, all in compute, with a CPU reference that must match the GPU byte for byte. Rasterizer is closer to a CPU scanline-band renderer (in the line of Li et al. 2016, see `research/gpu-2d-state-of-the-art.md` section 1.5) whose per-pixel stage runs in the raster pipeline. Its sort is on the CPU, per band, per path; it has no global sort and no retained rasters.

### 5.2 Ideas worth adopting

1. **Solid interior spans before per-pixel work.** Its sweep emits covered interior runs as single cells, so only edge pixels get coverage computation. Spinext's equivalent is Spinel's prefix-key (TTPK) handling of runs of fully covered tiles; Rasterizer is evidence that doing this aggressively pays on maps and drawings. Applies to full redraws and to rasterizing changed rasters.
2. **Front-to-back opaque rejection.** Depth-tested opaque spans make hidden content free. In a compute composite the analogue is to stop a pixel's (or tile's) layer walk once an opaque full-coverage layer is reached from the top, or to cull keys under an opaque solid tile before the sort. This applies to *retained* frames too, since composite cost scales with the layers a damaged tile holds.
3. **Use all CPU cores for whatever CPU work remains.** Its per-frame CPU work is split by measured cost into contiguous draw ranges and run with `dispatch_apply`. design/007 aims to keep the CPU near idle, which is better, but any CPU stage that remains (encoding, reference checks) should not be single-threaded.
4. **Pre-quantized, deduplicated geometry for small paths.** Its P16 molecules are the same bet as Spinext's rasterize-once, place-many split for glyphs, but done at the geometry level. Confirms the direction rather than adding something new.
5. **Measurement method.** One self-contained script that builds all competitors and replays identical geometry is a good model for Spinext's own comparison (design/007's p1 timing program does part of this).

Not worth adopting [I]: the approximate `awinding` coverage (incompatible with byte-exact output), fixed-function 8-bit blending per draw, and rewriting all geometry every frame.

### 5.3 What it gives up that Spinext requires

- **Retained rasters and damage-limited frames:** none. Every frame redraws the whole target from scratch; the GPU holds no state; even P16s are recopied every frame. A frame where one glyph changes costs the same as a full redraw [S].
- **Byte-identical CPU reference:** none. Its CPU reference is Core Graphics, compared by eye or PNG diff; its coverage is an approximation evaluated in fragment shaders with hardware interpolation and blending, which is not reproducible bit for bit on a CPU without emulating the GPU [S for the design; I for reproducibility].
- **Portability and Forma compatibility:** it depends on Apple-specific features (framebuffer fetch, tile memory, tier 2 argument buffers) [S]. Its CPU cost on a phone-class or Fuchsia-class CPU would be a larger share of the frame [I].
- **No CPU-idle frames:** large scenes need several ms of CPU across all cores each frame [I, from design; not measured].

### 5.4 Where Spinext competes with it

Only on a full redraw of a large scene. On a full redraw of a 50,000-path document Rasterizer's published wall time on an M4 Air (4.9 ms) is a fair bar to keep in mind, with the caveats in 4.3. On retained or damage-limited frames Spinext's design should win by construction, since Rasterizer has no such mode [I].

## 6. Measuring it here (not done; needs the owner's approval)

- **Build requirements:** Xcode with the Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`), clang, python3, curl, Rust via rustup (pinned 1.99.0). The first Skia build downloads prebuilt binaries from `github.com/rust-skia/skia-binaries`; Vello's crate is fetched from crates.io (`bench.sh:17-20, 2120-2127`) [S]. The script writes only under `Benchmarks/build/` in its own checkout.
- **Cost on this machine:** a full run builds Skia twice, Vello and the harness, then times five configurations over 20 files, three rounds each, using the GPU; it would collide with the other agents' timing work and must be scheduled under the GPU lock [I].
- **Feeding Spinext's scenes:** two routes [I]:
  1. Write SVG or PDF files from Spinext's scenes and drop them in its `TestFiles/`; simplest, but text would need to be outlines, and its parser decides what is supported.
  2. Write its RSD v1 dump format directly (specified in the header comment of `rabench.mm`, `bench.sh:97-103`) and add an `rabench` mode that loads a dump rather than parsing a file; that needs a small patch to the generated harness.
  Either way, also run it at 1280 × 800 to match `research/gpu-2d-state-of-the-art.md` section 3 and report its GPU time beside wall.
- **Licence:** MIT permits copying, modifying and running it, including a patched harness, with the copyright notice kept. Its test files carry their own, unstated provenance (maps and drawings by third parties) [U]; they should not be copied into this repository.
- **What it would settle:** its GPU-only time on an M1 Max against compute Vello on the same scenes, its wall time with its thread count capped (`--contexts 1` exists for this, `bench.sh:23`), and its output against Spinext's CPU reference.
