# Findings: why Spinext's GPU time grows with the surface, and what would stop it

Status: Findings (2026-12-21)
Charter: [spinext-gpu-scaling.md](spinext-gpu-scaling.md) (D-92) · Probe, tables
and notes: [spinext-gpu-scaling-probe/](spinext-gpu-scaling-probe/README.md) ·
Feeds: the design that follows

## Summary

Spinext's GPU time follows the number of **pieces**: one per pixel row or
column a segment crosses, plus one per segment. On Paris 70% to 77% of a zoom
frame's GPU time is the rasterize flush, at 2.5 to 2.6 ns a piece at either
size (2.9 and 5.9 million pieces). Each piece is written, moved 5 or 6 times
by a radix sort and merged into an entry: about 290 bytes moved a piece at 0.3
of the machine's copy bound, so faster kernels gain a constant, not a slope.
The compute Vello cuts lines per 16 × 16 tile (an estimated 1.2 and 1.5
million parts for the same scenes) and does its per-pixel work once, in
registers. Its GPU share is not flat either: about 7.5 and 9.0 ms on a busy
GPU, against Spinext's 10.2 and 21.9 ms. Nothing measured stops the growth
outright. Ranked:

1. **Settle the unexplained item.** Paris's real flush runs 1.2 to 2 times its
   staged sum; the data favours the GPU's performance state after 20 to 50 ms
   of CPU work, and three probe blocks decide it (section 6).
2. **No behaviour change:** take the two atomics per entry out of
   `batch_compact`: up to 0.9 and 3.0 ms of Paris's 7.3 and 15.4 ms.
3. **Design, small:** run the flush while the CPU prepares (OQ-43): 6 to 23 ms
   off `frame_wall`; the slope stays.
4. **Design, large:** keep cell runs per tile and make the pieces in the
   composite's threadgroup (no piece sort, no entries). Exact by construction;
   gain 0.3 to 2.7 and 1.2 to 7.2 ms, decided by one unmeasured cost.

The owner's idea (a coarser sort grid) gains nothing in the frame's key sort
and at most 1.3 and 3.2 ms on pieces as they are; item 4 is its better form.

## Conventions

[M] measured (table, row); [R] read (file:line); [I] inferred (basis given).
"Staged" is the block `flush-scenes/<unit>/zoom; each stage its own command
buffer`, "real" the block `...; the real flush in its own command buffer`, in
`spinext-gpu-scaling-probe/data/flush-scenes{,-2}/{a,b}/summary.tsv` (FS, FS2);
counts are `<block>::<item>` columns of `runs.tsv` beside them. Each summary is
one run's median of 31 frames; the four staged runs agree within 4%; FS/a is
quoted. VS and VS2048 are `spinext/reports/data/vello-scenes{,-2048}/a/summary.tsv`.
`VELLO/` is the compute Vello at `9f56470`, `VELLO/s/` its `vello_shaders/shader/`.
Kernel files are in `spinext/crates/spinext-metal/src/`. Pairs of figures are
1280 × 800 then 2048 × 2048. Machine: M1 Max ([sort.md](../spinext/reports/sort.md)).

## 1. By kernel (question 1)

The `place` row holds the whole rasterize flush as well as the six place
dispatches: the flush is encoded into the frame's command buffer ahead of
marker 0 [R, `renderer.rs:2607-2612`]. A `move` frame, which makes no raster,
has `place` 0.71 and 1.84 ms against a `zoom` frame's 10.29 and 24.23 ms [M, VS
and VS2048, `bench/paris-*` sampled].

Staged flush, first preparation, GPU µs [M, FS/a staged rows; the reduce's
parts come from a second pass and sum to within 5% of `reduce`]:

| stage | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 | Paris growth |
|---|---|---|---|---|---|
| `count` (walks every piece) | 40 | 72 | 610 | 1,174 | × 1.92 |
| `scan` of cell runs | 19 | 21 | 85 | 117 | × 1.38 |
| `emit` | 135 | 276 | 2,047 | 3,850 | × 1.88 |
| piece `sort` | 309 | 483 | 2,352 | 4,598 | × 1.95 |
| `reduce` | 362 | 727 | 2,177 | 5,611 | × 2.58 |
| of it: heads, two scans, run starts and sums, tail | 111 | 146 | 696 | 1,408 | × 2.02 |
| of it: `batch_compact` | 215 | 613 | 1,206 | 3,673 | × 3.05 |
| of it: `batch_prefix` | 47 | 93 | 311 | 783 | × 2.51 |
| `sum` | 871 | 1,582 | 7,302 | 15,380 | × 2.11 |

