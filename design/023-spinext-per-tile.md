# 023 — Spinext: a per-tile rendering path under an integer coverage rule
Status: Approved for steps pt0a to pt2 only (2026-12-22)
Answers: none yet. Bears on OQ-38 (a Vulkan port), OQ-41 (tile size),
OQ-42 (which intermediates to keep). Would amend, in later steps that
this draft does not ask approval for: `spinext/SPEC.md` (R8, R24 to
R27, R29, R31, R34, R36, R47 item 2, example 9.2),
`spinext/COUNTERS.md` (`pieces`), design/006 and design/007 (the
rasterize stage). Follows D-92, D-100, D-103, D-109.

## Summary

**Two proposals, to be decided apart. The per-tile path: `metal` keeps
a raster as 16 × 16 tiles of coverage bytes and a frame blends those
bytes; it is decided by frames that make no raster (pans), under
either coverage rule. Rule I: a pixel gets the exact area to the right
of each straight piece of an edge between two pixel-row lines, rounded
down once where the piece crosses a pixel-column line; it is decided
by frames that make many rasters, and only if the path is built. Rule
I is stated as `SPEC.md` text and its properties are proved or
checked. The evidence supports building neither yet: no frame of the
path has been timed as a frame, and since design/019 most raster work
is hidden under the CPU's preparation. This draft asks approval for a
probe and a CPU study (pt0a to pt2), never merged, ordered so that the
cheapest run that can end the work comes first, and for nothing in
`SPEC.md`.**

GPU ms: staged sums, back to back, not frames; one run on n2 (FU 9); "present" is the
sort-based pipeline. The raster part is segments to a kept raster; the
frame part is what every frame pays.

| | Paris 1280 × 800 | Paris 2048 × 2048 | Tiger 1280 × 800 | Tiger 2048 × 2048 |
|---|---|---|---|---|
| Present, n1 and n2: raster part + frame part | 4.33 + 2.87 | 8.73 + 6.54 | 1.10 in all | 2.51 in all |
| Present, n1 to n3 | n3's gate (2026-12-22) | | | |
| Per-tile, today's rule | 7.15 + 1.38 | 11.69 + 3.51 | 0.94 | 2.82 |
| Per-tile, rule I | 4.83 + 1.38 | 7.36 + 3.51 | 0.77 | 2.43 |

At 1280 × 800 rule I's raster part is slower than the present flush;
the gain there is the blend's, which does not depend on the rule.

What each would be worth in `frame_wall`, Paris zoom frames after
design/019 (`spinext/reports/data/019-bench`, side B), all inferred
[I, `spinext/reports/review-023.md` M1: staged times as they are, or
scaled by how much slower stages run inside a frame; equal CPU time
and early commits assumed]:

| Block | Frame, ms | Raster work not hidden under the CPU | The path, today's rule, saves | The rule, given the path, saves |
|---|---|---|---|---|
| `bench` 1280 × 800 | 55.8 | none (flush 7.70 in a window of 8.88) | 1.5 to −1.1 ms | 0 to 4 ms |
| `bench` 2048 × 2048 | 63.9 | none (12.53 in 17.88) | 3.0 to 4.3 ms | nothing |
| `bench-second` 1280 × 800 | 26.0 | 0.50 ms | 1.7 to −2.8 ms | 0.3 to 4 ms |
| `bench-second` 2048 × 2048 | 31.7 | 1.94 ms | 0.2 to 0.9 ms | 4 to 5 ms |
| Pan by whole pixels, Paris | 4.39 and 8.14 | no raster made | at most 0.8 and 1.2 ms [I, section 3] | nothing |
| Pan, Tiger | 0.82 and 2.00 | | none, or a loss at 2048 × 2048 without the opaque start | nothing |

