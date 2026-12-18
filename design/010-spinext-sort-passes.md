# 010 — Spinext's frame sort with fewer passes and fewer dispatches
Status: Approved in part (2026-12-17, D-49): step sp1, with Q1 (a). Steps sp2 and sp3 are not approved; they are revisited after the flattening design.
Answers: design/006 choice 5 (the sort path; `spinext/reports/s4.md`
follow-up F2). Carries out techniques 1 to 3 of
[research/gpu-sort-study-findings.md](../research/gpu-sort-study-findings.md)
(D-36, D-42). Leaves D-33 (the persistent key index) to the flattening
design.

## Summary

Three steps, in this order, each landing on its own after an A/B
comparison in the timing harness:

1. **sp1, sort only the tile fields.** Place's item order already
   carries the instance order a tile needs, so the frame sort's `lo`
   rises from `FrameKey::lo()` to `FrameKey::tile_lo()`: Glyph at
   T16 goes from 4 passes to 2, every other measured frame from 3 or 4
   to 2. Clip items move to just before their first instance's item.
   The sorted buffer is byte-identical to today's on frames without
   clip groups; on frames with clip groups it is byte-identical to
   `sort_reference` at the full `lo` of the same keys, and differs from
   today's only in record indices, which nothing downstream reads as
   numbers. No kernel changes.
2. **sp2, fewer dispatches per pass.** A new scan of one threadgroup
   (1 + 3P dispatches) is built in `spinext-sort` and measured against
   the existing look-back path (3 + P) on the packed keys at the new
   `lo`; the faster becomes the renderer's path. Today's path is
   1 + 6P.