The frame's own passes, from `move` frames [M, VS, VS2048, `bench/*/move`]:
place 150 / 389 / 712 / 1,839; key sort 142 / 158 / 185 / 223; segment 43 / 43
/ 121 / 136; composite 321 / 1,311 / 2,025 / 4,500; the unsampled command
buffer 543 / 1,638 / 2,886 / 6,527 µs. So at full GPU speed a Paris zoom frame
is about 7.3 + 2.9 = 10.2 and 15.4 + 6.5 = 21.9 ms, the flush 72% and 70% of
it; in the `bench` rows it is 13.1 and 28.7 ms, the flush 72% and 77% [I; the
difference is section 6]. On Tiger the flush is 62% and 49%, and composite
grows with the area (× 4.1).

No stage dominates: on Paris count and emit are 36% and 33%, the sort 32% and
30%, the reduce 30% and 36%. Chains 1 / 1 / 2 / 3; radix passes 4 / 4 / 5,5 /
5,5,6 [M, `chains`, `chain_passes`]. The first preparation's piece bound is
within 0.07% of the true count [M, `pieces_bound`, `pieces_true`].

A second-preparation zoom frame's stages were not timed. Its command buffer is
11.8 and 24.1 ms [M, VS, VS2048, `bench-second/paris-*/zoom`], so about 8.9
and 17.6 ms of flush, for 3.05 and 6.05 million pieces under bounds of 5.90
and 9.27 million, in 3 and 5 chains where the true counts need 2 and 3 [M,
`spinext/reports/data/g0-counts/counts.tsv`, `paris-*` `zoom-A`].

## 2. By count (question 2)

| Paris / Tiger | 1280 × 800 | 2048 × 2048 | ratio |
|---|---|---|---|
| segments | 1,096,346 / 46,670 | 1,224,006 / 73,164 | 1.12 / 1.57 |
| cell runs | 1,095,083 / 47,063 | 1,357,020 / 80,703 | 1.24 / 1.71 |
| pieces | 2,908,347 / 180,457 | 5,869,616 / 420,543 | 2.02 / 2.33 |
| grid-line crossings (pieces less segments) [I] | 1.81 M / 134 k | 4.65 M / 347 k | 2.56 / 2.60 |
| entries (edge pixels) | 1,734,159 / 115,499 | 4,514,799 / 309,028 | 2.60 / 2.68 |
| row words | 513,049 / 17,469 | 1,119,274 / 44,171 | 2.18 / 2.53 |
| candidates (item, tile) | 185,739 / 23,748 | 640,656 / 142,943 | 3.45 / 6.02 |
| per-tile line parts, estimated [I] | 1.21 M / 55 k | 1.51 M / 95 k | 1.25 / 1.72 |
| pieces per part | 2.4 / 3.3 | 3.9 / 4.4 | |

[M, FS/a staged items; `candidates` from the real block.] Keys, and the keys
left after the opaque skip, are in no table.

- A segment's pieces are its row and column crossings plus one [R, `SPEC.md`
  R24, R25, lines 359-382]. Crossings are edge length in pixels and follow the
  scale (2048 / 800 = 2.56). Paris's segments are 1.7 and 3.8 pixels long, so
  38% of its pieces at 1280 × 800 are the "plus one" and pieces grow × 2.02.
- Entries follow crossings. Candidates follow each fill's box in tiles: area
  for Tiger's large fills, less for Paris's small ones (3.7 and 12.7 tiles).
- **Per-tile parts.** The compute Vello counts, per line, its tile-column span
  less one plus its tile-row span [R, `VELLO/s/path_count.wgsl:63-66`]: one
  plus the tile lines crossed. Every sixteenth pixel line is a tile line, so
  for Spinext's segments the parts are segments + crossings / 16. Error:
  crossings are low by the horizontal segments (no piece, R23), at most +6% on
  the estimate. It is for Spinext's segments (1/16 pixel, `SPEC.md:168`); the
  compute Vello flattens to 0.25 pixel (`flatten.wgsl:376`) and has fewer
  lines for curves. Its own counts were not read; its `lines`, `seg_counts`
  and `segments` buffers hold 2^21 each [R, `VELLO/vello_encoding/src/config.rs:403-405`].

