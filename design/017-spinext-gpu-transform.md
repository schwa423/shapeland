# 017 — Flattened paths kept and transformed on the GPU (design/012, piece 4)
Status: Draft
Answers: design/012 "Build order" item 4 (the transform stage in
`metal`, `upload_flat`, the rasterize call for flattened paths,
per-path bounds, items found on the GPU, levels in the layer);
design/008 Q3's deferred half (items found on the GPU); OQ-31 (c)'s
build. Build design under D-1 and D-51 of the approved design/012
(D-58), on the second preparation as adopted in `SPEC.md` (R19b,
design/016, D-74).

## Summary

**A flattened path is uploaded once into a renderer-owned arena (8
bytes a stored point, 4 a subpath, written by the CPU, never by the
GPU); per frame the CPU writes 80 bytes per fill (the integers A and
C of `place`, and where the path and its output lie) and nothing per
segment; one GPU dispatch per flush writes every segment of every
flattened fill with its item count, and four dispatches per chain turn
the counts into the item table the existing rasterize chain reads
unchanged. Every buffer size comes from per-path figures computed at
upload, so nothing is read back.** The retention layer keeps
flattened paths per (path, level), runs `place` itself so that a
refused fill falls back to the first preparation at request time, and
the demo switches to it last.

The picks:

1. **The renderer takes a placed fill, not a transform**:
   `rasterize_placed(FlatId, &Placed)`, validated in O(1) by a new
   core function, so refusals are known before commit (Q1).
2. **Stored form**: points as `[i32; 2]` plus subpath ends;
   single-vertex subpaths dropped at upload, so one stored point
   starts exactly one segment (Q2).
3. **Items on the GPU** by count, scan and expand into the item table
   design/008 defined; `raster_count` and `batch_emit` unchanged (Q3).
4. **Sizes from closed-form bounds**: segments exact (the stored
   count); items and pieces bounded from two per-path sums (Q4).
5. **Levels**: powers of two, a finer level when ‖L‖_F exceeds it, a
   coarser one only at a quarter; one current level per layer (Q5).
6. **Culling** on the corners of the path's box, with the exact box
   only to decide "oversized" (Q6).
7. **Flattened fills in chains of their own**; one over the piece
   capacity is transformed on the CPU and queued as today (Q7).

Dispatches added per frame: 1 per flush, plus 4 per chain of
flattened fills; command buffers added: none. Expected [I]: Paris
1280 × 800 zoom from 72.9 ms to about 35 to 40 ms a frame; Tiger's
zoom frame about a fifth shorter; move frames unchanged.

## Terms

SPEC's terms (path, fill, prepared fill, segment, piece, raster), R19b's
(level s, stored point q, stored segment, placement (M, t), `Placed`:
A and C with k = 39), design/008's (major axis, cell, item, here
`BatchItem`, called "cell run" in the renderer) and design/014's
(timeline value, busy-until, fold) are used as defined there. Added:

- **Flat fill**: a fill rasterized from a retained flattened path
  under a `Placed`. **First-preparation fill**: one given as a
  `PreparedFill` (R19, or R19b written by `transform_flat` on the CPU).
- **Arena**: the renderer's buffer holding every uploaded path's
  stored points and subpath ends. **Upload**: the CPU's copy of a
  `FlatPath` into it; `FlatId` its handle, never reused.
- **Figures** (`FlatFigures`): a `FlatPath` without its points: rule,
  level, box, origin, h, e, Q, plus three added at upload: the stored
  segment count n, the box of the stored points (q_x and q_y minima
  and maxima), and the sums L_x = Σ|Δq_x| and L_y = Σ|Δq_y| over the
  stored segments, closing ones included.
- **Corner box**: the box of the four vertices the vertex rule gives
  the corners of the stored points' box under a `Placed`.
- **Piece bound P, item bound I**: per flat fill, upper bounds on its
  pieces and its items, computed on the CPU from the figures and A.
- **Flat chain**: a rasterize chain (design/007; 6 dispatches, the
  sort, 14 dispatches: `batch.rs` 6-17) whose fills are all flat.
- **Level crossing**: a frame whose ‖L‖_F makes the layer change its
  current level.