The last two columns add for the path with rule I: about 1.5 to 2.8,
3.0 to 4.3, 1.1 to 2.0 and 5 ms on the four zoom rows. **What ends
the work by itself:** a pan on Paris that is no faster at both sizes;
every other bad figure stops for the owner ("Predictions and stop
figures").

Tiger's zoom frames are 2.32 and 4.49 ms, with staged gains of 0.33
and 0.08 ms under rule I. Typing, scrolling and text pages have counts
only (FU 11). Raster time is still exposed where the rule could pay:
`bench-second`, `crossing-back-in` (flush 9.3 and 11.7 ms against
windows of 3.4 and 3.0, frames of 19.8 and 23.5 ms), and Tiger's zoom.
For Android and Vulkan the path needs neither a subgroup width of 32
nor 64-bit keys; its contended atomics and shared memory are
unmeasured there (VF 2 to 4).

What it costs if all is built: R24 to R26 replaced, with R27, R29,
R31, R34, R36 and R47 item 2 reworded (a raster kept as bytes has no
raster value to compare, R30); the goldens of every scene with a
slanted edge; `cpu`'s and `simd`'s rasterizers; new `metal` kernels
and a coverage pool; and, while both paths live, the sort-based emit
rewritten.

| Question | Pick |
|---|---|
| Q1. Rounding at a column line | the exact floor at every width: one formula, no 64-bit form in the rule |
| Q2. What is kept between frames | coverage bytes for the slots that need them, one shared mark for solid slots |
| Q3. The sort-based path | stays the default; rewritten to rule I if the rule is adopted; retired only on a judged comparison |
| Q4. Order of work | the probe first, pans before anything else; the rule returns as its own request |
| Q5. A tile with more than 2,048 keys | merged in a bounded number of passes; not covered by the probe |
| Q6. A 128 MiB limit on one binding | slot references leave room for pages now; paging is built at a port |

## Terms

- **Band**: the subpixel rows [Y, Y + 32) of one pixel row. **Band
  piece**: the straight line between a segment's two cut points on a
  band's row lines (or its end points).
- **Rule I**: section 1. **Today's rule**: R24 to R26 of `SPEC.md`.
- **Sort-based path** (present): pieces emitted per segment, sorted by
  pixel, summed into a compact raster in the pool (design/007).
- **Slot**: one 16 × 16 pixel tile of a raster's own grid. **Record**:
  16 bytes, a segment's end points, listed under a slot it crosses.
  **Carry**: the cover entering one pixel row of a slot from segments
  left of it. Kinds: **edge** (has a record), **solid** (no record,
  coverage 255 throughout), **row-uniform** (no record, rows differ),
  **empty**.
- **Key**: (instance, surface tile), as today. **z list**: a surface
  tile's keys in z order.
- Marks: [M] measured; [C] counted; [I] inferred; [K] checked on the
  CPU ("Checks"). Pairs are Paris at 1280 × 800 and 2048 × 2048. FU:
  `research/spinext-gpu-scaling-followup.md`; VF:
  `research/spinext-vulkan-feasibility-findings.md`. Present frame
  rows are the plain ones (`no markers`). **Every GPU figure is from
  one Apple GPU, the development machine's.**

## Context

- D-100: the per-tile path is judged against the present pipeline as
  improved. With n1 and n2 it takes 1.19 and 1.00 of the present GPU
  time on Paris under today's rule (FU 9). D-109 asks for this design
  on rule I: one rule, equal bytes.
- The probe (`research/spinext-gpu-scaling-probe/d2.patch`) ran one
  zoom frame a scene, with slots a placement on the surface's grid,
  tables built on the CPU, no kept state, no early commit (FU 5 to 7).
- design/019 commits rasterize chains while the CPU prepares. On
  `bench` the whole flush now lies inside that window, so raster time
  saved there does not reach `frame_wall`; what follows the window is
  the frame's passes, 5.36 and 9.33 ms [M, side B].
- A move frame's GPU time is 2.86 and 6.52 ms (Paris), 0.54 and 1.65
  (Tiger); `place` is 0.71 and 1.82, 0.15 and 0.39 of it [M, side B].
- Step n4 stopped on a GPU hang; nothing here rests on it. If its
  skipped rows return, the present move frame falls by up to 40% and
  30% (its own upper bound), and the pan's stop figures move with it.

## Goals / Non-goals

Goals: the rule's text, with what is proved and what is checked; what
each path keeps and costs on each kind of frame; the measurements that
decide, with the figures that stop the work stated before any run.
Non-goals: float coverage (D-109); GPU flattening; effects
(design/022); the port (OQ-38); any change to preparation,
compositing (`SPEC.md` section 6) or damage (section 7).

## Design

### 1. The rule

**Conclusion: R24 to R26 are replaced by the text below; R27, R29,
R31, R34 and R36 are reworded; P1 to P4 and R35 hold. Not approved by
this draft.**

> **R24 (band pieces).** A segment with y0 > y1 is taken as
> (x1, y1) → (x0, y0) with sign s = −1; otherwise s = +1. With
> y0 < y1, dx = x1 − x0 and dy = y1 − y0, for every multiple of 32, Y,
> with Y < y1 and Y + 32 > y0: ya = max(y0, Y), yb = min(y1, Y + 32),
> h = yb − ya; xa = x0 if ya = y0, else x0 + rhu(dx·(ya − y0), dy);
> xb = x1 if yb = y1, else x0 + rhu(dx·(yb − y0), dy). The band piece
> of row j = Y / 32 is the straight line (xa, ya) → (xb, yb), with
> xl = min(xa, xb), xr = max(xa, xb), w = xr − xl.
>
> **R25 (area left of a column line).** For a band piece and a
> multiple of 32, c: K(c) = 0 if c ≤ xl; K(c) = h·w + 2h·(c − xr) if
> c ≥ xr; otherwise K(c) = ⌊h·(c − xl)² / w⌋, computed exactly.
>
> **R26 (contribution).** T(i) = K(32i + 32) − K(32i). Let
> p = ⌊xl / 32⌋ and r = ⌈xr / 32⌉. q = p if T(p) ≠ 0; otherwise q is
> the least i with p < i ≤ r and either i = r or
> 64·(32i − xl) + 1024 ≥ ⌈w / h⌉. The band piece contributes cover s·h
> to pixel (q, j), area s·(64h − T(i)) to every pixel (i, j) with
> i ≥ q, and area −s·T(i) to every pixel with i < q. |cover| ≤ 32 and
> |area| ≤ 2047.

The row cuts are today's, the same integers. There are no column
cuts, no ordering of cuts and no one pixel a piece belongs to: R27 and
R29 would say "pieces contributing to that pixel" of a band piece that
contributes to several. T(i) is twice the area of pixel i to the right
of the piece, but for the floors, and by R31 a pixel's V is the sum of
s·T over its row's band pieces. The pair (cover, area) is kept so that
every stored form stands; for a vertical edge it is today's pair.

**R31 and R34 as they would read.** "V differs from 2048 times the
integral, over the pixel, of the winding number of the polygon formed
by the band pieces by less than one for each band piece that crosses
one of the pixel's two column lines." R34's "V(i, j) = 2048·∫ w′"
takes the same clause. R36's steps 2 to 4 rest on them.

**Proved:**

1. *Order (P1), whole-pixel shift (P2).* A contribution depends on its
   segment and pixel only; sums are integer; rhu commutes with integer
   shifts, so xl, xr move with the segment and h, w, c − xl do not.
2. *Reversal (P4).* The segment is oriented first, so b → a gives
   a → b's contributions negated. An edge shared as the same segment
   leaves no seam; one shared as differently split segments may, as
   today.
3. *Closed paths cancel (P3).* A row's covers are the s·h of its band
   pieces.
4. *Sums and range.* The sum of T up to pixel I is K(32I + 32): the
   exact doubled area left of that line, less one floor. 0 ≤ T(i):
   K is the floor of a non-decreasing function. T(i) ≤ 64h: the
   unrounded K rises by at most 64h, an integer, over a pixel.
5. *Exact interior and exterior (R35), the "no crack" property.* If no
   segment meets a pixel's open square, each band piece of its row is
   wholly left or wholly right: the exact segment within the band is,
   its ends on the row lines are at or beyond an integer column line,
   and rhu of a value ≤ an integer is ≤ it. Wholly left gives 64h
   exactly, wholly right 0, so V = 2048·w.
6. *q and the area's range.* From q on, T ≥ 1: where 32i + 32 ≤ xr the
   unrounded K rises by h·(64d + 1024)/w ≥ 1 over the pixel
   (d = 32i − xl), so its floor rises; where 32i < xr < 32i + 32,
   K(32i) < h·w ≤ K(32i + 32); at r and beyond T = 64h. Left of q,
   past p, that rise is under 1, so T is 0 or 1; such a pixel lies
   wholly within the piece's span, since a failing condition means
   w > d + 32. The condition is h·(64d + 1024) ≥ w, written so that
   it stays under 2^32. If T(p) ≠ 0 the
   condition already holds at p + 1, so T ≥ 1 from p on. Hence 0 ≤ 64h − T ≤ 2047 from
   q on and |area| ≤ 1 before it. Any q gives the same V.
7. *Accuracy (R36).* A band piece is within 1/64 pixel, horizontally,
   of the exact segment at every height: at most 128/8192 of a pixel's
   area; the floors add under 4/8192. The per-segment term becomes
   132/8192 (4.11 levels in place of 4.02).

**Checked, not proved** [K]: that a slot's records plus one carry a
pixel row give the same V as the whole fill
(`spinext/reports/review-023.md` (e), 1.42·10^9 pixels; pt1 repeats
it); the 32-bit forms below.

**Ranges.** With R7: h ≤ 32, w ≤ 2^21, |dx·(ya − y0)| < 2^42, and R8
gains h·(c − xl)² < 2^47 and the area bound 2047·2^20 < 2^31. A kernel
needs none of the wide values. Where w < 2^13 (under 256 pixels) h·d²
< 2^31 and the floor is one 32-bit division, or `mulhi(h·d², ⌊(2^32 −
1)/w⌋)` plus one correction (equal in all 1,073,348,640 cases [K]).
Beyond, and for a long segment's row cut, schoolbook division in
32-bit unsigned operations gives the same integers (0 wrong in 2·10^8
random inputs over the whole range [K]). So 64-bit arithmetic is an
implementation's choice. The probe used `mulhi` alone below 2^13 and a
64-bit floor above: two roundings; `mulhi` alone is one less than the
floor in 2.41% of cases [K].

**Error.** As probed (the `mulhi` form) against today's rule: coverage
differs by at most 8 of 255 (9 on Tiger at 1280 × 800) on 1.3 to 2.3%
of listed pixels; a frame's pixels by at most 6 to 9 on 1.5 to 12.9%
of pixels, mostly by 1. Against the true line, Paris at 1280 × 800:
both at most 7.5; 4.43% of pixels off by half a level or more against
4.63% [M, FU 7]. On 6,000 random polygons [K]: at most 8.05 levels
from the exact area (today's 9.22); at most 0.970 of the bound. The
rules agree exactly on a vertical edge and on a band piece crossing no
column line, so axis-aligned rectangles do not change. Example 9.2
becomes 84, 94, 11 and 104, 207, 193, 107, 17 (today 84, 96, 11 and
104, 207, 192, 104, 17; exact 83.5, 93.9, 10.5 and 103.6, 207.2,
193.3, 106.5, 17.2) [K].

**`cpu` and `simd`.** The walk of cuts, ordering and pieces becomes a
loop over a segment's bands and each band piece's pixels: one division
a row line as now, one a crossed column line in place of one a column
cut. Storage, accumulation and compositing do not change; `simd`
already keeps 16 × 16 tiles with their coverage bytes. Speed is not
measured; pt1 measures it.

**Files that would change, for approval when the rule is requested:**
`spinext/SPEC.md` as the header lists, with R36's steps 2 to 4 and
the reasons under P2, P4 and R35; `spinext/COUNTERS.md` (`pieces`);
the prototype in `spinext/spec-check/` and its fixtures (`raster.json`,
`frame.json`, `frame-clip.json`); `goldens.txt`, `goldens-flat.txt` and
those of the 19 images that change; `conformance/accuracy.rs` and
`clips.rs` (the bound); `spinext-core`'s `PIECE_AREA_BIAS` (2016 to
2047, still 12 bits) and `raster.rs`'s example; `spinext-simd`'s
`kernels/vector_tests.rs` (`AREA_MAX`) and a comment in `raster.rs`;
in `spinext-metal`, `model_batch.rs` (an area of ±2016) and the tests
that pin the walk (`model_narrow_walk.rs`, `gpu_narrow_walk.rs`,
`model_items.rs`, `gpu_items.rs`, `model_anchor.rs`). 34 test files
name pieces; pt1 lists which pin values.

**What a frame guarantees.** R46 as written: a retained frame and a
full redraw give the same bytes on every backend and by either path.
So the two paths cannot make rasters under different rules.

### 2. The sort-based path can compute rule I

**Conclusion: yes, by changing what a segment emits; keys, sort,
reduce, pool and composite keep their form. It gains almost nothing in
speed there, and three things in the emit are new work.**

Today `walk()` packs each piece as (px, py, cover, area) and composite
takes V = 64·carry − area. R26 is in that pair form: a band piece
emits a key for each pixel where its pair is not (0, 0).

- **Where the cover goes.** A thread emits one cell run, 8 columns of
  a shallow segment, while a band piece spans many runs, and T can be
  1, 0, 1, 0 for hundreds of pixels (h = 1, w = 2,093,348: first
  nonzero T at pixel 46 of the piece, q at 1,019 [C, review M5]). A
  run cannot find q by looking at its own columns. R26's closed form
  lets every run compute q from xl, w and h alone: proof 6.
- **Width tests.** `walk_fits_32()` admits |dx|·|dy| < 2^31, which does
  not bound h·d²: (0, 0) → (65536, 32) is admitted and needs 1.4·10^11.
  The narrow kernel needs its own test, w < 2^13, with the long
  division outside its loop (a 64-bit fallback inside one cost 24.9
  against 3.26 ms, FU 7).
- **The anchored cuts' range.** `walk()`'s proof that they fit 32 bits
  assumes the cut lies inside the run; a band's row cuts lie up to a
  row outside it. They still fit [I]; the proof is redone.
- The key's area bias (2016 to 2047); the cell-run table for shallow
  segments.

Keys: 0.998 of today's pieces of nonzero cover on the random polygons
[K]; today's keys also hold pieces of cover 0, so the ratio to sorted
keys is a little lower. Emit is 0.45 and 0.81 ms of a staged flush of
4.32 and 8.70 (FU 9): a free emit gains under 10%.

### 3. The per-tile path

**Conclusion: a raster is its slots. New fills are turned into slots
by a fixed sequence of dispatches committed early, as chains are;
every frame finds its keys, lists them a tile and blends bytes. Early
commit is a requirement: without it the path loses on every zoom row
of the Summary.**

| Stage | Does | Paris GPU ms, rule I [M, FU 7] |
|---|---|---|
| count | a thread a segment: for each tile row it crosses, its tile columns; one atomic add a record on the slot's count; one atomic add a pixel row (up to 16 a tile row) of that row's cover on the carry of the next column | |
| scan, carry, kinds | prefix sums: record offsets; carries along each tile row of the raster's box; each slot's kind, and a byte offset for edge and row-uniform slots | |
| write | each record at an atomic rank in its slot's range | 1.57 and 2.91 for these three |
| coverage | a threadgroup a listed slot, 64 threads of 4 pixels: 64·carry plus the records' contributions, R32 or R33, a byte a pixel | 3.26 and 4.45 (today's rule 5.64 and 8.96) |
| keys | a thread a (instance, surface tile) candidate, as `place`: reads up to 4 slot words, drops the key if all are empty, marks it solid if R41 allows | not in the probe; `place` is 0.71 and 1.82 today |
| z list | count, scan, write of each tile's keys, a sort of each run in threadgroup memory | 0.25 and 0.75 |
| blend | composite's groups, clips and opacity (R37 to R40, R48); a byte a key and pixel through the raster's slot table; writes D_T only, through the damage mask | 1.14 and 2.76, slots on the surface's grid, no mask |