**The cost model** (Paris, staged). Bytes are from each kernel's buffer
arguments [R, `rasterize.metal:414-425, 724-845`]; the sort's are design/004's
24 a key a pass. The copy bound is 385 GB/s of bytes moved, 0.0026 ns a byte
[M, `sort.md` Table 1, 2^24 keys, `copy`].

| stage | element | bytes an element | ns an element | at the bound | measured / bound |
|---|---|---|---|---|---|
| count | cell run | 28 | 0.56, 0.87 (0.21, 0.20 a piece) | 0.07 | 8, 12 |
| emit | piece | about 29, 21 | 0.70, 0.66 | 0.08, 0.05 | 9, 12 |
| piece sort | piece | 120, 127 | 0.81, 0.78 (0.16, 0.15 a pass) | 0.31, 0.33 | 2.6, 2.4 |
| reduce less the two below | piece | about 65 to 70 | 0.24, 0.24 | 0.17, 0.18 | 1.4, 1.3 |
| `batch_compact` | entry | 76, two atomics | 0.70, 0.81 (Tiger 1.86, 1.98) | 0.20 | 3.5, 4.1 (Tiger 9.4, 10) |
| `batch_prefix` | entry | 16 to 32 | 0.18, 0.17 | 0.04 to 0.08 | 2 to 4 |
| whole flush | piece | about 285, 300 | 2.51, 2.62 (Tiger 4.83, 3.76) | 0.74, 0.78 | 3.4, 3.3 |

- Every stage follows pieces (compact and prefix follow entries). Emit is
  0.66 to 0.75 ns a piece in all four units.
- Count and emit are bound by arithmetic: `walk()` makes a 32-bit division per
  cut and a 64-bit one per cell run [R, `rasterize.metal:111-116, 256-264,
  353-396`], and count repeats the walk only to count.
- The sort moves bytes at 0.39 and 0.42 of the copy bound; only fewer passes
  or fewer keys help it. Tiger's higher cost a piece is fixed cost (45
  dispatches at about 5 µs [I, [gpu-sort-study-findings.md](gpu-sort-study-findings.md)
  Summary]) and `batch_compact`.
- `batch_compact` is the outlier: 7 to 11 times the run kernels' cost per
  thread for comparable traffic, and 2.4 to 2.7 times more an entry on Tiger
  than on Paris. What differs is entries a fill (635 and 1,698 against 34 and
  89): each entry does an atomic minimum and maximum on its fill's two scratch
  words [R, `rasterize.metal:804-805`], so on Tiger whole threadgroups contend
  for one pair of words [I].
- The frame's passes: composite is 7 to 14 ns a candidate in all four units
  and place 2.7 to 6.3 ns [I, section 1 over `candidates`]; both follow
  candidates more closely than tiles. The key sort and segment do not grow.

## 3. Retention (question 3)

A zoom changes L, part of the raster key [R, `spinext/crates/spinext-timing/src/demo/frame.rs:262-268`],
so every raster is made again: `fills_placed_B` 50,620 of 50,620 [M,
`spinext/reports/data/g7-bench-second/a/runs.tsv`]. Kept flattened paths
(designs 012, 017, 018) remove CPU flattening and nothing on the GPU: the
retained frame repeats transform, emit, sort and reduce for every stored
segment, then the frame's passes. Only a whole-pixel move reuses rasters (GPU
2.9 and 6.5 ms). The retained zoom's flush is cheaper in the frame than the
full redraw's (about 8.9 and 17.6 against 9.6 and 22.4 ms) with 3% to 5% more
pieces in more chains; that fits section 6 (21 ms of CPU before it, not 50).

## 4. The compute Vello (question 4)

[R, note `vello-pipeline.md` section 1, with the lines below checked.]

| Spinext | compute Vello | follows |
|---|---|---|
| CPU flatten or `flat_transform` | `flatten`: a thread a path segment, transform applied there, slot from `atomicAdd(&bump.lines, 1)`, lines in no fixed order (`flatten.wgsl:782-785`) | path segments; lines a curve about √scale |
| count, scan, emit (per pixel) | `path_count`: per line, tiles touched; rank in each tile by `atomicAdd` (`path_count.wgsl:63-66, 173, 189`); `path_tiling` writes a 20-byte tile-local segment (`shared/segment.wgsl:5-10`) | parts |
| piece sort | none | |
| reduce (entries, running cover) | `backdrop` (winding along each tile row); the rest deferred | path tile boxes |
| place, key sort, segment | `binning` (256 × 256 px bins, bitmap), `tile_alloc`, `coarse`: a workgroup a bin writes each tile's command list | objects × bins; (path, tile) pairs; 20 and 64 workgroups |
| composite | `fine`: 4 pixels a thread; each FILL loops over its segments in the tile, a float reciprocal a segment and a division a pixel (`fine.wgsl:1013-1036`) | area × overdraw × segments a (fill, tile) |