3. **sp3, one threadgroup below a threshold.** A new kernel runs all P
   passes of a small sort in one threadgroup and one dispatch; the
   sorter takes it when the CPU-known maximum count (the frame's
   candidate count, the batch's piece bound) is at or under a
   threshold per pass count, set by a sweep in the harness.

The bar holds in every step: **the number of dispatches of a sort is a
constant of its path and its pass count, never of the key count**
(table under "Dispatches"). The pick of a path by size chooses between
two such constants; it never adds dispatches as keys grow.

Nothing in `SPEC.md`, `COUNTERS.md`, the conformance checks, the
fixtures, the goldens or `spinext-cpu/tests/counters.rs` changes in
any step (section "What approval covers"). Existing `spinext-metal`
tests that pin the pass count and the item order do change; they are
named there.

Expected saving, all inferred: sp1 30 to 104 µs of sort time per
frame; sp2 about 8 to 24 µs; sp3 tens to a few hundred µs on typing
frames, against a frame sort stage of 131 to 480 µs today. The
biggest unknown is how much of the sort's time in a frame is per
dispatch at all ("Not known").

## Context

- The study ranks the techniques and checks technique 1 on the CPU
  model ("Techniques ranked"; "Technique 1, checked on the CPU
  model"). It is linked, not restated.
- The sort is design/004's crate `spinext-sort`; the renderer uses its
  ranking path with the threadgroup count, direct write, blocks of 1024
  (`spinext-metal/src/renderer.rs`, `SORT_PATH`, `SORT_BLOCK`), chosen
  by design/006 choice 5, which said to revisit it once the paths are
  timed on packed keys (s4.md F2). design/007 packed the keys into the
  bits a frame uses, so the sort runs ⌈sorted bits / 8⌉ passes.
- Place and sort together are 0.56 to 0.74 of the sampled command
  buffer on all 66 damage-sized frames [M, s4-timing.md item 3].
- design/009 is how a change is measured: `spinext-timing compare`,
  back-to-back rows judged (D-44), rows not judged under the drift and
  near-zero guards (D-45), samples kept off the repository with their
  checksums in the committed tables (D-46, D-47).

## Conventions and terms

[M] marks a figure measured, with its file and place; [I] a figure
inferred, with its basis. "Item 1" and "item 4" are sections of
[s4-timing.md](../spinext/reports/s4-timing.md); "audit" is
[research/spinext-metal-cost-audit.md](../research/spinext-metal-cost-audit.md).

- **Key**: one 64-bit word per (place item, damaged tile) with
  coverage: sorted fields above a 21-bit record index.
- **Packed key** (`FrameKey`, `spinext-core/src/layout.rs`): from the
  top bit, tile row `ty`, tile column `tx`, instance index `k`, slot
  (0 for a clip key, 1 for an instance key; present only when the frame
  has a clip group), each as wide as the frame needs, then zero bits,
  then the record index. `lo` = 64 minus the four widths; `tile_lo` =
  64 minus the row and column widths.
- **`lo`**: the lowest bit the sort compares. A sort on `lo` is stable
  on bits `lo` to 63 and compares nothing below.
- **Tile bits**: the row and column widths, 64 − `tile_lo`.
- **Pass**: one 8-bit digit of the least-significant-digit radix sort;
  P = ⌈(64 − `lo`) / 8⌉.
- **Dispatch**: one compute kernel launch. **Dependent dispatch**: one
  that must wait for the previous one to finish, as every dispatch in
  the sort's one serial encoder does.
- **Threadgroup**: the threads that share threadgroup memory and
  barriers on one GPU core; Metal promises no progress between
  threadgroups.
- **Place item** (`PlaceItem`): one instance, or one clipped group that
  has an instance, with its tile rectangle. **Candidate**: one (item,
  tile) pair, one place thread; the candidate count bounds the key
  count and sizes the key buffers before encoding (design/007).
- **Clip group**: a group with a path clip; its **clip item** writes
  **clip keys** whose `k` is the group's first instance and whose slot
  is 0 (design/006, "Clips, groups and the tile stack").
- **Paths of the sorter**: **chosen** (today's: per pass a count, a
  four-dispatch scan, a ranking scatter, after a one-thread setup);
  **look-back** (`Path::LookBack`: init, one histogram read for every
  pass, offsets, then one scatter per pass with Decoupled Fallback);
  **one-group scan** (sp2: the chosen path with its four scan
  dispatches replaced by one threadgroup); **small** (sp3: every pass
  in one threadgroup).
- **Threshold**: the largest maximum count, per pass count, at which
  the sorter takes the small path.

## Goals / Non-goals

Goals:

1. The frame sort runs on the tile bits only (sp1).
2. Fewer dispatches per pass on every sort the renderer runs, frame
   and batch (sp2), chosen by measurement on packed keys.
3. One dispatch for small sorts (sp3), chosen on the CPU with no
   read-back.
4. Every step's output checked byte for byte against
   `sort_reference` at the key's full `lo`, and every step kept or
   reverted by a stated A/B result.

Non-goals, each later work:

- **Techniques 4 to 6.** The MSD split (4) saves about one dispatch
  over sp1 plus look-back, its model's scatter is not stable and its
  source is AGPL; binning (5) is not byte-identical, so stage checks
  would compare per-tile order; the persistent index (6) is D-33's,
  in the flattening design. Technique 5 is worth a look only if sort
  stays the largest stage after these steps.
- **The 32-bit key** (study Q5): halves bytes, which matter little at
  these counts; it changes the key layout and the record index's
  width. No step here needs it.
- **Wider digits** (study Q4): superseded by fewer sorted bits.
- **Place's own cost**, which an index (D-33) addresses.

## Design

### Dispatches as a function of bits and count

**Conclusion: every path's dispatch count depends only on P; after sp1
P is at most 3 for any frame (tile bits at most 22) and is 2 on every
measured scene frame.**

| Path | Dispatches per sort | P = 1 | P = 2 | P = 3 | P = 4 |
|---|---|---|---|---|---|
| chosen (today) | 1 + 6P | 7 | 13 | 19 | 25 |
| look-back | 3 + P | 4 | 5 | 6 | 7 |
| one-group scan (sp2) | 1 + 3P | 4 | 7 | 10 | 13 |
| small (sp3) | 1 | 1 | 1 | 1 | 1 |

Sources: chosen and look-back [M, read in `spinext-sort/src/metal.rs`,
`passes`, `scan`, `lookback_front`, `lookback_scatter`; audit §1c: 37
dispatches at P = 6]. The one-group scan and small rows are this
design's. No path reads a count back on the CPU; every count comes from
the GPU through the setup kernel's clamp or the small kernel's own.

Per scene, from `FrameKey::for_frame` (box rows, box columns,
instances, clip group) [I, computed from the widths; Glyph has 2,223
instances (12 bits), Line 209 and Paragraph 194 (8 bits); "+1" is the
slot bit of the rounded variants; boxes at 640 × 400 are 26 × 40 tiles
at T16 as `model_packed.rs` `frame_key_widths_are_the_smallest_that_fit`
asserts, and about 51 × 81 at T8]:

| Frame | Keys [M, item 1] | Sorted bits today | P today | Tile bits | P after sp1 | Chosen dispatches today → after sp1 | Frame sort stage today [M, item 1] |
|---|---|---|---|---|---|---|---|
| Glyph, whole, T16 | 16,971 (rounded 21,039) | 25 (+1) | 4 | 13 | 2 | 25 → 13 | 391 (480) µs |
| Line, whole, T16 | 14,794 | 21 (+1) | 3 | 13 | 2 | 19 → 13 | 297 µs |
| Paragraph, whole, T16 | 14,621 | 21 (+1) | 3 | 13 | 2 | 19 → 13 | 313 µs |
| Glyph, whole, T8 | 53,691 (69,529) | 27 (+1) | 4 | 15 | 2 | 25 → 13 | 387 (462) µs |
| Line, Paragraph, whole, T8 | 51,848 | 23 (+1) | 3 | 15 | 2 | 19 → 13 | 314, 316 µs |
| Glyph, 640 × 400, T16 | 5,986 (7,647) | 23 (+1) | 3 | 11 | 2 | 19 → 13 | 227 (206) µs |
| Line, Paragraph, 640 × 400, T16 | 5,217, 5,183 | 19 (+1) | 3 | 11 | 2 | 19 → 13 | 196, 196 µs |
| Glyph, 640 × 400, T8 | 17,596 | 25 (+1) | 4 | 13 | 2 | 25 → 13 | 277 µs |
| typing step, r × c tile box | 20 to 2,587 | b + 12 (Glyph), b + 8 | ⌈that / 8⌉ | b = ⌈log₂ r⌉ + ⌈log₂ c⌉ | ⌈b / 8⌉, 0 for one tile | 1 + 6P each | 131 to 321 µs |
| multi-app, whole (probe) | | 18 / 21 / 26 | 3 / 3 / 4 | 10 / 12 / 15 | 2 / 2 / 2 | | [M, study probe table, min / median / max] |

The stage times are from the sampled renderer, whose markers serialize
the stages, and vary 1.3 to 1.5 times from run to run [M, item 1
"Spread"]. A box of one tile has no tile bits: after sp1 its keys are
not sorted at all (`SortStage::encode` already skips `lo` = 64), which
is right because place writes them in (k, slot) order.

### Step sp1: sort only the tile fields

**Conclusion: the renderer passes `key.tile_lo()` to the sort instead
of `key.lo()`, and one shared function builds the place items with each
clip item just before its first instance's item. No kernel and no key
layout changes.**

Why the bytes are the same. Place numbers candidates by the items'
prefix, tiles row-major within an item, and writes each key at its
candidate's compacted position (`model/place.rs` module doc;
`place.metal` `place_count`, `place_write`). Within one tile, keys
therefore appear in item order, one per item. Items are instances in
ascending `k`; so on a frame without clip groups the keys of every tile
are already in ascending `k`, and a stable sort on (row, column) leaves
them there: the result equals the sort on (row, column, k, slot) byte
for byte. Today clip items come first, so a clip key (k = f, slot 0)
precedes instance keys with k < f in its tile; the full sort puts it
after them, the tile-only sort does not, and the pixels then differ
[M, study probe: B's composite differs on all 45 whole-surface rounded
passes]. With each clip item placed just before the item of its first
instance f, ties among clip items of the same f in group order
(outermost first, since R13 gives p(g) < g), the input of every tile is
in (k, slot) order and the tile-only sort equals the full sort of the
same keys byte for byte [M, study probe: sorted fields, record
contents, counts and pixels equal on every clipped pass it checked].

What differs from today on frames with clip groups: record indices,
because positions follow item order. The keys' sorted fields, each
record's contents in sorted order, the counts buffer and the pixels are
today's. Segment reads tiles from `tile_lo`, composite reads slot and
record through the key, the opaque skip reads records through the key
(`model/packed.rs`, `segment_packed`, `composite_packed`;
`model/solid.rs`): none reads a record index as a number.

What changes, by file:

- `spinext-metal/src/model/place.rs`: a function `item_order` (clip
  items each just before their first instance's item, ties in group
  order) used by `place_items`, so design/006's unpacked model and the
  packed path share one order. Prefixes are computed after ordering.
- `spinext-metal/src/model/packed.rs`: `place_items_from_bounds` uses
  `item_order`; a new `sort_frame(keys, key)` =
  `sort_reference(keys, key.tile_lo())`, the stage's definition.
  `sort_packed` stays the oracle at `key.lo()`.
- `spinext-metal/src/renderer.rs`: one function `frame_sort_lo(key)`
  (returns `key.tile_lo()`) used by the pass encoder in both
  `s.encode(...)` call sites, and by a new test hook
  `run_sort_frame(keys, key)` in `renderer::testing`, so the hook
  cannot drift from the render. `KeyPass::sort_passes` records the
  passes run, ⌈(64 − `tile_lo`) / 8⌉; `sorted_bits` keeps the key's.
- No `.metal` file. The GPU place kernel finds an item by binary search
  on prefixes (`place.metal` `item_of`) and is indifferent to order.
- Bands rebuild their items through the same function.

CPU cost: one stable merge of the clip items into the instance list,
O(items + clip groups log clip groups), beside building the items
[I].

Expected saving. A pass of the chosen path costs 30 µs at one key, 44
at 5,986 random keys and 52 at 16,971 [I, from the one-pass and
six-pass times of audit §5, which are measured standalone, each sort in
its own command buffer]. So: Glyph whole T16 (2 passes fewer) 60 to
104 µs; Line and Paragraph whole and every 640 × 400 frame (1 fewer)
30 to 52 µs; Glyph T8 whole, 2 fewer, at least 60 to 104 µs [I]. The
study's "31 to 62 µs" is the dispatch half of this [I, study technique
1].

