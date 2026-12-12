# Notes: cross-frame reuse of unchanged subgraphs (OQ-23)
Status: Working notes, not a design · Date: 2026-12-12
Feeds: OQ-23, the M3 scene-graph design, M5 measurement · Related: OQ-7,
OQ-15, OQ-18, OQ-20, [renderer-damage-findings.md](renderer-damage-findings.md)

The goal behind OQ-23: a Flatland-shaped scene stitches vector subgraphs
from several components into one global scene, and most of those
subgraphs are unchanged from one frame to the next. Which work can be
reused rather than redone, at what level, and is it worth building?
This note collects the reasoning, an estimate of the potential savings
and how to measure it, the Spinel precedent, and a sketch of how a
Spinel-like renderer could be built if the numbers justify one.

## 1. What raster reuse would save

A Spinel-style frame has two kinds of work:

- **Per-path geometry work:** flatten curves into lines, then rasterize
  the lines into per-tile coverage records. Retaining this result (a
  "raster") across frames is what reuse saves.
- **Per-frame composition work:** place every raster into the frame,
  sort all placed tile keys, then accumulate coverage and shade each
  tile. Reuse saves none of this; it scales with the whole composition.

So, roughly: saving ≈ (share of frame time spent on geometry) × (fraction
of geometry reusable this frame). The second factor shrinks because:

- Reuse is only exact for translations the retained representation can
  absorb (see section 3 for how far Spinel's format stretches); scaling
  and rotation need re-rasterization.
- Damage culling (OQ-7, now required; see the survey's 2026-12-12 update)
  already avoids recording subgraphs outside the damage. Reuse then adds
  savings only for unchanged geometry that *does* touch the damage (e.g.
  the background under a moving object), plus whole-frame cases such as
  scrolling.
- Retained rasters cost GPU memory, and composition cost still scales
  with the whole scene.

Existing evidence that raster reuse pays somewhere: both Vello
sparse-strips renderers already cache rasterized glyphs in an atlas, and
text is the most common repeated geometry.

## 2. Estimating the savings before building anything

1. **Stage split on the M1.** Upstream's `vello_bench` benchmarks
   flattening, strip generation (sparse strips' equivalent of
   rasterization), tiling, sorting and fine rasterization separately; run
   it on scenes shaped like our workload. GPU timestamps on `vello_gpu`'s
   passes (wgpu-profiler or an Xcode Metal capture) give the GPU side.
   This is the OQ-20 instrumentation already planned for M5.
2. **Workload characterization.** Log each subgraph each frame as
   unchanged, translated by whole pixels, translated by a fraction of a
   pixel, otherwise transformed, or content-changed; weight by geometry
   size; replay over typical interactions (scrolling, dragging a window,
   small animations, typing).
   *Our own scene graph is not representative yet.* This needs plausible
   content: several UI apps, or a system UI plus a launcher plus apps,
   composited into one image, the way a real Fuchsia session would be.
   Designing that content is a task in itself and belongs with the M3/M4
   demo work.
3. **Ablation for a direct upper bound.** In a fork of `vello_gpu`, keep
   each path's strips from the previous frame and replay them when the
   path is unchanged (or moved by an amount the strips tolerate: sparse
   strips are rows a few pixels tall, so vertical moves that aren't a
   multiple of the row height can't reuse them directly). Time real
   frames with and without; the M1 byte-exact oracle checks the replay
   changed no pixels. Days of work, not weeks.
4. **The eventual renderer measures itself** with per-stage GPU
   timestamps.

Steps 1 to 3 should land within roughly a factor of two of the eventual
renderer's savings: its stage proportions will differ from `vello_gpu`'s
(Spinel-style rasterization runs fully on the GPU and is cheaper relative
to sorting), but the workload fractions from step 2 carry over. **If step
3 shows small savings on realistic workloads, don't build a Spinel-like
renderer.** That decision gate is the main reason to run it first.

## 3. The Spinel precedent (checked 2026-12-12)

Source: the local Fuchsia checkout, at the last commit containing Spinel,
`e6d45db4f47ad782e436af136eeead11dbfa268a` (it was deleted in
`a5fc72a2`, 2026-10-15). This corrects the August survey, which said
Spinel re-placed retained rasters under translation.

**Facts from the code:**

- `spinel_composition_place` takes a per-raster translation,
  `spinel_txty_t { int32_t tx, ty; }`, annotated
  `FIXME(allanmac): It may be necessary to make tx/ty floats.` The host
  copies it into the placement commands (`composition_impl.c`), but **no
  shader reads it**: `place_ttsk.comp` and `place_ttpk.comp` only clip
  keys against the composition's tile clip. Same in the 2020 and 2022
  versions checked. Rasters were placed exactly where they were
  rasterized.
- Both placement kernels record the plan: "There are at least 4
  implementations of place", listing
  `CLIPPED + TILE TRANSLATION`, `CLIPPED + PIXEL TRANSLATION` and
  `CLIPPED + SUBPIXEL TRANSLATION` as to-do. Only the untranslated case
  exists. No commit in Spinel's history mentions subpixel translation or
  re-rasterization.
- Rasters are refcounted GPU objects retained by a composition until
  reset, so an unchanged raster at the same position is not
  re-rasterized. The transform/clip "weakrefs" are not cross-frame reuse:
  they avoid re-uploading identical transforms and clips within one
  raster-builder batch and are invalidated at every flush.
- A raster is not pixels: it is line segments stored per 16×16 tile, each
  a 32-bit record with endpoints at 5-bit subpixel resolution (1/32 px;
  some targets use 6 bits), in tile-relative coordinates (`core.h`, TTS
  encoding).

**Inference (not in the code):** that representation is the retained
stage needed for cheap re-placement, and the three planned cases form a
ladder:

- *Tile translation:* rewrite tile coordinates in the keys; nothing
  inside a tile changes.
- *Pixel translation:* shift segments within tiles, re-bin those that
  cross into neighbours, splitting any that straddle a tile edge.
- *Subpixel translation:* the same with the shift in 1/32 px units. For
  offsets that are multiples of 1/32 px this is exact integer arithmetic
  on stored segments, and since rasterization snaps endpoints to the
  same grid, the result should be byte-identical to rasterizing the
  translated path, while skipping flattening and segment generation.

Only off-grid offsets, scaling and rotation would need re-rasterization
from the path. 1/32 px steps are visually smooth, so this could cover most
moving UI content, removing the "whole pixels only" limit assumed in
section 1. It also gives a crisp correctness gate (see section 4).

Unchecked lead: Spinel grew out of Allan MacKinnon's earlier OpenCL
renderer, Skia Compute ("skc"), in the Skia repo; any translated-placement
prototype might be there.

## 4. If we build it: a Spinel-like renderer by gated hill-climbing

Aiming straight at "a GPU renderer that passes golden tests" is a cliff:
a half-built pipeline fails every test with no signal about which stage
is wrong. Instead:

1. **CPU reference first.** Spinel's pipeline as plain Rust (flatten,
   rasterize to tile-keyed coverage, sort, place, accumulate and shade).
   It is the specification and renders correct pixels from day one;
   check it loosely against Forma or `vello_cpu`, then freeze goldens.
2. **Replace one stage at a time with a GPU kernel,** reading its output
   back and feeding the remaining CPU stages. The pipeline stays correct
   throughout, and each stage has a dense oracle (its output must equal
   the CPU stage's).
3. **Golden suite becomes the gate** once every stage is on the GPU.
4. **Hill-climb performance** (workgroup sizes, layouts, kernel fusion,
   sort parameters); a candidate's timing counts only if it passes the
   gate.

Requirements that make the gate trustworthy:

- **Determinism by design:** integer or fixed-point coverage (Spinel
  already used fixed-point subpixels), a total order on sort keys,
  integer accumulation, so results don't depend on atomic ordering.
- **Canonical comparison where allocation is atomic:** block IDs from an
  atomic pool depend on scheduling, so compare logical content (follow
  each raster's block list) rather than raw buffers for those stages.
- **Evaluator outside the agent's reach** (timing, scenes, comparison),
  held-out scenes, fuzzed scenes (degenerate paths, huge coordinates,
  many overlapping layers), stress runs for rare races, Metal shader
  validation, and a watchdog, since a runaway kernel can hang the
  machine.
- **The subpixel-placement gate:** placing a raster at a 1/32 px offset
  must equal rasterizing the translated path, byte for byte.
- **Review focus:** Josh's understanding effort belongs on the CPU
  reference and the gate; a subtly wrong reference is the one failure the
  loop can't catch.

Optional differential oracle: the original Vulkan Spinel (recoverable at
`e6d45db4`) running through MoltenVK, if its subgroup support suffices
(unverified). This is weeks of work, not days, even with the loop.

## 5. GPU programming model: NoGraphicsAPI and plain Metal

Researched 2026-12-12 from [the blog
post](https://www.sebastianaaltonen.com/blog/no-graphics-api) and [the
repo](https://github.com/sebbbi/NoGraphicsAPI):

- A working C++20 library (MIT, created August 2026, single author,
  AI-assisted, fast-moving) with Metal 4 and Vulkan 1.4 backends.
  Memory is `gpuMalloc`-style mapped heaps with real GPU addresses;
  kernels take one root pointer; barriers carry no resource lists.
  Shaders are Slang, compiled offline to SPIR-V and Metal.
- **CPU/GPU sharing is data layouts only:** shared headers hold structs
  and constants, with a script checking offsets across C++, SPIR-V and
  Metal. No kernel runs on the CPU, and there is no CPU backend. A
  "Spinext" built on it would already be Vulkan plus Metal; there is
  nothing further to port.
- Gaps for Spinel: essentially no subgroup support (one hand-written
  prefix-count helper), no sort or prefix-sum library; M1 is listed as
  supported but untested; MoltenVK intentionally unsupported; the Vulkan
  backend requires mesh shaders and the newest descriptor extensions,
  likely excluding Fuchsia-class drivers.

**Conclusions:**

- **Share data structures, not kernels.** Shared layouts are what make
  stage-by-stage porting and byte comparison work. Shared kernel code
  would weaken the oracle: a bug in shared logic shows up identically on
  both sides and passes the gate. Keep two independent implementations
  over one layout.
- **Pointers for coarse structure, compact indices for keys and links.**
  A root struct of GPU pointers removes binding boilerplate. But
  Spinel's sort keys pack a 27-bit block ID beside tile coordinates and
  layer into 64 bits, and doubling link sizes costs bandwidth, Spinel's
  real bottleneck. For CPU-readable structures prefer byte offsets from a
  heap base over absolute addresses: on Apple unified memory the CPU and
  GPU see the same bytes at different addresses (`contents` versus
  `gpuAddress`), and offsets are stable across runs.
- **Plain Metal does the same without the library.** The M1 has buffer
  GPU addresses and pointer-holding argument buffers (Metal 3), argument
  buffers tier 2 and residency sets (Apple6). Pattern: one large buffer
  or heap made resident; suballocate; a root struct of addresses or
  offsets passed as buffer 0; MSL kernels follow `device T*` fields; the
  CPU uses `contents`.
- **One layout source for Rust and MSL:** a C header included by MSL and
  turned into Rust by `bindgen`, or `#[repr(C)]` Rust structs that
  generate the MSL header; plus size/offset assertions on both sides in
  CI.
- **This renderer would leave wgpu:** WGSL has no pointers into buffers,
  so it would use Metal directly (`objc2-metal` or `metal` crates),
  behind our `Renderer` trait. Handing its output texture to the
  wgpu-based rest of the stack should be possible through wgpu's HAL
  interop; the current API is unverified.