- The surface enters through the tile count (`tile_alloc`, `fine`), the bin
  count (`coarse`) and the scene's device-space size. Per-pixel work happens
  once, in `fine`; no per-pixel record is stored, sorted or merged.
- `coarse` gives a tile only the objects with segments in it or covering it
  [R, `VELLO/s/coarse.wgsl:335-346`], so `fine` discards nothing: the bins are
  an intermediate, not a coarser render grid.
- Output goes through atomic bump counters into fixed 2^21-entry buffers, with
  no report or rerun on overflow on the harness's path [R, note section 2].
  Slots depend on scheduling, so its buffers do not repeat run to run [I].
- **Cost.** No GPU timer. `frame_wall` less the measuring thread's CPU time
  [R, `spinext/crates/spinext-timing/src/workloads/baselines.rs:972-984`] is
  10.2 and 10.2 ms for `vello-full`, and 7.5 and 9.0 ms for
  `vello-retransform`, the same GPU work after 2.9 ms of CPU instead of 18.9
  [M, VS, VS2048, `baselines/paris-*`]. The calibration probe after the
  `vello-full` blocks reads 425 and 343 µs where a busy GPU reads 255, and 255
  after `retransform` [M, `probe_after_gpu_us`]. So "the compute Vello does
  not grow" is partly section 6's effect: at full speed its GPU share is about
  7.5 and 9.0 ms (× 1.2), near the parts estimate's × 1.25 [I]. Flatten's own
  cost: not measured.

## 5. Spinel and subgroups (question 5)

From this repository's notes only (Spinel's source was not read):

- Spinel rasterizes on the GPU into 32-bit segments that each lie in one
  pixel, **stored under tile keys**; its render adds each into a per-tile area
  buffer of (tile width + 1) × tile height words with atomic adds, then takes
  a prefix across columns [`spinel-like-renderer.md:35-57`,
  `spinel-styling.md:147-153, 384-387`]. So Spinel sorts tile keys and merges
  per pixel at render; Spinext does both when the raster is built. R30 allows
  either.
- Scaling: composition keys follow covered tile area × depth; a rasterize
  flush is one 5-pass radix sort of up to 2^20 keys
  (`spinel-like-renderer.md:82-83`, `gpu-2d-state-of-the-art.md:92`). How its
  rasterization time follows input or output size: not found. Numbers: none
  published (`gpu-2d-state-of-the-art.md:103`).
- Subgroup operations: in its radix sort (`radix-sort-fuchsia.md:299-320`) and
  its render (a subgroup a tile, a maximum over the subgroup for the opacity
  test; `spinel-styling.md:110-113, 170-172`). In rasterize: not found.
- Metal: `simd_ballot`, `simd_broadcast`, `simd_prefix_exclusive_sum`,
  `simd_sum` and `simd_is_first` are in use here [R,
  `spinext/crates/spinext-sort/src/sort.metal:144-146, 424-427, 475-476`;
  `composite.metal:108-109`]. Spinext's scans use none [R, `scan.metal:36-42`].
  Published cost on Apple GPUs: one third party's cycle table (note
  `spinel-subgroups-web.md` 2b, unverified); nothing from Apple was found.

## 6. The real flush against the staged sum

| Paris, ms | 1280 × 800 | 2048 × 2048 |
|---|---|---|
| staged sum [M, FS/a, FS2/a, FS2/b `sum`] | 7.30 to 7.33 | 15.38 to 15.45 |
| real flush, own command buffer [M, FS2/a, FS2/b `flush_gpu`] | 14.84, 14.61 | 19.12, 20.10 |
| `bench` zoom `place` less move `place` [M, VS, VS2048] | 9.58 | 22.39 |
| the frame after the real flush [M, FS2 `frame_gpu`]; the move frame | 3.95, 4.60; 2.89 | 7.15, 7.54; 6.53 |