- **Slots belong to rasters**, in the raster's own grid, as `simd`'s
  tiles, so instances share them and a kept raster serves any
  whole-pixel offset (P2). A key stays (instance, surface tile), so
  lists are at least as long as today's (the keys stage tests whole
  slots where `place` tests the tile's own entries, so some keys
  cover nothing); at an offset that is no multiple of
  16 a tile's pixels fall in up to 4 slots of the raster.
- **Early commit (design/019's form).** Count to coverage for a batch
  of fills is one unit, cut where the fills' record bound would pass
  the record buffer, and committed in a command buffer of its own at
  T1 (the unit closes) and T2 (the batch call ends with at least a
  floor of bound queued), into early staging sets. pt0b measures the
  window, the raster work that lands inside it and what is left
  exposed.
- **Bytes by need, the solid mark.** A slot word is empty, solid or a
  byte offset. Row-uniform slots (147 and 752 on Paris [C, FU 10])
  keep bytes. An opaque solid key starts its tile's blend (R41), as
  the opaque skip does today; the probe had no such start, which is
  why Tiger's blend (1.39 ms at 2048 × 2048) exceeds today's composite
  (1.29).
- **A pan frame** is keys, z list and blend: at least 2.1 and 5.3 ms
  on Paris against 2.86 and 6.52, at least 0.55 and 2.05 on Tiger
  against 0.54 and 1.65 [I: stage rows plus today's `place`; the
  slot-table read and the mask are not in it, nor the opaque start,
  which FU 10 puts at about 0.1 and 0.7 ms on Tiger].
- **Tables.** Count's items are the segments already staged for each
  new fill (design/007), so the probe's per-placement item list and
  slot table (2.8 and 3.3, 0.9 and 2.7 ms of CPU) are not built [I].
- **Sizes.** Records are scratch. design/017's piece bound allows at
  least 3 a segment, and serves as the record bound of every fill,
  GPU-prepared
  ones included. For a fill prepared on the CPU the tighter bound is
  |⌊x1/512⌋ − ⌊x0/512⌋| + |⌊y1/512⌋ − ⌊y0/512⌋| + 1 (tiles of the end
  points, not strict crossings: a band piece ending on a tile's
  column line is listed in the next tile). A kernel clamp and an
  error bit stay; there is no retry.
- **A crowded slot.** One threadgroup loops over its slot's records
  (mean 10, at most 315 on Paris; a fill may have 2^20 segments). The
  loop takes at most a fixed count a dispatch; a slot over it needs a
  second form that keeps V between dispatches. Not covered; in the
  probe such a slot sets the error bit.

### 4. What is kept between frames

**Conclusion: (b), coverage bytes for the slots that need them, with
the solid mark: the only option in which a frame that makes no raster
does no coverage work. By content it holds about what the pool holds;
by capacity both are far larger.**

| | (a) segments only | (b) bytes a slot (pick) | (c) compact rasters from slots | (d) both paths |
|---|---|---|---|---|
| Zoom, fractional pan | all stages | all stages | all, plus an unbuilt pass from V to entries | either |
| Pan by whole pixels | all stages: at least 6.9 and 12.7 ms | keys, z list, blend | today's frame: 2.86 and 6.52 | either |
| Scroll, typing | all stages | the new fills' raster part, then the frame part | the same, then composite | a raster at a time |
| Content, Paris | 17.5 and 19.6 MB [C] | 27.3 and 53.9 MB of bytes (29.1 and 65.8 without the mark), 0.7 and 2.5 MB of slot words [C] | 27.7 and 72.2 MB of entries, row tables left out [C] | the sum |
| Capacity, Paris | as content | 47.0 and 162.9 MB if bounded by each box's tiles | 128 and 256 MiB, by doubling (VF 3.8) | the sum |
| Content, Tiger | 0.75 and 1.17 MB | 1.47 and 4.14 MB (2.35 and 11.47) | 1.85 and 4.94 MB | |
| Capacity, Tiger | as content | 6.0 and 35.9 MB by boxes | not in a committed table | |
| Text, 14 px, 1280 × 800, a fill a glyph | 0.38 MB | 2.9 MB counted a placement; shared by 864 fills for 5,518 instances, so less, not counted | not in a committed table | |

- An edge slot has a record and records are bounded a segment, so
  only row-uniform slots force the box bound; a tighter capacity is
  possible and not designed.
- The coverage pool is a pool of byte ranges under design/014's
  timeline: it grows by a GPU copy, leaves holes on release and is
  compacted as the raster pool is. A zoom frame holds the old rasters
  and the new until the old are released: twice the content at its
  peak, as today.
- (a) fits a client whose every frame is new. (c) gives up the blend.

### 5. The fate of the present path

**Conclusion: default and untouched until the owner decides. If the
rule is adopted both paths compute it. One judged comparison retires
it, keeps both, or chooses a raster at a time.**

- **The measurement:** the per-tile path behind a renderer setting;
  `compare` off against on, 16 runs, `bench`, `bench-second`, `text`,
  the multi-app scenes; the paced blocks reported beside it. *Retire*
  the sort-based rasterize path if no `frame_wall` or `frame_cpu` row
  is established slower with its interval wholly above 1.03 and no
  capacity row of `bytes` is above 1.25. *A raster at a time* only if
  the slower rows share a property the CPU knows before rasterizing.
  Otherwise *both*, chosen at start.
- **Keeping both costs** `rasterize.metal` (1,293 lines), the pool's
  kernels and model twins (about 1,400 lines), some 20 test files and
  section 2's rewrite. Retiring it removes the piece sort; the frame's
  key sort goes with the z list.

### 6. What the probe left out

| Left out | This design | Step |
|---|---|---|
| Per-frame tables | not built (section 3) | pt0b measures `frame_cpu` |
| Early commit, `frame_wall` | section 3 | pt0b |
| Finding a retained frame's keys | the keys stage | pt0a |
| Group clips | the blend's clip branch reading the clip raster's bytes | pt0d |
| Even-odd and open fills | R33 in coverage; a row's cover right of the box kept a row | pt0d |
| More than 2,048 keys in a tile | sorted in runs of 2,048 and merged; R7 allows 2^20 instances and 2^16 clip keys in a tile, 544 runs, 10 passes over the flagged tiles | not covered: pt0d checks only that such a tile sets the error bit. Deepest seen: 161 (Paris), 9 (text) [C] |
| Record overflow | the bounds of section 3 | pt0d checks the bound on every frame it draws |
| Two frames in flight | lists a frame slot; bytes under design/014's values | not covered |
| A buffer over 128 MiB | content fits; capacity by boxes does not at 2048 × 2048. Q6 | not covered |
| A raster's value | bytes cannot answer `raster_value()`; R47 item 2 would compare coverage (OQ-55) | pt0d compares whole surfaces with `cpu` |

### 7. Hardware (D-103)

**Conclusion: the path asks less of a mobile GPU in features;
nothing is known of its speed there.**

- **Assumed of Apple GPUs:** fast contended atomic adds; cheap
  threadgroup memory with barriers (the z sort, 16 KB, a barrier a
  step); one buffer of any size; unified memory.
- **Mali at a subgroup width of 16:** no subgroup operation is used.
  Arm's guide advises small shared memory and few barriers; the z
  sort leans on both. Core Vulkan guarantees 128 invocations a group
  and 16 KB: coverage (64 threads) fits, the z sort is at the limit,
  the probe's 1,024-thread scan must shrink.
- **PowerVR with 128 MiB bindings:** Q6. Reports of wrong compute
  output when scratch is reused between dispatches bear on the record
  buffer (VF 5).
- **64-bit integers** (absent in about half of recent Android
  reports): the rule needs none; `mulhi` is an optimization.
- Buffers whose order atomics decide compare only as sets (VF 5.2).

## Checks

On the CPU, in a scratch directory; pt1 commits their like.

- A Python reference of both rules: 6,000 random closed polygons, 3
  to 7 vertices on the 1/32 grid, boxes of 1.25 to 20 pixels, 986,418
  pixels: shuffled order, shifts of −50 to 49 pixels, each segment
  reversed, a split along a chord, covers summing to zero; V equal to
  the exact integral (rationals) on the 875,593 pixels no
  non-horizontal segment crosses.
- 20,000 vertical segments, 3,000 rectangles, 200,000 segments
  crossing no column line: the two rules' raster values equal.
- 4,000 segments up to 2^21 wide and 1 to 100 high, or long and steep
  (13.6 million contributions), with R26's q: T ≥ 1 from q on, 0 or 1
  before it, |area| ≤ 2047, V from the pairs equal to the sum of s·T.
- A C program: every h in 1..32, w in 2..8191, d in 1..w − 1 for the
  corrected `mulhi`; 2·10^8 random inputs with ties and extremes for
  the 32-bit forms.

## Steps

The present path is the default throughout. All are probes under
D-92's terms: a branch off `spinext` as it stands (n3 is not needed;
"present" is that commit, in the same command), never merged. pt0a
is the cheapest in GPU time, not to build: it needs count to coverage
to make the rasters it pans.

