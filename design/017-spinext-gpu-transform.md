# 017 — Flattened paths kept and transformed on the GPU (design/012, piece 4)
Status: Approved (2026-12-20)
Answers: design/012 "Build order" item 4 (the transform stage in
`metal`, `upload_flat`, the rasterize call for flattened paths,
per-path bounds, items found on the GPU, levels in the layer);
design/008 Q3's deferred half (items found on the GPU); OQ-31 (c)'s
build. Build design under D-1 and D-51 of the approved design/012
(D-58), on the second preparation as adopted in `SPEC.md` (R19b,
design/016, D-74).

## Summary

**A flattened path is uploaded once, checked, into a renderer-owned
arena the GPU only reads (8 bytes a stored point). Per frame the CPU
writes 112 bytes per fill (an 80-byte row and a 32-byte `BatchFill`)
and nothing per segment; one dispatch per
flush writes every flat segment with its item count, and four per
chain build the item table the existing rasterize chain reads
unchanged. Sizes come from per-path figures, so nothing is read
back.** The retention layer keeps flattened paths per (path, level)
and runs `place` and the core validators itself, so refusals fall
back to the first preparation at request time; the demo switches
last.

**What the loose bound costs, measured.** Chains number the piece
bound over 2^21 (D-84); the closed-form bound P cuts one more than
today on Paris 1280 × 800 and two more at 2048², none on Tiger, about
0.3 ms each [M, `gpu-transform-experiment.md`] (Q4). Every chain write
is clamped to the CPU's reserve, and an exceeded bound is reported.

Dispatches added per flush: 1 + 4·c_f + 20·(c_p + c_f − c), and c_p +
c_f − c sorts ("Count"); no command buffer. **Measured at g5** [M,
`gpu-transform-g5.md`, 16 runs]: frames without culling or layer drawn
through the trait are 0.699 of the first preparation's on Paris 1280
× 800 (45.3 to 31.7 ms), 0.745 at 2048², 0.735 on Tiger 1280 × 800,
no bound exceeded, no CPU fallback. Expected for the demo's frames [I,
from those]: Paris zoom from 63.9 to about 46 to 50 ms at 1280 × 800
and from 77.0 to about 58 to 61 ms at 2048²; Tiger zoom from 2.69 to
about 2.0 ms; move frames unchanged.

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
- **Figures** (`FlatFigures`, fields in "The API"): a `FlatPath`'s
  fields but its points, plus `empty`, n, the subpaths kept, the box
  of the stored points after the drop, and L_x = Σ|Δq_x|, L_y =
  Σ|Δq_y| over the stored segments, closing ones included.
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

**On the Paris zoom frame the CPU spends about 36 of its 64 ms on
work this piece removes or replaces; the GPU's time adds to the frame
in full, since the demo waits for each frame** [M, `paris-profile-2.md`
and `second-preparation.md`; the terms in "Expected at g7"]. The
second preparation on the CPU alone already makes a `metal` frame 15%
shorter on Paris and 5% longer on Tiger, whose extra segments cost
`rasterize_all`'s walk; this piece removes that walk.

## Goals / Non-goals

Goals: flattened paths retained on the GPU, handles the renderer's,
lifetime the layer's (D-53); a flat fill's segments, box, bounds and
items made without the CPU touching a segment; byte equality with
`cpu` and `simd` (R46); no dispatch or command buffer per fill or
path; the demo's transform-change frames on it.

Non-goals: the key index (design/012 piece 6); raster lifetime
classes (piece 5); image paint; flattening on the GPU; threads (D-57);
fast variants (D-55); clipped fills on R19b; a sort above 2^21 keys.

## Design

### What lives on the GPU, and for how long

**Conclusion: the arena holds each uploaded path's stored points and
subpath ends in one buffer the CPU appends to and the GPU only reads;
the renderer keeps the figures; the layer owns and releases the
`FlatId`; holes are reclaimed by a CPU copy into a new buffer. Nothing
waits and nothing commits at an upload or a release.**

- **Upload checks.** `FlatPath`'s fields are public (`flat.rs` 29-48),
  so `validate_flat(&FlatPath) -> Result<FlatFigures, Error>` (core,
  new) runs on every renderer's `upload_flat` and in the layer before
  it: `subpath_ends` non-decreasing, each at most `points.len()`, the
  last equal to it (or both empty); every |q| at most 2^29 (flatten's
  own bound, `flat.rs` 379) and at most Q on its axis; level finite
  and positive; e within F5's range, −988 ≤ e ≤ 931, and e = 0 when
  h = 0 (a requirement: F5 gives that pair), so that `place_figures`' 2^(e+44) and 2^(−e) are normal (`pow2`
  asserts its range, `flat.rs` 92-95); n at most 2^20 (R21). It
  computes the figures from the points in the same pass. A failure
  is `Error::InvalidFlatPath`, the same on all three renderers.
  `flatten`'s output always passes [I]; G6 then bounds the GPU's
  `long` products, since every |q| is within Q.
- **Layout.** Per path, in u32 words from its base: the n points of
  the kept subpaths in order, point i at words base + 2i (q_x) and
  base + 2i + 1 (q_y), each an i32's bits; then one word per kept
  subpath, its end in points counted from the path's first kept point
  (one past its last point, so the last end is n). Single-vertex
  subpaths are dropped: they give no segment (R22; `transform_flat`,
  `flat.rs` 581-610, skips them), so each kept point starts one
  segment. A path with n = 0 takes no words.
  The renderer's record per `FlatId` (about 120 bytes [I]): figures,
  base, subpath count, a dead flag and a count of queued fills naming
  it.
- **The closing segment** (Q2): the kernel finds a point's subpath by
  binary search over the path's subpath ends, keeping 8 bytes a point.
