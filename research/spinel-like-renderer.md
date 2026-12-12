# Notes: a Spinel-like renderer built for subgraph reuse ("Spinext")
Status: Working notes, not a design; nothing here is approved or
scheduled · Date: 2026-12-12
Feeds: OQ-23 · Related: [subgraph-reuse.md](subgraph-reuse.md) (savings
model, measurement plan and the decision gate that comes before any of
this), [renderer-damage-findings.md](renderer-damage-findings.md)

"Spinext" is a working name for a possible renderer in the lineage of
Spinel (Allan MacKinnon's GPU compute vector renderer, deleted from the
Fuchsia tree in `a5fc72a2`, 2026-10-15), redesigned around a
Flatland-like scene where sub-scenes from several apps are stitched
together and mostly unchanged from frame to frame.

**Provenance markers.** Spinel source was read at its last commit,
`e6d45db4f47ad782e436af136eeead11dbfa268a`, under
`src/graphics/lib/compute/spinel` in a local Fuchsia checkout.

- **[V]** verified in the source by the main session.
- **[R]** reported with file:line citations by a reader subagent; not
  spot-checked unless also marked [V].
- **[C]** conclusion of an independent critic subagent (a design review
  given the facts and our docs); its source citations were spot-checked
  only where marked [V].
- **[I]** inference. **[S]** speculation.

## 1. Spinel as shipped

### Stages

In pipeline order; names are Spinel's.

1. **Paths.** Built on the host from lines, quadratics, cubics, rational
   and projective variants, copied to the GPU; retained, refcounted,
   stored in a shared block pool. [V, from the kernel list and header]
2. **Rasters.** A path × full device transform × raster-time clip,
   flattened and rasterized on the GPU into per-tile segment records,
   grouped under tile keys: segment keys (TTSK) and prefix keys (TTPK),
   the latter probably carrying coverage across runs of tiles a path
   fully covers [I]. Retained, refcounted, immutable once built. [R]
3. **Compositions.** Rasters placed on layers become composition keys
   (TTCK), which are radix-sorted and segmented into per-tile runs.
4. **Stylings.** A per-layer command program (fill rule, colour or
   gradient, blend mode, group enter/leave); the README calls the
   renderer "effectively a small virtual machine".
5. **Render.** Per tile: walk the sorted keys, accumulate each layer's
   coverage, run its styling program, blend into Spinel's own surface.
6. **Store.** Copy the whole surface into the caller's Vulkan image.

### Raster format

- A segment is a 32-bit record with tile-relative endpoints at 5-bit
  subpixel resolution (1/32 px; some targets 6 bits). [V, `core.h`]
- Lines are cut into per-pixel-row slivers and split at pixel columns,
  with rounded slice points, so each stored segment lies within one
  pixel; render scatters each segment into a single pixel cell. [V for
  the y slivers in `rasterize.comp` and the single-cell scatter in
  `render.comp`; x splitting per the critic, C]
- Tile size is per GPU target: 4×4 (ARM Bifrost-4), 8×8 (Bifrost-8,
  Intel Gen8, lavapipe), 16×16 (AMD, NVIDIA). Block size varies too (32
  to 256 words). [V, target configs]
- Coverage accumulation is integer `atomicAdd`, so order-independent.
  [C]

### Composition semantics

- **API:** `place`, `seal`, `unseal`, `reset`, `set_clip` only. Nothing
  removes, moves or replaces one placed raster. [V, `spinel.h`]
- **Translation was never implemented.** `place` takes a per-raster
  `spinel_txty_t { int32_t tx, ty; }` (annotated `FIXME(allanmac): It
  may be necessary to make tx/ty floats.`), the host copies it into the
  placement commands, and no shader reads it; same in the 2020 and 2022
  versions checked. Rasters land where they were rasterized. [V]
- **Seal sorts everything:** a radix sort over all composition keys,
  then segmenting into per-tile offsets. No merge or incremental path.
  Placing more after `unseal` and re-sealing appears broken (sorted keys
  end up in a different buffer from the one new keys append to; one
  counter is only zeroed by `reset`) [R, the breakage is the reader's
  inference]. Practical cycle: reset, place everything, seal.
