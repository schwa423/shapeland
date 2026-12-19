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

**A flattened path is uploaded once, after a check of its structure,
into a renderer-owned arena (8 bytes a stored point, 4 a subpath,
written by the CPU, never by the GPU). Per frame the CPU writes 80
bytes per fill into the staging set and nothing per segment; one GPU
dispatch per flush writes every segment of every flattened fill with
its item count, and four dispatches per chain turn the counts into
the item table the existing rasterize chain reads unchanged. Buffer
sizes come from per-path figures computed at upload, so nothing is
read back.** The retention layer keeps flattened paths per (path,
level), runs `place` and the two core validators itself, so that a
refused fill falls back to the first preparation at request time and
commit cannot fail on validation; the demo switches to it last.

**What a loose bound costs.** Rasterize chains, each with 24
dispatches and a sort, number at least the frame's piece bound over
2^21, as today; the closed-form bound is at least about 3 pieces a
stored segment, so on scenes of short segments it cuts about three
times as many chains as today's exact walk, and Paris needs at least
two flat chains from that term alone. g0 measures the cost; Q4 offers
a tighter bound. Every write of the chain is clamped to the capacity
the CPU reserved, and a bound found exceeded is reported, never
silent ("When a bound is wrong").

The picks, each in "Questions for the owner": a placed fill as the
renderer's input (Q1); 8 bytes a stored point (Q2); items expanded on
the GPU into design/008's table (Q3); the closed-form piece bound, or
a tighter proven one if g0's counts favour it (Q4); power-of-two
levels with hysteresis (Q5); culling on each path's control box under
the second preparation only (Q6); flat fills in chains of their own
(Q7).

Dispatches added per flush: 1 + 4·c_f + 20·(c_f − c), and c_f − c more sorts ("Count");
command buffers added: none. Expected [I]: Paris 1280 × 800 zoom from 72.9 to about
35 to 43 ms a frame; Paris 2048² from 84.1 to about 43 to 51 ms;
Tiger's zoom frame up to a quarter shorter, or not at all; move frames
unchanged.

## Terms

SPEC's terms (path, fill, prepared fill, segment, piece, raster), R19b's
(level s, stored point q, stored segment, placement (M, t), `Placed`:
A and C with k = 39), design/008's (major axis, cell, item, here
`BatchItem`, called "cell run" in the renderer) and design/014's
(timeline value, busy-until, fold, staging set) are used as defined
there. Added:

- **Flat fill**: a fill rasterized from a retained flattened path
  under a `Placed`. **First-preparation fill**: one given as a
  `PreparedFill` (R19, or R19b written by `transform_flat` on the CPU).
- **Arena**: the renderer's buffer holding every uploaded path's
  stored points and subpath ends. **Upload**: the CPU's checked copy
  of a `FlatPath` into it; `FlatId` its handle, never reused.