What could make it not pay: the in-frame cost of a pass is not
measured, and the frame sort stage on typing frames (131 to 321 µs [M,
item 1] at 2 or 3 passes, 13 to 19 dispatches) is above what 5 µs per
dispatch predicts (65 to 95 µs [I]), so part of the sort's time in a
frame is not per pass; the clip reorder costs CPU time in the frame
tables (expected negligible). Nothing can make it slower on the GPU:
it removes whole passes and adds no work.

### Step sp2: fewer dispatches per pass

**Conclusion: build the one-group scan as a new path of `spinext-sort`,
time it against look-back (blocks of 2048) and the chosen path on the
packed keys at `tile_lo` (this is F2), and make the fastest the
renderer's `SORT_PATH` if the in-frame A/B keeps it. On a tie take the
one-group scan, which has no dependence between threadgroups.**

The one-group scan. Today's scan is four dispatches (`sort.metal`:
`sort_scan_reduce`, `sort_scan_chunks`, `sort_scan_digits`,
`sort_scan_down`), two of them indirect. At the renderer's counts the
table is small: 70,000 keys in blocks of 1024 are 69 rows of 256 words
[I, study technique 3(b)]. One kernel, `sort_scan_one`, one threadgroup
of 256 threads, does it: thread `d` sums column `d` over the blocks,
the threadgroup forms each digit's start by an exclusive prefix over
the 256 totals (SIMD-group prefix sums, as the staged write-out does in
`sort_scatter_ranked`), and thread `d` walks its column again writing
output positions. A pass becomes count, scan, scatter: 1 + 3P per sort.
It is a `Path::Ranking` option (a third value beside the count and
write-out choices), so the count and scatter kernels are today's.