The tables disagree and both are shown: the real block gives × 2.0 and × 1.24
to 1.31 of the staged sum, the `bench` rows × 1.31 and × 1.45. Tiger's real
flush equals its staged sum (872 and 1,592 against 871 and 1,582 µs). The
committed tables hold block medians only; the measuring session read 8.8 to
19.1 and 16.9 to 26.1 ms over the frames, and frames with a pool compaction
(every other one) 0 to 2 ms slower (`spinext/PROGRESS.md`, 2026-12-21 11:22).

**The data favours the GPU's performance state**, on four counts, none
conclusive:

1. The harness's calibration probe, the same work each time, reads in the
   probe's four runs one of five values: 255 to 262, 342, 423, 513 and 844 to
   848 µs (× 1, 1.34, 1.66, 2.0, 3.3) [M, `probe_before_gpu_us`,
   `probe_after_gpu_us`]: what a clock with discrete states gives [I].
2. After every staged block but one and both Tiger real blocks it reads 255;
   after Paris's real blocks 343 and 513 at 1280 × 800, 258 and 342 at
   2048 × 2048: slowest where the flush is inflated most.
3. Paris's GPU works 19% to 22% of a 99 to 121 ms frame, after 50 ms or more
   of CPU; Tiger's 36% to 43% of a 4 to 8 ms frame; the staged blocks keep it
   busy throughout [M, FS2 `frame_wall`, `flush_gpu`, `frame_gpu`].
4. The frame after the flush is inflated less (× 1.1 to 1.6) than the flush,
   as a clock that rises under load gives; the retained zoom and the compute
   Vello's two frames fit too (sections 3, 4).

Against the others: fresh pool memory could slow only the kernels that write
the pool (`batch_compact`, `batch_prefix`: 1.5 and 4.5 ms staged); to add the
observed 7.5 ms at 1280 × 800 they would have to run six times slower, and the
excess is larger where less is written; Tiger's pool also appends and compacts
every other frame, with no excess. The compaction's 0 to 2 ms is too small.

**Measurements that settle it**, for the probe tree, in this order:

- **S1, idle gap on the staged flush.** Blocks `flush-scenes/<unit>/zoom;
  staged; gap <G> ms; <sleep|spin>`, G in 0, 5, 20, 50, 100, both kinds, Paris
  at both sizes and Tiger at 2048 × 2048. Before each timed repetition the
  thread sleeps, or spins on `Instant`, for G ms; then `time_batch_stages` for
  every chain, without the split. Rows as now (`count` to `sum`). If `sum`
  rises with G toward the real figure, the first stages most, under both
  kinds, the cause is GPU idle time; under `spin` only, it is tied to CPU
  load; if it stays at 7.3 and 15.4, it is not the state (go to S3, S4).
- **S2, warm start on the real flush.** The real block with a fixed GPU load
  submitted and waited for just before `r.flush()` (the calibration kernel
  repeated to about 2 and about 8 ms): blocks `...; the real flush; warm <W>
  ms`, rows as now plus `warm_gpu`. `flush_gpu` falling to the staged sum
  confirms S1 inside a frame.
- **S3, the real flush by stage.** Counter samples at the flush's encoder
  boundaries (each chain's emit encoder, sort, reduce encoder; such samples
  agree with separate command buffers to 1%, `sort.md` "Per-pass GPU
  timestamps"): rows `real.emit`, `real.sort`, `real.reduce` summed over
  chains and `real.chain<n>` in order, beside the staged figures. One ratio
  across stages, falling from first chain to last: a rising clock. Inflation
  in `real.reduce` only: memory.
- **S4, pool memory, only if S1 and S2 are negative.** The split reduce
  without its pool-state reset, successive repetitions appending into an
  entries buffer of the real capacity (8,388,608 and 16,777,216 entries [M,
  FS2 `entry_capacity`]): rows `reduce.compact.fresh`, `reduce.prefix.fresh`.
- **In every real block:** rows `flush_gpu.min`, `flush_gpu.max`, and
  `flush_gpu` split by `compactions` 0 and 1, so the spread is committed.

If S1 and S2 confirm: the kernels' cost to design against is the staged one,
the `bench` GPU rows overstate it by 1.3 to 2 times on frames with long CPU
work, and the remedy is scheduling (D1), not kernels.

## 7. Options, ranked (question 6)

None adds a dispatch that grows with the number of items; chains per flush
stay ⌈pieces / 2^21⌉ or fall.

### 7.1 Options that change no behaviour (standing approval; timed before and after)

| | change | gain supported | cost, risk, not known |
|---|---|---|---|
| N1 | Fold each fill's column bounds per row in `batch_prefix` (a row's first and last entry), not by two atomics per entry in `batch_compact` | Up to 0.9 and 3.0 ms on Paris (12%, 19% of the flush), 0.17 and 0.55 ms on Tiger (20%, 35%), if compact then costs twice the run kernels a thread [I, section 2] | Two kernels, same bytes. Not known: the atomics' share. First a timing-only variant without the two lines (`reduce.compact.noatomic`) |
| N2 | Cuts by stepping in `walk()`: carry the remainder from cut to cut, no division | Unknown; count and emit are 2.7 and 5.0 ms and arithmetic-bound | One function, same integers; the equality suites judge it. First a timing-only variant with a shift for the division, as the bound |
| N3 | Fuse the reduce's small dispatches; `simd_prefix_exclusive_sum` inside the scans' blocks | At most 0.2 and 0.5 ms (3%) for the first; the three scans are 0.33 and 0.62 ms (4.6%, 4.0%), at most half of it for the second | Low value; no published cost of the SIMD-group functions found |