- **Figures** (`FlatFigures`): a `FlatPath`'s fields but its points,
  unchanged (rule, level, F3's box, origin, h, e, Q), plus: `empty`
  (the path has no stored point, F3), the stored segment count n, the
  box of the stored points after the drop (q_x and q_y minima and
  maxima), and the sums L_x = Σ|Δq_x| and L_y = Σ|Δq_y| over the
  stored segments, closing ones included.
- **Corner box**: the box of the four vertices the vertex rule gives
  the corners of the stored points' box under a `Placed`.
- **Control box under L**: F3's box's four corners transformed by
  R18's expression.
- **Piece bound P, item bound I**: per flat fill, upper bounds on its
  pieces and its items, computed on the CPU from the figures and A.
- **Flat chain**: a rasterize chain (design/007; 6 dispatches, the
  sort, 14 dispatches: `batch.rs` 6-17) whose fills are all flat.
- Marks: [R] read, with its place (file:line at `b54db26`, or a
  document's section); [M] measured, with its report; [I] inferred,
  with its basis.

## Context

**On the Paris zoom frame the CPU spends about 41 of its 58 ms on
work this piece removes or replaces, and the GPU's 13.5 ms adds to the
frame in full.** [M, `spinext/reports/paris-profile-2.md`, zoom 1280 ×
800, `frame_wall` 72.93 ms, `frame_cpu` 58.08 ms]: `prepare` with its
allocations 13.7 ms; `rasterize_all` 16.9 ms (validation 2.2, the
copy and box walk 3.6, the item and `open` walk 11.2); the path copy
before `prepare` 3.5 ms; `transformed_box` and its map 4.6 ms; the
staging copies in `write_tables` 3.45 ms; the GPU wait 14.64 ms
against a command buffer of 13.52 ms (`gpu_cb_plain`). The demo waits
for each frame, so the GPU is not hidden behind the CPU. Steps o1 to
o3 shrink the walks, the layer's hashing and the per-instance lookups
without removing per-segment CPU work (`spinext/PROGRESS.md`,
2026-12-19; o1 and o2 committed, o3 running, none timed yet).

design/016's `place` and `transform_flat` on the CPU take 0.345 of
`prepare`'s time on Paris and 0.397 on Tiger but store 16 to 49% more
segments [M, `second-preparation.md`, p3-6]. The GPU vertex rule costs 9.96 µs at 73,709 points and 31.5 µs at 737,090,
1.16 and 1.11 times a float kernel, every vertex equal three ways on
13,372,855 points [M, `xform-kernel.md`].

## Goals / Non-goals

Goals: flattened paths retained on the GPU, handles the renderer's,
lifetime the layer's (D-53); a flat fill's segments, box, bounds and
items made without the CPU touching a segment; byte equality with
`cpu` and `simd` (R46); no dispatch or command buffer per fill or
path; the demo's transform-change frames on it.

Non-goals: the persistent key index (design/012 piece 6, OQ-42's
placement); raster lifetime classes (piece 5); image paint; flattening
on the GPU; threads (D-57); any fast variant (D-55); clipped fills
taking R19b (design/016 "D-62 and the demo's clipper"); a sort above
2^21 keys.

## Design

### What lives on the GPU, and for how long

**Conclusion: the arena holds each uploaded path's stored points and
subpath ends in one shared buffer the CPU appends to and the GPU only
reads; the renderer keeps each path's figures on the CPU; the layer
owns the `FlatId` and releases it; a release frees nothing at once,
and holes are reclaimed by copying the paths still needed into a new
buffer on the CPU. Nothing waits and nothing commits at an upload or
a release.**

- **Upload checks.** `FlatPath`'s fields are public (`flat.rs` 29-48),
  so `validate_flat(&FlatPath) -> Result<FlatFigures, Error>` (core,
  new) runs on every renderer's `upload_flat` and in the layer before
  it: `subpath_ends` non-decreasing, each at most `points.len()`, the
  last equal to it (or both empty); every |q| at most 2^29 (flatten's
  own bound, `flat.rs` 379) and at most Q on its axis; level finite
  and positive; e within F5's range, −988 ≤ e ≤ 931 (0 when h = 0),
  so that `place_figures`' 2^(e+44) and 2^(−e) are normal (`pow2`
  asserts its range, `flat.rs` 92-95); n at most 2^20 (R21). It
  computes n, `empty`, the stored box and L_x, L_y from the points in
  the same pass, and under Q4 (b) R by the sweep (the renderers'
  call; the layer's, which needs no bound, skips it). A failure
  is `Error::InvalidFlatPath`, the same on all three renderers.
  `flatten`'s output always passes [I]; G6 then bounds the GPU's
  `long` products, since every |q| is within Q.
- **Layout.** Per path, in u32 words from its base: 2n words of
  points, then one word per subpath kept (one past its last point,
  relative to the base). Single-vertex subpaths are dropped: they give
  no segment (R22; `transform_flat`, `flat.rs` 581-610, skips them),
  so each remaining point starts one segment and the point count is n.
  The renderer's record per `FlatId` (about 120 bytes [I]): figures,
  base, subpath count, a dead flag and a count of queued fills naming
  it.
- **The closing segment** (Q2): the kernel finds a point's subpath by
  binary search over the path's subpath ends, keeping 8 bytes a point.
- **Memory** [I, from p3-6's stored counts]: arena 10.2 MB for Paris
  1280 × 800 (level 2), 11.6 MB at 2048² (level 4), 0.56 and 0.77 MB
  for Tiger; records about 6 MB in the renderer and 5 MB in the layer
  for Paris; per flush, GPU-private, about 40 MB on Paris (segments,
  fill indices, item counts, items), grown by doubling and kept, in
  place of about 31 MB of staging copies today.
- **Upload** writes at the arena's end, a range no command buffer
  reads, so it needs no wait [I]. When the arena is full, it is
  replaced by one of twice the size into which the CPU copies the old
  buffer's used words verbatim, so bases do not change and paths named
  by queued fills, released or not, stay where they were. Committed
  command buffers keep the old buffer: `Kernels::command_buffer`
  (`kernels.rs` 567-569) calls `commandBuffer`, which retains the
  buffers bound to it [I, Metal's documented behaviour; the pool's
  compaction relies on the same, `batch.rs` 21-25].
- **Release** (`release_flat`) marks the record dead and adds its
  words to the holes; those words are never written again in that
  buffer, so no busy-until is needed (design/014, "Release, fold and
  reuse").
- **Compaction**: when holes exceed live words, the next flush first
  copies, on the CPU, every path that is live or named by a queued
  fill into a new buffer and rewrites those bases, then writes its
  tables. O(live bytes), about 1 ms for Paris's 10 MB [I], once per
  live size of churn.
- **Handles**: `FlatId(u32)`, never reused; when exhausted,
  `upload_flat` returns `Error::FlatIdsExhausted` instead of
  panicking as raster ids do (`renderer.rs` 1515): a Paris level
  crossing uploads 50,620 paths.
- **The raster pool** is unchanged, except that a flat fill reserves
  its entries from P and its row words from the corner box, both
  looser than today's walk, until the raster is learned (design/014,
  `learn_complete`, `renderer.rs` 1982-1989). With P near 3 pieces a
  segment, the pool may grow to about three times today's reservation
  before `learn` [I].

### The per-frame work

**Conclusion: per flat fill the CPU computes the corner box, P and I
in O(1), assigns a header slot and writes one 80-byte row and one
`BatchFill` into the staging set; it no longer copies, walks or
validates segments, builds items, or computes `open` (false for every
closed polygon). The GPU runs one transform dispatch per flush and
four dispatches per flat chain before the chain's existing twenty and
its sort.**

**CPU, per flat fill** (in `rasterize_placed`, queued as `queue_fill`
is, `renderer.rs` 1475-1508):

1. `validate_placed(&figures, &placed) -> Result<PlacedBounds, Error>`
   (core, new). For an empty path or n = 0: nothing to check;
   `FillBox::default()`, P = I = 0, and the fill gets no row in the
   transform table, as an empty `PreparedFill` gets today. Otherwise:
   G6's row check exactly in i128 (as `place`, `flat.rs` 526-538), and
   the corner box's four vertices by the vertex rule, each |X|, |Y| at
   most 2^20 (`MAX_PREPARED_COORDINATE`, `limits.rs` 21, the limit
   `validate_prepared_fill` applies). A failure is
   `Error::PlacedOutOfRange` on every renderer. A `Placed` from `place`
   is expected to pass [I: the stored box lies within F3's box rounded
   by g/2, whose corners G3 keeps within 2^20 − 2 subpixels, and G7's
   budget and the final rounding add under one subpixel]; the layer
   checks it anyway and falls back to R19 if not.
2. The box: rows and columns of the corner box by `div_euclid(32)`, as
   `walk_box` (`raster.rs` 698) converts endpoints. It contains every
   vertex, each coordinate of the vertex rule being monotone in q_x and
   q_y [I], so it contains `walk_box`'s box.
3. P and I ("Sizes without a readback"); `open` false: every R19b
   subpath is closed, so every row's covers sum to 0 (`COUNTERS.md`
   "Per raster", P3) [I].
4. `pool.assign(rows + 1, P)`, the bound recorded (`set_bound`), the
   id issued, the fill pushed on a second queue, of flat fills.
   `flush_queue`'s early return (`renderer.rs` 1603) tests both
   queues, and the end of a flush clears both (1657-1660).

Below `Stages::All`, `rasterize_placed` runs `transform_flat` on the
CPU and `add_on_cpu`, as `rasterize_all` does for prepared fills
(`renderer.rs` 2834-2838).

Removed per flat fill [R, pf1 items 1 and 5]: the validation walk
(`rasterize_all`, `renderer.rs` 2828-2830), the copy into
`queue_segments` and both queue walks (`queue_fill`, 1473-1505), and
the flush's staging copies of segments, fill indices and items
(`write_tables`, 1691-1750).

**CPU-written tables.** The per-fill rows and the flat chains'
`BatchFill`s go into the staging set chosen by the flush, under its
busy-until (`flush_queue`, 1618-1633; design/014 "The second staging
set"): `Tables` gains one table, `flat_fills`, laid out by
`plan_flush` beside the others at `TABLE_ALIGN`, and the flat chains'
`BatchFill`s use the existing `fills` table. A row: the dense segment
base, the output base, arena base, n, subpath base and count, the
fill's index in its chain, A (4 × i64) and C (2 × i64): 80 bytes.

**GPU-private tables and alignment.** Segments, fill indices, item
counts and items of all flat chains live in four GPU-private buffers
(grown by doubling, ordered by Metal's hazard tracking as the chain
scratch is). Each chain's start is padded to a multiple of 64
segments, so that its segment (16 bytes), fill-index and count (4
bytes) offsets are multiples of `TABLE_ALIGN` = 256 (`batch.rs`
61-65), and each chain's items to a multiple of 32 items (8 bytes).
The row's output base is the fill's padded index; its dense base is
the prefix of n over the flush's flat fills in the table.

**Kernels**, in a new `flat.metal` compiled at the renderer's start:

- **`flat_transform`**, one thread per dense segment g of the flush,
  dispatched for the exact total Σ n. Thread g finds its row f as the
  last row whose dense base is at most g, by binary search of at most
  32 steps (as `batch_row_words` does, `rasterize.metal` 892-901), so
  that no zero-length run of rows can win; its local index l = g −
  base; its subpath, the first whose end exceeds l, by binary search
  over the path's subpath ends (at most 32 steps); the successor (l +
  1, or the subpath's first point at its end); and transforms both
  points by R19b's rule with k = 39: S = (A0·q_x + A1·q_y) + C, X = (S
  + 2^38) >> 39, in `long`, as `xform_int` does (`xform.metal` 25-46)
  with k fixed. It writes, at output base + l, the `Segment`, the
  fill's index in its chain, and the item count: 0 for a horizontal
  segment, else ⌈(M + 1)/8⌉ with M the major lines, as
  `queue_walk_segments` computes it (`renderer.rs` 2595-2606). Clamps,
  each the identity on valid data: f to max(rows, 1) − 1; l to max(n,
  1) − 1; every arena index to the arena's words less one; the
  subpath index to max(count, 1) − 1; the output index to the
  buffer's length less one. No other loop.
- **Per flat chain**, in its compute pass before `batch_init`: the
  scan's three dispatches (`raster_scan_reduce`, `raster_scan_sums`,
  `raster_scan_blocks`, `batch.rs` 429-469) over the chain's item
  counts, through a variant of `scan()` that binds `values` at the
  chain's offset (today's binds it from 0, `Arg::Buf`, 444 and 457).
  Its length is the counts word `RC_FLAT_LEN` = 8, which the CPU
  writes with the chain's segment count; its cap and its `bound` (the
  dispatch size) are that segment count; its total goes to
  `RC_FLAT_TOTAL` = 9 (`RC_WORDS` becomes 10, `msl.rs` 72). Then
  **`flat_expand`**, one thread per item slot up to the chain's I (a
  count the CPU wrote): a thread at or past min(total, I) returns;
  else it finds the last segment j with position ≤ gid by binary
  search (at most 32 steps) and writes `BatchItem { segment: j, first:
  (gid − pos[j])·ITEM_CELLS }`; thread 0 writes min(total, I) to
  `RC_ITEMS`, read only by later dispatches. The items are the CPU's
  table in order [I: segment order, first cells 0, 8, 16, ...;
  `layout.rs` 1050-1065; a zero-count segment never holds the last
  position at most gid below the total].