Look-back is already built and tested in the crate, with forced
fallback, withheld posts and delayed blocks (design/004 "Second
version"; `spinext-sort/tests/metal.rs`). Taking it into the renderer
reverses design/006's rule that no renderer kernel reads another
threadgroup's writes within a dispatch ("Protecting the machine": "there
is no look-back"); Decoupled Fallback bounds every wait, so no kernel
waits unboundedly, but the renderer's GPU suite then exercises
cross-threadgroup reads for the first time.

Output: every path is a stable LSD sort on the same bits, so the sorted
buffer is byte-identical across paths [I, by construction; each path
passes the same suite against `sort_reference`]. The result buffer
follows the pass parity on every path (design/004), and the renderer
reads it from the sorter's return value.

The renderer's sorter also sorts the batch's piece keys
(`batch.rs`, `encode_sort_reduce`), so the pick applies to both.

Expected saving at P = 2: the chosen path's 13 dispatches become 5
(look-back) or 7 (one-group scan). Moving from the chosen path to
look-back on unpacked keys saved, per removed dispatch, about 2.1 to 2.7
µs at 30,000 to 70,000 keys, 0.8 to 3.2 µs at 1,000 to 10,000 and 3.8
to 11.7 µs below 1,000 [I, from item 4's medians: look-back over chosen
0.81 to 0.84, 0.74 to 0.93, 0.40 to 0.53 for 37 against 9 dispatches].
So about 8 to 24 µs per frame for look-back above 1,000 keys. The
one-group scan removes three dispatches per pass, two of them indirect:
about 10 µs per pass at the audit's 1.5 µs per dispatch and 3.0 µs per
indirect dispatch [M, audit §3], less its own kernel's time, about 20
µs per frame at P = 2 [I].

What could make it not pay: savings of 10 to 25 µs are near 2% of a
whole-frame command buffer (about 1,300 µs [M, item 1]), so they may be
established only on the sort rows; look-back's per-pass scatter does
more work than the ranking scatter (its walk), which is why its net
saving per dispatch above 1,000 keys is under the study's 5 µs; the
one-group scan's single threadgroup walks every block's row, which is
cheap at 69 blocks but at the renderer's maximum of 2^21 keys (2,048
blocks) is about 0.5 M words read twice by one core [I]; the sorter
therefore refuses the one-group scan above a maximum of 4,096 blocks
at creation, which the renderer's maximum is within.

### Step sp3: one threadgroup below a threshold

**Conclusion: a new kernel `sort_small` sorts up to a few thousand keys
in one threadgroup, all P passes in one dispatch, streaming keys
between `A` and `B` in device memory; the sorter takes it inside
`sort_indirect` when the caller's maximum count is at or under the
threshold for that P, so no call site changes and nothing is read
back.**