- **Key:** 64 bits; from the top: tile Y (9), tile X (9), layer (18),
  prefix flag (1), block id (27). Sorted by Y, then X, then layer. Raster
  keys are already in YX order. [R]
- **Keys scale with covered tile area × depth, not with edges:** each
  interior span expands to one key per tile at placement. [C]
- **A sealed composition can be rendered again without re-sorting,** and
  stylings are read at render time, so a colour or opacity change needs
  no composition work. [R]
- **One composition and one styling per render.** The render never loads
  the surface: each tile starts from zero and is written whole; tiles
  with no keys are untouched. Two compositions can share a surface only
  where they touch different tiles; there is no nesting. [R]
- **Clips:** one tile-granular clip per composition, applied at place
  time; one render clip per submit. [R]
- Transform/clip "weakrefs" are not cross-frame reuse; they dedupe
  uploads within one raster-builder batch. [V]

### Planned but never built

- Placement with tile, pixel and subpixel translation
  (`place_ttpk.comp`, `place_ttsk.comp`: "implement CLIPPED + TILE
  TRANSLATION / PIXEL TRANSLATION / SUBPIXEL TRANSLATION"). [V]
- Translation at render time instead: "FIXME(allanmac): skipping per-key
  pixel and subpixel translation for now -- implement via a dedicated
  opcode", and "The return of the key translation feature might
  complicate things" (`render.comp`). [V]
- Composition as merging: "If the TTXK keys can be stored together then
  composition high-performance sorting problem becomes a merging
  problem" (`place_ttpk.comp`). [R]
- Per-place clip; "tile activation" clear; composition from a clip rect;
  boolean algebra on compositions; hit detection; styling that flushes
  only what changed; storing only changed tiles; early exit from
  placement past the clip. [V/R, `spinel.h` and shader TODOs]
- "Coordinated external operations": blur, sharpen, rotate or scale an
  intermediate layer; subpixel anti-aliasing from neighbouring pixels;
  blits within and between surfaces; rendezvous with an external
  pipeline. [V, `spinel.h`]

Unchecked lead: Spinel grew out of MacKinnon's OpenCL renderer Skia
Compute ("skc") in the Skia repo; a translated-placement prototype might
be there.

## 2. What translation can reuse exactly

- **Whole-pixel translation: exact** [C, I]. Segments never straddle a
  pixel, so a whole-pixel shift only re-bins them into other pixels and
  tiles. Not yet tested; see section 6 for the property test and the
  position-independence requirement it depends on.
- **Whole-tile translation: exact and nearly free.** Only key
  coordinates change.
- **Fractional (1/32 px) translation: not exact.** Counterexample (in
  subpixel units, checked by hand): the line (0,0)→(100,37) sliced at
  x=32 gives y = round(11.84) = 12. Shift the path by +1 and slice
  freshly: y = round(37·31/100) = round(11.47) = 11. Shift the stored
  piece instead, (1,0)→(33,12), and re-slice at x=32: y =
  round(12·31/32) = round(11.63) = 12. The two disagree. Exactness would
  need a retained unsliced polyline and a pipeline defined to slice from
  it. [C, arithmetic V]

The resulting snapping policy is in
[subgraph-reuse.md](subgraph-reuse.md) section 3.

## 3. Does Spinel's division fit a Flatland-like scene?

Critic's verdict [C], which the main session agrees with: keep paths and
rasters, replace the composition, split the styling by owner.

- **Rasters: right idea, wrong cache key.** Baking the full transform
  and clip into a raster means any movement invalidates it. Wanted:
  raster = path × linear (2×2) part, in a sub-scene-local pixel grid,
  unclipped; integer translation and clip applied later.
- **Composition: wrong shape.** Flatland's unit of change is the
  sub-scene; a Spinel composition is one flat, all-or-nothing list with
  no matching sub-structure.
- **Layer ids: mismatched.** The layer is in the sort key and indexes
  one global styling table, so an app inserting a layer, or a window
  being raised, renumbers other apps' keys. [I]
- **Styling: good fit, wrong ownership.** Read at render time; groups
  are contiguous layer ranges, which matches Flatland's depth-first draw
  order where a view occupies a contiguous z-interval. But one styling
  object can't express that the child owns paint while the parent owns
  the viewport's clip, opacity and offset.

### Ways to update a composition when sub-scenes only translate

| Idea | Per-frame cost | What breaks or complicates | Exact? |
|---|---|---|---|
| (a) Throwaway composition over the damage only | Sort is O(keys in damaged tiles), which render reads anyway | One clip per composition in Spinel; see section 4 | Yes |
| (b) Tile translation in keys | O(keys of the sub-scene) | Only for tile-multiple offsets; a fast path | Yes |
| (c) Per-sub-scene sorted runs, merged globally | One O(all keys) merge instead of ~5 radix passes | Still whole-scene; GPU merge is harder than radix; nested viewports split runs | Yes |
| (d) Whole-pixel translation at render time | No composition work; a misaligned tile reads up to 4 source tiles (2 for 1-D scroll) | Kernel complexity: clamping segments left of the tile to cover-only, carry-in prefixes | Yes [I] |
| (e) Persistent key index per sub-scene + per-frame instance list | O(instances × damaged tiles); unchanged sub-scenes cost no per-key work even inside damage | Group logic becomes explicit enter/leave entries; one offset table per sub-scene | Yes, if the per-tile layer sequence matches a flat build [I] |
| (f) Subpixel translation of stored segments | Re-split at pixel boundaries | Not byte-identical (section 2) | No |

In (e), each sub-scene keeps its own sorted keys and tile offsets in
local tile coordinates with local layer ids, rebuilt only when it
changes. The frame is a z-ordered list of (index, integer pixel offset,
clip rect, layer slab, group enter/leave). Because views are contiguous
z-intervals, the tile kernel concatenates sub-ranges and never merges.
Combined with (d) for offsets that aren't tile multiples.

**One composition or many?** Neither as Spinel defines them. Blending
composition over composition on the surface would need a destination
load, back-to-front passes and intermediate pixels, and would lose
front-to-back early-out. Instead: many persistent per-sub-scene indices
combined inside one render pass, as in (e). A fully covering opaque
instance can then drop everything below it for that tile [S].

**Main-session qualifications.** (a) helps least where help is most
needed: small-damage frames are already cheap, while scrolling and
window drags damage large areas, and there the savings depend on (d) and
(e), the unproven parts. (d)'s exactness is believed, not tested.

### Recommended division (sketch)

1. **Path:** session-owned, immutable.
2. **Raster:** path × linear part, local pixel grid, no baked
   translation or viewport clip. Cache key (path, linear, phase), phase
   normally 0.
3. **Placement-group index:** persistent sorted keys and tile offsets
   with local layers. The unit is a translate-only subtree, not strictly
   a session, since scrolling usually happens inside an app; OQ-15's
   transform profile could make this static. Inserting or removing a
   raster is an order-preserving merge or filter over that group only.
4. **Styling, split by owner:** a session table (local layer → fill,
   paint, blend, local groups) and scene-owned instance attributes
   (offset, clip rect, opacity, z-slab).
5. **Stitch:** the instance list binned to damaged tiles. Build it first
   as "materialize by place + sort" (a), later as lazy concatenation
   (e); same interface, byte-compared.
6. **Render:** damaged tiles only. Clips: tile-granular cull at stitch
   plus a pixel-exact rectangle at render (a new op); arbitrary clip
   paths through Spinel-style mask ops.

## 4. Damage-only composition in detail

For one damage rectangle, Spinel's existing API suffices [I, from the
semantics above; never run]: reset; `set_clip` to the rectangle; place
only rasters whose bounds touch it (culling is the caller's job); seal,
which sorts only surviving keys; submit with the same render clip.
Unchanged, unmoved content inside the damage is placed again but not
rasterized again; a cursor crossing a complex static background is the
clearest case.

What Spinel lacks, and Spinext would add:

- **Several rectangles.** One clip per composition means one composition
  per rectangle or a bounding box. Proposal: turn the damage list into a
  **tile bitmask** (a 4K surface with 16 px tiles is about 32,000 tiles,
  4 KB); placement tests one bit per key, any number of rectangles costs
  the same, and render needs no clip since it visits only tiles with
  keys. Our `Renderer::render(dst, &Damage)` already passes the disjoint
  rectangle list.
- **Tile granularity.** Damage must be grown to tile boundaries before
  culling, since render writes whole tiles.
- **Empty damaged tiles.** A tile with no keys isn't written, so
  something must clear tiles where content moved away (a full-coverage
  background raster, or an explicit tile clear).
- **Early exit** for rasters only partly inside the damage (keys are
  YX-sorted; a per-row skip index would do).
- **Partial copy-out** of changed tiles only.

This makes per-frame cost proportional to damage, matching what M1 does
on Vello, plus raster reuse.

## 5. Building it by gated hill-climbing

Aiming straight at "a GPU renderer that passes golden tests" is a cliff:
a half-built pipeline fails every test with no signal about which stage
is wrong. Instead:

1. **CPU reference first.** The pipeline as plain, single-threaded Rust.
   It is the specification and renders correct pixels from day one.
2. **Replace one stage at a time with a GPU kernel,** reading its output
   back and feeding the remaining CPU stages. The pipeline stays correct
   throughout, and each stage has a dense oracle.
3. **Golden suite becomes the gate** once every stage is on the GPU.
4. **Hill-climb performance** (workgroup sizes, layouts, kernel fusion,
   sort parameters); a candidate's timing counts only if it passes the
   gate.

Requirements that make the gate trustworthy:

- **Determinism by design:** integer or fixed-point coverage, a total
  order on sort keys, integer accumulation.
- **Canonical comparison where allocation is atomic:** block ids from an
  atomic pool depend on scheduling, so compare logical content (follow
  each raster's block list) rather than raw buffers for those stages.
- **Evaluator outside the agent's reach** (timing, scenes, comparison),
  held-out scenes, fuzzed scenes (degenerate paths, huge coordinates,
  many overlapping layers), stress runs for rare races, Metal shader
  validation, and a watchdog, since a runaway kernel can hang the
  machine.
- **Review focus:** Josh's understanding effort belongs on the CPU
  reference and the gate; a subtly wrong reference is the one failure
  the loop can't catch.

Optional differential oracle: the original Vulkan Spinel (recoverable at
`e6d45db4`) through MoltenVK, if its subgroup support suffices
(unverified). The whole effort is weeks of work, not days.

## 6. Testing: bootstrapping trust in the CPU reference

### Public corpora (checked 2026-12-12)

- **resvg's test suite** (Linebender, Apache-2.0, active): 1,820
  single-issue SVG tests with reference PNGs: shapes 133, painting 324,
  paint servers 172, masking 104, structure 271, filters 418, text 398.
  The first five roughly match Spinel's feature set. `usvg` turns SVG
  into a simplified tree of paths, transforms and paints, so the
  reference needs no SVG parser of its own.
- **W3C SVG 1.1 test suite** (2011): about 500 tests with PNGs.
- **Vello's sparse-strips snapshot tests** (PNGs in Git LFS).

These references are some renderer's output, not ground truth: reliable
on semantics, not on anti-aliasing, where renderers legitimately differ
by a few levels at edges. Compare with a tolerance.

### Three layers for the straightforward path

1. **Semantics** against resvg (and `vello_cpu` as a third opinion),
   with a tolerance; both can render any generated scene.
2. **Coverage math** against an analytic oracle: for polygons, exact
   per-pixel covered area by rational-arithmetic clipping, with a known
   error bound from 1/32 px quantization. Independent of every renderer.
3. **Freeze the reference's output as goldens.**

### Augmentation for reuse

No public suite exercises retained rasters. Generated equivalences that
must hold byte for byte:

- **Re-placement equals re-rasterization** for whole-pixel offsets
  (tile-multiple and other offsets tested separately).
- **Incremental equals fresh:** a frame sequence rendered with reuse
  (retained rasters, re-placement, retain/release, some subgraphs
  changing, damage-only composition) equals rendering each frame from
  scratch. Same shape as M1's oracle test, one level up.
- **The fallback is taken:** fractional offsets, scaling and rotation
  re-rasterize, and still match a fresh render.

Generator: take corpus scenes, split them into subgraphs (e.g. per
top-level group), animate with random moves, additions, removals and
reordering. Cases run from seeds; failing seeds are frozen as regression
tests.

Trust chain: straightforward CPU path (checked against resvg, the
analytic oracle and goldens) → CPU reuse path (checked against the
straightforward path) → CPU reference as stage-by-stage oracle for the
GPU.

### Design this in early: position independence

"Re-placed equals re-rasterized" holds only if rasterization behaves
identically wherever a shape sits. Spinel transforms in floating point
and then rounds, so even an integer-translated fresh rasterization may
rarely differ [S]. Define the specification as "rasterize in the
sub-scene's local grid, place by integer offset", so the equivalence
holds by construction.

## 7. Raster format: stability, persistence, production use

- **The in-memory format should stay free to change.** Tile size, block
  size and layout are what performance tuning will vary; Spinel's own
  varied per GPU, and blocks are referenced by pool index, so a raster
  is not a self-contained blob.
- **A canonical, relocatable form** (walk each raster's block list in a
  fixed order, rewrite block ids as offsets, add a version and
  configuration header) is needed anyway for oracle comparison, and
  doubles as a file format.
- **Save and reload:** yes, through the canonical form. **CPU↔GPU
  transfer:** yes; on unified memory with matching configuration the GPU
  can place a CPU-built raster directly, which lets tests start the GPU
  pipeline mid-way.
- **Dev/test uses:** fixtures, capturing the state behind a failing run.
- **Possible production uses, both niche:** a per-device on-disk cache
  of expensive static content (keyed by format version, device
  configuration, scale and transform), like a shader cache; and
  cross-process handoff, where a component rasterizes its own subgraph.
  Handoff means validating untrusted rasters (a malformed block list
  could hang the GPU), which may cost as much as rasterizing. Never an
  interchange format between machines or versions.

### Text as cached rasters

Text needs no special path in the renderer if the layer above keeps a
glyph cache of raster handles: one raster per (font, glyph, size,
linear transform, horizontal subpixel phase), each glyph drawn as an
instance at a whole-pixel offset. That is the raster cache key of
section 3 with the phase in use. Upstream Vello does the equivalent
with bitmaps: its `glifo` crate (checked 2026-12-12) rasterizes each
glyph once into atlas pages (shelf packing, age-based eviction), keyed
by font, glyph id, exact size, hinting, 4 horizontal subpixel buckets,
embolden settings and variation coordinates, and then draws glyphs as
image blits. Differences for Spinext: a glyph's raster is about the
size of its 8-bit bitmap but costs coverage accumulation per tile where
a bitmap costs one read per pixel; in exchange there is one pipeline, no
atlas, and exact coverage. Not covered by cached rasters: animated
scale or rotation (every glyph re-rasterizes, as in an atlas), LCD
subpixel anti-aliasing, and colour glyphs (layers with gradients or
bitmaps; OQ-25). S2's multi-app scenes model text this way so its
counters measure it.

**Granularity.** One raster per glyph shares rasterization between
repeats but makes every glyph an instance: more per-frame instance
data, more keys per tile, and one blend per glyph per pixel. One raster
per line or paragraph is one instance, one key per tile and one blend,
and overlapping glyphs union correctly; it costs memory in proportion
to the text on screen, re-rasterizes the whole unit on an edit, needs
one raster per colour run, and makes a row index for partly damaged
rasters important. A possible middle path, not in design/003: raster
values add exactly (SPEC.md R30, P4), so a line or paragraph raster
could be defined as the sum of glyph rasters placed at whole-pixel
offsets and built by re-binning their records, with no re-rasterizing.
Spinel's equivalent was placing many rasters on one layer. S2 compares
per-glyph, per-line and per-paragraph rasters on the multi-app scenes.

## 8. GPU programming model: NoGraphicsAPI and plain Metal

Researched 2026-12-12 from [the blog
post](https://www.sebastianaaltonen.com/blog/no-graphics-api) and [the
repo](https://github.com/sebbbi/NoGraphicsAPI):

- A working C++20 library (MIT, created August 2026, single author,
  fast-moving) with Metal 4 and Vulkan 1.4 backends. Memory is
  `gpuMalloc`-style mapped heaps with real GPU addresses; kernels take
  one root pointer; shaders are Slang.
- **CPU/GPU sharing is data layouts only:** shared headers hold structs
  and constants, with a script checking offsets across C++, SPIR-V and
  Metal. No kernel runs on the CPU.
- Gaps for a Spinel-like renderer: essentially no subgroup support, no
  sort or prefix-sum library; M1 listed as supported but untested;
  MoltenVK intentionally unsupported; the Vulkan backend needs mesh
  shaders and the newest descriptor extensions.

Conclusions:

- **Share data structures, not kernels.** Shared layouts make
  stage-by-stage porting and byte comparison work. Shared kernel code
  would weaken the oracle: a bug in shared logic passes the gate on both
  sides.
- **Pointers for coarse structure, compact indices for keys and links.**
  A root struct of GPU pointers removes binding boilerplate, but sort
  keys need compact ids and bandwidth is the bottleneck. For
  CPU-readable structures prefer byte offsets from a heap base: on Apple
  unified memory the CPU and GPU see the same bytes at different
  addresses (`contents` versus `gpuAddress`).
- **Plain Metal does the same without the library.** The M1 has buffer
  GPU addresses and pointer-holding argument buffers (Metal 3), argument
  buffers tier 2 and residency sets (Apple6). Pattern: one large
  resident buffer or heap; suballocate; a root struct passed as buffer
  0; MSL kernels follow `device T*` fields; the CPU uses `contents`.
- **One layout source for Rust and MSL:** a C header included by MSL and
  turned into Rust by `bindgen`, or `#[repr(C)]` structs that generate
  the MSL header; size/offset assertions on both sides in CI.
- **This renderer would leave wgpu** (WGSL has no pointers into
  buffers), using Metal directly behind our `Renderer` trait. Handing
  its output texture to the wgpu-based stack should be possible through
  wgpu's HAL interop; the current API is unverified.

## 9. CPU performance expectations versus Forma

Estimates only; nothing measured.

- **Full-frame redraws: parity at best.** Forma is already Spinel's
  design on the CPU (flatten, per-pixel records, sort, per-tile paint,
  multithreaded and SIMD), tuned over a long period. Expect within
  roughly 2× (slower) with moderate effort, about equal with serious
  effort; painting dominates and both paint the same way. Possible
  structural advantage, from memory of Forma's code and unverified:
  Forma sorts one record per pixel an edge crosses, Spinel one key per
  raster per tile.
- **Mostly-static frames: Spinext should win clearly.** Forma
  transforms, rasterizes and sorts all retained geometry every frame and
  skips only painting of unchanged tiles (survey, Forma section).
  Retained rasters plus damage-only composition have no whole-scene
  floor. The gap narrows on simple scenes.
- **Two tiers:** keep the plain reference as the oracle, and check any
  optimized (SIMD, multithreaded) CPU renderer against it byte for byte,
  the same way as GPU stages.

## 10. Open uncertainties, cheapest resolution first

1. **Is place + sort over damaged-tile keys material next to render?**
   Decides whether (e) is worth building beyond (a). Count keys and
   segments per stage in the CPU reference on multi-app scenes.
2. **Is the 2-4× read amplification of render-time translation (d)
   acceptable?** Count block reads in the reference; compare with lazily
   re-binning a group at rest. The right tile size on Apple GPUs is
   unknown.
3. **Is whole-pixel exactness real end to end?** Property-test
   `place(raster, dx, dy) == rasterize(translated)` in the reference.
4. **Nested group opacity across instances** (view-in-view opacity).
   Prototype in the reference; Spinel's group accumulator depth was not
   checked.
5. **Where do translations occur, and how often are they whole-pixel or
   tile-aligned?** The workload log in
   [subgraph-reuse.md](subgraph-reuse.md) section 2. Long scrolled
   content also needs banded rasters to bound memory.