- **The chain** then runs as today: `raster_count` and `batch_emit`
  gate on `rc[RC_ITEMS]` (`rasterize.metal` 409, 719), dispatched for
  I threads; every later kernel is unchanged.

**Every loop and index bounded by data the CPU wrote** (the kernels'
rule, `rasterize.metal` 65-81, design/007 "Rules every stage obeys"):
thread counts are the CPU's totals and bounds; the searches stop at
32 steps; the scan's length is clamped to the CPU's cap; table
indices are clamped as listed; and the chain's keys are clamped to
its reserved capacity (below).

**When a bound is wrong.** Today the chain's kernels may trust their
counts, because the CPU's walk is exact: `batch_emit` writes
`keys[at + n]` with `at` a scan position (`walk`, `rasterize.metal`
385, 393), and `batch_heads` (744), `raster_run_starts` (513) and
`batch_compact` (769) run to `rc[RC_KEYS]` or `rc[RC_RUNS]` uncapped.
Under this design P, P' and I are derived, so a mistake in them must
not write out of bounds. Changes to existing kernels, in g3:

- `walk` gains a `cap` argument and skips any key write at or past it;
  `batch_emit` passes `p.pieces_cap` (the chain's Σ P, for which the
  keys and the chain's scratch are reserved, `batch.rs` 481), and
  `raster_emit` and `raster_count` pass `UINT_MAX`, so their behaviour
  is unchanged.
- `batch_emit`'s thread 0 writes `rc[RC_KEYS]` = min(rc[RC_KEYS],
  p.pieces_cap) (no thread of that dispatch reads it) and sets bit 0
  of a new counts word `RC_OVERFLOW` = 10 (`RC_WORDS` becomes 11) when
  it clamps. Every later count then stays within the reserve: the sort
  reads `RC_KEYS` (its `max_count` is already the bound, `batch.rs`
  572-577), runs and entries are scanned from keys, and entries,
  written at the pool's end, number at most the Σ P the pool reserved
  [I]. `batch_heads` also takes min(rc[RC_KEYS], p.pieces_cap), so it
  does not depend on that order.
- `flat_expand`'s thread 0 sets bit 1 of `RC_OVERFLOW` when the item
  total exceeds I (the items are already clamped to I).

Each change only adds a condition: no existing clamp is weakened, and
on valid data every byte is today's. Cost [I]: one comparison per key
write and one store per chain, small beside walks of up to 16 pieces.

**Reporting.** A clamped chain drew wrong rasters. The `RC_OVERFLOW`
words sit in the staging set's `rc` table, which the CPU rewrites only
after the set's busy-until completes. When the renderer next takes
that set (`take_staging_set`, `renderer.rs` 1676), and in
`sync_pool`, it reads the previous flush's chains' overflow words
(shared, complete: no wait), adds them to a counter `bound_overflows`
in the flush log (`testing`), and asserts zero, panicking with
"internal error: a flat chain exceeded its piece or item bound", as a
frame slot's composite error word is checked today (`renderer.rs`
521-528; failures outside SPEC panic, per the `Renderer` trait). The
report comes one or two flushes late. Tests in `gpu_bounded_loops.rs` (g1-t, run at
g3): a chain with its capacity forced below its true count leaves
guard words past the keys buffer and the pool untouched, sets the
word and is reported; the corpus, Tiger, Paris and seeded scenes run
with `bound_overflows` asserted 0.