### 7.2 Options that need a design

**D1. Commit rasterize chains while the CPU prepares (OQ-43).** Changes
design/007's rule 1 (one command buffer a frame) and design/014's staging
sets; no kernel, no `SPEC.md` rule, no bytes. Gain: `frame_wall` falls by the
part of the flush that overlaps CPU work, about two thirds to all of it with 2
to 5 chains: Paris full redraw 63.3 to about 54 to 57 ms and 82.6 to about 60
to 68; retained zoom 33.4 to about 25 to 28 and 45.9 to about 28 to 34 [I, VS,
VS2048 `frame_wall`; flush 9.6 and 22.4, retained 8.9 and 17.6 ms]. If S1
confirms, the flush also runs warm. Risk: ordering against the frame's passes
and against pool growth and compaction. GPU work and its slope stay. OQ-43's
open measurement (the flush's share of GPU time) is section 1's 70% to 77%.

**D2. Cell runs per tile; pieces made at composite** ("coarser pieces").
- Changes: the raster keeps, per (fill, tile), the cell runs that touch the
  tile and one integer for cover carried in from the left. Cell runs (8 bytes)
  and segments (16 bytes) are emit's input today. The composite's threadgroup,
  for each key of its tile, walks those runs with today's `walk()`, adds each
  piece into a 17 × 16 array of (cover, area) cells in threadgroup memory,
  takes a running sum along each row, and each pixel reads its cell. The piece
  sort, the per-pixel reduce and the entries go.
- Gain [I]: removed are the piece sort, the reduce and count's walk, 5.1 and
  11.4 ms; emit's 2.0 and 3.9 ms moves to composite. Added: a closed-form tile
  count per run and a write (taken at 0.3 to 0.7 ns each, half of today's
  count a run and emit a piece), a 4-pass sort and a tile-level reduce over
  1.2 and 1.5 million (run, tile) pairs at today's rates (0.15 ns a key a
  pass, 0.24 ns a key): 1.9 to 2.9 and 2.3 to 3.8 ms; and the accumulate per
  edge key and tile in composite, unmeasured: at 3 to 10 ns for at most 186 k
  and 641 k of them, 0.6 to 1.9 and 1.9 to 6.4 ms. Net 0.3 to 2.7 of 7.3 ms
  and 1.2 to 7.2 of 15.4. Paris needs one chain, not 2 to 5. Pieces hidden by
  the opaque skip or outside the damage are never made.
- Costs: 7.4. Risk: high; the largest rewrite here, and whole-pixel move
  frames lose unless the summed form is kept for rasters that survive.
- Not known: the accumulate's cost; runs per (fill, tile), mean and worst;
  keys per tile after the skip.

**D3. A persistent key index (design/012 topic 3).** Saves place and key sort
where keys do not change: 0.9 and 2.1 of a move frame's 2.9 and 6.5 ms;
nothing on a zoom. Unchanged by this study.

**Weighed and not recommended:**

- *A larger tile (OQ-41).* The flush does not depend on the tile size. T = 32
  needs R42 to R45 amended and touches only the frame's passes; the trend from
  8 to 16 is mixed (Paris move 15% slower at 1280 × 800, 43% faster at
  2048 × 2048; [tile-sizes.md](../spinext/reports/tile-sizes.md)).
- *Fewer radix passes.* Keys are the chain's fill, row and column bits (36 to
  41 on Paris). Keying on the row-word index, or chaining small fills apart
  from large, saves at most one pass of 5 or 6: 0.5 and 0.9 ms (6%).