The kernel, per pass: count the digits of all n keys with threadgroup
atomics (as `sort_count_grouped` does for one block), form each
digit's start by an exclusive prefix, then rank and write in rounds of
one key per thread (as `sort_scatter_ranked` does for one block of the
whole input), from `src` to `dst` in device memory; then a
`threadgroup_barrier(mem_flags::mem_device | mem_flags::mem_threadgroup)`
before the next pass reads `dst`. Within one threadgroup that barrier
orders the device writes of one pass before the reads of the next [I,
Metal's barrier semantics, tested by the suite]. It is new source, in a
file of its own (`spinext-sort/src/small.metal`), calling the existing
static helpers (`count_add_digit`, `div_ceil`); **no existing kernel
changes in any step**. Passes alternate `A` and `B` as every path's do,
so the result buffer's parity rule is unchanged.

Keys stay in device memory, not threadgroup memory, because design/006
caps any renderer kernel at 16 KB of threadgroup memory so that shader
validation (which about doubles it) can run it; 16 KB holds about
2,000 64-bit keys and nothing else, against the study's 4,096 in 32 KB
(study technique 2). Streaming removes that cap; the threshold is then
a question of time only.

The choice. The sorter gains a creation option, a threshold per P from
1 to 4. `sort_indirect` already takes the maximum count on the CPU: at
or under the threshold for the call's P it encodes `sort_small`, else
its path. The renderer passes the candidate count (frames) and the
piece bound (batches), as it does today. The choice is conservative: a
frame with many candidates and few keys takes the larger path.

Where it applies: typing frames (20 to 2,587 keys [M, item 1]), small
bands, the small-damage composite blocks, and batches of one or a few
fills, such as a typing step's new glyph (median fills 56 to 528
pieces [M, item 4 "Pieces"]). Whole-scene batches (Glyph's 41,609
pieces, design/007) and whole-surface frames stay on sp2's path.

Expected saving: unmeasured on any Apple GPU (study, "Not known"). A
typing frame's sort stage is 131 to 321 µs [M, item 1]; if one
threadgroup sorts its keys in 2 passes in 20 to 60 µs, the saving is
about 70 to 260 µs per typing frame against a `metal` wall of 533 to
1,102 µs [I]. The smallest standalone sort measured, look-back below
1,000 keys, took 95 µs including its command buffer's fixed cost [M,
item 4], so part of today's time is not the sort's dispatches at all.

What could make it not pay: one threadgroup uses one of 32 cores, and
each round of the ranking has two barriers and up to 8 ballots, so the
time grows with n/256 rounds per pass; the crossover may be at a few
hundred keys rather than thousands [I]. The sweep finds it.

### Kernel safety (D-21 and design/006 "Protecting the machine")

**Conclusion: two new kernels, both with every loop bounded by a
constant or a CPU-checked, kernel-clamped value, every index below a
buffer length checked on the CPU; sp1 has no kernel change.** Each new
kernel first runs only after a work-in-progress commit, in a child
process with a timeout, under API and shader validation, with
`SPINEXT_REQUIRE_METAL=1` set (D-21); two timeouts on one kernel stop
the step.

`sort_scan_one` (sp2), one threadgroup of exactly 256 threads (checked
against the pipeline's maximum at creation; direct dispatch of one
threadgroup):

| Quantity | Where from | Clamp |
|---|---|---|
| `blocks`, the loop length (twice) | `Sizes.blocks`, written by `sort_setup` from min(GPU count, CPU maximum), or bytes on the direct form | `min(p.blocks, SCAN_ONE_MAX_BLOCKS)`, a define the CPU prepends: ⌈maximum / block size⌉, at most 4,096, the table's allocated rows (checked at creation as today) |
| column `d` | thread index | `d < 256` by the dispatch width |
| index `b * 256 + d` | the two above | below the table's length |
| threadgroup memory | 256 + 8 words | about 1 KB |
| CPU writes | the define; nothing per sort | |

`sort_small` (sp3), one threadgroup of `rank_threads` threads (a
multiple of 32, at most 256), direct dispatch of one threadgroup:

| Quantity | Where from | Clamp |
|---|---|---|
| n, the key count | word at the count offset (indirect; offset checked aligned and inside the buffer on the CPU, as `sort_setup`'s) or bytes | `min(n, max_count, SMALL_MAX)`; `max_count` is checked on the CPU to be at most the threshold and at most the keys `A` and `B` hold; `SMALL_MAX`, a define, is at most `MAX_RANKED_BLOCK` (2^16), the most keys the 16-bit per-SIMD-group counts allow |
| P, passes | bytes from the CPU, from `lo` | `min(P, 8)` |
| digit shift and mask per pass | an array of 8 in bytes | widths 1 to 8 by construction |
| rounds per pass | ⌈n / threads⌉ | at most `SMALL_MAX` / 32 |
| inner loops | 256 digits; at most 8 SIMD-groups; at most 8 ballot bits | constants |
| read index | `src[i]`, i < n | n ≤ keys in the buffer |
| write index | digit start + rank | written only if below n, as the ranking scatter does |
| threadgroup memory | two count arrays (8 × 256 × 2 B each), digit starts and seen counts | about 11 KB, under the 16 KB rule |
| barriers | every barrier under uniform control flow (n and P are the same for every thread) | |

Look-back's kernels (sp2, if it wins) are unchanged and already under
these rules in `spinext-sort`.

### Measurement plan

**Conclusion: each step is an A/B of two binaries built by
`spinext/scripts/build-rev.sh`, the commit before the step's change
against the change, compared by `spinext-timing compare` at 16 runs a
side or more, judged on back-to-back rows (D-44) under the guards
(D-45). The harness blocks a step needs land in a commit of their own
before its change, so both binaries have them.**

Harness additions (in `spinext/crates/spinext-timing`, as design/009
allows "a later diagnosis may add a block"; covered by this approval):

- sp1: render blocks at 640 × 400 and at the S2 recordings' typing
  steps 1, 15 and 29 (as item 1 times them), for Glyph, Line and
  Paragraph, plain and rounded, T16, sampled and without markers,
  each checked equal to `cpu` before timing, as every harness block
  is. Today's units time only whole-surface Glyph frames in the stage
  set and whole-frame Glyph, Line and Paragraph (`workloads/mod.rs`).
- sp2: a `sort` unit (`workloads/sort.rs`): each scene's placed keys
  at the frame's `tile_lo`, sorted alone in a command buffer by each
  path (chosen, look-back 2048, one-group scan), GPU time, b2b, 31
  samples. This is F2. One more block sorts 2^21 keys (2,048 blocks,
  the renderer's maximum) on the one-group scan and the chosen path.
- sp3: the sweep, in the same unit: n in {20, 50, 100, 250, 500, 1000,
  2000, 4000, 8192, 16384}, P in {1, 2, 3, 4}, the small path against
  sp2's path, keys in place order drawn from the Glyph frames at the
  needed tile bits and keys uniform in the same bits; and a flush block
  of one fill (a typed glyph).

Rows and verdicts (16 runs a side, about 20 minutes per comparison
[M, PROGRESS.md 2026-12-17 17:16: 18 minutes for the default blocks];
tables committed under `spinext/reports/data/<step>/` with their
checksums; findings in `spinext/reports/sort-passes.md`):

| Step | Rows expected to move (faster) | Rows expected not to move | Keep | Revert |
|---|---|---|---|---|
| sp1 | `sort`, `span`, `gpu_cb`, `gpu_cb_plain` of the render blocks (whole, 640 × 400, typing); `b2b-full/*` frame rows; `sort` of the composite blocks | `place`, `segment`, `composite` rows; every `flush/*` row (piece sorts untouched) | `sort` established faster on Glyph whole and on 640 × 400, and no judged row established slower | any judged row the step reaches established slower |
| sp2 | every `sort` row, `flush/*` `sort` rows included (shared sorter); in the `sort` unit, the winner's rows | `place`, `segment`, `composite`; rasterize `count`, `emit`, `reduce` | the chosen winner's `sort` rows established faster on whole and 640 × 400 blocks, flush `sort` rows not slower | otherwise; the renderer keeps the chosen path |
| sp3 | `sort` of typing blocks, small composite blocks and the one-fill flush | every whole-surface and 640 × 400 row (above the threshold: this checks the selection) | typing `sort` rows established faster, no judged row slower | any judged row slower |

A step with nothing established either way goes to the owner with its
table (Q6). Typing and small-damage rows switch between two levels
about 2.2 times apart [M, PROGRESS.md 2026-12-17 15:42]; such blocks
get the verdict `drift` and are not judged, and the remedy is more
runs, not a smaller threshold.

Setting the threshold (sp3): for each P, the largest swept n at which
the small path's median is not established slower than sp2's path,
below the first n at which sp2's path is established faster, capped at
`SMALL_MAX`. Four constants, written in the renderer with the sweep's
table cited.

### Crates and documents touched

- `spinext-metal`: `model/place.rs`, `model/packed.rs`, `renderer.rs`
  (sp1); `SORT_PATH` and block size (sp2); the threshold option (sp3).
- `spinext-sort`: the one-group scan path and `sort_scan_one` (sp2);
  `sort_small`, `small.metal`, the threshold option (sp3);
  its README.
- `spinext-timing`: the blocks and unit above.
- Design text amended, as part of this approval: design/006 Stage 3
  ("Items are in a fixed order (clipped groups by index, then
  instances by index)" becomes the order above), "Stage 2" (the frame
  sorts on `tile_lo`), choice 5 (the path), and, if look-back wins,
  "Protecting the machine"; design/007 "Keys packed into the bits a
  frame uses" (passes are the tile bits'); design/004's paths list.
- `spinext-core`: none (`FrameKey::tile_lo` exists).

## Steps

Each step is a test agent's tests first (design/003; committed
ignored), then a builder, checked and committed by the main session.
The builder may add unit tests of its own with a mutation each (D-19).
"GPU" means the step runs Metal work under the GPU lock.

| Step | Builds | Must pass | Measured | Needs |
|---|---|---|---|---|
| sp1-h | sp1's harness blocks | each new block equal to `cpu`; harness tests | nothing | GPU |
| sp1 | shared item order; frame sort at `tile_lo`; `run_sort_frame`; `KeyPass::sort_passes` as run; the test edits named below | the Testing plan's sp1 checks; full `spinext-metal` suite with and without the GPU | A/B sp1-h against sp1 | GPU |
| sp2-h | the `sort` unit | harness tests | F2: three paths on packed keys at `tile_lo` | GPU |
| sp2 | the one-group scan path (new kernel, wip commit first); the renderer takes the F2 winner | the sort crate's suite on the new path; full `spinext-sort` and `spinext-metal` GPU suites | F2 with the new path; A/B sp2-h against sp2 | GPU |
| sp3-h | the sweep and the one-fill flush block | harness tests | the sweep on sp2's binary: the thresholds | GPU |
| sp3 | `sort_small` (wip commit first); the threshold option; the renderer's thresholds | the Testing plan's sp3 checks; full `spinext-sort` and `spinext-metal` GPU suites | A/B sp3-h against sp3 | GPU |