**Count.** Per flush with flat fills: 1 transform dispatch, then per
flat chain 4 + 20 dispatches and a sort; no command buffer is added,
since the flush joins the render's command buffer (`renderer.rs`
1840-1845). Against today's walk on the same fills, the frame makes 1
+ 4·c_f + 20·(c_f − c) more dispatches and c_f − c more sorts. c_f is
set by `plan_flush`'s rule (`renderer.rs` 713-745): a chain closes at
2^21 pieces of bound (`PIECE_CAPACITY`, `raster.rs` 70, the sorter's
maximum) or at 45 bits of key widths (`BATCH_PIECE_MAX_BITS`,
`layout.rs` 759). So c_f ≥ ⌈Σ P / 2^21⌉: proportional to the scene's
pieces bound, not constant. Paris 1280 × 800: Σ P ≥ 3n + ⌈n/16⌉ =
3,911,180 for n = 1,277,120, above 2^21 = 2,097,152, so **c_f ≥ 2 from
the n terms alone**, and 3 once the length term passes 283,124 [I].
Today's chain count follows the exact piece count, whose per-segment
minimum is 1, so for short segments c_f grows about three times as
fast as c. A chunked fill's own command buffers (`renderer.rs`
1807-1836) never apply to a flat fill (Q7).

### Sizes without a readback

**Conclusion: the segment count is exact (n); the item and piece
counts are bounded in closed form from n, L_x, L_y and |A|; the GPU
finds the exact item count and passes it on in the counts buffer. The
item bound is tight for short segments; the piece bound is not.**

Per segment, the rounded endpoints being within half a subpixel of
the exact ones, |ΔX| ≤ (|A00|·|Δq_x| + |A01|·|Δq_y|)/2^39 + 1, so Σ|ΔX|
≤ (|A00|·L_x + |A01|·L_y)/2^39 + n, likewise Y [I]; `crossed`
(`raster.rs` 690-693) is at most (|d| + 31)/32. Hence, in u128 with
ceilings (both fit u64: P < 2^42 under G6 [I]):

- **P** = ⌈((|A00| + |A10|)·L_x + (|A01| + |A11|)·L_y) / 2^44⌉ +
  ⌈n/16⌉ + 3n, from pieces = crossed_y + crossed_x + 1 per sloped
  segment (`renderer.rs` 2597-2599).
- **I** = ⌈(the same numerator) / 2^47⌉ + ⌈n/128⌉ + ⌈9n/8⌉, from
  items = ⌈(M + 1)/8⌉ with M ≤ (|d| + 31)/32 on the major axis. I ≤ P
  term by term (not I ≤ P': under P', I may exceed it by about 0.13n;
  the scan scratch is sized from max(pieces, items), `batch.rs`
  337-338), and Σ I fits the u32 scan [I].

The 3n term is a per-segment worst case: a short segment can cross
one vertical and one horizontal pixel line wherever it lies, and the
phase is not known at upload. On Paris (1.1 M segments for 50,620
fills, `paris-profile-2.md`), I ≈ 1.13 n but P is at least about 3n
against an actual count not measured. The cost [I]: c_f − c more
chains (above), keys and chain scratch sized from P (8 and 24 bytes a
piece, `batch.rs` 334-349), and the pool's larger reservations.

**A tighter proven bound** (Q4 (b)). **The run count R**, exactly:
for a direction u ≠ 0 and a subpath with stored points p_0, ...,
p_{k−1} (k ≥ 2, after the drop), take its k differences Δ_i =
p_{(i+1) mod k} − p_i, closing one included, and the signs of u·Δ_i
in exact integer arithmetic; drop the zeros; on the remaining signs
read as a cycle (last followed by first), count the adjacent pairs
that differ. That count is the subpath's runs at u (0 if every
product is 0). R(u) is the sum over the path's subpaths; R is the
largest R(u) over all u. R(u) changes only where u is perpendicular to
some Δ_i, so R is reached at a direction just to one side of such a
normal. The square (0, 0), (10, 0), (10, 10), (0, 10): at u = (1, 0)
the signs are +, 0, −, 0, so the cycle +, − has 2 changes; at u = (1,
1), +, +, −, − gives 2; R = 2. Counted without the wrap it would give
1, which undercounts.

Why it bounds [I]: fix a row of A, u = (A00, A01); exact ΔS = u·Δq,
so over one run S is weakly monotone, and so is the rounded X (the
rule is monotone in S). `crossed` counts multiples of 32 strictly
inside each segment's span, and within a run the spans meet only at
vertices, so the run's Σ crossed_x is at most (|ΔX_run| + 31)/32,
with |ΔX_run| ≤ |exact ΔS_run|/2^39 + 1; a run may wrap through the
closing segment. Summed over runs, Σ crossed_x ≤ (|A00|·L_x +
|A01|·L_y)/2^44 + (33/32)·R, likewise y with row 1; with the n terms
of the +1s:

P' = ⌈((|A00| + |A10|)·L_x + (|A01| + |A11|)·L_y) / 2^44⌉ + n +
⌈(33/16)·R⌉.

R is computed once at upload by an exact angular sweep over the
stored differences (integer cross products, O(n log n) a path). For
outlines that turn one way R is a few per subpath and P' approaches
n plus the length term, close to today's exact count; a zigzag path
has R near n and P' near P. Its upload cost and Paris's Σ P' are not
known; g0 counts both.

Not bounds: counts read back from a counted pass (design/007 rule 5),
or measured at upload under a reference placement and scaled
(crossings depend on the phase).

### Byte equality (R46)

**Conclusion: the GPU computes R19b's vertex rule in exact 64-bit
integers on the same stored points as `transform_flat`, so a flat
fill's segments are `transform_flat`'s, in the same order, and its
raster is `cpu`'s and `simd`'s for the same `Placed`. A refused fill
never reaches the renderer: the layer prepares it by R19.**

- The arithmetic is `transform_point`'s (`flat.rs` 561-573); G6 and
  upload's Q check keep every intermediate below 2^63. x12b covered
  the vertex rule on 13.4 M points [M, `xform-kernel.md` "Part (a)"],
  not the assembly, search, counts and expansion, which the model
  checks (Testing plan).