- *Flattening on the GPU (design/012 topic 2 (B)).* GPU work that follows path
  segments, not the surface; its bits would have to match R19's through square
  roots (`design/012-spinext-retention.md:469-472`), so a fast-mode variant
  (D-55). It is about CPU time.
- *Skipping work for kept content.* A zoom keeps nothing reusable (section 3).
- *A looser R19 tolerance.* Up to 19% and 10% fewer pieces on Paris (half the
  "plus one" pieces, if curves' segments halve at four times the tolerance)
  [I], at the price of every backend's bytes and every golden.

### 7.3 The owner's idea: sort coarser than the grid rendered

- **In the frame's key sort.** It is 0.18 to 0.23 ms on tile row and column
  only [R, `renderer.rs:288-298`]: 13 and 14 bits for these surfaces, two
  8-bit passes. Cells of 64 × 64 px leave 9 and 10: still two passes [I]. No
  gain, and composite would walk a cell's keys in each of its 16 tiles.
- **Pieces sorted per tile, unmerged (Spinel's shape, section 5).** Sorting on
  (fill, tile) drops 8 key bits, one pass of 5 or 6, and `batch_compact` and
  `batch_prefix`: 2.0 and 5.3 ms. It keeps count, emit and a sort of every
  piece, and adds D2's per-key accumulate (0.6 to 1.9 and 1.9 to 6.4 ms) and
  per-tile records for the carry (0.1 to 0.5 and 0.2 to 1.0 ms). Net between a
  loss of 0.4 and a gain of 1.3 ms, and between a loss of 2.1 and a gain of
  3.2 ms [I], slope unchanged. A radix sort costs keys × passes; coarser cells
  remove bits, and bits remove a pass only across a multiple of 8.
- **Parts sorted per tile, pieces deferred.** This is D2: the sort falls from
  2.9 and 5.9 million keys of 36 to 41 bits to 1.2 and 1.5 million of about
  30. The idea pays where it cuts the number of things sorted, not of cells.
- The premise that the compute Vello discards per tile does not hold (section
  4): it bins coarsely, then makes exact per-tile lists before `fine`.

### 7.4 Byte equality for a per-tile cut

- **Can composite produce exactly the reduce's sums? Yes.** R29's value is a
  sum of integers, independent of order (P1, `SPEC.md:428-432`); R30
  (`SPEC.md:419-424`) names segment records and unmerged pieces as equal
  forms. In D2 the pieces come from the same `walk()` [`rasterize.metal:315-404`].
- **Arithmetic.** Per piece as in emit today, then one add and a running sum
  of at most 16 cells a row; no division per pixel. Two runs can add into one
  cell, so the adds are atomic in threadgroup memory, as Spinel's are. A
  closed form per pixel, as in `fine`, is also exact: a segment's piece in
  pixel (i, j) is bounded by at most two R24 cuts (a division each), and the
  cover at or left of i telescopes to a difference of two of y0, y1, 32j,
  32j + 32 and the column cut at 32(i + 1), since pieces share cut points
  (R25). But every pixel then visits every part of its key, 256 visits where
  the walk takes 2.4 to 4.4 steps: the wrong form for short segments.
- **The carry at a tile's left edge** (R31 sums over all i' ≤ i). Today the
  record holds it per row. For closed contours (P3, `SPEC.md:449-461`) the
  covers left of the edge telescope, for row j, to the sum over the fill's
  crossings of the edge's line of ±clamp(y_c − 32j, 0, 32), y_c being the R24
  column cut. That is 32 × one integer per (fill, tile), the signed count of
  crossings past the tile's last row, plus a term for each segment that
  crosses the edge inside the tile's rows, whose cut the walk already makes:
  hence the 17th column. The integer comes from a prefix along each tile row
  at raster time, as the compute Vello's backdrop does
  (`path_count.wgsl:168-188`). The proof obligations are ties (a vertex or
  vertical segment on the edge's line, a cut at a tile corner); R26
  (`SPEC.md:401-404`) fixes each. Hand-built open fills (`open`,
  `rasterize.metal:842-844`) need their ends treated as crossings.
- **The kept raster pool.** Entries and row tables give way to runs per (fill,
  tile). P2 lets a raster sit at any whole-pixel offset (`SPEC.md:434-447`),
  but tile lines move unless the offset is a multiple of 16; so the binning
  runs per placement, or rasters that survive a frame are promoted to today's
  summed form. Otherwise a move frame, which runs no flush today, pays the
  walk each frame: about 2.0 and 3.9 ms at emit's rate [I].
- **Place.** `place_candidate`'s two binary searches per tile row and its
  49-word record [R, `place.metal:73-97`, `layout.rs:736-739`] become one
  lookup of a (fill, tile) range and its integer.
- **The CPU backends and the rules.** `cpu` and `simd` do not change and still
  define the bytes (R46); no `SPEC.md` rule changes. What changes is
  `spinext_metal::model`, the per-stage twin the stage tests compare byte for
  byte, and those tests for rasterize, place and composite. A sort keeps
  buffers repeatable; atomic ranks as in the compute Vello would not
  (`rasterize.metal:32-36`). Composite gains a loop over rounds of 256 runs,
  with a CPU-written bound like every loop's (`rasterize.metal:66-76`).

## 8. Recommendation

1. **Measure before any draft** (probe tree): S1 to S3; N1's and N2's
   timing-only variants; the staged flush for flat chains; and for D2, on the
   CPU, keys, edge keys and (run, tile) pairs per (fill, tile) (mean, 99th
   percentile, most) for the four units, and a throwaway kernel that walks N
   runs for K keys in one 256-thread group, adds into threadgroup cells and
   takes the row sums, timed per piece and per key.
2. **Build N1** under the standing approval once its variant confirms, and N2
   if its bound is worth it.
3. **The design that follows should cover D1 first.** Its gain is the only one
   the present tables support at both sizes; it touches no kernel and no rule;
   and it is what the performance-state reading calls for.
4. **D2 is the design for the slope, and should wait for item 1's two D2
   measurements.** Its range runs from nothing to half the flush, and it costs
   a second raster form. If the accumulate costs under about 5 ns a key and
   tile (1.3 to 2.3 and 4.4 to 5.9 ms gained), draft it, with promotion to the
   summed form in it.
5. **Leave alone:** the frame's key sort and its grid, the tile size, the
   scans, flattening on the GPU, unmerged pieces under tile keys, R19.

## 9. Not settled

- Whether the performance state is the cause, and so how much of each `bench`
  GPU row on Paris is kernel cost.
- The atomics' share of `batch_compact`; the division's share of `walk()`.
- Keys, edge keys and keys after the opaque skip per tile; why composite costs
  7 to 14 ns a candidate.
- The flat chains' stage times; why the retained zoom's flush is cheaper.
- The compute Vello's line and part counts, stage times and GPU time by a GPU
  timer; whether a buffer of its overflowed by less than the pixel check sees.
- The cost of integer division, atomics and barriers on this GPU; how Spinel's
  rasterization time scales; scenes other than Tiger and Paris.

## 10. Sources checked

Checked against code or data and found right: the flush's place ahead of
marker 0; every staged, real and `bench` row and count quoted (all four probe
runs); the raster key; the reduce kernels' elements and loops; the frame
sort's bits; the compute Vello's workgroup counts, fixed buffer sizes,
`path_count`'s count and atomics, `flatten`'s bump counter and tolerance,
`fine`'s loop, `coarse`'s per-tile test, and the absence of subgroup
operations; the repository's Spinel notes at the lines cited; the copy bound.

Found wrong or unsupported:

- `spinel-subgroups-web.md` 2a: "`simd_ballot`. Not found by that name." It is
  called at `spinext-sort/src/sort.metal:146, 424, 427`.
- `spinext-pipeline.md` section 5 puts the retained zoom's lower GPU time down
  to "fewer dispatches". The flat chains are more (3 and 5 against 2 and 3).
- `spinext-pipeline.md` 1.2 and section 6: the reduce runs "at the loose CPU
  bound". True of flat chains only (× 1.9, × 1.5); the first preparation's
  bound is within 0.07%.
- `spinext-pipeline.md` section 3: pieces "linear in scale (x2.47)", not
  measured. Measured: crossings follow the scale; Paris's pieces grow × 2.02.
- `vello-pipeline.md` section 8 offers `coarse`'s workgroup count as why the
  frame is flat; the flat figure is at least partly the GPU's state.
- [vello-scenes.md](../spinext/reports/vello-scenes.md) calls `frame_cpu` the
  thread's wall time before the wait; for the baselines it is the thread's CPU
  time (`baselines.rs:972-984`).

Not checked: the web note's quotations (leads only); `spinext-pipeline.md`'s
dispatch tables beyond the kernels read here; `vello-pipeline.md` on clips.