- Marks: [R] read, with its place (file:line at `b54db26`, or a
  document's section); [M] measured, with its report; [I] inferred,
  with its basis.

## Context

**The measurements point here: on the Paris zoom frame the CPU
spends about 37 of its 58 ms on work this piece removes or replaces.**
[M, `spinext/reports/paris-profile-2.md`, zoom 1280 × 800, `frame_wall`
72.93 ms, `frame_cpu` 58.08 ms]: `prepare` with its allocations 13.7
ms; `rasterize_all` 16.9 ms (validation 2.2, the copy and box walk
3.6, the item and `open` walk 11.2); the path copy before `prepare`
3.5 ms; `transformed_box` and its map 4.6 ms; the staging copies of
segments and items in `write_tables` 3.45 ms; the GPU wait 14.6 ms.
Steps o1 to o3 shrink the walks, the layer's hashing and the
per-instance lookups without removing per-segment CPU work
(`spinext/PROGRESS.md`, entries of 2026-12-19; o1 and o2 committed,
o3 running, none timed yet).

design/016's `place` and `transform_flat` on the CPU take 0.345 of
`prepare`'s time on Paris and 0.397 on Tiger but store 16 to 49% more
segments [M, `second-preparation.md`, p3-6]; a whole text-scene frame
is 2 to 3% shorter on `simd`, up to 6% longer on `cpu` [M, there,
p3-5a]. What pays is taking the per-segment work off the CPU. The GPU vertex rule
costs 9.96 µs at 73,709 points and 31.5 µs at 737,090, 1.16 and 1.11
times a float kernel, every vertex equal three ways on 13,372,855
points [M, `xform-kernel.md`].

## Goals / Non-goals

Goals: flattened paths retained on the GPU with renderer-issued
handles and layer-decided lifetime (D-53); the transform, the box,
the piece bound and the items of a flat fill produced without the CPU
touching a segment; byte equality of `metal`'s flat fills with `cpu`
and `simd` (R46); dispatch and command-buffer counts independent of
the number of fills and paths; the demo's zoom, rotate and fractional
pan frames on it.

Non-goals: the persistent key index (design/012 piece 6, OQ-42's
placement); raster lifetime classes (piece 5); image paint; flattening
on the GPU; threads (D-57); any fast variant (D-55); clipped fills
taking R19b (design/016 "D-62 and the demo's clipper").

## Design

### What lives on the GPU, and for how long

**Conclusion: the arena holds each uploaded path's stored points and
subpath ends in one shared buffer the CPU appends to and the GPU only
reads; the renderer keeps each path's figures on the CPU; the layer
owns the `FlatId` and releases it; a release frees nothing at once,
and holes are reclaimed by copying the live paths into a new buffer
on the CPU. Nothing waits and nothing commits at a release or an
upload.**

- **Layout.** Per path, in u32 words from its base: 2n words of
  points, then one word per subpath (one past its last point,
  relative to the base). Single-vertex subpaths are dropped at upload:
  they give no segment (R22; `flat.rs` 581-610 skips them), so each
  remaining point starts one segment and the point count is n [I].
  The renderer's record per `FlatId` (about 120 bytes [I]): figures,
  base, subpath count, a dead flag and a count of queued fills naming
  it.
- **Options for the closing segment** (Q2): **(a)** the kernel finds
  a point's subpath by a binary search over the path's subpath ends
  (pick: 8 bytes a point, design/012's figure; Paris paths have few
  subpaths, so a search of one or two steps [I]); (b) a successor word
  per point, 12 bytes a point, no search; (c) the first point repeated
  at each subpath's end, which breaks "one point, one segment".
- **Memory at the bench views** [I, 8 bytes per stored segment from
  `second-preparation.md` p3-6's counts, subpath words not counted]:
  Paris 1280 × 800 at level 2, 1,277,120 points, 10.2 MB; Paris
  2048² at level 4, 11.6 MB; Tiger at levels 8 and 16, 0.56 and 0.77
  MB. Records: Paris about 6 MB on the CPU in the renderer and about
  5 MB of figures in the layer [I, 50,620 paths]. Per flush,
  GPU-private: segments 16 bytes, fill index 4, item count 4 per
  segment, items 8 per item bound: about 40 MB on Paris, grown by
  doubling and kept (design/007 rule 3), in place of today's staging
  copies of about 31 MB [I, 1.1 M segments × (16 + 4) bytes plus the
  item table].
- **Upload** writes at the arena's end, a range no command buffer
  reads, so it needs no wait [I]; it computes n, the stored box and
  L_x, L_y in the same pass over the points. When the arena is full it
  is replaced by one of twice the size, the live paths copied by the
  CPU; command buffers already committed keep the old buffer, since
  `Kernels::command_buffer` makes buffers with retained references
  (`kernels.rs` 567-569 calls `commandBuffer`) [I, Metal's documented
  behaviour, not tested in this repository].
- **Release** (`release_flat`) marks the record dead and adds its
  words to the holes. Its memory is never written again in that
  buffer, so no busy-until is needed (design/014, "Release, fold and
  reuse": nothing waits, nothing commits).
- **Compaction**: when holes exceed live words, the next flush first
  copies, on the CPU, every path that is live or named by a queued
  fill into a new buffer and rewrites the bases, then writes its
  tables with the new bases. O(live bytes), about 1 ms for Paris's 10
  MB [I], once per live size of churn. The old buffer is never read
  by the CPU after a GPU write because the GPU never writes it.
- **The raster pool** is unchanged except that a flat fill reserves
  its entry and row words from P and the corner box, both looser than
  today's walk; they become exact when the raster is learned
  (design/014, `learn_complete`, `renderer.rs` 1982-1989).

### The per-frame work

**Conclusion: per flat fill the CPU validates the `Placed`, computes
the corner box, P and I in O(1), assigns a header slot and writes one
80-byte row and one `BatchFill`; it no longer copies, walks or
validates segments, builds items, or computes `open` (false for every
closed polygon). The GPU runs one transform dispatch per flush and
four dispatches per flat chain before the chain's existing twenty
and its sort.**

**CPU, per flat fill** (in `rasterize_placed`, queued as `queue_fill`
is, `renderer.rs` 1475-1508):

1. `validate_placed(&figures, &placed)` (new, `spinext-core`): R19b's
   G6 row check exactly in i128 (as `place`, `flat.rs` 526-538), the
   corner box's four vertices by the vertex rule, each |X|, |Y| at
   most 2^20 − 1. For a `Placed` from `place` both always hold [I: G6
   is `place`'s own; the stored box lies within the f64 box rounded by
   g/2, whose corners G3 keeps within 2^20 − 2 subpixels, and G7's
   budget plus the final rounding add under one subpixel]. A failure
   is `Error::PlacedOutOfRange`, the same on every renderer.
2. The box: rows and columns of the corner box by `div_euclid(32)`, as
   `walk_box` (`raster.rs` 698) converts endpoints. It contains every
   vertex, since each coordinate of the vertex rule is monotone in
   q_x and q_y [I]; so it contains `walk_box`'s box.
3. P and I (below, "Sizes without a readback"); `open` false: every
   R19b subpath is closed, so every row's covers sum to 0
   (`COUNTERS.md` "Per raster", P3) [I].
4. `pool.assign(rows + 1, P)`, the bound recorded (`set_bound`), the
   id issued, the fill queued in a second queue of flat fills.

Removed per flat fill [R, pf1 items 1 and 5; `renderer.rs`
1691-1750]: the validation walk, the copy into `queue_segments`, both
queue walks, and the flush's staging copies of segments, fill indices
and items.

**GPU, per flush with flat fills.** The flat fills are cut into chains
by `plan_flush`'s rule (`renderer.rs` 713-745) on P and on the key
widths; the chains' segments lie one after another in a GPU-private
segments buffer, so each chain's offset is known on the CPU. Kernels,
in a new `flat.metal` compiled at the renderer's start:

- **`flat_transform`**, one thread per output segment g of the flush,
  dispatched for the exact total (Σ n). Inputs: the parameters (total
  segments, flat fill count, arena words), the per-fill table and the
  arena. Thread g finds its fill f by binary search over the table's
  segment bases (at most 32 steps, as `batch_row_words` does,
  `rasterize.metal` 880-912), its local index l, its subpath by binary
  search over the path's subpath ends (at most 32 steps), the
  successor (l + 1, or the subpath's first point at its end), and
  transforms both points by R19b's rule with k = 39:
  S = (A0·q_x + A1·q_y) + C, X = (S + 2^38) >> 39, in `long`, as
  `xform_int` does (`xform.metal` 25-46) with k fixed. It writes the
  `Segment`, the fill's index within its chain, and the item count:
  0 for a horizontal segment, else ⌈(M + 1)/8⌉ with M the major
  lines, as `queue_walk_segments` computes it (`renderer.rs`
  2595-2606). Clamps: f to the fill count less one; l to the fill's
  n less one; every arena index to the arena's words less one;
  subpath search bounds to the path's subpath count. On valid data
  each clamp returns its input. No other loop.
- **Per flat chain**, in its compute pass before `batch_init`: the
  existing scan (`raster_scan_reduce`, `raster_scan_sums`,
  `raster_scan_blocks`; three dispatches, `batch.rs` 429-469) over the
  chain's item counts, its length a counts word the CPU writes (the
  chain's segment count), its cap the chain's I, its total to a new
  counts word; then **`flat_expand`**, one thread per item slot up to
  the chain's I (a count the CPU wrote): a thread at or past the
  total, clamped to I, returns; else it finds the last segment j with
  position ≤ gid by binary search (at most 32 steps) and writes
  `BatchItem { segment: j, first: (gid − pos[j])·ITEM_CELLS }`. Thread
  0 writes min(total, I) to `RC_ITEMS`, read only by later
  dispatches. The items are the CPU's table in order [I: segment order,
  first cells 0, 8, 16, ...; `layout.rs` 1050-1065].
- **The chain** then runs as today on these tables: `raster_count` and
  `batch_emit` gate on `rc[RC_ITEMS]` (`rasterize.metal` 409, 719) and
  are dispatched for I threads; every later kernel is unchanged.

**Count** (Q7's pick): a frame with flat fills makes 1 + 4·c_f more
dispatches than the same frame's chains today, c_f its flat chains,
and no more command buffers: the flush still joins the render's
command buffer (`renderer.rs` 1840-1845). c_f grows with Σ P / 2^21
(`PIECE_CAPACITY`, `raster.rs` 70) and with key-width cuts
(`BATCH_PIECE_MAX_BITS` = 45, `layout.rs` 759), as today's chain count
does; it does not grow with the number of fills or paths [I]. Today's
rule that a chunked fill gets its own command buffers
(`renderer.rs` 1807-1836) is unchanged and never applies to a flat
fill (Q7).

**Bounded by data the CPU wrote** (D-21's practice, `rasterize.metal`
65-81): the transform's thread count is the CPU's total; its two
searches have 32-step limits; the expand's thread count is the CPU's
I and its search 32 steps; the scan reads its length clamped to the
CPU's cap. Indices from the per-fill table are clamped as listed.

### Sizes without a readback

**Conclusion: the segment count is exact (the stored count); the
item and piece counts are bounded in closed form from n, L_x, L_y and
|A|; the GPU finds the exact item count and passes it on in the
counts buffer. The item bound is tight for short segments; the piece
bound is about two to three times the count on Paris [I], which can
add chains.**

Per segment, with rounded endpoints within half a subpixel of the
exact ones, |ΔX| ≤ (|A00|·|Δq_x| + |A01|·|Δq_y|)/2^39 + 1, so Σ|ΔX|
≤ (|A00|·L_x + |A01|·L_y)/2^39 + n, likewise Y [I]. `crossed`
(`raster.rs` 690-693) is at most (|d| + 31)/32. Hence, computed in
u128 with ceilings:

- **P** = ⌈((|A00| + |A10|)·L_x + (|A01| + |A11|)·L_y) / 2^44⌉ +
  ⌈n/16⌉ + 3n, from pieces = crossed_y + crossed_x + 1 per sloped
  segment (`renderer.rs` 2599).
- **I** = ⌈(...the same numerator...) / 2^47⌉ + ⌈n/128⌉ + ⌈9n/8⌉, from
  items = ⌈(M + 1)/8⌉ with M ≤ (|d| + 31)/32 on the major axis.

Options (Q4): **(a)** these bounds (pick); (b) a per-path box scaled
by ‖M‖, simpler and looser; (c) exact counts read back from a counted
pass, which design/007 rule 5 forbids and which would wait. Cost of
(a)'s looseness [I]: on Paris, segments are short (1.1 M segments for
50,620 fills, `paris-profile-2.md`), so I ≈ 1.13 n, but P ≈ 3n plus a
length term, against an actual count not measured; Σ P may pass
2^21 and cut the flat fills into two or three chains where today's
exact walk needs fewer, each adding 24 dispatches and a sort. Buffers
sized from P (keys 8 bytes, chain scratch 24 bytes a piece, `batch.rs`
334-349) grow accordingly and are kept. The experiment below counts
both.

### Byte equality (R46)

**Conclusion: the GPU computes R19b's vertex rule in exact 64-bit
integers on the same stored points as `transform_flat`, so a flat
fill's segments are `transform_flat`'s, in the same order, and its
raster is `cpu`'s and `simd`'s for the same `Placed`. A refused fill
never reaches the renderer: the layer prepares it by R19.**

- The arithmetic is the CPU function's (`flat.rs` 561-573): the same
  products, sum, tie and arithmetic shift; G6 bounds every
  intermediate below 2^63, so `long` does not wrap [R, design/016 "The
  SPEC amendment"]. What x12b covered: the vertex rule, every vertex
  equal on 13.4 M points [M, `xform-kernel.md` "Part (a)"]. What it
  did not: the segment assembly (successor, closing pair, dropped
  single-vertex subpaths), the per-fill search, the item counts and
  expansion. Those are integer index work, checked against the model
  (Testing plan).
- `cpu` and `simd` run `transform_flat` and `rasterize`; `metal`
  writes the same segments, so R46 holds by construction, and is
  tested.
- A segment of zero length is kept (R19b; `transform_flat` keeps it);
  it is horizontal, so its item count is 0, as `raster_count` would
  find no pieces for it [R, design/016 "`cpu` and `simd`"].
- Refusals (G2 to G7) are decided by `place` in the layer, before the
  renderer is called; the fill takes R19 (D-57). A `Placed` that
  fails `validate_placed` is an error on every renderer.
- A flat fill over the piece capacity: `metal` reads its points back
  from the arena on the CPU (shared memory the GPU never writes),
  runs `transform_flat` and queues the `PreparedFill` as today, which
  may chunk it. Same bytes [I].

### Culling and clipping

**Conclusion: cull on the corners of the stored path's f64 box under
L, which contains today's box, so every fill culled now stays culled
or is kept with no pixel inside the surface; decide "oversized"
exactly as today, computing `transformed_box` only for fills whose
corner box passes 2^14 px. Clipped fills stay on the first
preparation through the clipper.**

- Today: `transformed_box` (`clip.rs` 99) transforms every control
  point of every fill when L changes (`frame.rs` 595), 4.6 ms a Paris
  zoom frame and 3.5 ms of a deep-zoom frame [M, pf1]. The control
  points' box under L lies inside the transformed corners of their
  axis-aligned box [I], so the corner box (4 points) is a superset.
- **Culling** (`frame.rs` 608-613 tests the box against G): a fill
  whose corner box misses G is culled, and so would be today. A fill
  whose corner box meets G while its exact box misses is now kept: it
  is rasterized and placed, and has no pixel in the surface, since the
  surface lies inside G (design/013 "Terms") [I]. More fills and keys,
  no change of pixels; how many is counted in the experiment.
- **Oversized** (`frame.rs` 615-618, `OVERSIZED_PX` = 2^14, `clip.rs`
  47): options (Q6): **(a)** a fill whose corner box stays within 2^14
  px is not oversized (the exact box is inside it); otherwise its
  exact box decides, as today (pick: same clipped set, same pixels);
  (b) the corner box decides alone, an amendment to design/013,
  clipping some fills not clipped today; (c) `transformed_box` kept
  for every fill, no saving.
- **Clipped fills** (deep zoom, 29 of 31 fills in view [M, pf1]) take
  the clipper and R19, unchanged; their keys keep the clip offset. A
  deep-zoom frame then costs today's less most of `transformed_box`
  (about 3 of 3.5 ms [I]); the clipper's 4.7 ms and the pass over all
  50,620 instances stay (o3's work and a spatial index are not this
  piece).
- **G3 under rotation**: a fill near R17's limit can pass the
  oversized test and still fail G3 (its box corners rotated reach
  past 2^20 − 2 subpixels); it takes R19 (D-74's stated cost) [I].

### Levels in the layer

**Conclusion: the layer keeps one current level, a power of two; it
moves to a finer level when a requested ‖M‖_F exceeds it, and to a
coarser one only when every request of a frame is at most a quarter
of it. Flattened paths of the current level stay while it is current,
whether or not their fills are culled; at a level change the old
level's paths retire after the frame that changed it. A raster's key
includes the level.**

- **Rule** (Q5): **(a)** as above (pick: zooming back and forth across
  a power of two flattens once; a level serves down to a quarter of
  itself at up to twice the segments [I, design/012 "Levels"]);
  (b) the smallest power of two at least ‖M‖_F every frame, as p3-6
  used: a zoom oscillating across a boundary flattens every frame;
  (c) powers of four, as design/013's table assumed: fewer crossings,
  up to twice the segments always.
- **Per layer, not per path**: in the demo every fill has M = L
  (`frame.rs` 653-660), so one level serves the frame [R]; a caller
  with several norms gets the finest level they need, a cost to
  measure if such a caller appears [I].
- **Paths kept while current**: retiring flats of culled fills (the
  rasters' rule, design/015 "The policy") would release 50,589 Paris
  paths at deep zoom and flatten them again on the way out [M, pf1's
  fill counts; I, the consequence]. Kept, the arena holds at most one
  level of the scene's requested paths.
- **What a crossing costs** [I]: flattening every fill in view at the
  new level, 22.3 ms on Paris 1280 × 800 and 24.2 ms at 2048² [M,
  p3-6 `flatten`], plus the upload, about 1 to 2 ms for 10 MB [I],
  instead of the steady frame's few ms of `place`. On Paris that
  frame is about as long as today's zoom frame; on Tiger about 0.7 to
  0.9 ms more [M, p3-6 `flatten` 724 and 933 µs]. Flattening is
  lazy: a culled or clipped fill is never flattened.
- **Keys.** The demo's `Key` (`frame.rs` 163-168: fill, L, phase,
  clip) gains the level's bits: under hysteresis the level is not a
  function of L, and two levels give different segments (R19b). The
  layer's flat map is keyed by (the caller's path key, level).

### The API

**Conclusion: a sibling trait `FlatRenderer: Renderer` in
`spinext-core` with four methods, implemented by all three
renderers; `cpu` and `simd` share a small store in core; the layer
gains a flat map, the level rule and a second kind of miss. `no_std`
holds in core. Nothing enters Shapeland's renderer abstraction.**

```rust
// spinext-core, new file flat_renderer.rs
pub struct FlatId(pub u32);              // never reused

pub trait FlatRenderer: Renderer {
    /// Copies the path; never waits, never commits.
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error>;
    /// `validate_placed`, then as `rasterize` of
    /// `transform_flat(flat, placed)`.
    fn rasterize_placed(&mut self, flat: FlatId, placed: &Placed)
        -> Result<RasterId, Error>;
    /// Validates every pair first (none retained on failure), then
    /// one `rasterize_placed` per pair in order.
    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)])
        -> Result<Vec<RasterId>, Error>;
    /// Forgets the handle; never waits, never commits.
    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error>;
    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error>;
}

// spinext-core flat.rs, added beside the existing functions
pub struct FlatFigures { /* FlatPath's fields but points and
    subpath_ends; n; stored box; l1: [u64; 2] */ }
impl FlatPath { pub fn figures(&self) -> FlatFigures; }
pub fn place_figures(f: &FlatFigures, m: Transform, t: [f64; 2])
    -> Result<Placed, Error>;              // `place` calls it
pub fn validate_placed(f: &FlatFigures, p: &Placed)
    -> Result<PlacedBounds, Error>;        // corner box, P, I
```

- **Options for the rasterize call** (Q1): **(a)** `rasterize_placed`
  with the layer running `place_figures` (pick: refusals known at
  request time, where the caller can prepare by R19; one `place` per
  fill; the renderer's check O(1)); (b) design/012's
  `rasterize_flat(FlatId, M, t)`, the renderer placing: refusals
  surface at commit, after the miss closure is gone, so the layer
  would need a second phase to prepare them; (c) both, `place` twice,
  about 40 ns a fill more [I, p3-6's Paris `place` 4,572 µs less
  `transform_flat` at 2.03 ns a segment, over 50,620 fills].
- `place` is unchanged in behaviour: its body moves into
  `place_figures` (its empty-path test reads n = 0 instead of
  `points.is_empty()`); `place`'s tests pin its output.
- **Errors**: `UnknownFlat(FlatId)`, `PlacedOutOfRange`; `Refused` is
  never returned by the renderer.
- **`cpu` and `simd`**: a `FlatStore` in core (a `BTreeMap<FlatId,
  FlatPath>`, `alloc` only) holds uploads; `rasterize_placed` is
  `validate_placed`, `transform_flat`, `rasterize`. So the testkit
  compares all three through one trait.
- **`spinext-retain`**: `Layer` gains a map (path key, level) →
  (`FlatId`, `FlatFigures`); `request_flat(path_key, make)` returning
  the figures (a miss calls `make`, which flattens; the `FlatPath` is
  held until commit, uploaded there, and only its figures kept); a
  miss kind `Make::Placed(flat, placed)` beside `PreparedFill`;
  commit calls `upload_flat` for new paths, `rasterize_all` for
  prepared misses and `rasterize_placed_all` for placed ones, both
  validated before either retains anything; `release_due` releases
  retired flats with `release_flat`. `R: Intermediates + FlatRenderer`.
- **Demo**: a `Preparation::{First, Second}` switch on `Stage`; under
  `Second`, a fill not clipped is flattened through the layer at the
  current level and placed with M = L, t = the phase (`view.rs`
  331-355 gives d and the phase; the path is no longer shifted by
  L⁻¹·f); a refusal prepares the shifted path by R19 as today.
  `First` stays the default until the last step, so `frame_oracle.rs`'s
  lockstep tests (`frame_oracle.rs` 1-31) keep running unchanged.

### SPEC and COUNTERS

**Conclusion: no rule changes meaning. One sentence is proposed for
R47 item 10, for the owner to adopt separately; `COUNTERS.md` needs
nothing; no protected file is edited.**

> **R47 item 10, proposed:** "R46: identical bytes across thread
> counts, repeated runs, and frame sequences rendered with and
> without raster reuse, and with fills prepared by R19b from
> flattened paths kept across frames."

Why no more [I]: R46 already names the implementation, retention and
storage layout; R19b's output, R21's stored count and R22 already
describe a flat fill; `segments` in `COUNTERS.md` "Per raster" counts
the prepared fill's segments, which a flat fill has. Protected files
(`spinext/PROGRESS.md`, "What needs Josh"): none needs an edit. New
`Error` variants could break an exhaustive match; design/016 found
`fixtures.rs` 282 matches a tuple [R, design/016 "Conformance"], and
step g1 confirms the workspace builds with protected files untouched.
New files: `spinext-core/src/flat_renderer.rs`,
`spinext-metal/src/flat.metal`, `spinext-metal/src/flat.rs`,
`spinext-metal/src/model/flat.rs`, testkit `flat_renderer.rs`, tests
and timing units beside the existing ones.

### The experiment before the build

**Conclusion: the harness has the CPU side (`flat`, `flat-frame`,
`flat-bench` groups) and the bare vertex rule on the GPU (`xform`);
it lacks `metal` with R19b fills and three counts. The smallest
measurement that would show the piece does not pay is Tiger's zoom
frame on `metal` with R19b fills prepared on the CPU, against its
R19 frame: if the GPU's extra time for 1.49 times the segments
exceeds the CPU time this piece removes there (about 0.6 ms [I]),
Tiger gets slower and the piece pays only on Paris-sized scenes.**

What exists [R, `workloads/`]: `xform` (x12b, synthetic points, the
vertex rule alone); `flat` (`flatten:`, `place:`, `prepare-alt:` on
Glyph, Line, Paragraph, CPU); `flat-frame` (whole `cpu` and `simd`
frames); `flat-bench` (`flatten:`, `place:`, `prepare-alt:` on Tiger
and Paris at the zoom block's views, CPU, `flat_bench.rs` 1-60). The
`bench` blocks time the demo's zoom frame on `metal` today
(`bench_blocks.rs` 1-34).

Missing, as step g0 (D-83 item 2 approved timing `metal` with R19b
fills):

1. **`metal` frames with R19b fills** on Tiger and Paris at the zoom
   views: the fills `flat-bench` builds, prepared by `transform_flat`,
   `rasterize_all`, render, release; against the same fills by
   `prepare`. Rows as `flat-frame`, plus `gpu_cb_plain`. It times
   what extra segments cost `metal`'s walks and GPU.
2. **Counts, CPU only**, per view: Σ P against the pieces of the
   fills' segments (`walk_box`'s sum), Σ I against the items, the
   chains each would cut; the corner box against `walk_box`'s box in
   place-item candidates; fills kept by corner-box culling that
   `transformed_box` culls; G3 refusals at the `rotate` views.

Reading: design/012's row "Retained paths (A)" asks that the frame's
wall fall by more than the transform, item finding and extra
candidates add. g0 bounds the last two terms and the segments' share;
the stage kernels themselves are timed at g3.

### Steps

**Conclusion: nine steps; tests by a different agent first (D-19);
g0, g2 and g5 are pure additions; the first kernel runs at g3, after a
`wip` commit; the first existing bench block gets faster at g7, the
demo's switch, which is last.**

| Step | Builds | Must pass | Measures |
|---|---|---|---|
| g0 | timing units and counts above | outputs hashed stable; A/A shows nothing established | the experiment |
| g1-t | test agent: core tests (`validate_placed`, bounds against seeded and corpus fills, figures), model tests, GPU stage tests and three-renderer tests, all ignored | compile; fail at `unimplemented!` only | |
| g1 | `FlatId`, `FlatFigures`, `place_figures` (`place` delegating), `validate_placed`, bounds, `Error` variants, `FlatRenderer`, `FlatStore`; `cpu`, `simd` impls | core tests; `place`'s and every flatten test unchanged; seeded `cpu` = `simd` through the trait; android `no_std` clippy; protected files untouched | |
| g2 | `model/flat.rs`: what `flat_transform`, the scan and `flat_expand` write, byte for byte | model segments = `transform_flat`'s; model items = `queue_walk_cell_runs`' on them; bounds ≥ actual | |
| g3 | `wip` commit, then `flat.metal`, the arena (upload, growth, release, compaction), encoding behind `testing` hooks | GPU stage outputs = model on seeded, corpus, Tiger and Paris paths; kernel loop audit | the stage's GPU time at Line, Tiger, Paris sizes |
| g4 | `MetalRenderer: FlatRenderer`: flat queue, flat chains, CPU fallback over capacity | three renderers equal (rasters, frames) on seeded and mixed frames; `release_flat` never waits (counted waits 0); compaction with renders in flight | flush log: dispatches, chains |
| g5 | harness: `metal` flat-frame blocks on Tiger and Paris through the trait | as g0 | the first block faster: these, against g0's R19b-on-CPU rows |
| g6 | layer: flat map, levels, `Make::Placed`, retirement | layer model tests extended; existing layer tests unchanged | |
| g7 | demo: `Preparation::Second`, level in `Key`, corner-box culling; bench blocks gain a second-preparation variant; report | demo frames under `Second` equal `cpu` under `Second`; oracle tests under `First` unchanged | `bench:` zoom, rotate, frac-pan, deep-zoom, both preparations |

Expected at g7 [I, from pf1's figures, before
o1 to o3's gains, which overlap the walks]:

- **Paris 1280 × 800 zoom**: CPU removed about 13.7 (`prepare`) +
  16.9 (`rasterize_all`) + 3.5 (path copy) + 3 (staging copies) + 4
  (most of `transformed_box`) ≈ 41 ms; added about 2 to 8 ms
  (`place`, bounds, queueing at 40 to 150 ns a fill) and 1 to 3 ms of
  GPU (16% more segments, the stage, perhaps a chain more); so from
  72.9 to about 35 to 40 ms.
- **Paris 2048² zoom**: from 84.1 to about 45 to 50 ms (its GPU wait
  is 24 ms [M, pf1]).
- **Tiger zoom**: `prepare` 0.33 ms plus walks of about 0.4 ms [I,
  46,670 segments at about 8 ns] of a 2.73 ms frame, less 49% more
  segments on the GPU: about a fifth shorter, or nothing if g0 shows
  the GPU taking it back.
- **Deep zoom**: about 3 ms of 17.6 (culling only). **Move**: none.
- **A level crossing** on Paris: about today's zoom frame.

### Testing plan

**Conclusion: a model of each new kernel, byte equality of the GPU
stage with it and of the model with `transform_flat` and the CPU item
walk, the three renderers equal through the trait, the bounds tested
as inequalities on every input, and a mutation per rule; tests from
an agent other than the builder (D-19, design/003).**

- **By hand**: SPEC 9.10's square placed at t = (0.25, 0) and
  (1/64, 0), segments as SPEC states; a single-vertex subpath between
  two others; a zero-length segment; an all-horizontal fill (no
  items); segments of 8 and 9 cells; a vertical segment of 2^20
  subpixels; the corner box at ±(2^20 − 1); a `Placed` one unit past
  G6, and one with a corner vertex at 2^20 (`PlacedOutOfRange` on all
  three); a fill with P over 2^21 (CPU fallback, equal bytes).
- **The model** (`model/flat.rs`, as `model/` does for every stage,
  `model.rs` 1-19): plain Rust writing the segments, fill indices,
  item counts, positions, items and counts words; compared with the
  GPU byte for byte, and itself with `transform_flat` and with
  `queue_walk_segments` and `queue_walk_cell_runs` on its output.
- **Bounds**: P ≥ pieces, I ≥ items, corner box ⊇ `walk_box`'s box on
  seeded paths and placements across G3's boundary, the corpus (665
  files, 2,331 paths), Tiger and Paris at the bench views; the
  largest ratios recorded.
- **Seeded equality**: `cpu`, `simd` (1, 2, all threads) and `metal`
  give equal raster values and frames from flat fills, in frames that
  mix R19 fills, R19b fills prepared on the CPU and flat fills, and
  across releases, compactions and arena growth with renders in
  flight; the corpus and multi-app scenes at two levels under
  similarities, shears up to refusal and fractional translations
  (R46, R47 items 2, 8, 10).
- **Timeline**: `release_flat` and `upload_flat` make no counted wait
  and no command buffer (`testing` tallies, as design/014's tests).
- **Mutations** (each run and restored): the tie term dropped; k =
  38; the closing segment to the subpath's second point; a
  single-vertex subpath kept; the item count without the horizontal
  test, or ⌊ for ⌈; `flat_expand`'s `first` off by one cell; the fill
  search off by one; P without its 3n term; the corner box from two
  corners; `validate_placed` skipping G6; a released path's words
  reused before compaction.

## Portability notes

- **Core-portable**: `FlatFigures`, `place_figures`, `validate_placed`,
  the bounds, `FlatStore` and the trait, all in `spinext-core`,
  `no_std`; the integer kernels port to any backend with 64-bit
  integers, or with 32-bit halves (D-56, OQ-38).
- **Prototype-only**: the arena and kernels in `spinext-metal`; the
  layer's level rule (policy, `spinext-retain`).
- **Forma** stays a drop-in behind Shapeland's abstraction,
  unmodified; a polyline kept in path units is its retained form too
  (OQ-23, design/012).

## Alternatives considered

- **Items found by binary search inside count and emit** (design/008's
  alternative, no table): two fewer dispatches per chain, two changed
  kernels whose bytes today's tests pin; lost to an expansion that
  leaves them untouched (Q3).
- **Per-segment fill indices written by the CPU**: no search in the
  transform, but 4 bytes per segment of CPU writes, the kind of work
  this piece removes.
- **Mixed chains** of flat and first-preparation fills: fewer chains,
  but each chain's segment and item tables would be part CPU-written,
  part GPU-written; lost to separate chains (Q7).

## Open questions introduced

None for `plan/open-questions.md`. OQ-42 is untouched: the frame's
placement stays unkept.

## Questions for the owner

**Q1. The rasterize call.** (a) `rasterize_placed(FlatId, &Placed)`,
`place` in the layer (pick). (b) `rasterize_flat(FlatId, M, t)` as
design/012 wrote, refusals handled in a second commit phase. (c) Both
place, 40 ns a fill twice.

**Q2. The stored form.** (a) 8 bytes a point, subpath ends searched
(pick). (b) 12 bytes a point with a successor word. (c) The first
point repeated per subpath.

**Q3. Items on the GPU.** (a) Count in the transform, scan and expand
into the existing item table (pick). (b) Count and emit search for
their item themselves. (c) Items still built on the CPU from
`transform_flat` output, keeping the walks this piece removes.

**Q4. Sizes.** (a) Closed-form P and I from L_x, L_y (pick). (b) A
per-path box scaled by ‖M‖. (c) Measure the actual counts at upload
under identity and scale them, unproven as a bound.

**Q5. Levels.** (a) Powers of two with a quarter's hysteresis, one per
layer, kept while current (pick). (b) No hysteresis. (c) Powers of
four.

**Q6. "Oversized" in the demo.** (a) Corner box first, exact box when
it passes 2^14 px (pick). (b) Corner box alone, amending design/013.
(c) The exact box for every fill.

**Q7. Chains and capacity.** (a) Flat fills in chains of their own;
one over the piece capacity transformed on the CPU (pick). (b) Mixed
chains. (c) Flat fills chunked on the GPU, a new path through
`rasterize_into_pool`.

**Q8. R47 item 10's sentence.** (a) Adopt it (pick). (b) Leave R47 as
it is; R46 covers the case.

## What approval covers

This design with its picks, for steps g0 to g7, built on a branch
off `spinext` and merged only after the owner's approval (D-83 item
3). It does not amend `SPEC.md` (Q8 is a separate decision), touches
no protected file, adds no fast variant, no threads and no key index.
Changing the demo's default to the second preparation is g7's, not
earlier.

## Not known

- The GPU time of `flat_transform` with its two searches, the scan and
  `flat_expand` at Paris's 1.28 M segments: x12b timed only the
  vertex rule (31.5 µs at 737,090 points).
- Σ P against the actual pieces on Paris and Tiger, so how many flat
  chains a frame cuts; the extra place-item candidates of the corner
  box; how many fills corner-box culling keeps.
- What 16 to 49% more segments cost `metal`'s GPU per frame; g0
  measures.
- `place`'s own cost per fill; 40 ns is inferred from p3-6's totals.
- The baseline after o1 to o3: their timing chain had not run when
  this was written down (`spinext/PROGRESS.md`, 2026-12-19 10:45).
- How many subpaths Paris's paths have, which sets the subpath search
  and the arena's subpath words.
- That Metal's retained command buffers keep a replaced arena buffer
  alive: Metal's documented behaviour, not tested here.
- Where code and documents disagree, the code read here wins:
  design/012's piece bound "plus 2n" is 3n with today's per-segment
  count (crossed_y + crossed_x + 1, `renderer.rs` 2599); design/012
  and design/007 rule 2 describe one chain per batch, but
  `plan_flush` cuts chains at 2^21 pieces of bound and gives each
  chunked fill command buffers of its own (`renderer.rs` 713-745,
  1807-1836), so today's dispatch count already grows with a frame's
  pieces, though not with its fills; design/012's 0.6 MB for Line's
  points at a level is 0.82 MB at level 2 (102,113 stored segments,
  `second-preparation.md`); design/013 assumed levels a factor of 4
  apart, the p3-6 units used powers of two.