- A zero-length segment is kept (R19b): horizontal, no items, no
  pieces.
- Refusals, and a `Placed` failing `validate_placed`, are decided in
  the layer before the renderer is called; the fill takes R19 (D-57).
- A flat fill over the piece capacity: `metal` reads its points from
  the arena (never GPU-written), runs `transform_flat` and queues the
  `PreparedFill` as today, which may chunk it.
- **The level is part of the input**: under Q5 a frame's segments
  depend on the level sequence before it. R46 holds since the fill
  includes its level; a reference must replay the sequence, which the
  tests do by driving `cpu` and `metal` with the same `Stage` code and
  views.

### Culling and clipping

**Conclusion: under the second preparation only, cull on the control
box under L, from F3's box computed once per path (at scene load, for
every fill, flattened or not); it contains today's box, so every fill
culled now stays culled or is kept with no pixel in the surface.
"Oversized" is decided as today, with `transformed_box` only for fills
whose control box passes 2^14 px. Under the first preparation nothing
changes. Clipped fills stay on R19 through the clipper.**

- **Today**: `transformed_box` (`clip.rs` 99) transforms every control
  point of every fill when L changes (`frame.rs` 595), 4.6 ms a Paris
  zoom frame and 3.5 ms of a deep-zoom frame [M, pf1].
- **Where the box comes from.** F3's box is over every point of every
  command (SPEC R19b F3) and does not depend on the level, so a fill
  that is culled, and never flattened, has it too: `DemoScene` holds
  it per fill, computed with the scene's anchoring, beside `anchors`.
  `FlatFigures` carries the same box for flattened paths.
- **Why it contains today's box.** `transformed_box` computes x' =
  (l00·x) + (l01·y) (`clip.rs` 139, R18); rounded multiplication by a
  fixed l00 and rounded addition are monotone, so over the box x' is
  extreme at a corner computed by the same expression [I]. The control
  box must use `clip.rs`'s `transform` on the corners, in that order.
- **Culling** (`frame.rs` 608-613 tests the box against G): a fill
  whose control box misses G is culled, and so would be today. A fill
  whose control box meets G while its exact box misses is kept: it is
  rasterized and placed, and has no pixel in the surface, which lies
  inside G (design/013 "Terms") [I]. More fills and keys, no change
  of pixels; g0 counts them.
- **Oversized** (`frame.rs` 615-618, `OVERSIZED_PX` = 2^14, `clip.rs`
  47; Q6): (a) a fill whose control box stays within 2^14 px is not
  oversized; otherwise `transformed_box` decides, as today (pick: the
  same clipped set, the same pixels); (b) the control box alone, an
  amendment to design/013; (c) `transformed_box` for every fill, no
  saving.
- **Under `First`** the builder keeps `transformed_box` for culling:
  the control box keeps more fills, which would break
  `frame_oracle.rs`'s field-by-field lockstep (`frame_oracle.rs`
  1-12). Those tests run under `First` unchanged.
- **Clipped fills** (deep zoom, 29 of 31 fills in view [M, pf1]) take
  the clipper and R19; their keys keep the clip offset. A deep-zoom
  frame under `Second` saves most of `transformed_box` (about 3 of 3.5
  ms [I]); the clipper's 4.7 ms and the pass over all 50,620 instances
  stay.
- **G3 under rotation**: a fill near R17's limit can pass the
  oversized test and fail G3; it takes R19 (D-74's stated cost) [I].

### Levels in the layer

**Conclusion: the layer keeps one current level, a power of two. The
caller gives the frame's largest ‖M‖_F before its first request; the
frame flattens at a finer level when that norm exceeds the current
one, and at the next coarser fitting level when it is at most a
quarter of it. The change, and the retirement of the old level's
paths, take effect only when the frame's commit succeeds. Paths of the
current level stay while it is current, culled or not. A raster's key
includes the level.**

- **Rule** (Q5): zooming back and forth across a power of two
  flattens once; a level serves down to a quarter of itself at up to
  twice the segments [I, design/012 "Levels"]. Without hysteresis, as
  p3-6's units chose levels (`flat_bench.rs` 417, `level_for`), a zoom
  oscillating across a boundary flattens every frame.
- **Per layer**: in the demo every fill has M = L (`frame.rs`
  653-660), so one norm serves the frame [R]. The caller calls
  `Layer::begin_frame(max_norm)` before its first request, max_norm
  the largest ‖M‖_F any of its requests will use. It returns the
  frame's level: the smallest power of two at least max_norm if that
  exceeds the current level or is at most a quarter of it, else the
  current level. The level is held as pending for the frame; commit,
  on success, makes it current and retires the old level's paths
  (tagged with the issued value, released by `release_due`); a failed
  or abandoned frame discards it, so the current level and its paths
  are as before. A request whose norm exceeds max_norm is refused by
  G2 and takes R19, as any refusal.
- **Paths kept while current**: the rasters' rule (design/015 "The
  policy") would release 50,589 culled Paris paths at deep zoom and
  flatten them again on the way out [M, pf1's counts].
- **A crossing costs** flattening every fill in view at the new level
  (22.3 and 24.2 ms on Paris, 0.72 and 0.93 ms on Tiger [M, p3-6
  `flatten`]) plus about 1 to 3 ms of upload [I]: on Paris about
  today's zoom frame. Culled and clipped fills are never flattened.
- **The bench zoom block** alternates home and home × 1.01; whether
  their ‖L‖_F straddle a power of two is not recorded (p3-6 gives one
  level for both). If they do, only the hysteresis keeps the block
  from flattening every frame; g0 records both norms.
- **Keys.** The demo's `Key` (`frame.rs` 163-168: fill, L, phase,
  clip) gains the level's bits: under hysteresis the level is not a
  function of L, and two levels give different segments (R19b). The
  layer's flat map is keyed by (the caller's path key, level).

### The API

**Conclusion: a sibling trait `FlatRenderer: Renderer` in
`spinext-core`, implemented by all three renderers, with core
validators that the layer runs before calling it; `cpu` and `simd`
share a store in core; the layer gains a flat map, the level rule, a
second kind of miss and a commit that cannot fail on validation.
`no_std` holds in core. Nothing enters Shapeland's renderer
abstraction.**