- **Memory** [I, p3-6's counts]: arena 10.2 MB for Paris, 11.6 MB at
  2048²; about 40 MB a flush GPU-private, against 31 MB staged today.
- **Upload** writes at the arena's end, a range no command buffer
  reads, so it needs no wait [I]. A full arena is replaced by one of
  twice the size holding the old used words verbatim, so bases do not
  change; committed command buffers retain the old buffer
  (`commandBuffer`, `kernels.rs` 567-569) [I, Metal's documented
  behaviour, which the pool already relies on, `batch.rs` 21-25].
- **Release** (`release_flat`) marks the record dead and adds its
  words to the holes; those words are never written again in that
  buffer, so no busy-until is needed (design/014, "Release, fold and
  reuse").
- **Compaction**: when holes exceed live words, the next flush first
  copies, on the CPU, every path that is live or named by a queued
  fill into a new buffer and rewrites those bases, then writes its
  tables. O(live bytes), about 1 ms for Paris's 10 MB [I], once per
  live size of churn.
- **Handles**: `FlatId(u32)`, never reused; exhaustion is
  `Error::FlatIdsExhausted`, not a panic as for raster ids
  (`renderer.rs` 1515).
- **The raster pool** is unchanged, except that a flat fill reserves
  entries from P and row words from the corner box until the raster is
  learned (`learn_complete`, `renderer.rs` 1982-1989): up to about
  three times today's reservation before `learn` [I].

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
   For n = 0: nothing to check, every field 0, and no row in the
   transform table, as an empty `PreparedFill` today. Otherwise:
   G6's row check exactly in i128 (as `place`, `flat.rs` 526-538), and
   the corner box's four vertices by the vertex rule, each |X|, |Y| at
   most 2^20 (`MAX_PREPARED_COORDINATE`, `limits.rs` 21, the limit
   `validate_prepared_fill` applies). A failure is
   `Error::PlacedOutOfRange` on every renderer. A `Placed` from `place`
   is expected to pass [I: G3 keeps F3's box within 2^20 − 2 subpixels,
   and G7's budget and rounding add under one]; the layer checks
   anyway.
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

**The over-capacity fallback is decided at the `rasterize_placed`
call**, once: if the fill's P (`piece_bound` of the uploaded path's
figures and the placement's A) exceeds the renderer's piece capacity
(2^21, or the capacity `force_piece_capacity` sets), the renderer reads
the path's points from its CPU-side copy of the arena (never
GPU-written), runs `transform_flat` to a `PreparedFill` and queues it
as a prepared fill is queued today (Q7), which may chunk it; else
(P equal to the capacity included) the fill joins the flat queue. The
fallback fill counts in `FlushLog`'s `fills` and, as a prepared fill
does, in `chunked_fills` or a prepared chain, never in `flat_fills`. A
fill already in the flat queue is not examined again: if a test then
forces the capacity below its P (only the testing hook can; in
production the capacity is constant), the flush gives it a flat chain
of its own, since the cutting rule closes a chain before a fill that
would pass the capacity and a chain always takes at least one fill;
the clamps and the overflow report guard it as any bound.

Below `Stages::All`, `rasterize_placed` runs `transform_flat` on the
CPU and `add_on_cpu`, as `rasterize_all` does for prepared fills
(`renderer.rs` 2834-2838).

Removed per flat fill [R, pf1 items 1 and 5]: the validation walk
(`renderer.rs` 2828-2830), the segment copy and queue walks
(1473-1505), and the staging copies (`write_tables`, 1691-1750).

**CPU-written tables.** The per-fill rows and the flat chains'
`BatchFill`s go into the staging set chosen by the flush, under its
busy-until (`flush_queue`, 1618-1633; design/014 "The second staging
set"): `Tables` gains one table, `flat_fills`, laid out by
`plan_flush` at `TABLE_ALIGN`, of `model::flat::FlatRow`s ("Test
surfaces"); the flat chains' `BatchFill`s use the existing `fills`
table. **A flat fill's `BatchFill` carries its corner box**
(`PlacedBounds`' `row0`, `column0`, `rows`, `columns`, in pixels),
not clipped to the surface or any grid, as today's bound is not: it
contains every piece, being looser than the walk's bound that
`layout.rs` 963-973 describes for prepared fills, and the chain's key
widths come from it. An n = 0 fill has all four 0.

**GPU-private tables and alignment.** Segments, fill indices, item
counts and items of all flat chains live in four GPU-private buffers
(grown by doubling, ordered by Metal's hazard tracking as the chain
scratch is). Each chain's start is padded to a multiple of 64
segments, so that its segment (16 bytes), fill-index and count (4
bytes) offsets are multiples of `TABLE_ALIGN` = 256 (`batch.rs`
61-65), and each chain's items to a multiple of 32 items (8 bytes).
Each fill's slots follow the previous fill's in its chain with no gap;
"Test surfaces" gives every base.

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
  each the identity on valid data: f to max(rows, 1) − 1, kept in the
  kernel and the model as a second guard because the kernels' rule
  clamps every index against a CPU-written count before the read,
  without relying on an argument about the search, at the cost of one
  `min` (no test can distinguish it while the search is correct: its
  removal in the model is caught by nothing, as expected, and g3's
  loop audit lists it); l to max(n, 1) − 1; every arena index to the arena's words less one; the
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
  `RC_FLAT_TOTAL` = 9. Then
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
Under this design P and I are derived, so a mistake in them must
not write out of bounds. Changes to existing kernels, in g3:

- `walk` gains a `cap` argument and skips any key write at or past it;
  `batch_emit` passes `p.pieces_cap` (the chain's Σ P, for which the
  keys and the chain's scratch are reserved, `batch.rs` 481), and
  `raster_emit` and `raster_count` pass `UINT_MAX`, so their behaviour
  is unchanged.
- `batch_emit`'s thread 0 writes `rc[RC_KEYS]` = min(rc[RC_KEYS],
  p.pieces_cap) (no thread of that dispatch reads it) and sets bit 0
  of a new counts word `RC_OVERFLOW` = 10 when it clamps.
  **`RC_WORDS` becomes 11** (`msl.rs` 72, today 8), with the three
  constants, at g2. **The existing loops never name the new words**:
  g2 also adds `pub const RC_LOOP_WORDS: usize = 8` to `msl.rs`, the
  counts words the batch and raster kernels' loops may name, and
  `check_loop_input` (`raster.rs`, the `run_loop_kernel` hook's check)
  tests `len_word` and `total_word` against it instead of `RC_WORDS`,
  with its messages unchanged, so its two unit tests that refuse word
  8 (`raster.rs`, `loop_input_refuses_a_len_word_past_the_counts` and
  its `total_word` twin) pass unedited and an existing
  kernel's loop cannot be pointed at a flat word. The flat scan's
  words come only from `fn flat_scan_params(cap: u32) -> ScanParams`
  (`spinext-metal/src/flat.rs`, g3): `len_word` `RC_FLAT_LEN`,
  `total_word` `RC_FLAT_TOTAL`, `cap` the chain's segment count; it
  asserts both words lie in `RC_LOOP_WORDS..RC_WORDS` and differ, and
  g3 adds its unit tests (a word below 8, a word at 11, the two
  equal, each refused). Every later count then stays within the reserve: the sort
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
after the set's busy-until completes, so each set remembers the
offsets of the flat chains' `rc` words its last flush wrote, with that
flush's value. **Reading** a set means: if its value has completed,
read its words (shared and complete: no wait), add one per non-zero
word to `bound_overflows`, a `u64` the renderer keeps from its
creation and never resets, and forget the offsets; then, if any word
was non-zero, panic with "internal error: a flat chain exceeded its
piece or item bound", as a frame slot's error word is checked today
(`renderer.rs` 521-528). Counting and forgetting come before the
panic. Sets are read at three points:

- `poll_flushes` (`renderer.rs` 1991), which polls without waiting:
  every render (2156) and the `release` and `raster_value` fold
  points. So the latest report is the first of these after the
  flush's command buffer completes (in the demo, the next frame, move
  frames included).
- `flush()` and every `sync_pool` (1971-1977), right after their
  wait, read every set.
- **Drop**: `MetalRenderer` has no `Drop` today [R, no `impl Drop` in
  `spinext-metal/src`]. It gains one that waits for the last value of
  a set holding unread words, if any (a wait at teardown only), and
  reads them; on a thread already panicking it counts and does not
  panic.

The counter is read through the hook `bound_overflows(&self) -> u64`,
not `FlushLog`, which each flush replaces (`batch_hooks.rs` 140-145).
A test that fails if nothing reads the words: a forced overflow then
`flush()` must panic with that message, leaving `bound_overflows()` at
1 ("Test surfaces").

**Count.** Per flush with flat fills: 1 transform dispatch, then per
flat chain 4 + 20 dispatches and a sort; no command buffer is added,
since the flush joins the render's command buffer (`renderer.rs`
1840-1845). Flat and prepared fills are cut into chains separately
(Q7): with c chains today on the frame's fills, c_f flat and c_p
prepared chains under this design, the frame makes 1 + 4·c_f +
20·(c_p + c_f − c) more dispatches and c_p + c_f − c more sorts; the
two queues together make at most one chain more than one queue would
[I: ⌈a/C⌉ + ⌈b/C⌉ ≤ ⌈(a + b)/C⌉ + 1 for the cut at capacity; packing
whole fills and the 45-bit cut can each add more].
Each queue's count is set by `plan_flush`'s rule (`renderer.rs` 713-745): a chain closes at
2^21 pieces of bound (`PIECE_CAPACITY`, `raster.rs` 70, the sort's
capacity) or at 45 bits of key widths (`BATCH_PIECE_MAX_BITS`,
`layout.rs` 759). This is D-84's rule: a fixed number of dispatches
per chain, chains numbering the frame's piece bound over the sort's
capacity, nothing else depending on fills, paths or segments; a loose
bound, and the second queue, are stated costs (measured chains: Q4).

### Sizes without a readback

**Conclusion: the segment count is exact (n); the item and piece
counts are bounded in closed form from n, L_x, L_y and |A|; the GPU
finds the exact item count and passes it on in the counts buffer. The
item bound is tight for short segments; the piece bound is not.**

Per segment, the rounded endpoints being within half a subpixel of
the exact ones, |ΔX| ≤ (|A00|·|Δq_x| + |A01|·|Δq_y|)/2^39 + 1, so Σ|ΔX|
≤ (|A00|·L_x + |A01|·L_y)/2^39 + n, likewise Y [I]; `crossed`
(`raster.rs` 690-693) is at most (|d| + 31)/32. Hence, in u128 with
ceilings, saturated to `u64::MAX` (P < 2^42 under G6 [I], so a
placement `validate_placed` accepts never saturates):

- **P** = ⌈((|A00| + |A10|)·L_x + (|A01| + |A11|)·L_y) / 2^44⌉ +
  ⌈n/16⌉ + 3n, from pieces = crossed_y + crossed_x + 1 per sloped
  segment (`renderer.rs` 2597-2599).
- **I** = ⌈(the same numerator) / 2^47⌉ + ⌈n/128⌉ + ⌈9n/8⌉, from
  items = ⌈(M + 1)/8⌉ with M ≤ (|d| + 31)/32 on the major axis. I ≤ P
  term by term, and Σ I fits the u32 scan [I].

The 3n term is a per-segment worst case: a short segment can cross
one vertical and one horizontal pixel line wherever it lies, and the
phase is not known at upload. On Paris Σ P is 1.9 times the actual
pieces at 1280 × 800 and 1.5 times at 2048², on Tiger 1.8 and 1.5
(below). The cost: more chains ("Count"), keys and chain
scratch sized from P (8 and 24 bytes a piece, `batch.rs` 334-349),
and the pool's larger reservations.

**A tighter bound, not built** (Q4 (b)): P' replaces ⌈n/16⌉ + 3n by
n + ⌈(33/16)·R⌉, with R a path's largest number of monotone runs in
any direction, found at upload by an exact angular sweep (defined and
checked against brute force in g0's `workloads/flat_bounds.rs`).

**Measured** [M, `gpu-transform-experiment.md`]: no fill of the
corpus, Tiger or Paris exceeds P, P' or I. A fill's *actual pieces*
are `walk_box`'s bound, which sizes today's chains; the corpus is
placed by the testkit's R19b adapter (level from the fill's own
transform, t = 0). The largest per-fill ratio of P to actual is 10.5
to 11.5 on Paris and 2.2 to 3.5 on Tiger. P' gives 2 chains on Paris
1280 × 800 and 4 at 2048², and its sweep costs 2.0 times `flatten` on
Paris and 2.8 to 3.0 times on Tiger.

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
  the rest is the model's to check. A zero-length segment is kept.
- Refusals, and a `Placed` failing `validate_placed`, are decided in
  the layer before the renderer is called; the fill takes R19 (D-57).
- A flat fill over the piece capacity takes the fallback of "The
  per-frame work": `transform_flat` on the CPU, then a prepared fill.
- **The level is part of the input** ("Levels in the layer"): a
  reference replays the level sequence.

### Culling and clipping

**Conclusion: under the second preparation only, cull on the control
box under L (F3's box, once per fill at scene load), which contains
today's box: a fill culled today stays culled or is kept with no
pixel. "Oversized" uses `transformed_box` only past 2^14 px of control
box. Clipped fills stay on R19.**

- **Today** `transformed_box` (`clip.rs` 99) transforms every control
  point when L changes (`frame.rs` 595).
- **Where the box comes from.** F3's box does not depend on the level,
  so `DemoScene` holds it per fill, beside `anchors`, culled fills
  included.
- **Why it contains today's box.** `transformed_box` computes x' =
  (l00·x) + (l01·y) (`clip.rs` 139, R18); rounded multiplication by a
  fixed l00 and rounded addition are monotone, so over the box x' is
  extreme at a corner computed by the same expression [I]. The control
  box must use `clip.rs`'s `transform` on the corners, in that order.
  **Without rotation or shear the two boxes are equal**: l01 = l10 =
  0, so x' = l00·x is extreme where x is, at a corner's x, and so for
  y [I]. That is why the zoom, move, fracpan and deep views show no
  difference; they differ only under rotation or shear (the rotate
  views' 1.8 to 6.0% more candidates).
- **Culling** (`frame.rs` 608-613): a fill whose control box meets G
  while its exact box misses is kept, with no pixel in the surface,
  which lies inside G (design/013 "Terms") [I]; at the bench views
  none is [M, `gpu-transform-experiment.md`].
- **Oversized** (`frame.rs` 615-618, `OVERSIZED_PX` = 2^14, `clip.rs`
  47; Q6): a fill whose control box stays within 2^14 px is not
  oversized; otherwise `transformed_box` decides, as today: the same
  clipped set and pixels.
- **Under `First`** culling keeps `transformed_box`, so
  `frame_oracle.rs`'s lockstep tests (1-12) run unchanged.
- **Clipped fills** (deep zoom, 29 of 31 fills in view [M, pf1]) take
  the clipper and R19, as today.
- **G3 under rotation**: a fill near R17's limit can pass the
  oversized test and fail G3; it takes R19 (D-74's stated cost) [I].

### Levels in the layer

**Conclusion: the layer keeps one current level, a power of two, made
finer when the frame's largest ‖M‖_F exceeds it and coarser when that
is at most a quarter of it; a change and the old level's retirement
take effect at a successful commit; paths stay while their level is
current; a raster's key includes the level.**

- **Rule** (Q5): zooming back and forth across a power of two
  flattens once; a level serves down to a quarter of itself at up to
  twice the segments [I, design/012 "Levels"].
- **Per layer**: in the demo every fill has M = L (`frame.rs`
  653-660), so one norm serves the frame [R]. `begin_frame(max_norm)`,
  before the frame's first request, returns the smallest power of two
  at least max_norm if that exceeds the current level or is at most a
  quarter of it (or if there is none), else the current level; it is
  pending until a commit succeeds ("The API"). A request whose
  norm exceeds the frame's level is refused by G2 and takes R19.
- **Paths stay while current**: the rasters' rule would drop 50,589
  culled Paris paths at deep zoom [M, pf1].
- **A crossing costs** flattening every fill in view (22.3 to 24.2 ms
  on Paris [M, p3-6]) plus 1 to 3 ms of upload [I]. No bench view pair
  crosses a level [M, `gpu-transform-experiment.md`]; g7 adds a block
  that does.
- **Keys.** The demo's `Key` (`frame.rs` 163-168) gains the level's
  bits: under hysteresis the level is not a function of L.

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FlatId(pub u32);  // issued 0, 1, 2, ... per renderer; never reused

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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatFigures {
    pub rule: FillRule,       // the FlatPath's, unchanged
    pub level: f64,           // s
    pub bbox: [f64; 4],       // F3's box, path units
    pub origin: [f64; 2],
    pub half_extent: f64,     // h
    pub exp: i32,             // e
    pub q_max: [u32; 2],      // Q
    pub empty: bool,          // points.is_empty()
    pub segments: u32,        // n, closing segments included
    pub subpaths: u32,        // subpaths of at least 2 stored points
    pub stored_box: [i32; 4], // q_x min, q_x max, q_y min, q_y max over
                              // the kept subpaths; all 0 when n = 0
    pub lx: u64,              // L_x, stored units
    pub ly: u64,              // L_y
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlacedBounds {     // all 0 when n = 0
    pub row0: i32,            // corner box in pixels: Y min div_euclid 32
    pub column0: i32,         // X min div_euclid 32
    pub rows: u32,            // Y max div_euclid 32, less row0, plus 1
    pub columns: u32,         // likewise X
    pub pieces: u64,          // P
    pub items: u64,           // I
}
pub fn validate_flat(f: &FlatPath) -> Result<FlatFigures, Error>;
pub fn place_figures(f: &FlatFigures, m: Transform, t: [f64; 2])
    -> Result<Placed, Error>;              // `place`'s G1 to G7, copied
pub fn validate_placed(f: &FlatFigures, p: &Placed)
    -> Result<PlacedBounds, Error>;
pub fn piece_bound(f: &FlatFigures, a: [i64; 4]) -> u64; // P; 0 if n = 0
pub fn item_bound(f: &FlatFigures, a: [i64; 4]) -> u64;  // I; 0 if n = 0
// Both total: u128 inside, saturating to u64::MAX for any A.

// spinext-core flat_renderer.rs: `cpu`'s and `simd`'s uploads
#[derive(Debug, Default)]
pub struct FlatStore { /* BTreeMap<FlatId, (FlatPath, FlatFigures)>, next id */ }
impl FlatStore {
    pub fn new() -> Self;
    pub fn starting_at(next: u32) -> Self;  // for the exhaustion test
    pub fn upload(&mut self, f: &FlatPath) -> Result<FlatId, Error>;
    pub fn get(&self, id: FlatId) -> Result<(&FlatPath, &FlatFigures), Error>;
    pub fn release(&mut self, id: FlatId) -> Result<(), Error>;
    pub fn bytes(&self, id: FlatId) -> Result<u64, Error>;
    pub fn len(&self) -> usize;
}
```

`validate_placed` returns `piece_bound` and `item_bound` in its fields;
they are public so tests and the layer compute them alone. Every
renderer's `flat_bytes` is the arena's 8·n + 4·subpaths, so the three
agree. `FlatStore::upload` is `validate_flat` and a clone, with ids in
order and `FlatIdsExhausted` once id u32::MAX would be issued; `get`,
`release` and `bytes` return `UnknownFlat` for an id not held. It
neither grows a buffer nor compacts: a test observes ids, `len` and
errors only (the arena's growth and compaction are `metal`'s, observed
through `arena_log`, "Test surfaces").

- **Why a placed fill** (Q1): refusals are known at request time,
  where the caller can still prepare by R19, not at commit. `place`
  costs about 40 ns a fill [I, from p3-6's Paris `place`].
- **`place` is untouched; `place_figures` is a copy** of its G1 to G7
  on the figures, since `place` must not gain a pass over the points
  nor change behaviour before the owner approves. A test keeps the two
  equal (`place_figures(validate_flat(f)?, m, t)` = `place(f, m, t)`,
  values and errors) on the seeded and by-hand paths, and on Tiger and
  Paris where a step has the scenes. Its early return for the empty
  path reads `empty` (no stored point, today's `points.is_empty()`,
  `flat.rs` 465), not n = 0: a path of one `MoveTo` has n = 0 and
  still runs G2 to G7, as `place` and the testkit's `place_ref`
  (`flat_reference.rs` 629) do.
- **Errors** (new variants): `UnknownFlat(FlatId)`,
  `InvalidFlatPath`, `PlacedOutOfRange`, `FlatIdsExhausted`.
  `Refused` is never returned by a renderer. Their `Display` wording
  is the implementer's; no test matches on it (tests match variants).
- **`cpu` and `simd`** hold a `FlatStore`; `rasterize_placed` is
  `validate_placed`, `transform_flat`, `rasterize`.
- **`spinext-retain`** (`layer.rs`; `request`, `commit` and
  `release_due` keep their signatures and tests):

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatRef { Held(FlatId), Pending(u32) } // Pending(i): the frame's i-th upload
pub enum Make { Prepared(PreparedFill), Placed(FlatRef, Placed) }
pub struct Flats<'a> { /* the flat map and pending uploads, lent */ }
impl Flats<'_> {
    pub fn level(&self) -> f64;            // the frame's level
    pub fn request_flat<E: From<Error>>(&mut self, path: u64,
        make: impl FnOnce(f64) -> Result<FlatPath, E>)
        -> Result<(FlatRef, FlatFigures), E>;
}
impl<K, V, S> Layer<K, V, S> {
    pub fn level(&self) -> Option<f64>;    // None until a commit makes one current
    pub fn begin_frame(&mut self, max_norm: f64) -> f64;
    pub fn request_with<E>(&mut self, key: K,
        make: impl FnOnce(&mut Preparer, &mut Flats<'_>) -> Result<(Make, V), E>)
        -> Result<Want, E>;
    pub fn commit_flat<R: FlatRenderer + ?Sized>(&mut self, r: &mut R)
        -> Result<(Committed<V>, CommittedFlats), Error>;
    pub fn release_due_flat<R: Intermediates + FlatRenderer + ?Sized>(
        &mut self, r: &mut R) -> Result<usize, Error>; // rasters + flats
    pub fn take_all_flats(&mut self) -> Vec<FlatId>;   // held, then retired
    pub fn flats_held(&self) -> usize;
    pub fn flat_bytes_held<R: FlatRenderer + ?Sized>(&self, r: &R)
        -> Result<u64, Error>;             // Σ flat_bytes over held flats
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommittedFlats {
    pub placed: usize,          // placed misses rasterized
    pub placed_segments: usize, // their Σ n
    pub uploaded: usize,        // paths uploaded by this commit
}
// Committed<V> is unchanged (`layer_model.rs` 548 builds it by a struct
// literal): its `prepared` and `segments` count prepared misses only.
```

  - `request_flat` keys the flat map by (path, the frame's level); the
    caller's `path` is a `u64` (the demo's fill id), so `Layer` keeps
    its three type parameters. A hit returns `Held` and the figures; a
    miss calls `make(level)`, runs `validate_flat` (an `Error` becomes
    `E`), keeps the path as the frame's next pending upload and returns
    `Pending(i)`; a path requested twice in a frame is one upload.
  - **Level before the first frame**: `level()` is `None`, and the
    first `begin_frame(max_norm)` returns the smallest power of two at
    least max_norm (pending until commit). `begin_frame`'s domain is
    max_norm finite, above 0 and at most 2^1023 (the largest finite
    power of two; above it no power of two is at least max_norm); it
    panics outside it; `Flats::level` and
    `request_flat` panic in a frame without `begin_frame`; `commit`
    panics on a frame holding a `Make::Placed` or a pending upload
    (each a caller's bug). **Either commit, on success, makes the
    pending level current** and retires the old level's flats, since
    the level is the layer's state, not the renderer's; a frame with
    no `begin_frame` keeps the current level.
  - **A failing `request_with`** (its closure, or `request_flat`'s
    `make` through it, returning the caller's error) drops the frame's
    state as `abandon` does, as a failing `request` does today: wants,
    misses, placed misses, pending uploads, the per-frame flat map and
    the pending level. The current level is untouched, so the next
    frame's `begin_frame` decides its level afresh from it.
  - **The rest of the layer**: `take_all` and `len` keep their meaning
    (rasters); `take_all` also drops the frame in progress as `abandon`
    does (design/015), its flat parts and pending level included, and
    leaves the flats held. `take_all_flats` empties the held flats
    (in the flat map's order) then the retired ones (in retirement
    order) for the caller to release, and sets the level to `None`; it
    leaves the frame's state untouched, so it is called between frames
    (after a commit or `abandon`), never mid-frame: a frame in
    progress may name a `Held` flat it returns, whose release would
    make that frame's `commit_flat` fail with `UnknownFlat` (and unwind).
    `abandon` drops the flat frame state with the rest; `forget_all`
    also forgets flats, flat retirees and the level; `bytes_held`
    counts rasters, and `flat_bytes_held` flats.
  - The demo's closure runs `place_figures` and `validate_placed` on
    the figures; on any refusal or error it returns
    `Make::Prepared` by R19, as today.
  - `commit_flat` runs `validate_prepared_fill` on every prepared miss
    before any renderer call (placed misses and uploads were validated
    at request time); then `upload_flat` for each pending path in
    order, resolving `Pending(i)`; `rasterize_all`;
    `rasterize_placed_all`; on success it returns `Committed` (prepared
    misses, as today) and `CommittedFlats`, the pending level becomes
    current and the old level's flats are retired, tagged as rasters
    are. **On any error** it releases the rasters and flats it obtained
    (`release`, `release_flat`: neither waits) and returns the error,
    leaving every state as before the frame's first request: held
    rasters, held flats with their figures, the current level,
    retirees of both kinds and the issued value. The frame's state is
    dropped: `index`, `wants`, `misses`, `miss_values` (`layer.rs`
    64-82) and the new placed misses, pending uploads, per-frame map
    from (path, level) to `Pending(i)`, and pending level. The renderer
    holds what it held (`layer.rs` 215-222's promise). A `release` or
    `release_flat` failing during the unwinding, of an id this commit
    just obtained, is a renderer's internal error: it panics, naming
    both errors. `abandon` drops the same frame state, with no renderer
    call.
- **Demo** (g7), "The demo under the second preparation" below.

### The demo under the second preparation (g7)

**Conclusion: `Stage` gains a preparation, fixed at its making and
changed only by a call that empties it; `Stage::new` stays `First`
for good, so every existing test, the oracle and the `bench` blocks
draw as today; the window and the `demo` subcommand take
`--preparation`, whose default becomes `second` at g7's last commit. A
`Second` frame is today's guarded frame with the control box for
culling, the layer's level, and a placed fill in place of a prepared
one wherever the fill is not clipped and not refused.**

```rust
// spinext-timing/src/demo/mod.rs (every host, beside `DemoArgs`, whose
// field names it; `frame.rs`, macOS only, re-exports it)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Preparation { #[default] First, Second }

// spinext-timing/src/demo/frame.rs (macOS only)
pub use super::Preparation;

pub struct DemoScene {
    /* the existing fields, unchanged */
    /// F3's box (x0, y0, x1, y1) of each fill's anchored path, path
    /// units, over every point of every command; absent for a fill with
    /// no point. Computed by `load_scene` and `multiapp_scene` for every
    /// fill of `desc.fills`, culled or not.
    pub control_boxes: BTreeMap<FillId, [f64; 4]>,
}

/// A `Second` frame's counts, beside its `Built` (whose fields stay as
/// they are: `frame_oracle.rs` builds `Built` by a struct literal).
/// `Built::prepared` and `segments` count the fills prepared by R19
/// (clipped or refused) and their segments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SecondBuilt {
    pub level: f64,              // the frame's level (the layer's after commit)
    pub placed: usize,           // CommittedFlats::placed
    pub placed_segments: usize,  // CommittedFlats::placed_segments
    pub refused: usize,          // unclipped misses that fell back to R19
    pub uploaded: usize,         // CommittedFlats::uploaded: paths flattened
    pub flats_released: usize,   // retired flats released by this frame
    pub flats_held: usize,       // Layer::flats_held after the frame
    pub flat_bytes_held: u64,    // Layer::flat_bytes_held after the frame
}

pub fn build_frame_second<R: Intermediates + FlatRenderer>(
    scene: &DemoScene, view: &View, size: SurfaceSize, background: Color,
    renderer: &mut R, cache: &mut RasterCache,
) -> Result<(Built, SecondBuilt), String>;

impl Stage {
    pub fn new(kind: RendererKind) -> Result<Stage, String>; // First, as today
    pub fn with_preparation(kind: RendererKind, p: Preparation)
        -> Result<Stage, String>;
    pub fn preparation(&self) -> Preparation;
    /// Releases every raster and flat held (as `clear`), then sets `p`.
    pub fn set_preparation(&mut self, p: Preparation) -> Result<(), String>;
    pub fn second(&self) -> Option<SecondBuilt>; // the last frame's; None under First
    pub fn level(&self) -> Option<f64>;          // the layer's current level
    #[doc(hidden)]
    pub fn refuse_fills(&mut self, fills: Vec<FillId>); // tests: treated as Refused
}

// spinext-timing/src/demo/mod.rs
pub struct DemoArgs { /* scene, size, unchanged */ pub preparation: Preparation }
// `--preparation first|second`, at most once; default First until g7's
// last commit, Second from it; HELP gains the line.
```

- **`Stage`** gains the private fields `preparation`, `second:
  Option<SecondBuilt>` and `refused: Vec<FillId>`. `Stage::build`
  calls `build_frame_guarded` under `First` (as today) and, under
  `Second`, `build_frame_second` on the concrete renderer (a `match`
  on `DemoRenderer`, so no trait object needs both traits). `switch`
  keeps the preparation; `clear` also takes and releases every flat
  (`take_all_flats`). **What "the default changes at g7" means**:
  `DemoArgs::preparation`'s default, which the window's render thread
  passes to `Stage::with_preparation` (`window.rs` 667, today
  `Stage::new`), and nothing else: `Stage::new`, the existing `bench`
  and `bench-tiles` blocks (`bench_blocks.rs` 174, 313) and every
  existing test stay on `First`, with their names, rows, items and
  hashes, because R19b's pixels differ from R19's.
- **`Key`** gains `level: u64`: the frame's level's bits for a fill
  not clipped under `Second`; 0 under `First` and for clipped fills,
  whose rasters do not depend on the level. `Key`'s `Hash` is written
  by hand: the four existing fields in today's order, then the level
  only when it is not 0 (a level's bits never are), and `Eq` compares
  all five. Under `First` a key therefore hashes and compares exactly
  as today's four-field key does, which the frame oracle relies on: it
  keeps its own copy of that key (`frame_oracle.rs` 71-79), and the
  order of `take_all` and of the retired list follows the hash. Under
  `Second` two keys are equal when fill, L,
  phase, clip offset and level are; the refusal is a function of
  them, so one key is always placed or always refused. The cache
  keeps the rasters of one frame, and one L in two frames running has
  one level, so no frame can show the level's part in the key; it is
  there so that the key alone says what a raster is, should the cache
  ever keep more than a frame. What a level change must do, and tests
  can see, is release: `second_releases_the_rasters_it_no_longer_draws`
  reads the renderer's held set after every frame.
- **The frame's flow under `Second`** (`build_frame_second`, the full
  pass; a move's shift is today's, with no layer call: its
  `SecondBuilt` carries the current level and the held counts, every
  other count 0):
  1. G as today. Before the first request,
     `begin_frame(frobenius(L))` (the testkit's
     `flat_reference::frobenius`, as `flat_bench.rs` uses): every fill
     has M = L.
  2. Per instance and group clip: the control box is the fill's
     `control_boxes` corners through `clip.rs`'s `transform` (R18),
     cached per L as `transformed_box` is today; a fill with none is
     skipped as today. Culling tests it against G (group clips never
     culled); "oversized" is decided by it when within 2^14 px, else
     by `transformed_box`, as "Culling and clipping" says.
  3. A clipped fill: `request` with the clipper, as today (R19).
  4. Any other fill: `request_with(key, ..)`, whose closure calls
     `flats.request_flat(fill.0, |level| flatten(&f.path, f.rule,
     level))`, then `place_figures(&figures, L, phase)` and
     `validate_placed`; success gives `Make::Placed`. A flatten error,
     a refusal, a `validate_placed` error or a fill listed by
     `refuse_fills` gives `Make::Prepared` of the shifted path by R19,
     exactly as `First` prepares it, and counts as refused; an R19
     error then fails the frame as today.
  5. `commit_flat`. On error the layer has unwound ("`spinext-retain`")
     and the frame fails with the cache, G and boxes as before it.
  6. `take_retired` gives `Built::stale` (rasters of other keys,
     the old level's included at a level change), released by the
     caller after the render as today; then `release_due_flat` releases
     the retired flats (the old level's): the demo never calls
     `issued`, so every retiree is due, and a release never waits.
  7. `SecondBuilt` from `CommittedFlats`, the refusals counted in step
     4, and the layer's held counts; kept as `Stage::second()`.


### Test surfaces

**Conclusion: the model and the GPU stage take one input, (path,
placement) pairs cut into chains, and give one output type, so each
step's test is an equality; Tiger and Paris are tested inside
`spinext-timing`, through a new public loader.**

**The model** (g2), `spinext-metal/src/model/flat.rs`; g2 also adds
`pub mod flat` to `model.rs` and the three counts words to `msl.rs`:

```rust
pub const FLAT_SEGMENT_ALIGN: u32 = 64;  // a chain's segment base
pub const FLAT_ITEM_ALIGN: u32 = 32;     // a chain's item base
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlatRow {                     // the table's 80-byte row
    pub dense_base: u32, pub out_base: u32, pub arena_base: u32,
    pub segments: u32, pub ends_base: u32, pub subpaths: u32,
    pub fill: u32,                       // index in its chain
    pub pad: u32,                        // 0
    pub a: [i64; 4], pub c: [i64; 2],
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatChain {
    pub rows: Range<u32>,                // its rows (fills with n > 0)
    pub segment_base: u32,               // a multiple of 64
    pub segments: u32,                   // Σ n: RC_FLAT_LEN and the scan's cap
    pub item_base: u32,                  // a multiple of 32
    pub item_bound: u32,                 // Σ I, or the forced reserve
    pub piece_bound: u64,                // Σ P, or the forced reserve
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatTables { pub arena: Vec<u32>, pub rows: Vec<FlatRow>,
    pub chains: Vec<FlatChain> }
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatStageOutput {
    pub tables: FlatTables,
    pub segments: Vec<Segment>,          // per slot; padding slots zero
    pub fill_index: Vec<u32>,            // likewise
    pub item_count: Vec<u32>,            // likewise
    pub items: Vec<BatchItem>,           // per chain from item_base;
                                         // slots past RC_ITEMS zero
    pub rc: Vec<[u32; RC_WORDS]>,        // per chain: RC_FLAT_LEN,
                                         // RC_FLAT_TOTAL, RC_ITEMS,
                                         // RC_OVERFLOW bit 1; others 0
}
/// The CPU's tables: each path appended to the arena in input order (a
/// path given twice is copied twice), chains of `chains`' lengths (in
/// fills) in order, each chain's bounds capped by `reserve` (pieces,
/// items; [u32::MAX; 2] for none). Σ P and Σ I over a chain saturate,
/// and the piece bound is capped at u32::MAX with no reserve: neither
/// is reached, since `plan_flush` closes a chain at 2^21 of Σ P and
/// sends a fill over 2^21 to the CPU (and P < 2^42 for any placement
/// `validate_placed` accepts); `run_flat_chains` asserts it.
pub fn flat_tables(fills: &[(&FlatPath, Placed)], chains: &[usize], reserve: [u32; 2])
    -> FlatTables;
/// `flat_transform`: (segments, fill indices, item counts) per slot.
pub fn flat_transform(t: &FlatTables) -> (Vec<Segment>, Vec<u32>, Vec<u32>);
/// The scan: exclusive positions of counts[..min(len, cap)], and the total.
pub fn flat_scan(counts: &[u32], len: u32, cap: u32) -> (Vec<u32>, u32);
/// `flat_expand`: items 0..min(total, bound), and whether total > bound.
pub fn flat_expand(positions: &[u32], total: u32, bound: u32) -> (Vec<BatchItem>, bool);
/// All of them for every chain, as the GPU stage leaves its buffers.
pub fn flat_stage(t: FlatTables) -> FlatStageOutput;
```

**The layout, exactly.** Fills are numbered in input order; a fill
with n = 0 keeps its `fill` number in its chain but has no row, no
arena words and no slots. Arena: as "What lives on the GPU", paths
from word 0, so `arena_base` is the words of the paths before it and
`ends_base` = `arena_base` + 2n (absolute words); its length is the
words used. `dense_base`: Σ n over earlier rows of the flush.
Chain 0 has `segment_base` 0 and `item_base` 0; chain c + 1 has
`segment_base` = ⌈(base + segments of c) / 64⌉·64 and `item_base` =
⌈(item_base + item_bound of c) / 32⌉·32. `out_base`: the chain's
`segment_base` plus Σ n over the chain's earlier rows. Lengths:
`segments`, `fill_index` and `item_count` end at the last chain's
`segment_base` + `segments`, `items` at its `item_base` +
`item_bound`, all 0 with no chain; `rc` has one entry per chain. A
`BatchItem`'s `segment` counts from its chain's `segment_base`.

**Worked example** (A = (2^39, 0, 0, 2^39), C = 0, so X = q_x, Y =
q_y; chains [2, 1]): fill 0 the square (0, 0), (10, 0), (10, 10), (0,
10); fill 1 a lone `MoveTo` (n = 0); fill 2 the triangle (0, 0), (64,
0), (0, 64). Arena (16 words): 0, 0, 10, 0, 10, 10, 0, 10, 4, then 0,
0, 64, 0, 0, 64, 3. Row 0: dense 0, out 0, arena 0, n 4, ends 8,
subpaths 1, fill 0. Row 1: dense 4, out 64, arena 9, n 3, ends 15,
subpaths 1, fill 0. Chain 0: rows 0..1, segment base 0, segments 4,
item base 0, item bound 7, piece bound 15. Chain 1: rows 1..2,
segment base 64, segments 3, item base 32, item bound 6, piece bound
18. Slot vectors 67 long, `items` 38. The square's counts are 0, 1,
0, 1, its items (1, 0) and (3, 0), its `RC_FLAT_TOTAL` and `RC_ITEMS`
2.

g2's equalities, per fill at row r: slots `out_base` to `out_base` + n
equal `model::rasterize::segments_of(&transform_flat(path,
placed))`; their fill index is r's `fill`; slot j's count is
`segment_items(&s, j).len()` with j counted from `segment_base`; the
chain's items are the concatenation over j of `segment_items(&s, j)`
(`model::testing`), which is what `queue_walk_cell_runs` writes (it is
private; `renderer.rs` 4927-4966 pins that equality); and P and I are
at least the actual pieces and items. `model_flat.rs` also checks
`size_of::<FlatRow>()` = 80 and `a` at byte 32, the MSL twin's layout
(compared in effect at g3).

**A flat chain's keys exactly**, in `model/flat.rs` too:

```rust
/// Chain `c`'s `Batch` as its kernels read it: segments, `fill_of` and
/// items from `out`'s region of the chain (items to its RC_ITEMS);
/// one `BatchFill` per fill of the chain, n = 0 ones included: the
/// corner box, `row_base` the prefix of rows + 1, `header` the fill's
/// index in the chain, `rule` its path's; `key` = `for_batch` of the
/// fill count and the largest corner-box rows and columns;
/// `pieces_bound` the chain's `piece_bound`; `row_words` Σ (rows + 1).
pub fn flat_batch(fills: &[(&FlatPath, Placed)], chains: &[usize],
    out: &FlatStageOutput, c: usize) -> Batch;
/// `emit_batch_items`' count, scan and emit over `batch.items` as
/// given (without its check that they are the segments' whole table),
/// the pieces at the first min(total, `reserve`) positions kept, then
/// `sort_batch`.
pub fn flat_chain_keys(batch: &Batch, reserve: u64) -> Vec<u64>;
```

Since `walk` skips exactly the key writes at positions at or past the
reserve, a clamped chain's keys are this prefix, sorted: g3 compares
`run_flat_chains`' keys with `flat_chain_keys` word for word, forced
and unforced, in place of a multiset check.

**The GPU stage** (g3; `bound_overflows` is g4's), new methods of
`testing::Hooks`
(`renderer.rs` 3178), with `FlatChainsOutput` and `ArenaLog` in the
same `testing` module:

```rust
/// Runs `validate_flat` and `validate_placed` on every pair and panics
/// on a failure (no kernel sees a `Placed` past G6: `long` overflow is
/// undefined in MSL); uploads the paths to a fresh arena, writes
/// `flat_tables`' tables (under the forced reserve) with the
/// renderer's own writer, runs `flat_transform` and per chain the scan
/// and `flat_expand` alone, and reads everything back. Every buffer is
/// cleared first and has 64 guard words past its used length.
fn run_flat_stage(&mut self, fills: &[(&FlatPath, Placed)], chains: &[usize])
    -> FlatStageOutput;
/// Asserts every chain's Σ P ≤ 2^21 before any buffer is made; then
/// `run_flat_stage`, then each chain's twenty dispatches and its sort
/// into a scratch pool; keys, chain scratch and the pool's reserved
/// range also get 64 guard words. (`run_flat_stage` asserts no Σ P:
/// no kernel it runs reads or writes a piece, and its buffers are sized
/// by segments and by I, so a chain far above 2^21 of Σ P, as
/// `gpu_flat_stage.rs`'s `large_chains` uses, is valid input there.)
fn run_flat_chains(&mut self, fills: &[(&FlatPath, Placed)], chains: &[usize])
    -> FlatChainsOutput;
/// Each flat chain's reserve becomes min(Σ P, pieces) keys and
/// min(Σ I, items) items, for its buffers and its kernels' caps alike;
/// chains are still cut by Σ P. (u32::MAX, u32::MAX) restores. Panics
/// if either is 0.
fn force_flat_reserve(&mut self, pieces: u32, items: u32);
fn bound_overflows(&self) -> u64;        // g4: since creation ("Reporting")
fn arena_log(&self) -> ArenaLog;
fn force_next_flat_id(&mut self, next: u32);
pub struct FlatChainsOutput { pub stage: FlatStageOutput,
    pub rc: Vec<[u32; RC_WORDS]>, pub keys: Vec<Vec<u64>>, // sorted, to RC_KEYS
    pub guards_intact: bool }            // every guard word as written
pub struct ArenaLog {                    // u32 words; counts since creation
    pub words: u64,                      // the buffer's capacity
    pub end: u64,                        // words appended (the next base)
    pub live: u64,                       // words of paths not released
    pub holes: u64,                      // words of released paths
    pub growths: u32, pub compactions: u32 }
// FlushLog (`batch_hooks.rs` 50) gains flat_fills (fills the flush
// rasterized from its flat queue) and flat_chains (chains cut from that
// queue): u32. A flat fill whose P exceeds the piece capacity at its
// `rasterize_placed` call is transformed on the CPU and queued as a
// prepared fill ("The per-frame work"): it counts in `fills` and, as today,
// in `chunked_fills` or a prepared chain, never in flat_fills, and its
// pieces in no flat chain. `fills`, `chains`, `dispatches` and `sorts`
// include the flat fills, the flat chains and the transform dispatch.
```

`run_flat_stage` checks its own guard words and panics if one
changed. Unlike `force_piece_capacity`, which
reroutes a fill to the CPU, `force_flat_reserve` leaves the bound and
shrinks the reserve, so the true count exceeds it while every clamp
stays in place; buffers and caps share the reserve. The forced cases
use one chain, so a write past a chain's reserve lands in guard words,
not in the next chain's region.

**Test files**, all new, so `gpu_bounded_loops.rs` and every
existing test stay untouched: `spinext-metal/tests/model_flat.rs`
(g2); `gpu_flat_stage.rs` (g3, stage = model on seeded and corpus
paths); `gpu_flat_bounds.rs` (forced reserves: at g3 through
`run_flat_chains`, one chain each: items clamped with bit 1, keys
clamped to the reserve with bit 0 and equal to `flat_chain_keys`,
guards intact, and the stage equal to the model under the same
reserve; at g4 through the renderer: the
report by `flush()`, at the first render after completion over move
frames, and at drop, each by the panic's message under `catch_unwind`
and `bound_overflows()` 1; and 0 after `flush()` on the corpus and
seeded scenes); `gpu_flat_renderer.rs` (g4). The stage test is
`run_flat_stage` = `flat_stage(flat_tables(..))`. No kernel is ever
run with a clamp removed or weakened.

**The shared renderer cases** (g1 on `cpu` and `simd`, g4 on
`metal`), testkit `flat_renderer.rs`, after `intermediates.rs`'s
pattern (design/015's shared cases, with a result type of their own,
`BytesTally`): they return a `FlatReport` defined in that file, so
`conformance.rs`, its `Check` variants and the conformance run are
untouched. R47 item 10's sentence (Q8) asks for the property, not for
the conformance run to carry it.

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatFailure {
    pub check: &'static str,     // "uploads", "errors", "rasters" or "frames"
    pub case: String,            // the case: its name, or seed and index
    pub expected: String,
    pub actual: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatReport {
    pub cases: usize,            // cases run
    pub failures: Vec<FlatFailure>, // all of them, in the order found
}
impl FlatReport {
    pub fn passed(&self) -> bool;               // no failure
    pub fn extend(&mut self, other: FlatReport);
}
impl fmt::Display for FlatReport { /* "N cases, M failures", then one
    line per failure: "check case: expected E, got A" */ }
pub const FLAT_SEEDS: [u64; 4];
pub fn check_flat_uploads(r: &mut dyn FlatRenderer) -> FlatReport;
pub fn check_flat_errors(r: &mut dyn FlatRenderer, twin: &mut dyn FlatRenderer)
    -> FlatReport;
pub fn check_flat_rasters(r: &mut dyn FlatRenderer, reference: &mut dyn Renderer,
    seed: u64) -> FlatReport;
pub fn check_flat_frames(r: &mut dyn FlatRenderer, reference: &mut dyn Renderer,
    seed: u64) -> FlatReport;
pub fn check_flat_all(r: &mut dyn FlatRenderer, twin: &mut dyn FlatRenderer,
    reference: &mut dyn Renderer) -> FlatReport;
```

A renderer's test asserts `report.passed()` and prints the report on
failure. A check never panics on a renderer's wrong answer; it records
a failure and goes on to the next case.

Uploads: each `InvalidFlatPath` case, ids consecutive from the first
the case receives and never reused, `flat_bytes`, `UnknownFlat` after
release. Errors: `PlacedOutOfRange`; `rasterize_placed_all` with one
failing pair retains nothing: `twin`, a fresh renderer of `r`'s type
and settings, is driven in lockstep without that call, and every later
id and raster value must equal the twin's. `r` and `twin` must be
fresh; `check_flat_all` runs `check_flat_errors` first, while both
are, and uses `twin` for nothing else. Rasters:
`rasterize_placed` byte-equal to the reference's
`rasterize(&transform_flat(..))`. Frames: R19, CPU-made R19b and flat
fills mixed, across releases, equal to the reference's. Each renderer's
tests call them with `cpu` as reference. Id exhaustion: `cpu` and
`simd` gain `#[doc(hidden)] pub fn flat_store_mut(&mut self) -> &mut
FlatStore`, so a test installs `FlatStore::starting_at(u32::MAX − 1)`;
`metal` has `force_next_flat_id`. The over-capacity fallback is
`metal`'s alone (`cpu` and `simd` have no piece capacity), reached
with `force_piece_capacity`; `gpu_flat_renderer.rs` pins its threshold
(P equal to the forced capacity stays flat, P one above falls back,
by `flat_fills` and `fills`; `chunked_fills` only when the walk's own bound also exceeds the capacity) and the single-fill flat chain of
a queued fill whose capacity is forced below its P afterwards.
`gpu_flat_bounds.rs` pins that `bound_overflows()` never falls across
flushes: it counts since creation.

**Tiger and Paris**: their loader is private to
`spinext-timing` (`bench_scene` is `pub(super)`, `bench_blocks.rs`
60), so their tests live there: `workloads/flat_bounds.rs` (g0's,
public) gains, under `#[cfg(target_os = "macos")]` since the timing
crate depends on its core only on macOS,

```rust
pub struct BenchFlatFills { pub paths: Vec<FlatPath>,
    pub views: [Vec<(usize, Placed)>; 2] } // per view: (path index, placement)
pub fn bench_flat_fills(unit: &str) -> Result<BenchFlatFills, String>;
```

the unit's distinct whole fills flattened at its level and placed as
the second preparation places them, at its zoom views A and B, from
`flat_bench::load`; and
`spinext-timing/tests/gpu_flat_scenes.rs` runs the stage and the
renderer on them (g3, g4), with `SPINEXT_BENCH_SCENES` set. The tests
move to the loader rather than widening it, so the scene files keep
one reader.

**The `bench-second` blocks** (g7), in the new
`spinext-timing/src/workloads/bench_second.rs` (macOS), group
`bench-second`:

```rust
// workloads/bench.rs (every host)
pub const CROSS_ZOOM: f64 = 4.0;
pub enum SecondKind { Bench(BenchKind), Crossing }  // name: the kind's, or "crossing"
/// Home, and home times CROSS_ZOOM about the surface's centre.
pub fn crossing_views(home: View, size: (u32, u32)) -> Option<[View; 2]>;
/// "bench-second/{scene}-{W}x{H}/{kind}; metal in place; b2b warm; no markers"
pub fn bench_second_block(scene: &str, size: (u32, u32), kind: SecondKind) -> String;
// workloads/mod.rs
// Unit::BenchSecond(&'static str), named "bench-second:{unit}";
// pub const BENCH_SECOND_UNITS: [Unit; 4] over BENCH_UNITS' four units;
// `--blocks bench-second` selects them (`run.rs`). Not in the default set.
```

- **Kinds**: every kind of `kinds_of(scene)` (move, zoom, rotate,
  fracpan; deep-move and deep-zoom on Paris) as `SecondKind::Bench`,
  with `scripted_views`' views, and `SecondKind::Crossing`. One block
  each, without markers, as `bench-tiles`' are.
- **Rows**: the `bench` blocks' without markers: `frame_wall`,
  `frame_cpu`, `prepare_wall`, `gpu_cb_plain`, by `bench_time`
  (`bench_blocks.rs`, made `pub(super)` with `draw` and `load_unit`;
  their signatures unchanged, since its tests call them).
- **Items**: the `bench` items (`pixels`, `note`, `fills_in_view`,
  `fills_prepared`, `fills_clipped`, `fills_culled`,
  `segments_prepared`, `candidates`), plus from `SecondBuilt` of each
  of the three frames of the check below (A, B, A again; item names
  end `_A`, `_B`, `_A2`): `level`, `fills_placed`, `segments_placed`,
  `fills_refused`, `paths_uploaded`, `flats_released`, `flats_held`,
  `flat_bytes_held`; and `bound_overflows`, read after a `flush()`
  that follows those three frames, before the timed loop
  (`bench_time` takes the stage by value and keeps its signature, so
  nothing is read after it; the renderer panics on any overflow word
  it reads, at drop included, so a block that completes had none).
  `--bench-only` does not apply to the group, as with `bench-tiles`.
- **Before timing**: views A, B, A drawn by
  `Stage::with_preparation(Metal, Second)` equal byte for byte those
  drawn by `Stage::with_preparation(reference, Second)` in the same
  order (`cpu` for Tiger, `simd` for Paris, as `bench`), so both replay
  one level sequence.
- **The crossing** (`crossing_views`): ‖L‖_F = √2 × scale, and home's
  norm a is 5.66 (Tiger 1280 × 800), 14.5 (Tiger 2048²), 1.065 (Paris
  1280 × 800), 2.63 (Paris 2048²) [M, `gpu-transform-experiment.md`];
  view B's is 4a: 22.6, 58.0, 4.26, 10.5. Levels (smallest power of
  two at least the norm, "Levels in the layer"): A 8, 16, 2, 4; B 32,
  64, 8, 16. A to B: 4a exceeds A's level, so the level rises to B's.
  B to A: a is at most a quarter of B's level (5.66 ≤ 8, 14.5 ≤ 16,
  1.065 ≤ 2, 2.63 ≤ 4), so it falls back to A's. Every frame of the
  alternation crosses: two crossings a cycle of two frames. Its items
  are the group's, nothing more: `level_A`, `level_B`, `level_A2` show
  the crossing, and `paths_uploaded` (paths flattened),
  `flats_released` and `flat_bytes_held` per frame its cost.

**g7's tests**, all in new files; none edits an existing test:

- `spinext-timing/tests/demo_second.rs` (`cpu` and `simd` only, no
  GPU), on the snippet scene (as `demo_frames2.rs` loads it) at 320 ×
  200 unless named:
  - `second_frames_over_levels`: views `View::new(s, 0.0, [0.0,
    0.0])` for s = 1, 3, 10, 3, 2, 0.5 (‖L‖_F = √2·s: 1.41, 4.24,
    14.1, 4.24, 2.83, 0.71) give levels 2, 8, 16, 16, 4, 1 (rising
    through two levels, held by hysteresis, falling past the quarter
    threshold twice); `cpu` and `simd` (1 and all threads) equal byte
    for byte at every frame; and each frame equals a fresh `cpu`
    `Second` stage's that first draws `View::new(0.6·level, 0.0, [0.0,
    0.0])` (norm 0.85·level, so its first level is exactly that level;
    a norm of exactly the level is not used, since √2·(level/√2) may
    round above it) and then the frame's view, whose norm lies above a
    quarter of that level and at most at it, so the level is kept.
  - `second_layer_across_levels`: on that sequence, `flats_held` is
    the number of distinct fills not clipped and not culled in any
    frame since the current level became current (`request_flat` runs
    before placement, so a refused fill's path counts; a path stays
    while its level is current),
    `flat_bytes_held` their Σ (8n + 4·subpaths) from `validate_flat` of
    `flatten` at that level, and `flats_released` at a level change the
    previous level's count.
  - `second_refused_fill_draws_as_first`: a one-fill scene with the
    fill listed by `refuse_fills` draws the pixels `Stage::new` draws;
    `refused` 1, `placed` 0.
  - `second_culls_on_the_control_box`: on a 64 × 48 surface (G =
    [−32, −24, 96, 72] by `Guard::around`: (w + 1)/2 = 32, (h + 1)/2 =
    24), the one-fill scene `<path d="M -50.5 -50 L 49.5 50 L 50.5 50
    Z"/>`, a thin triangle along the diagonal whose box corners
    (50.5, −50) and (−50.5, 50) lie far from it. F3's box is [−50.5,
    −50, 50.5, 50], centred on the origin, so the anchor is (0, 0)
    and the path is unchanged. View `View::new(1.0, π/4, [−60.0,
    24.0])`: L = c·[[1, −1], [1, 1]] with c = cos π/4 ≈ 0.7071; the
    anchor lands at (−60, 24), phase 0. Transformed control points:
    (−50.5, −50) → (−0.35, −71.06), (49.5, 50) → (−0.35, 70.36), (50.5,
    50) → (0.35, 71.06), so `transformed_box`'s x spans −60.35 to −59.65
    on the surface, wholly left of G's left edge (−59.65 < −32):
    `First` culls it
    (`frame.rs` 675-698). The box corners (50.5, −50) → (71.06, 0.35) and
    (−50.5, 50) → (−71.06, −0.35) widen the control box to x −131.06 to
    11.06 and y −47.06 to 95.06, which meets G: `Second` keeps it.
    Expected: `First` culled 1, placed none; `Second` culled 0, placed
    1; both frames all background, equal byte for byte (the triangle's
    x stays below −59, off the surface).
  - `second_oversized_threshold`: `frame.rs` 699 calls a fill oversized
    when a coordinate of its box, measured from its anchor (the box's
    centre), has |v| > 2^14 px (`OVERSIZED_PX`, strictly greater), so a
    width W at scale 1 reaches W/2. One-fill scenes `<rect x="0" y="0"
    width="W" height="10"/>`, view `View::new(1.0, 0.0, [32 − W/2,
    19.0])` (anchor at the surface's centre, phase 0): W = 32766 (reach
    16383), W = 32768 (reach 16384, exactly 2^14, not greater), W =
    32770 (reach 16385). Without rotation the control box equals
    `transformed_box`, so under both preparations clipped is 0, 0 and
    1. And the triangle `M -18000 -3000 L 18000 3000 L 17999 3000 Z`
    (anchor (0, 0)) under `View::new(1.0, π/6, [32.0, 24.0])`, cos 0.866,
    sin 0.5: its control box's corner (18000, −3000) reaches x =
    15588.5 + 1500 = 17088.5 > 2^14, so `Second` asks
    `transformed_box`, whose farthest point (18000, 3000) reaches x =
    15588.5 − 1500 = 14088.5 and y = 9000 + 2598.1 = 11598.1, both
    within 2^14: clipped 0 under both preparations (and within G3's
    2^20 − 2 subpixels, 17088.5 px being about 546,831, so `Second` may place
    it).
  - `second_deep_zoom_clips_on_r19`: the snippet under
    `View::new(1000.0, 0.0, [160.0 − 25000.0, 100.0 − 20000.0])`
    (scene point (25, 20), inside the 47 × 31 rectangle of
    `demo_frames2.rs`'s snippet, at the surface's centre): that
    rectangle reaches 23,500 px from its anchor, past 2^14, so it is
    clipped; clipped fills (at least 1)
    counted in `Built::clipped` and `prepared`, not in `placed`; `cpu`
    = `simd`.
  - `second_failed_commit_leaves_the_stage`: a `cpu` stage whose store
    is `FlatStore::starting_at(u32::MAX − u)` (`flat_store_mut`), u the
    uploads of the sequence's first two frames: the third frame fails;
    `cache().len()`, `second()`, `level()` are as after frame two, and
    drawing frame two's view again succeeds with no upload and its
    earlier pixels.
- `spinext-timing/tests/gpu_demo_second.rs` (`metal`, run only with
  `SPINEXT_REQUIRE_METAL=1`, as `gpu_run.rs`): the sequence of
  `second_frames_over_levels` on `metal` equal to `cpu`'s at every
  frame, and
  `bound_overflows()` 0 after it.
- `spinext-timing/tests/bench_second.rs` (every host):
  `bench_second_block`'s names, the four units, and `crossing_views`'
  norms and levels as the bullet above gives them for given home
  scales.
- Under `First`, `frame_oracle.rs`, `demo_frames.rs`,
  `demo_frames2.rs`, `demo_clip.rs` and the `bench` blocks' tests run
  unchanged.

**Files g7 edits**: `demo/frame.rs`, `demo/mod.rs`, `demo/window.rs`,
`demo/clip.rs` (`transform`'s visibility only, the control box using
R18's expression), `workloads/bench.rs`, `workloads/bench_blocks.rs`
(visibility only), `workloads/mod.rs`, `workloads/host.rs`, `run.rs`;
new `workloads/bench_second.rs`. Checked
for struct literals and exhaustive matches in existing tests: `Built`
(built by `frame_oracle.rs` 330 and 588, so unchanged; the counts go
to `SecondBuilt`), `DemoScene` (built only in `frame.rs` 99 and 137),
`DemoArgs` (tests read fields only), `Stage` and `RasterCache`
(private fields), `Unit` (tests use `matches!` and `let ... else`),
`BenchKind` (unchanged: `SecondKind` wraps it, so `BenchKind::ALL`
and the `bench` units keep their six kinds), `Key` (private).

### SPEC and COUNTERS

**Conclusion: no rule changes meaning. One sentence is added to
R47 item 10, adopted by the owner separately from this design (D-85);
`COUNTERS.md` needs nothing; no protected file is edited.**

> **R47 item 10:** "R46: identical bytes across thread
> counts, repeated runs, and frame sequences rendered with and
> without raster reuse, and with fills prepared by R19b from
> flattened paths kept across frames."

Why no more [I]: R46 already names the implementation, retention and
layout; R19b, R21 and R22 describe a flat fill. No protected file
(`spinext/PROGRESS.md`, "What needs Josh") needs an edit. New
`Error` variants could break an exhaustive match; `fixtures.rs` 282
matches a tuple [R, design/016 "Conformance"], and g1 confirms the
workspace builds with protected files untouched. The new counts words
grow `RC_WORDS`, which existing tests use generically
(`gpu_bounded_loops.rs` 214, 244; `tests/layout.rs` 260) [R]. New
files: `spinext-core/src/flat_renderer.rs`,
`spinext-metal/src/flat.metal`, `spinext-metal/src/flat.rs`,
`spinext-metal/src/model/flat.rs`, testkit `flat_renderer.rs`, the
test files of "Test surfaces" and timing units beside the existing
ones.

### The experiment before the build

**Conclusion: done (g0, `gpu-transform-experiment.md`), folded into
"Sizes without a readback" and Q4.**

### Steps

**Conclusion: g0 is done; nine steps remain; tests by a different
agent first (D-19), in two passes: g1-t before core, g2-t once core's
types exist; g5 adds files only, g2 files and three constants; the first kernel runs at g3,
after a `wip` commit; the first existing bench block gets faster at
g7, the demo's switch, which is last.**

| Step | Builds | Must pass | Measures |
|---|---|---|---|
| g0 | done: counts, `metal` frames with R19b fills, one more chain | bounds held; sweep = brute force | the measurements behind Q4's pick |
| g1-t | test agent, against "The API": core's `spinext-core/tests/flat_validate.rs` (figures, P, I and `PlacedBounds` by hand, exact); testkit `flat_renderer.rs` (the shared cases); `spinext-cpu/tests/flat_renderer.rs` and `spinext-simd/tests/flat_renderer.rs` calling them; `spinext-retain/tests/flat_layer.rs` (g6); the skeleton of every type and function of "The API"; ignored with their steps | fail at `todo!` or `unimplemented!` only | |
| g1 | core: `FlatFigures`, `PlacedBounds`, validators, `place_figures`, `piece_bound`, `item_bound`, errors, trait, `FlatStore`; `cpu`, `simd` | g1-t's tests; `place` and flatten tests unchanged; `no_std` clippy; protected files untouched | |
| g2-t | test agent, after g1: adds to `flat_validate.rs` the by-hand case with n > 128 ("Testing plan"); `model_flat.rs` (g2); `gpu_flat_stage.rs`, `gpu_flat_bounds.rs`, `gpu_flat_scenes.rs` (g3, g4); `gpu_flat_renderer.rs` (g4); skeletons of "Test surfaces", the three counts constants defined with `RC_WORDS` left at 8 (g2 makes it 11); ignored | fail at `todo!` or `unimplemented!` only | |
| g2 | `model/flat.rs` with `flat_batch` and `flat_chain_keys`; `pub mod flat` in `model.rs`; `RC_WORDS` from 8 to 11 and `RC_LOOP_WORDS` = 8 in `msl.rs` (the three indices exist from g2-t); `check_loop_input` against `RC_LOOP_WORDS` | `model_flat.rs`; every existing test unchanged | |
| g3 | `wip` commit, then `flat.metal`, the arena, the scan's offset variant, the clamps, the hooks, `bench_flat_fills` | stage = model on seeded, corpus, Tiger, Paris; chain keys = `flat_chain_keys`, forced and unforced; forced reserves in bounds, with `RC_OVERFLOW`'s bits set in the chain's `rc` (the kernels' writes; reading them is g4's); existing stage checks byte-equal; a loop audit of `flat.metal` and the changed kernels in g3's report (each loop and index against the CPU-written bound clamping it; a reading, not a test) | the stage's GPU time at Line, Tiger, Paris sizes (one unjudged read, `g3-stage.md`) |
| g4 | `MetalRenderer: FlatRenderer`: flat queue, staging table, flat chains, the report (reading the `RC_OVERFLOW` words at the poll after a flush completes, after `flush()`'s and `sync_pool`'s wait, and at drop; the `bound_overflows` counter and hook), CPU fallbacks | shared cases on `metal`, every `Stages`; no wait or commit at upload or release; compaction and growth in flight; the fallback at `rasterize_placed` with P = capacity flat and P = capacity + 1 on the CPU; `bound_overflows()` never falling across flushes | flush log: dispatches, chains |
| g5 | done: harness, `metal` flat-frame blocks on Tiger and Paris through the trait | outputs hashed stable; `bound_overflows` 0 in 112 blocks; no CPU fallback; flat chains 1 / 3 / 5 as predicted | [M, `gpu-transform-g5.md`, 16 runs, one binary both sides] `frame_wall` gpuflat over prepare: Glyph 0.886, Line 0.621, Paragraph 0.611, Tiger 1280 × 800 0.735 [0.727, 0.736], Tiger 2048² 0.765, Paris 1280 × 800 0.699 [0.698, 0.703], Paris 2048² 0.745; `gpu_cb_plain` 0.996 to 1.117 |
| g6 | layer: the API of "`spinext-retain`", `CommittedFlats` included: `commit_flat` validating, then uploading, then `rasterize_all`, then `rasterize_placed_all`; plain `commit` promoting the pending level and panicking on placed misses or pending uploads; `abandon`, a failing `request_with` and `forget_all` dropping the flat state; `begin_frame` panicking outside (0, 2^1023] or on a non-finite norm | `flat_layer.rs`, a failing commit's unwinding included; existing tests, `layer_model.rs` with its `Committed` literal, unchanged | |
| g7 | demo, as "The demo under the second preparation": `Preparation`, `Stage::with_preparation`, `DemoScene::control_boxes`, `Key::level`, `build_frame_second`, `SecondBuilt`, `--preparation`; the `bench-second` blocks with the crossing; the default to `second` in the last commit; report | `demo_second.rs`, `gpu_demo_second.rs`, `bench_second.rs`; every existing test unchanged, the oracle under `First` included | `bench-second:` every unit, every kind and the crossing, against `bench:`'s rows |

**Expected at g7** [I, from measured terms]. Bases are
`tile-sizes.md`'s T16 frames after o1 and o3 [M]; the demo waits for
each frame. g5 measured the frames without culling or layer drawn by
the first preparation ("prepare") and through the trait ("gpuflat")
on the same fills [M, `gpu-transform-g5.md`]: Paris 1280 × 800 45,262
to 31,709 µs (−13.55 ms), 2048² 59,306 to 44,156 µs (−15.15 ms), Tiger
1280 × 800 2,583 to 1,892 µs (−0.69 ms). The demo's frame is that
frame plus its own work (culling, the layer, the instance loop); under
`Second` that work loses most of `transformed_box`, about 4.0 ms on
Paris [I, pf1 scaled], and gains the flat map's probe, 0 to 3.3 ms
[I, up to half of pf1's 6.6 ms in the layer's maps].

- **Paris 1280 × 800 zoom, 63.9 ms** [M]: 63.9 − 13.55 − 4.0 + 0 to
  3.3 = **46.3 to 49.6 ms**. Cross-check by terms: removed 36.1 ms
  [as before: u1's `prepare` 13.2 and `rasterize_all` 12.8 [M]; path
  copy, staging copies and `transformed_box` 3.1, 3.0, 4.0 [I]];
  added `place_figures` with `validate_placed` 2.69 ms (53 ns a fill,
  [M], against 40 ns inferred), `rasterize_placed_all` 7.25 ms (143 ns
  a fill [M], a queueing cost the earlier sum left out), the render
  call's CPU 7.66 against 4.89 ms, +2.78 [M], the probe 0 to 3.3 [I],
  the command buffer +0.20 ms [M, `gpu_cb_plain`, stage, extra chain
  and segments together]: 63.9 − 36.1 + 12.9 to 16.2 = 40.7 to 44.0
  ms. The terms overstate the saving by about 5.6 ms (g5's CPU fell by
  13.9 ms, 32,963 to 19,076 µs, where the terms remove 32.1 and add
  12.7, a net 19.4) [I: part of u1's rows stays]; the direct figure is
  the expectation.
- **Paris 2048² zoom, 77.0 ms** [M]: 77.0 − 15.15 − 4.0 + 0 to 3.3 =
  **57.9 to 61.2 ms**.
- **Tiger 1280 × 800 zoom, 2.69 ms** [M]: 2.69 − 0.69 = **about 2.0
  ms** (Tiger's `transformed_box` and probe are under 0.05 ms [I]).
- **Deep zoom, 11.4 ms** [M]: about 2.7 ms less [I: `transformed_box`'s
  about 3 of its 3.5 ms, less 0.3 ms for the chain its 2 flat fills
  make apart from the 29 prepared ones (Q7)]. **Move**: none [I]. **A
  level crossing** on Paris: the steady frame plus 23.3 ms of
  `flatten` [M, p3-6] and 1 to 3 ms of upload [I].

**Measured at g7** [M, run `g7-bench-second`: one binary, 16 runs,
`bench` and `bench-second` in each; `frame_wall` medians, first then
second preparation, and the median of the 16 per-run ratios with its
95% interval; `gpu-transform-g7.md`]:

| Unit | zoom, µs | ratio | rotate | fracpan | deep-zoom | move | crossing, µs: cheaper, dearer frame |
|---|---|---|---|---|---|---|---|
| Tiger 1280 × 800 | 2,689 to 1,865 | 0.693 [0.690, 0.696] | 0.693 | 0.704 | | 1.000 | 3,388, 5,999 |
| Tiger 2048² | 5,118 to 3,884 | 0.758 [0.753, 0.764] | 0.755 | 0.762 | | 1.046 | 5,769, 11,693 |
| Paris 1280 × 800 | 66,742 to 48,320 | 0.724 [0.721, 0.728] | 0.733 | 0.714 | 0.895 | 1.000 | 74,399, 97,907 |
| Paris 2048² | 82,235 to 60,749 | 0.741 [0.736, 0.748] | 0.743 | 0.738 | 0.924 | 0.996 | 70,384, 113,018 |

Each zoom figure lies inside its expectation above. Deep zoom gains
1.2 ms on Paris 1280 × 800 (11,634 to 10,420 µs), under half the 2.7
expected. A move is unchanged but on Tiger 2048², 4.6% slower (1,998
to 2,086 µs, all of it in `gpu_cb_plain`, 1,646 to 1,742 µs), with no
cause known. A crossing frame re-flattens every path in view (view A
all 50,620 of Paris's, view B the 20,592 or 13,402 not culled at 4×
home), and the block's two frames cost differently, so each is given
apart (each run's samples by parity): the dearer costs 1.47 times the
first preparation's zoom frame on Paris 1280 × 800, 1.37 on Paris
2048², 2.23 and 2.28 on Tiger; the cheaper 1.12, 0.86, 1.26, 1.13.
Paris 1280 × 800's dearer frame is 49.6 ms over its steady frame,
where `flatten` and the upload were expected to add 24 to 26: the
rest is the layer's and the arena's work on 50,620 new and 20,592
released flats (`second-loop-profile.md`). The block
crosses on every frame; a view zooming in crosses once each time the
norm doubles, and one zooming out once each time it falls by four
("Levels in the layer"). `bound_overflows` 0
and `fills_refused` 0 in every block of every run.

Three changes of data structure after g7, none changing a pixel or a
count (the arena's records behind a hash index, the demo's control
boxes resolved at load, the layer's byte count as a running total),
take Paris 1280 × 800's zoom frame from 48.1 to 34.1 ms, each step
established against the one before, and its dearer crossing frame
from 96.3 to 84.9 ms; a fourth (the pool's headers read through one
mapping) takes the zoom frame to 33.2 ms [M,
`second-loop-speedups.md`, which also records two changes tried and
taken out]; Tiger's frame is unchanged.

### Testing plan

**Conclusion: the stage equal to a model equal to `transform_flat`
and the item walk; the renderers equal through shared cases; the
bounds exact by hand and inequalities on every input; a mutation per
rule; tests by another agent than the builder (D-19).**

- **By hand**: SPEC 9.10's square at t = (0.25, 0) and (1/64, 0); a
  single-vertex subpath between two others; one `MoveTo` (n = 0, not
  empty: G2 to G7 still run); the empty path; a zero-length segment;
  an all-horizontal fill; segments of 8 and 9 cells; a vertical
  segment of 2^20 subpixels; a corner vertex at 2^20 and one past it;
  a `Placed` one past G6; P at the capacity (flat) and one above it
  (CPU fallback); zero-segment
  fills between others in a chain; each `InvalidFlatPath` case of
  `validate_flat`, on all three renderers.
- **P, I and the corner box exactly** (`flat_validate.rs`), so a
  bound too large fails: the square (0, 0), (10, 0), (10, 10), (0, 10)
  (n 4, L_x = L_y = 20) and the triangle (0, 0), (64, 0), (0, 64) (n 3,
  L_x = L_y = 128) under A = (2^39, 0, 0, 2^39), C = 0: square row0 0,
  column0 0, rows 1, columns 1, P 15, I 7; triangle 0, 0, 3, 3, P 18,
  I 6. Under A = (2^40, 0, 0, 2^40), C = (5·2^39, −40·2^39), so X =
  2q_x + 5, Y = 2q_y − 40: square row0 −2, column0 0, rows 2, columns
  1, P 16, I 7; triangle −2, 0, 5, 5, P 26, I 7. **n > 128** (g2-t),
  so ⌈n/64⌉ for ⌈n/128⌉ fails: the sawtooth q_i = (i, i mod 2), i = 0
  to 199, one subpath, n 200, L_x = 199 + 199 = 398, L_y = 199 + 1 =
  200, under A = (2^39, 0, 0, 2^39), C = 0: P = ⌈598/32⌉ + ⌈200/16⌉ +
  600 = 19 + 13 + 600 = 632; I = ⌈598/256⌉ + ⌈200/128⌉ + ⌈1800/8⌉ = 3
  + 2 + 225 = 230 (232 under ⌈n/64⌉); row0 0, column0 0, rows 1,
  columns 7.
- **The model** (`model.rs` 1-19's rule for every stage): every word
  the new kernels write, compared with the GPU byte for byte, and
  itself with `transform_flat` and the item walk ("Test surfaces").
- **Bounds**: P ≥ actual pieces ("Sizes without a readback"), I ≥
  items, corner box ⊇ `walk_box`'s box, control box ⊇
  `transformed_box`, on seeded placements across G3's boundary, the
  corpus, Tiger and Paris at the bench views.
- **Seeded equality**: the shared cases on `cpu`, `simd` (1, 2, all
  threads) and `metal`, and in `metal` across compaction and growth in
  flight (`arena_log`); level sequences in the demo (g7,
  `demo_second.rs`, `gpu_demo_second.rs`, "Test surfaces") (R46, R47
  items 2, 8, 10).
- **Layer** (g6, `spinext-retain/tests/flat_layer.rs`, a
  `FlatRenderer` stub failing on demand): `begin_frame`'s levels from
  `None` and across both thresholds; a `commit_flat` failing at upload,
  at `rasterize_all` and at `rasterize_placed_all` leaves `level()`,
  the held rasters and flats, `take_retired` and the stub's held ids
  as before the frame; a successful one's `CommittedFlats` (placed,
  placed segments, uploaded) and `Committed` counting prepared misses
  only; plain `commit` promotes the level too; `take_all_flats`,
  `forget_all`, `flats_held` and `flat_bytes_held`.
- **Timeline**: `upload_flat` and `release_flat` make no counted wait
  and no command buffer (`testing` tallies, as design/014's tests).
- **Mutations** (each run and restored): the tie term dropped; the
  closing segment to the subpath's second point; a single-vertex
  subpath kept; ⌊ for ⌈ in the item count; `flat_expand`'s `first` off
  by one cell; the fill search taking the first base ≤ g; padding
  dropped; P without 3n, P with 4n, ⌈n/8⌉ for ⌈n/16⌉, ⌈n/64⌉ for ⌈n/128⌉ (the
  exact values); `validate_placed` skipping G6; `validate_flat` skipping the
  Q or e check; growth copying live paths only; `place_figures`
  testing n = 0; the overflow words never read (the `flush()` case).
  **A clamp is mutated only in the model** (`flat_expand` ignoring
  its bound, `flat_scan` its cap: `model_flat.rs` catches each); on
  the GPU, clamps are exercised by forced reserves with every clamp in
  place. No kernel is run with a clamp removed or weakened.

## Portability notes

- **Core-portable**: `FlatFigures`, `validate_flat`, `place_figures`,
  `validate_placed`, the bounds, `FlatStore` and the trait, all in
  `spinext-core`, `no_std`; the integer kernels port to any backend
  with 64-bit integers, or with 32-bit halves (D-56, OQ-38).
- **Prototype-only**: the arena and kernels in `spinext-metal`; the
  layer's level rule (policy, `spinext-retain`).
- **Forma** stays an unmodified drop-in (OQ-23, design/012).

## Alternatives considered

The options of Q1 to Q7 not picked, and per-segment fill indices
written by the CPU (4 bytes a segment of the work this piece removes).

## Open questions introduced

None; OQ-42 is untouched.

## Questions for the owner

Answered by the owner, 2026-12-20: (a), the pick, in each (D-85).

**Q1. The rasterize call.** (a) `rasterize_placed(FlatId, &Placed)`
(pick); (b) `rasterize_flat(FlatId, M, t)`; (c) both place.

**Q2. The stored form.** (a) 8 bytes a point (pick); (b) 12 with a
successor word; (c) first points repeated.

**Q3. Items.** (a) Expanded on the GPU (pick); (b) searched inside count
and emit; (c) built on the CPU.

**Q4. The piece bound.** Chains number Σ P / 2^21 (D-84); today / P /
P' chains are 1 / 1 / 1 on Tiger, 2 / 3 / 2 on Paris 1280 × 800 and 3 /
5 / 4 at 2048², about 0.3 ms a chain. (a) P: O(1) a fill, nothing at
upload; 0.3 ms a Paris frame, 0.6 ms at 2048². (b) P': one chain fewer,
but about 47 ms more at every Paris level crossing and first upload.
(c) A larger sort capacity than 2^21 keys. (d) A bound learned from the
previous frame: a zoom changes every placement. The criterion, stated
before g0's measurements: P' only if it is within one chain of today on Paris and its
sweep costs under a tenth of `flatten`. P' meets the first (2 against
2) but not the second: the sweep costs 2.0 times `flatten` on Paris
and 2.8 to 3.0 on Tiger [M, `g0-counts/counts.tsv`], twenty times or
more the threshold. **Pick: (a).** Either bound is guarded by the
clamps and the report.

**Q5. Levels.** (a) Powers of two with hysteresis, per layer (pick);
(b) no hysteresis; (c) powers of four.

**Q6. "Oversized" in the demo.** (a) Control box, then the exact box
past 2^14 px (pick); (b) control box alone; (c) exact box always.

**Q7. Chains.** (a) Flat chains of their own, over-capacity fills on
the CPU (pick); (b) mixed chains; (c) GPU chunking.

**Q8. R47 item 10's sentence.** (a) Adopt it (pick). (b) Leave R47 as
it is; R46 covers the case.

## What approval covers

This design with its picks and the names and signatures of "The API"
and "Test surfaces", for steps g1-t, g1, g2-t and g2 to g7 (only new
test files; `spinext-timing` gains `bench_flat_fills`), built on a branch
off `spinext` and merged only after the owner's approval (D-83 item
3); Q4 is (a) (D-85). It does not amend `SPEC.md` (Q8's sentence was
adopted separately, D-85), touches no protected file (`conformance.rs` included: the
shared cases report through their own `FlatReport`), changes no field
of an existing public type that a test builds by a struct literal
(`Committed` stays as it is; `FlushLog`, `DemoScene` and the demo's
`Key`, which gain fields, are built only in their crates' sources;
every existing match on `Error` outside `spinext-core/src`, in tests,
testkit and timing, has a wildcard arm, so the new variants break
none), adds no fast variant, no
threads and no key index. Changing the demo's default to the second
preparation is g7's, not earlier.

## Not known

- The stage's own GPU time inside a frame: g5's command buffer grows
  by 0.20 ms on Paris 1280 × 800, 1.87 ms at 2048² and 0.17 ms on
  Tiger [M], the stage, the extra chains and the extra segments
  together, which no run has separated; a level-crossing frame (g7);
  the demo's frame under `Second` (g7: the expectation above rests on
  g5's frames, which have no culling pass and no layer).
- That every `Placed` from `place` passes `validate_placed`: argued,
  not proven; the layer falls back to R19 if not.
- How many subpaths Paris's paths have; how o1's saving splits at
  2048² (not timed there).
- How far the arena grows when a scene's paths churn within one level
  (a level's flats stay until it changes), and how often a path whose
  `make` failed is flattened again (a failure is not remembered).
- That retained command buffers keep a replaced arena alive (Metal's
  documented behaviour, which the pool already relies on).
- Where code and documents disagree, the code wins: design/012's
  "plus 2n" is 3n (`renderer.rs` 2599); `plan_flush` cuts chains by
  pieces, not one per batch (`renderer.rs` 713-745).