**How a row is judged.** As this project judges: 16 runs a side,
alternated in `compare`'s order, at a quiet gate on AC power in the
high power mode; the ratio's interval, not its median; a row under
`drift` is run again, not read; a verdict that would end or revert
anything must repeat in a second comparison (D-66). "Hashes equal
over three runs" below are correctness runs, not timed ones.

| Step | Does | Must pass | Gate time [I] |
|---|---|---|---|
| pt0a | Pan. Slots a raster, bytes by need, the mark, the keys stage with the opaque start, the damage mask, the blend with its clip and even-odd branches in; today's-rule kernel. `bench`'s move frame (3 px in x) and a pan in both axes by amounts that are no multiple of 16, Tiger and Paris, both sizes: `frame_wall`, `frame_cpu`, GPU by stage, key count beside today's, bytes by content and capacity | 0 pixels differ from the present frame; hashes equal over three runs | 10 min |
| pt0d | Untimed, before pt0b: the corpus, `frame.json`, `frame-clip.json` (clips), even-odd and open fills, whole frames against `cpu` under today's rule; a tile with over 2,048 keys and a crowded slot each set the error bit; the record bound holds on every fill. If it changes a kernel pt0a timed, pt0a is run again | 0 pixels differ | 10 min |
| pt0b | Zoom with early commits, both kernels (today's rule; rule I, floor form, and the `mulhi` form for prediction 4): `bench` and `bench-second` zoom, `crossing-back-in`, Tiger and Paris, both sizes: `frame_wall`, `frame_cpu`, the window, raster GPU time inside and outside it | today's rule: 0 pixels differ; rule I: the whole surface equals a CPU frame under rule I; hashes repeat with items shuffled | 25 min |
| pt0c | Typing and scrolling: the harness's `typing` group on `spinext`. A text page (full, retained, typing, scroll at 14 px): only once design/020's `text` group is on `spinext`; without it this row is reported as not run | as pt0b | 10 min |
| pt1 | CPU only: rule I in Rust beside `cpu`'s rasterizer; section 1's properties at R7's extremes, slot-and-carry evaluation, cell runs with R26's q, the record bound; `cpu`'s and `simd`'s rasterize time under each rule on the corpus; which goldens change; which tests pin piece values | every property holds; lists complete against a grep | none |
| pt2 | The report: each prediction and stop figure against its row | fails if a prediction or stop figure has no row | none |

With one comparison repeated under drift or D-66: about 80 minutes of
GPU time in all.

Later steps, each after the owner's decision and its tests (D-19):
the rule in `SPEC.md`, prototype, fixtures and `cpu`; `simd`; the
sort-based emit; the per-tile kernels behind a setting; the pool and
timeline; long lists and crowded slots; section 5's comparison.

## Predictions and stop figures

Ratios are per-tile over present, `frame_wall`, plain rows, judged as
"Steps" says. "Above" and "below" mean the whole interval.

**The work ends by itself** in one case: at pt0a, Paris's pan is not
faster at both sizes (neither interval below 1.00), and that repeats.

**The work stops for the owner, with the figures in ms,** and goes on
only at his word:
- pt0a: Paris's pan is faster at one size only, or by less than 10%
  (not below 0.90) at both; or a Tiger pan row is above 1.10. A loss
  on Tiger at 2048 × 2048 is inside prediction 1's range.
- pt0b: under the better rule, `bench-second` Paris at 2048 × 2048 is
  not below 1.00, or any zoom row is above 1.03.
- `frame_cpu`: every established rise is reported beside the frame's
  gain in ms; it stops nothing by itself (D-105).

**What ends the rule:** rule I over today's rule in the per-tile path
is not below 0.95 on any of `bench-second` Paris at 2048 × 2048 and
`crossing-back-in` at both sizes; or a row is above 1.02; or `cpu`
under rule I is above 1.25 of today's (pt1). If the rule ends, the
path's lines above are read again under today's rule before anything
goes on. The rule is requested only if it does not end and prediction
6 holds. Pans, and typing or scrolling once the new glyphs are made,
say nothing about the rule.

| | Figure | False if |
|---|---|---|
| 1. Pan, GPU ms (`frame_wall` ratio) | Paris 2.1 to 2.7 (0.83 to 0.96) and 5.3 to 6.2 (0.85 to 0.96); Tiger 0.45 to 0.6 (0.90 to 1.08) and 1.4 to 2.1 (0.88 to 1.22) [I] | a Paris row not below 1.00, or a Tiger row above its range |
| 2. Zoom, rule I, `frame_wall` | `bench` 0.95 to 0.97 and 0.93 to 0.95; `bench-second` 0.92 to 0.96 and about 0.84 [I, Summary] | `bench-second` at 2048 × 2048 above 0.92 |
| 3. Rule I over today's rule, per-tile, staged GPU to pixels | 0.73 and 0.72 on Paris [M, FU 9] | above 0.85 |
| 4. Floor form's coverage stage over the `mulhi` form's | within 1.10 | above 1.10 |
| 5. `frame_cpu`, zoom, Paris | 0.97 to 1.03 [I] | above 1.05; reported, not a stop |
| 6. Capacity of kept bytes and slot words at a zoom frame's peak | under the pool's capacity on Paris and Tiger | above 1.25 of it |
| 7. Typing one glyph | within 0.1 ms of the present frame [I: about 10 dispatches against a chain's 45] | slower by more than 0.1 ms |
| 8. `cpu` rasterizing under rule I | 0.8 to 1.2 of today's [I] | above 1.25 |

## Testing plan

The probes are checked by their must-pass lines. If the rule is
adopted: `cpu` first against regenerated fixtures and the prototype;
every conformance check in its present form but check 2 (OQ-55) and
check 7's constant; `simd` and both `metal` paths byte for byte
against `cpu`, per stage where a buffer's order is fixed and as sets
where atomics decide it; mutations on the CPU model only.

## Portability notes

All inside Spinext: Shapeland's scene graph and renderer boundary do
not change, and the pure-logic crates stay free of Apple-only code.

## Alternatives considered

- **Float coverage** (0.57 and 0.53 on Paris): bytes differ run to
  run; no exact oracle for a port. D-109.
- **The per-tile path under today's rule:** what remains if the rule ends.
- **The probe's two roundings:** a machine operation and a width
  threshold in the rule. Q1 (b).
- **Cutting wide band pieces** every 128 pixels: no long division,
  more text, today's error on those pieces. Q1 (c).
- **q as "the least i from which T stays nonzero":** same V, but a
  cell run cannot evaluate it.

## Open questions introduced

- **OQ-55 — What a per-tile raster's conformance is:** its coverage
  bytes, or a raster value recomputed for the test.
- **OQ-56 — A coverage pool in pages under a 128 MiB binding:** page
  size, how the blend selects a binding, what it costs.

## Questions for the owner

**Q1. Rounding where a band piece crosses a column line.** (a) The
exact floor at every width (pick): one formula; 32-bit operations
suffice [K]; one correction a column line more than the probe's
kernel (prediction 4). (b) As probed: two roundings and a threshold.
(c) Wide pieces cut: more text, larger error on them.

**Q2. What is kept.** (a) Segments only. (b) Bytes for the slots that
need them, with the solid mark (pick). (c) Compact rasters made from
slots. (d) Both forms, a raster at a time.

**Q3. The sort-based path.** (a) Default until a judged comparison;
rewritten to rule I if the rule is adopted, at the cost section 2
names (pick). (b) Retired with the rule: least code; the port loses
its measured fallback. (c) Kept on today's rule: only if the per-tile
path keeps today's rule too.

**Q4. Order.** (a) pt0a first, then pt0d, pt0b, pt0c, pt1, pt2; the rule is
requested with their figures (pick). (b) The rule approved now: the
goldens change before any frame has been timed as a frame.

**Q5. A tile with more than 2,048 keys.** (a) Runs merged in at most
10 passes, built after the probe (pick). (b) An error under R7: a
limit the present path lacks. (c) Such a frame takes the present key
stages: keeps the subgroup sort alive.

**Q6. The 128 MiB binding.** (a) Slot references keep bits for a
page; one buffer on Metal; paging at a port (pick). (b) Pages from
the start: a cost on Metal for no gain there.

## What approval covers

The picks on Q1 to Q6 as the probe's basis; steps pt0a to pt2 on
branches never merged, about 80 minutes of GPU time at timing gates;
the stop figures above. Not covered: any change to `SPEC.md`,
`COUNTERS.md`, a golden, a fixture, a protected test or a kernel on
`spinext`; any later step.

## Not known

- Every frame of the path as a frame; every text page; anything off
  one Apple GPU.
- Whether per-tile raster stages committed early run as fast as
  staged, and how much lands inside the window.
- The blend's cost with slots off the surface's grid and with the
  damage mask; contended atomics as slots fill.
- The present pipeline with n3 and after; n4's effect on move frames.
- `cpu`'s and `simd`'s speed under rule I; how many goldens change.
- How often scenes have segments with |dx|·dy ≥ 2^30 or band pieces
  256 pixels wide: none in Tiger and Paris at these views; a diagonal
  longer than about 1,024 pixels is one.