```rust
// spinext-core, new file flat_renderer.rs
pub struct FlatId(pub u32);              // never reused

pub trait FlatRenderer: Renderer {
    /// `validate_flat`, then a copy; never waits, never commits.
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

// spinext-core flat.rs, beside the existing functions
pub struct FlatFigures { /* see Terms */ }
pub fn validate_flat(f: &FlatPath) -> Result<FlatFigures, Error>;
pub fn place_figures(f: &FlatFigures, m: Transform, t: [f64; 2])
    -> Result<Placed, Error>;              // `place` calls it
pub fn validate_placed(f: &FlatFigures, p: &Placed)
    -> Result<PlacedBounds, Error>;        // corner box, P, I
```

- **Why a placed fill** (Q1): refusals are then known at request
  time, where the caller can still prepare by R19; with design/012's
  `rasterize_flat(FlatId, M, t)` they surface at commit, after the
  miss closure is gone. `place` costs about 40 ns a fill [I, p3-6's
  Paris `place` 4,572 µs less `transform_flat` at 2.03 ns a segment,
  over 50,620 fills].
- **`place` keeps its behaviour.** Its body moves into
  `place_figures`, whose early return for the empty path reads
  `empty` (no stored point at all, today's `points.is_empty()`,
  `flat.rs` 465), not n = 0: a path of one `MoveTo` has n = 0 and
  still runs G2 to G7, as today and as the testkit's `place_ref`
  (`flat_reference.rs` 629). `place`'s tests pin it.
- **Errors** (new variants): `UnknownFlat(FlatId)`,
  `InvalidFlatPath`, `PlacedOutOfRange`, `FlatIdsExhausted`.
  `Refused` is never returned by a renderer.
- **`cpu` and `simd`**: a `FlatStore` in core (a `BTreeMap<FlatId,
  FlatPath>`, `alloc` only) holds uploads; `rasterize_placed` is
  `validate_placed`, `transform_flat`, `rasterize`. The testkit
  compares all three through one trait.
- **`spinext-retain`**:
  - `begin_frame(max_norm) -> f64` (the level, above).
  - `request_flat(path_key, make) -> Result<FlatRef, E>`: a hit returns
    the held `FlatId` and figures; a miss calls `make` (which flattens
    at the frame's level), runs `validate_flat`, keeps the `FlatPath`
    as a pending upload, and returns `FlatRef::Pending(i)` with its
    figures. A path key requested twice in a frame is one pending
    upload.
  - A miss closure returns either a `PreparedFill` or
    `Make::Placed(FlatRef, Placed)`. The demo's closure runs
    `place_figures` and `validate_placed` on the figures; on any
    refusal or error of either it prepares by R19, as today.
  - Commit runs `validate_prepared_fill` on every prepared miss before
    any renderer call (placed misses and pending uploads were
    validated at request time), so the renderer calls cannot fail on
    validation; then `upload_flat` for each pending path in request
    order, resolving `Pending(i)`; `rasterize_all`;
    `rasterize_placed_all`. If a call still fails (`FlatIdsExhausted`,
    or a renderer's internal refusal), commit releases the rasters and
    flats this commit obtained (`release`, `release_flat`: neither
    waits), drops the frame's requests and returns the error: the
    layer and the renderer hold what they held before the frame, as
    `commit` promises today (`layer.rs` 215-222): the pending level
    is discarded and no path of the old level is retired.
  - Retired flats are released by `release_due` with `release_flat`.
    `R: Intermediates + FlatRenderer`.
- **Demo**: a `Preparation::{First, Second}` switch on `Stage`. Under
  `Second`, a fill not clipped is flattened through the layer at the
  frame's level and placed with M = L and t = the phase (`view.rs`
  331-355 gives d and the phase; the path is not shifted by L⁻¹·f); a
  refusal prepares the shifted path by R19 as today. `First` stays
  the default until g7, so `frame_oracle.rs`'s lockstep tests keep
  running unchanged.

### SPEC and COUNTERS

**Conclusion: no rule changes meaning. One sentence is proposed for
R47 item 10, for the owner to adopt separately; `COUNTERS.md` needs
nothing; no protected file is edited.**

> **R47 item 10, proposed:** "R46: identical bytes across thread
> counts, repeated runs, and frame sequences rendered with and
> without raster reuse, and with fills prepared by R19b from
> flattened paths kept across frames."

Why no more [I]: R46 already names the implementation, retention and
layout; R19b, R21 and R22 describe a flat fill; `COUNTERS.md`'s
`segments` applies as it stands. Protected files
(`spinext/PROGRESS.md`, "What needs Josh"): none needs an edit. New
`Error` variants could break an exhaustive match; `fixtures.rs` 282
matches a tuple [R, design/016 "Conformance"], and g1 confirms the
workspace builds with protected files untouched. The two counts words
grow `RC_WORDS`, which existing tests use generically
(`gpu_bounded_loops.rs` 214, 244; `tests/layout.rs` 260) [R]. New
files: `spinext-core/src/flat_renderer.rs`,
`spinext-metal/src/flat.metal`, `spinext-metal/src/flat.rs`,
`spinext-metal/src/model/flat.rs`, testkit `flat_renderer.rs`, tests
and timing units beside the existing ones.

### The experiment before the build

**Conclusion: the harness has the CPU side (`flat`, `flat-frame`,
`flat-bench`) and the bare vertex rule on the GPU (`xform`); it lacks
`metal` with R19b fills and the counts that size the chains. Two
results could show the piece does not pay before anything is built:
Tiger's `metal` zoom frame with R19b fills on the CPU taking more
extra GPU time than the 0.73 ms of CPU this piece removes there [I];
and Paris's Σ P cutting so many chains that their sorts exceed the
CPU saving. g0 measures the first and counts the second, and decides
Q4.**

What exists [R, `workloads/`]: `xform` (the vertex rule alone);
`flat` and `flat-frame` (text scenes, CPU renderers); `flat-bench`
(Tiger and Paris at the zoom views, CPU, `flat_bench.rs` 1-60); the
`bench` blocks (the demo on `metal`, `bench_blocks.rs` 1-34).

Missing, as step g0 (D-83 item 2 approved timing `metal` with R19b
fills):

1. **`metal` frames with R19b fills** on Tiger and Paris at the zoom
   views: `flat-bench`'s fills by `transform_flat`, `rasterize_all`,
   render, release; against the same fills by `prepare`. Rows as
   `flat-frame`, plus `gpu_cb_plain`.
2. **Counts, CPU only**, per view: Σ P, Σ P' (with each path's R and
   the time to compute it) and Σ I against the actual pieces and
   items of the fills' segments, and the chains each would cut. R by
   the sweep must first equal R by brute force on every path of the
   corpus, Tiger and Paris (R(u) evaluated exactly at both sides of
   every Δ_i's normal, a side taken by breaking each zero product
   u·Δ_j with the sign of ±Δ_i·Δ_j; O(n²) a path, offline); a
   mismatch stops g0 before its counts are used. Then:
   corner box against `walk_box`'s box in place-item candidates;
   fills kept by control-box culling that `transformed_box` culls; G3
   refusals at the `rotate` views; ‖L‖_F of views A and B.