## Portability notes

The sort is prototype-only (design/004). Sorting only the tile fields
because place's input order supplies the depth is a property of the
key and item order, not of Metal: Spinel's composition sort could take
it the same way. Nothing here touches the renderer boundary or Forma.

## Testing plan

**Conclusion: the invariant every step must keep is byte equality of
the sorted buffer with `sort_reference` at the key's full `lo` on the
same input, on the whole corpus including clipped frames; tests by a
different agent from the builder; GPU suites chosen by reach (D-38).**

sp1, on the model (no GPU), over the corpus, generated sequences,
multi-app plain and rounded, and the per-stage scenes, at T4, T8 and
T16, whole damage and banded passes (the study probe's coverage):

- `sort_frame(placed.keys, key)` equals `sort_packed(placed.keys,
  key)` (full `lo`) byte for byte on every pass.
- Against today's order (clip items first, kept in the test): sorted
  fields, record contents in sorted order, counts and pixels equal;
  record indices allowed to differ, and only on passes with clip items.
- Nested clipped groups that start at the same instance (an existing
  per-stage scene, `model_stages.rs` "tied clip keys") keep outermost
  first.
- On the GPU: `run_sort_frame` equals `sort_reference(keys, key.lo())`
  on the same corpus's placed keys; the key log's `sort_passes` is
  ⌈tile bits / 8⌉; every existing pixel check unchanged.
- Mutations, each shown failing: clip items left first (fails on
  clipped passes); tied clip items in reverse group order; the sort at
  `tile_lo + column_bits` (rows only); the renderer still at `key.lo()`
  (fails the pass count); the input reversed (shows the check can
  fail).

sp2 and sp3, in `spinext-sort`: the existing suite (sizes 0, 1, 2 and
around block boundaries, `lo` 0, 1, 7, 8, 28, 29, 56, 63, distributions,
stability, guard keys past the count, reuse, indirect counts above the
maximum) run on each new path; for the small path also sizes 31, 32,
33, 255, 256, 257 and the threshold minus one, at and plus one, with
the selection observed (which path ran is logged); mutations: the scan
inclusive instead of exclusive, its block loop one short, the small
kernel's result parity flipped, the threshold compared with `<`, a
rank taken from the wrong lane (stability). In `spinext-metal`: frame
and batch pixels through the full GPU suite; the existing constant
dispatch test (`gpu_batch.rs` `dispatches_do_not_follow_the_fill_count`)
excludes the sort's own dispatches and is unchanged; the steady
frame's four compute passes (`gpu_frame_cost.rs`) hold because every
path stays one encoder.

Suites by reach (D-38): sp1, the `spinext-metal` no-GPU and GPU suites
(the renderer and model only); sp2 and sp3, the `spinext-sort` GPU
suite (about 37 minutes in debug under validation, D-21) and the
`spinext-metal` suites; `spinext-timing`'s tests for each harness
commit. No step reaches `spinext-cpu`; `scripts/presubmit.sh`'s format
and lint run on every commit.

## Alternatives considered

- **Keep key bytes identical under the new item order** by numbering
  records in the old order while writing keys in the new: a second
  scan in place, more dispatches, to preserve numbers nothing reads.
- **Technique 1 only on frames without clip groups**: no item order
  change and no item-order test edit, but every rounded scene keeps 3
  or 4 passes (Q1).
- **Change the order only in the packed path**: leaves design/006's
  model on the old order, so `model_packed.rs`'s item, record and
  sorted-order equalities break on every clipped frame, a larger edit
  than one shared order (Q1).
- **Keys in threadgroup memory for the small sort**: faster per pass,
  but under the 16 KB rule at most about 2,000 keys, and two kernels
  for one job.
- **A merge-based block sort** (MLX's): stable and one dispatch, but new
  code with nothing shared with the existing ranking, and no Apple
  figures either.
- **Look-back only, no one-group scan**: fewer dispatches, but it is
  the path that reads other threadgroups' writes; measuring both costs
  one kernel.
- **Count and scan fused**: needs one threadgroup to know the others
  finished, a dependence between threadgroups.

## Questions for the owner

Decided (D-49): Q1 (a). For sp2, if it is approved later, the
direction is Q2 (c) with Q3 (b): the one-group scan only, and
design/006's rule against reading another threadgroup's writes
stays. The options not taken on Q1, Q2 and Q3 remain available to
try. Q6 for sp1 is (a) (D-50): sp1 is kept unless a judged row is
established slower. Q4, Q5 and Q6 for sp2 and sp3 are open.

| # | Question | Options | Pick |
|---|---|---|---|
| Q1 | The clip item order | (a) one order for both models (edits one assertion of `model_stages.rs`); (b) the packed path only (edits `model_packed.rs`'s equalities); (c) technique 1 only on frames without clip groups | (a) |
| Q2 | sp2's path | (a) build the one-group scan, time it with look-back on packed keys, take the faster, the scan on a tie; (b) look-back only; (c) the scan only | (a) |
| Q3 | Look-back in the renderer, if it wins | (a) allowed, design/006's no-look-back rule amended, fallback counters reported in the step's report; (b) not allowed | (a) |
| Q4 | Builders reading published sort source (D-36 left it to this design) | (a) still no implementation read; the study's prose and our own code suffice for these steps; (b) the sources on D-43's list | (a) |
| Q5 | Thresholds | (a) one per pass count from the sweep; (b) one for all | (a) |
| Q6 | A step whose A/B establishes nothing either way | (a) kept if no judged row is slower, since its output is byte-identical and it removes work (sp1 also sets sp3's pass counts); (b) reverted | (a) |

## What approval covers

The approval of 2026-12-17 (D-49) covers sp1 with its harness and
test sub-steps (sp1-h, sp1), the edits to existing tests listed
below that sp1 needs (`gpu_packed.rs`, `gpu_render.rs`,
`model_stages.rs`), and nothing of sp2 or sp3. Approving the whole
document would authorize sp1, sp2 and sp3 with their harness
and test sub-steps as the Steps table lists, the design-text
amendments under "Crates and documents touched", and these edits to
existing tests, made by the test agent of the step and listed in its
report (design/003, "Tests come first and are protected"):

- `spinext-metal/tests/gpu_packed.rs`: the module doc's pass counts
  ("sorts ⌈sorted bits / 8⌉ passes"; "4 over the whole surface, 3 over
  the timing programs' 640 × 400"), `check_log`'s assertion
  `p.sort_passes == p.sorted_bits.div_ceil(8)`, and the
  `packed/glyph_passes` case's comparison with
  `key.sorted_bits().div_ceil(8)`: all become ⌈tile bits / 8⌉ (2 and
  2).
- `spinext-metal/tests/gpu_render.rs`: the model plan's `KeyPass`
  (`sort_passes: key.sorted_bits().div_ceil(8)`), compared with the
  renderer's key log.
- `spinext-metal/tests/model_stages.rs` (Q1 (a)): the module doc's
  "clipped groups with instances in group order, then every instance"
  and the "place items and their order" assertion.

It does not cover, and no step needs: any change to `SPEC.md` (it
defines no item order or record index; R13 is unchanged),
`COUNTERS.md` (`sorted_all` and `sorted_damage` count keys, not passes),
the conformance checks or goldens (pixels unchanged),
`spinext-cpu/tests/counters.rs`, or any corpus exception. A step that
finds it needs one of these stops and asks. Also not covered: the
32-bit key, techniques 4 to 6, reading published source (Q4 (b)), and
pushing.

## Open questions introduced

None for `plan/open-questions.md`. design/006 choice 5 is answered by
sp2's result.

## Not known

- **How much of the frame sort is per dispatch.** Typing frames sort in
  131 to 321 µs at 13 to 19 dispatches [M, item 1], above the 65 to 95
  µs that about 5 µs per dispatch gives [I]; the rest (marker
  serialization, the GPU's two-level state, per-encoder cost) is not
  separated. Every saving above is uncertain by that remainder.
- **The study's per-dispatch figure against its own data.** The study
  uses about 5 µs per dependent dispatch; the measured net saving of
  moving from the chosen path to look-back is about 1 to 3 µs per
  removed dispatch above 1,000 keys and 4 to 12 below [I, from item
  4]. The study quotes the measured ratios; its ranking leans on the
  larger figure.
- **The study's clipped-pass count.** It reports the reordered items
  checked on "all 3,220 passes with clip groups", but its own table's
  clip-group passes sum to 3,497 (633 whole, 2,864 banded). Either 277
  passes were not checked under the reorder or a figure is wrong; sp1's
  tests check every clipped pass again.
- **Sorted bits at T8.** The study gives 24 to 26 sorted bits on Glyph;
  that holds at T16. At T8 Glyph has 27 or 28 [I, from
  `FrameKey::for_frame` at 100 × 160 tiles]: still 4 passes, so no
  conclusion changes.
- **Look-back and the one-group scan on packed keys** (F2): unmeasured
  until sp2-h.
- **A one-threadgroup sort on an Apple GPU**: no measurement anywhere;
  nor whether `threadgroup_barrier` with `mem_device` is enough between
  passes in practice (believed from Metal's semantics; the suite tests
  it).
- **Typing boxes' tile bits**: no file read records them; the table
  gives the formula.
- **Whether keys in place order sort slower than random keys** (audit
  §5: one input at 271 and 698 µs in two runs), which affects the
  proportional half of every estimate.
- **The one-group scan at the renderer's maximum** (2,048 blocks): not
  timed; sp2-h includes one block at that size.