3. **One more chain's cost**: item 1's frame with the piece capacity
   forced lower (the existing `force_piece_capacity` hook,
   `renderer.rs` 3274) so that it cuts one more chain.

Reading: design/012's row "Retained paths (A)" asks that the frame's
wall fall by more than the transform, item finding and extra
candidates add. g0 bounds the extra segments, chains and candidates;
the stage kernels are timed at g3.

### Steps

**Conclusion: nine steps; tests by a different agent first (D-19);
g0, g2 and g5 add files only; the first kernel runs at g3, after a
`wip` commit; the first existing bench block gets faster at g7, the
demo's switch, which is last.**

| Step | Builds | Must pass | Measures |
|---|---|---|---|
| g0 | timing units and counts above, R by sweep and by brute force | sweep = brute force on corpus, Tiger, Paris; outputs hashed stable; A/A shows nothing established | the experiment; decides Q4 |
| g1-t | test agent: core, model, GPU stage, clamp and overflow (`gpu_bounded_loops.rs`) and three-renderer tests, ignored | fail at `unimplemented!` only | |
| g1 | core: the types, validators, `place_figures`, P (and P' under Q4 (b)), errors, trait, `FlatStore`; `cpu`, `simd` | core tests; `place` and flatten tests unchanged; `cpu` = `simd`; `no_std` clippy; protected files untouched | |
| g2 | `model/flat.rs`: what `flat_transform`, the scan and `flat_expand` write, byte for byte, with padding | model segments = `transform_flat`'s; model items = `queue_walk_cell_runs`' on them; bounds ≥ actual | |
| g3 | `wip` commit, then `flat.metal`, the arena, the scan's offset variant, the clamps in `walk`, `batch_emit`, `batch_heads` and `RC_OVERFLOW`, encoding behind `testing` hooks | GPU stage = model on seeded, corpus, Tiger, Paris paths; existing stage checks byte-equal; forced-capacity chains in bounds and reported; kernel loop audit | the stage's GPU time at Line, Tiger, Paris sizes |
| g4 | `MetalRenderer: FlatRenderer`: flat queue, staging table, flat chains, CPU fallbacks | three renderers equal on seeded and mixed frames, every `Stages`; no wait or commit at upload or release; compaction and growth in flight | flush log: dispatches, chains |
| g5 | harness: `metal` flat-frame blocks on Tiger and Paris through the trait | as g0 | first faster block: these, against g0's rows |
| g6 | layer: `begin_frame`, flat map, pending uploads, `Make::Placed`, commit's validation and unwinding | layer model tests, including a failing commit; existing tests unchanged | |
| g7 | demo: `Preparation::Second`, level in `Key`, control boxes, culling under `Second`; new bench blocks under new names, existing ones unchanged; report | `Second` frames equal `cpu`'s over a level sequence; oracle tests under `First` unchanged | `bench:` zoom, rotate, frac-pan, deep-zoom, both |

**Expected at g7** [I, from pf1's figures, before o1 to o3's gains,
which overlap the walks]. The GPU wait is about the whole command
buffer (14.64 against 13.52 ms at 1280 × 800, 23.97 against 22.95 at
2048² [M, pf1]), so added GPU time adds to the frame one for one.

- **Paris 1280 × 800 zoom**: removed 13.7 + 16.9 + 3.5 + 3.0 (the
  staging copies, of 3.45) + 4.0 (of `transformed_box`'s 4.62) = 41.1
  ms; added 2 to 7.6 ms of CPU (40 to 150 ns a fill, 50,620 fills) and
  1 to 3 ms of GPU (the stage, 16% more segments, one or two more
  chains): 72.93 − 41.1 + 3.0 to 10.6 = **34.8 to 42.4 ms**.
- **Paris 2048² zoom**: removed 11.63 + 2.61 + 2.35 + 3.89 + 4.70 +
  7.58 + 3.44 + 3.66 + about 4 = 43.9 ms [M, pf1's 2048² table]; added
  as above: 84.07 − 43.9 + 3 to 11 = **43.2 to 51.2 ms**.
- **Tiger 1280 × 800 zoom**: removed `prepare`'s 0.33 ms and about 0.4
  ms of walks [I, 46,670 segments at about 8 ns], 0.73 of 2.73 ms;
  added 49% more segments on the GPU, not measured: **about 2.0 to
  2.7 ms**, up to a quarter shorter or nothing.
- **Deep zoom**: about 3 ms of 17.6. **Move**: none. **A level
  crossing** on Paris: about today's zoom frame.
- **What could remove the gain**: c_f − c extra chains (24 dispatches
  and a sort each); the pool's reservations at about 3 pieces a
  segment before `learn`, which can grow the pool; more place-item
  candidates from the corner box and control-box culling.

### Testing plan

**Conclusion: a model of each new kernel, byte equality of the GPU
stage with it and of the model with `transform_flat` and the CPU item
walk, the three renderers equal through the trait, the bounds tested
as inequalities on every input, structural checks of uploads, and a
mutation per rule; tests from an agent other than the builder (D-19,
design/003).**

- **By hand**: SPEC 9.10's square at t = (0.25, 0) and (1/64, 0); a
  single-vertex subpath between two others; one `MoveTo` (n = 0, not
  empty: G2 to G7 still run); the empty path; a zero-length segment;
  an all-horizontal fill; segments of 8 and 9 cells; a vertical
  segment of 2^20 subpixels; a corner vertex at 2^20 and one past it;
  a `Placed` one past G6; P over 2^21 (CPU fallback); zero-segment
  fills between others in a chain; each `InvalidFlatPath` case of
  `validate_flat`, on all three renderers.
- **The model** (`model/flat.rs`, as for every stage, `model.rs`
  1-19): every word the new kernels write, padding included, compared
  with the GPU byte for byte, and itself with `transform_flat` and the
  two queue walks on its output.
- **Bounds**: P (and P') ≥ pieces, I ≥ items, corner box ⊇ `walk_box`'s
  box, control box ⊇ `transformed_box`, on seeded paths and placements
  across G3's boundary, the corpus (665 files, 2,331 paths), Tiger and
  Paris at the bench views; the largest ratios recorded.
- **Seeded equality**: `cpu`, `simd` (1, 2, all threads) and `metal`
  equal in raster values and frames, in frames mixing R19, CPU-made
  R19b and flat fills, across releases, compaction and growth in
  flight and level sequences; the corpus and multi-app scenes at two
  levels, shears up to refusal, fractional t (R46, R47 items 2, 8,
  10).
- **Timeline**: `upload_flat` and `release_flat` make no counted wait
  and no command buffer (`testing` tallies, as design/014's tests).
- **Mutations** (each run and restored): the tie term dropped; the
  closing segment to the subpath's second point; a single-vertex
  subpath kept; ⌊ for ⌈ in the item count; `flat_expand`'s `first` off
  by one cell; the fill search taking the first base ≤ g; padding
  dropped; P without 3n; `validate_placed` skipping G6;
  `validate_flat` skipping the Q or e check; growth copying live
  paths only; `place_figures` testing n = 0; R counted without the
  wrap, or with zeros as a sign (caught by the brute-force R); the
  emit clamp removed (caught by the guard words); `RC_OVERFLOW` never
  read.

## Portability notes

- **Core-portable**: `FlatFigures`, `validate_flat`, `place_figures`,
  `validate_placed`, the bounds, `FlatStore` and the trait, all in
  `spinext-core`, `no_std`; the integer kernels port to any backend
  with 64-bit integers, or with 32-bit halves (D-56, OQ-38).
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
- **Per-segment fill indices written by the CPU**: 4 bytes a segment
  of the CPU work this piece removes.
- **Mixed chains** of flat and first-preparation fills: each chain's
  tables would be part CPU-written, part GPU-written; lost to
  separate chains (Q7).
- **A bound learned from the previous frame**: Q4 (d).

## Open questions introduced

None for `plan/open-questions.md`. OQ-42 is untouched: the frame's
placement stays unkept.

## Questions for the owner

**Q1. The rasterize call.** (a) `rasterize_placed(FlatId, &Placed)`,
`place` and the validators in the layer (pick). (b)
`rasterize_flat(FlatId, M, t)`, refusals in a second commit phase.
(c) Both place, 40 ns a fill twice.

**Q2. The stored form.** (a) 8 bytes a point, subpath ends searched
(pick). (b) 12 bytes with a successor word. (c) The first point
repeated per subpath.

**Q3. Items.** (a) Counted, scanned and expanded on the GPU (pick).
(b) Count and emit search for their item, two kernels changed. (c)
Built on the CPU, keeping the walks.

**Q4. The piece bound, and so the chain count.** Chains, 24
dispatches and a sort each, number at least Σ P / 2^21, as today's do
with the exact count; P cuts about three times as many on Paris-like
scenes (c_f ≥ 2 on Paris from 3n). That is a cost g0 measures. (a)
Accept P for a first version: O(1) per fill, nothing at upload;
costs c_f − c chains, measured in g0 items 2 and 3. (b) P' from each
path's largest number of monotone runs R, computed at upload by an
exact sweep (O(n log n) a path, added to every upload and level
crossing): near today's count for outlines, P on zigzag paths. (c)
Raise the per-chain capacity: limited by the sorter's maximum of 2^21
keys (`raster.rs` 66-70, `MAX_KEY_CAPACITY`), so it needs the sort's
own design changed, and 16 MB a key buffer per 2^21. (d) A bound
learned from the previous frame's counts read back through the
timeline, as raster sizes are: a zoom changes every placement, so it
bounds nothing, and exceeding it would need detection and a second
submission, against design/007 rule 5. **Pick: (b) if g0 shows Σ P' within one chain of
today's count on Paris at an upload cost under about a tenth of the
crossing frame's `flatten` time; else (a), with g0's figures as its
stated cost.** g0's counts (item 2), after its brute-force check of
R, decide between (a) and (b) before anything is built. Either bound
is guarded by the clamps and the overflow report.

**Q5. Levels.** (a) Powers of two, finer at once, coarser a frame
after every request fell to a quarter, one per layer, kept while
current (pick). (b) No hysteresis. (c) Powers of four.

**Q6. "Oversized" in the demo.** (a) Control box first, the exact box
past 2^14 px (pick). (b) Control box alone, amending design/013. (c)
The exact box for every fill.

**Q7. Chains.** (a) Flat chains of their own; a fill over capacity
transformed on the CPU (pick). (b) Mixed chains. (c) Flat fills
chunked on the GPU.

**Q8. R47 item 10's sentence.** (a) Adopt it (pick). (b) Leave R47 as
it is; R46 covers the case.

## What approval covers

This design with its picks, for steps g0 to g7, built on a branch
off `spinext` and merged only after the owner's approval (D-83 item
3); Q4's choice between (a) and (b) as g0's figures decide it, by the
stated threshold. It does not amend `SPEC.md` (Q8 is a separate
decision), touches no protected file, adds no fast variant, no
threads and no key index. Changing the demo's default to the second
preparation is g7's, not earlier.

## Not known

- The GPU time of the stage at Paris's 1.28 M segments (x12b timed
  only the vertex rule); Σ P, Σ P' and R's upload cost against the
  actual pieces; the extra candidates and kept fills; what more
  segments and one more chain cost the GPU; `place`'s cost per fill
  (40 ns inferred). g0 and g3 measure them.
- That every `Placed` from `place` passes `validate_placed`: argued,
  not proven; the layer falls back to R19 if not.
- Whether the bench zoom views straddle a power of two of ‖L‖_F.
- The baseline after o1 to o3, not yet timed (`spinext/PROGRESS.md`,
  2026-12-19 10:45).
- How many subpaths Paris's paths have.
- That retained command buffers keep a replaced arena alive (Metal's
  documented behaviour, which the pool already relies on).
- Where code and documents disagree, the code wins: design/012's
  piece bound "plus 2n" is 3n (`renderer.rs` 2599); design/012 and
  design/007 rule 2 describe one chain per batch, but `plan_flush`
  cuts chains by pieces and gives chunked fills their own command
  buffers (`renderer.rs` 713-745, 1807-1836); Line's points at level
  2 take 0.82 MB, not design/012's 0.6 MB (`second-preparation.md`).
