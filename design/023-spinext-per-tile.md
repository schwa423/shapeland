# 023 — Spinext: a per-tile rendering path under an integer coverage rule
Status: Draft
Answers: none yet. Bears on OQ-38 (a Vulkan port), OQ-41 (tile size),
OQ-42 (which intermediates to keep). Would amend, in later steps that
this draft does not ask approval for: `spinext/SPEC.md` (R8, R24 to
R26, R36, example 9.2), `spinext/COUNTERS.md` (`pieces`), design/006
and design/007 (the rasterize stage). Follows D-92, D-100, D-103, D-109.

## Summary

**Proposal: one coverage rule for every backend, "rule I", in which a
pixel gets the exact area to the right of each straight piece of an
edge between two pixel-row lines, rounded down once where the piece
crosses a pixel-column line; and a second way for `metal` to turn
segments into pixels, the per-tile path, in which a raster is kept as
16 × 16 tiles of coverage bytes and a frame blends those bytes. Rule I
is stated below as `SPEC.md` text, its properties are proved, and the
sort-based path is shown able to compute it. The evidence supports
building neither yet: no pan, scroll or typing frame of the per-tile
path has been timed, its figures are GPU time on one Apple GPU, and on
the frames timed the rule's gain on Paris is 1 to 4 ms of GPU time in
frames of 62 to 75 ms. So this draft asks approval for a probe and a CPU study
(steps pt0 to pt2), never merged, and for nothing in `SPEC.md`.**

What is measured, GPU ms from segments to pixels, staged back to back
(follow-up section 9; two runs within 1%; "present" is the sort-based
pipeline on `spinext`):

| | Paris 1280 × 800 | Paris 2048 × 2048 | Tiger 1280 × 800 | Tiger 2048 × 2048 |
|---|---|---|---|---|
| Present, with n1 and n2 | 7.20 | 15.27 | 1.10 | 2.51 |
| Present, with n1 to n3 | n3's gate (2026-12-22) | | | |
| Per-tile, today's rule | 8.55 | 15.20 | 0.94 | 2.82 |
| Per-tile, rule I | 6.25 (0.87) | 10.92 (0.72) | 0.77 (0.70) | 2.43 (0.97) |

What it would buy, by frame, and how well each is known:

| Frame | Present | Per-tile, bytes kept (pick of Q2) | Known how |
|---|---|---|---|
| Zoom, fractional pan: every raster new | as above | as above | measured, staged, one GPU; the probe built its tables on the CPU (10.8 and 14.3 ms a frame), which section 3 removes by inference only |
| Pan by whole pixels: no raster new | 3.05 and 6.72 ms (Paris), 0.67 and 1.88 (Tiger) | 1.4 and 3.5; 0.40 and 1.66 | inferred: the probe's list and blend stage rows added; never run as a frame |
| Scroll with new lines, typing one glyph | not timed here (design/020's `text` group) | not timed | nothing |
| Text pages | not timed here | not timed | counts only (follow-up section 11) |
| Android, Vulkan | needs a subgroup width of 32 and 64-bit keys | needs neither; contended atomics and shared memory unmeasured | read, not run (Vulkan findings sections 2 to 4) |

What it costs if all of it is built: three rules of `SPEC.md` replaced
and the goldens of every scene with a slanted edge regenerated;
`cpu`'s and `simd`'s rasterizers rewritten; a new set of `metal`
kernels with a coverage pool beside or in place of the raster pool;
and, while both paths live, the sort-based path's emit rewritten so
the two agree byte for byte.

| Question | Pick |
|---|---|
| Q1. Rounding at a column line | the exact floor at every width: one formula, no 64-bit form in the rule |
| Q2. What is kept between frames | coverage bytes for the slots that need them, one shared mark for solid slots |
| Q3. The sort-based path | stays the default; rewritten to rule I if the rule is adopted; retired only on a judged comparison |
| Q4. Order of work | the probe and the CPU study first; the rule returns as its own request with their figures |
| Q5. A tile with more than 2,048 keys | merged in a bounded number of extra passes, not an error |
| Q6. A 128 MiB limit on one binding | slot references leave room for pages now; paging is built at a port |

## Terms

- **Band**: the subpixel rows [Y, Y + 32) of one pixel row, Y a
  multiple of 32. **Band piece**: the straight line between a
  segment's two cut points on a band's row lines (or its end points).
- **Rule I**: section 1. **Today's rule**: R24 to R26 of `SPEC.md`.
- **Sort-based path** (the present path): pieces emitted per segment,
  sorted by pixel, summed into a compact raster in the pool
  (design/007). **Per-tile path**: section 3.
- **Slot**: one 16 × 16 pixel tile of a raster's own grid. **Record**:
  16 bytes, a segment's end points, listed under a slot it crosses.
  **Carry**: the cover entering a slot's pixel row from segments left
  of it. Slot kinds: **edge** (has a record), **solid** (no record,
  coverage 255 throughout), **row-uniform** (no record, rows differ),
  **empty**.
- **z list**: a surface tile's keys (instance, slot) in z order.
- Marks: [M] measured, with its table; [C] counted on the CPU; [I]
  inferred; [K] checked on the CPU for this design ("Checks"). Pairs
  are Paris at 1280 × 800 and 2048 × 2048. FU:
  `research/spinext-gpu-scaling-followup.md`; VF:
  `research/spinext-vulkan-feasibility-findings.md`. **Every GPU figure
  is from one Apple GPU, the development machine's.**

## Context

- D-100 asked that the per-tile path be judged against the present
  pipeline as improved. With n1 and n2 the per-tile path under today's
  rule takes 1.19 and 1.00 of the present GPU time on Paris, so its
  case on speed is gone; rule I and float coverage still lead (FU 9).
  D-109 asks for this design on rule I: one rule, equal bytes.
- The probe (`research/spinext-gpu-scaling-probe/d2.patch`, never
  merged) ran one zoom frame per scene, from the frame's segments to
  pixels, with slots per placement on the surface's tile grid, frame
  tables built on the CPU, and no kept state (FU 5 to 7).
- A zoom frame of `bench` on Paris is 62.0 and 74.5 ms, of which
  preparation on the CPU is 43.4 and 46.0 and the frame's GPU time
  11.7 and 21.8 [M, `spinext/reports/data/019-bench`, side A: n1, n2].
  A move frame is 4.52 and 8.32 ms, GPU 3.04 and 6.72; Tiger's GPU
  time is 0.67 and 1.88 [M, `spinext/reports/data/n2-bench`].
- The GPU runs up to twice as slow after idling (FU 1); staged figures
  understate both paths inside a paced frame alike [I].
- Step n4 stopped on an unexplained GPU hang; nothing here rests on it.

## Goals / Non-goals

Goals: settle the rule's text and proofs; say what each path keeps and
costs on each kind of frame, with what is not known marked; name the
measurement that decides, before anything commits to the rule.
Non-goals: float coverage (D-109); GPU flattening; effects
(design/022); the port itself (OQ-38); any change to preparation
(`SPEC.md` section 3), compositing (section 6) or damage (section 7).

## Design

### 1. The rule

**Conclusion: R24 to R26 are replaced by the three rules below; R27 to
R35 and P1 to P4 keep their wording, with reasons reworded; R8's area
bound and R36's constant change. Every property the present rule
gives is proved for it. It is not approved by this draft.**

Proposed text:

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
> c ≥ xr; otherwise K(c) = ⌊h·(c − xl)² / w⌋. It must be computed
> exactly.
>
> **R26 (contribution).** T(i) = K(32i + 32) − K(32i). With q the
> least i such that T(i′) ≠ 0 for every i′ ≥ i, the band piece
> contributes cover s·h to pixel (q, j), area s·(64h − T(i)) to every
> pixel (i, j) with i ≥ q, and area −s·T(i) to every pixel with
> i < q. |cover| ≤ 32 and |area| ≤ 2047.

In words: the row cuts are today's (R24's first bullet, the same
integers). There are no column cuts, no ordering of cuts (R25) and no
assignment of a piece to one pixel (R26). K(c) / 2 is the area, in
square subpixels, between the band piece and the column line x = c;
T(i) is twice the area of pixel i to the right of the piece, and by
R31 a pixel's V is the sum of s·T over the band pieces of its row.
The one rounding is the floor in R25. The pair (cover, area) is kept
so that R27 to R31 and every stored form stand; for a vertical edge
it is today's pair. Left of q, T is 0 or 1 (a very shallow piece whose
first sliver rounds up and next rounds down), so the area there is 0
or −s.

**Proved** (each also run, [K]):

1. *Order (P1), shift by whole pixels (P2).* A contribution depends on
   its segment and pixel only, and sums are integer. rhu commutes with
   integer shifts, so xl, xr move with the segment and h, w, c − xl
   do not change.
2. *Reversal (P4).* The segment is oriented before anything is
   computed, so b → a gives a → b's contributions negated exactly.
   Two polygons sharing an edge as the same segment leave no seam.
3. *Closed paths cancel (P3).* A row's covers are the s·h of its band
   pieces, which sum to zero for a closed polygon as today.
4. *No area is lost in a row.* Σ_i T(i) telescopes to 64h. The floor at
   a column line moves less than one unit of 1/2048 pixel from one
   pixel to its neighbour and nowhere else. 0 ≤ T(i) ≤ 64h, since K is
   a floor of an increasing function.
5. *Exact interior and exterior (R35).* If no segment meets a pixel's
   open square, each band piece of its row lies wholly left or wholly
   right: the exact segment within the band does, its ends at the row
   lines are at or beyond an integer column line, and rhu of a value
   ≤ an integer is ≤ it. Wholly left gives 64h exactly, wholly right
   0, so V = 2048·w and coverage is exactly 0 or 255. This is the
   "no crack" property: rounding enters only pixels an edge crosses.
6. *Accuracy (R36).* A band piece is within 1/64 pixel, horizontally,
   of the exact segment at every height, so it moves at most
   128/8192 of a pixel's area; the two floors add under 4/8192. The
   per-segment term 129/8192 becomes 132/8192 (4.11 levels in place
   of 4.02); the vertex term is unchanged. The author's derivation;
   check 7 of R47 tests it.

As today, exactness along an edge holds for equal segments, not for
an edge shared as differently split segments.

**Ranges.** With R7's limits: h ≤ 32, w ≤ 2^21, |dx·(ya − y0)| < 2^42,
h·(c − xl)² < 2^47; R8's area bound becomes 2047·2^20 < 2^31. A
kernel needs none of the wide values: where w < 2^13 (a band piece
under 256 pixels wide) h·d² < 2^31 and the floor is one 32-bit
division, or `mulhi(h·d², ⌊(2^32 − 1)/w⌋)` plus one correction (equal
in all 1,073,348,640 cases [K]); beyond that, and for the row cut of
a long segment, schoolbook division in 32-bit unsigned operations
gives the same integers (0 wrong in 2·10^8 random inputs over the
whole range, no intermediate over 32 bits [K]). So the rule states
one formula, and 64-bit arithmetic is an implementation's choice. The
probe's kernel used `mulhi` alone below 2^13 and an exact floor in 64
bits above: two roundings (FU 7). `mulhi` alone differs from the
floor in 2.41% of cases [K], always by one.

**Error.** Against today's rule, as probed (the `mulhi` form):
coverage after the fill rule differs by at most 8 of 255 (9 on Tiger
at 1280 × 800) on 1.3 to 2.3% of listed pixels; a frame's pixels by at
most 6 to 9, on 1.5 to 12.9% of pixels, mostly by 1 [M, FU 7]. Against
the true line on Paris at 1280 × 800: both rules at most 7.5 of 255;
4.43% of pixels off by half a level or more under rule I, 4.63% under
today's [M, FU 7]. On 6,000 random polygons [K]: at most 8.05 levels
from the exact area (today's rule 9.22), 46.8% of crossed pixels off
by half a level or more (56.0%), at most 0.970 of the bound above.
The two rules agree exactly on a vertical edge and on any band piece
that crosses no column line, so axis-aligned rectangles do not change
[K]. Example 9.2's coverage becomes 84, 94, 11 and 104, 207, 193, 107,
17 (today 84, 96, 11 and 104, 207, 192, 104, 17; exact 83.5, 93.9,
10.5 and 103.6, 207.2, 193.3, 106.5, 17.2) [K].

**`cpu` and `simd`.** Both replace the walk of R24 to R26 (cuts,
ordering, pieces) by a loop over a segment's bands and each band
piece's pixels: one division a row line as now, one a crossed column
line in place of one a column cut, and no ordering. Storage,
accumulation, coverage and compositing do not change; `simd` already
keeps a raster as 16 × 16 tiles holding its coverage bytes. Their
speed under rule I is not measured; the same number of divisions and
contributions (0.998 of today's pieces on the random polygons [K])
suggests no large change [I]. Step pt1 measures it.

**Files that would change, for the owner's approval when the rule is
requested** (none by this draft): `spinext/SPEC.md` (R8, R24 to R26,
R36 and its derivation step 4, the reasons under P2, P4 and R35,
example 9.2 and any other example with a slanted edge);
`spinext/COUNTERS.md` (`pieces` is defined by R25);
the prototype in `spinext/spec-check/` and the fixtures made from it,
`spinext-testkit/fixtures/raster.json`, `frame.json` and
`fixtures-clip/frame-clip.json`; `goldens/goldens.txt`,
`goldens-flat.txt` and those of the 19 stored images that change,
regenerated from `cpu`;
`conformance/accuracy.rs` and `clips.rs` (the bound); `spinext-core`'s
`PIECE_AREA_BIAS` (2016 to 2047, still 12 bits) and the example in
`raster.rs`; in `spinext-metal`, the tests that pin the walk
(`model_narrow_walk.rs`, `gpu_narrow_walk.rs`, `model_items.rs`,
`gpu_items.rs`, `model_anchor.rs` and their shared modules). 34 test
files name pieces; step pt1 lists which of them pin values.

**What a frame guarantees.** R46 stands as written: a retained frame
and a full redraw give the same bytes, on every backend and by either
path, because every path computes the same integer function of
segment and pixel and P2 holds. That is why the two paths cannot run
side by side under different rules.

### 2. The sort-based path can compute rule I

**Conclusion: yes, by changing only what a segment emits. The keys,
the piece sort, the reduce, the pool and composite keep their form.
It gains almost nothing in speed there.**

Today `walk()` in `rasterize.metal` steps a cell run's row and column
cuts in order of parameter and packs each piece as (px, py, cover,
area), cover = yb − ya, area = cover·(la + lb); the sort orders keys
by pixel and the reduce sums them; composite takes V = 64·carry − area
(R31). R26 above is written in that same pair form: a band piece emits
one key per pixel it crosses with a nonzero pair, cover s·h on
pixel q and 0 on the rest, area as R26 gives it. The sums are then
R31's. What changes:

- the walk: a band's two row cuts from the cell run's anchor, as
  `anchored_cut()` gives them now, then one K a column line; no order
  test and no column cut;
- the key's area bias (2016 to 2047); the cell-run table for shallow
  segments, whose runs follow columns within a band.

Keys: 0.998 of today's pieces [K], so sort and reduce cost what they
do. Emit is 0.45 and 0.81 ms of a staged flush of 4.32 and 8.70 ms
(FU 9), so even a free emit gains under 10%. Cost: the walk, its
32-bit twin, the model's twin and their tests are rewritten; not
sized beyond that.

### 3. The per-tile path

**Conclusion: a raster is its slots; new fills are turned into slots
by a fixed sequence of dispatches, and every frame builds each surface
tile's z list and blends bytes. It differs from the probe in three
ways, all unmeasured: slots belong to rasters, not placements; bytes
are allocated by need; the staged segments are the only table the CPU
builds.**

| Stage | Does | Paris GPU ms, rule I [M, FU 7] |
|---|---|---|
| count | a thread a segment: for each tile row band it crosses, its tile columns (R24's row cut at the band's lines); one atomic add a record on the slot's count, and the band's cover on the carry of the next column | |
| scan, carry, kinds | prefix sums: record offsets; the carry along each tile row of the raster's box; each slot's kind, and a byte offset for edge and row-uniform slots only | |
| write | each record at an atomic rank in its slot's range | 1.57 and 2.91 for these three |
| coverage | a threadgroup a listed slot, 64 threads of 4 pixels: 64·carry plus the rule's contributions of the slot's records, then R32 or R33, one byte a pixel | 3.26 and 4.45 (today's rule: 5.64 and 8.96) |
| z list | per surface tile: count, scan, write of its keys, then a sort of each tile's run in threadgroup memory | 0.25 and 0.75 |
| blend | composite's group, clip and opacity handling (R37 to R40, R48), reading one byte a key and pixel | 1.14 and 2.76 |

- **Slots belong to rasters.** A slot is a tile of the raster's own
  grid, as `simd`'s raster tiles are, so instances share them and a
  kept raster serves any whole-pixel offset (P2). The blend maps a
  surface pixel to a raster pixel and finds its slot through the
  raster's slot table: one more read a key and pixel than the probe's
  surface-aligned slots, not timed.
- **Bytes by need, and the solid mark.** A slot's word is empty,
  solid, or a byte offset. Solid slots hold no bytes and the blend
  takes 255. Row-uniform slots (147 and 752 on Paris, a horizontal
  edge crossing a tile [C, FU 10]) keep bytes. An opaque solid key
  may start a tile's blend (R41), as the opaque skip does today.
- **Tables.** The count's items are the segments already staged for
  each new fill (16 bytes and a fill word, design/007), in the
  raster's grid; the per-placement item list and slot table of the
  probe (2.8 and 3.3, 0.9 and 2.7 ms of CPU) are not built, and the
  rest of its 10.8 and 14.3 ms is the concatenation the staging
  already does [I]. A fill prepared on the GPU (design/017) feeds
  count the same way.
- **Sizes.** Records are scratch, sized by a CPU bound a segment
  (tile columns plus tile rows crossed, plus one), as the piece bound
  is today; a batch over the capacity is cut into chains; a kernel
  clamp and an error bit stay. There is no retry.
- Damage: the blend runs on 16-pixel tiles and writes only D_T
  through the frame's damage mask, so R42 to R45 hold as written.

### 4. What is kept between frames

**Conclusion: (b), coverage bytes for the slots that need them, with
the solid mark. It is the only option in which a frame that makes no
raster does no coverage work, and on Paris it holds no more than the
pool does. Every time below except zoom is inferred.**

| | (a) segments only | (b) bytes a slot (pick) | (c) compact rasters from slots | (d) both paths |
|---|---|---|---|---|
| Zoom, fractional pan | all stages | all stages | all, plus a pass that turns V into entries, unbuilt | either |
| Pan by whole pixels | all stages: 6.25 and 10.92 against today's 3.05 and 6.72 | z list and blend: 1.4 and 3.5 [I] | today's composite: 3.05 and 6.72 | either |
| Scroll, a few new lines; typing one glyph | all stages | the new fills' count to coverage, then z list and blend | the same, then composite | chosen a raster at a time |
| Kept, Paris | 17.5 and 19.6 MB of segments [C] | 27.3 and 53.9 MB (29.1 and 65.8 without the mark) [C, FU 10] | 27.7 and 72.2 MB of entries [C] | the sum for whatever each holds |
| Kept, Tiger | 0.75 and 1.17 MB | 1.47 and 4.14 MB (2.35 and 11.47) | 1.85 and 4.94 MB | |
| Kept, text at 14 px, 1280 × 800, a fill a glyph | 0.38 MB | 2.9 MB counted a placement (3.9 without the mark); a raster's slots are shared by its instances, 864 fills for 5,518 instances, so less, not counted | not in a committed table | |
| New machinery | none kept | a coverage pool under design/014's timeline | the pass above; the pool as today | both pools |

- The present pool's figures are entries at 16 bytes, row tables left
  out; its capacity is 128 and 256 MiB on Paris (VF 3.8). The marker
  is worth 6% and 18% of written slots on Paris, 37% and 64% on
  Tiger, 26% to 55% of bytes on text pages (the background) [C].
- Not allocating the untouched slots of a box is the larger saving on
  Paris: 47.0 and 162.9 MB as the probe allocates against 29.1 and
  65.8 [C].
- (a) makes every retained frame pay for coverage; it fits a client
  whose every frame is new. (c) keeps today's composite and so gives
  up the blend's lower time. (d) is section 5.
- A mixed frame is the sum of its parts in (b): new fills pay count to
  coverage, every instance pays z list and blend.

### 5. The fate of the present path

**Conclusion: it stays the default and is not touched until the owner
decides on the rule. If the rule is adopted both paths compute it. The
sort-based path is retired, chosen at start, or chosen a raster at a
time, by one judged comparison.**

- Under different rules the two paths cannot both make rasters: R46.
  Under today's rule they already agree (0 differing pixels, FU 7).
- **The measurement:** with the per-tile path built behind a renderer
  setting, `compare` of the setting off against on, 16 runs, the
  groups `bench`, `bench-second`, `text` and the multi-app scenes.
  *Retire* the sort-based rasterize path if no `frame_wall` row is
  established slower with its interval wholly above 1.03 and no
  `bytes` row is above 1.25. *Choose a raster at a time* only if the
  slower rows share a property the CPU knows before rasterizing.
  Otherwise *keep both*, chosen at start.
- **What keeping both costs:** `rasterize.metal` (1,293 lines), the
  piece sort's use, the pool's kernels and their model twins (about
  1,400 lines), some 20 test files, and the emit rewrite of section 2.
  Retiring it removes the kernels that need a subgroup width of 32
  for pieces; the frame's key sort goes with the z list.

### 6. What the probe left out

| Left out | This design | Known how |
|---|---|---|
| Per-frame tables (10.8 and 14.3 ms of CPU) | not built: section 3, "Tables" | inferred; pt0 measures |
| Group clips | the blend's clip branch, ported from composite, reading the clip raster's bytes | ported, never run: no probe scene has a clip |
| Even-odd fills, open fills | R33 in coverage; a row's cover right of the box kept a row, as `simd` does | not run |
| More than 2,048 keys in a tile | the in-tile sort handles 2,048 (16 KB); a longer run is sorted in runs and merged in at most 9 more passes over the flagged tiles, a fixed count that does not grow with items | unbuilt; the deepest tile seen is 161 keys (Paris), 9 on text [C] |
| Overflow and retry of the record buffer | none: the CPU bound of section 3 | bound not checked for tightness |
| Two frames in flight | z counts and lists a frame slot, two slots, as frame tables are; a raster's bytes carry design/014's values (ready-at, learned size, fold on release) | designed by analogy, nothing run |
| A buffer over 128 MiB | by content the bytes fit (53.9 MB); by capacity they do not at 2048 × 2048, since the CPU can only bound slots by a box's tiles (636,353 slots, 163 MB). Q6 | counted |
| A raster's value | bytes cannot answer `raster_value()`: a per-tile raster is checked by its coverage at every pixel. Conformance check 2 would gain that form (OQ-51) | |

### 7. Hardware (D-103)

**Conclusion: the per-tile path asks less of a mobile GPU than the
present one in features, and nothing is known of its speed there.**

- **Assumed of Apple GPUs:** fast contended atomic adds (count's
  record counts, carries and ranks: a mean of 10 records an edge slot
  on Paris, at most 315 [C]); cheap threadgroup memory with barriers
  (the z sort, 16 KB, a barrier a step); one buffer of any size;
  32-bit `mulhi`; unified memory.
- **Mali at a subgroup width of 16:** no subgroup operation is used,
  so the width does not matter. Arm's guide advises small shared
  memory and few barriers; the z sort leans on both, unmeasured.
  Core Vulkan guarantees 128 invocations a group and 16 KB: the
  coverage group (64 threads) fits, the z sort is at the limit, and
  the probe's 1,024-thread scan must shrink.
- **PowerVR with 128 MiB bindings:** Q6. Reports of wrong compute
  output when scratch memory is reused between dispatches bear on the
  record buffer; exact integers are what would catch it (VF 5).
- **64-bit integers** (absent in about half of recent Android
  reports): under Q1's pick the rule needs none. `mulhi` is an
  optimization, not a need.
- Buffers whose order atomics decide (records, lists) compare only as
  sets; results stay exact (VF 5.2).

## Checks

Run on the CPU for this design, in a scratch directory, not in the
tree; pt1 commits their like.

- A Python reference of rule I and of R24 to R26: 6,000 random closed
  polygons of 3 to 7 vertices on the 1/32 grid in boxes of 1.25 to 20
  pixels; 986,418 pixels, 110,825 crossed by a non-horizontal segment.
  Shuffled order, shifts of −50 to 49 pixels, each segment reversed,
  a split along a chord, covers summing to zero a row: all equal. On
  the 875,593 other pixels V equals the exact integral. Exact areas
  in rationals.
- 20,000 vertical segments, 3,000 rectangles and 200,000 segments
  crossing no column line: the two rules' raster values equal.
- 4,000 segments up to 2^21 subpixels wide and 1 to 100 high, or long
  and steep (13.6 million contributions): |area| ≤ 2047, T left of q
  is 0 or 1, and V from the pairs equals the sum of s·T.
- A C program: every h in 1..32, w in 2..8191, d in 1..w − 1 for the
  `mulhi` form; 2·10^8 random (h, d, w ≤ 2^21) and (dx, a, dy) with
  ties and extremes for the 32-bit forms.

## Steps

The present path is the default throughout. pt0 and pt1 are probes
under D-92's terms: on a branch off `spinext`, never merged.

| Step | Does | Must pass |
|---|---|---|
| pt0 | The probe rebuilt on `spinext` with n1 to n3, changed as section 3: slots a raster, bytes by need, the mark, bytes kept across frames. Coverage kernels: today's rule, rule I (floor), the probe's `mulhi` form. Frames: zoom, move and fractional pan of `bench` on Tiger and Paris at both sizes; full, retained, typing and scroll of design/020's `text` pages at 14 px, a fill a glyph and a fill a line. Rows: GPU ms to pixels by stage, CPU ms a frame by table, bytes held; the present pipeline in the same command, at a timing gate | today's-rule kernel: 0 pixels differ from the present pipeline on every frame; rule I: every listed pixel equals a CPU reference; hashes equal over three runs and with items shuffled; each run on AC power in the high power mode |
| pt1 | CPU only: rule I in Rust beside `cpu`'s rasterizer; the properties of section 1 at R7's extremes; `cpu`'s and `simd`'s rasterize time under each rule on the corpus; which goldens' hashes change; which tests pin piece values | every property holds; the lists are complete against a grep |
| pt2 | A report, each prediction against its row, and the requests it supports: the rule (with section 1's file list), what is kept, the present path | |

Later steps, each needing the owner's decision first and tests before
it (D-19): the rule in `SPEC.md`, the prototype, fixtures and `cpu`;
`simd`; the sort-based emit; the per-tile kernels behind a setting,
making rasters, then the blend, then the pool and timeline, then long
lists; the judged comparison of section 5.

## Predictions

Read in pt0, each against the present pipeline in the same run.

| | Figure | False if |
|---|---|---|
| 1. Move frame, Paris, GPU ms to pixels | 1.4 to 2.2 and 3.5 to 5.0 [I: stage rows plus the slot-table read] | above 0.85 of the present at either size |
| 2. Zoom frame, Paris, rule I, slots a raster and bytes by need | 6.2 to 7.0 and 10.9 to 12.0 | above 1.0 of the present at 1280 × 800 or 0.85 at 2048 × 2048 |
| 3. Rule I against today's rule in the per-tile path, zoom, to pixels | 0.73 and 0.72 on Paris, 0.82 and 0.86 on Tiger [M, FU 9] | above 0.85 on Paris at either size |
| 4. The floor form's coverage stage against the `mulhi` form's | within 1.10 (3.26 and 4.45 ms) | above 1.10 |
| 5. CPU a zoom frame for the per-tile path's tables | no more than the present path's queueing and flush work [I] | `frame_cpu` above 1.05 of the present |
| 6. Typing one glyph on a text page | within 0.1 ms of the present frame's GPU time [I: about 10 dispatches against a chain's 45] | slower by more than 0.1 ms |
| 7. Bytes kept, slots a raster | Paris and Tiger as section 4; text under the per-placement count | above 1.25 of the present pool on any scene |
| 8. `cpu` rasterizing under rule I (pt1) | 0.8 to 1.2 of today's [I] | above 1.25 |

**What would support requesting the rule:** 1, 2, 3 and 6 all hold.
If 1 holds and 3 fails, the per-tile path is worth building under
today's rule with no change to `SPEC.md`. If 1 fails, the case rests
on zoom frames and on a port, and is not made on speed.

## Testing plan

pt0 and pt1 are checked by their must-pass lines. If the rule is
adopted: `cpu` first against regenerated fixtures and the prototype;
every existing conformance check unchanged in form (check 7 with the
new constant); `simd` and both `metal` paths byte for byte against
`cpu`, per stage where a buffer's order is fixed and as sets where
atomics decide it; mutations on the CPU model only, never in a kernel.

## Portability notes

All of it is inside Spinext. Nothing in Shapeland's scene graph or
renderer boundary changes, and no Vello or Forma type is involved.
The rule and the pure-logic crates stay free of Apple-only
dependencies; section 7 states what is Apple's.

## Alternatives considered

- **Float coverage** (0.57 and 0.53 of the present on Paris): bytes
  differ run to run on one GPU; no exact oracle for a port. D-109.
- **The per-tile path under today's rule:** no change to `SPEC.md`;
  ties the present path on zoom (1.19 and 1.00). Kept as pt0's
  comparison and as the fallback named under "Predictions".
- **The probe's two roundings** (`mulhi` below 2^13, floor above):
  measured, but puts a machine operation and a width threshold into
  the rule. Q1 (b).
- **Cutting wide band pieces** at column lines 128 pixels apart so
  every piece is narrow: 32-bit with no long division, more rule
  text, today's error on those pieces. Q1 (c).
- **Rounding to nearest in R25:** no cheaper; the floor is what a
  division or a corrected `mulhi` gives directly.
- **V as the raster value in place of (cover, area):** would rewrite
  R27 to R31 and the pool's format for no change in pixels.

## Open questions introduced

- **OQ-55 — What a per-tile raster's conformance is:** its coverage
  bytes, or a raster value recomputed for the test.
- **OQ-56 — A coverage pool in pages under a 128 MiB binding:** page
  size, how the blend selects a binding, what it costs.

## Questions for the owner

**Q1. Rounding where a band piece crosses a column line.** (a) The
exact floor at every width (pick): one formula; 32-bit operations
suffice [K]; one correction a column line more than the probe's
kernel, unmeasured (prediction 4). (b) As probed: measured; two
roundings and a threshold in the rule. (c) Wide pieces cut: no long
division; more text; larger error on wide pieces.

**Q2. What is kept.** (a) Segments only. (b) Bytes for the slots that
need them, with the solid mark (pick). (c) Compact rasters made from
slots. (d) Both paths' forms, a raster at a time. Section 4.

**Q3. The sort-based path.** (a) Default until a judged comparison;
rewritten to rule I if the rule is adopted (pick). (b) Retired with
the rule, before any comparison: least code, and the port loses the
fallback that is measured. (c) Kept on today's rule: possible only
if the per-tile path keeps today's rule too.

**Q4. Order.** (a) pt0 to pt2 first; the rule is requested with their
figures (pick). (b) The rule approved now, pt0 alongside: sooner by
the probe's length; the goldens change before any frame but zoom has
been timed.

**Q5. A tile with more than 2,048 keys.** (a) Runs merged in a bounded
number of passes (pick). (b) An error under R7: simplest, and a limit
the present path does not have. (c) Such a frame takes the present
place, key sort and segment stages: keeps the subgroup sort alive.

**Q6. The 128 MiB binding.** (a) A slot reference keeps bits for a
page now; one buffer on Metal; paging built at a port (pick).
(b) Pages built from the start: a cost on Metal for no gain there.

## What approval covers

This draft's direction and the picks on Q1 to Q6 as the basis for the
probe; steps pt0 to pt2 on branches that are never merged, with GPU
runs at timing gates. Not covered: any change to `SPEC.md`,
`COUNTERS.md`, a golden, a fixture, a protected test or a kernel on
`spinext`; any later step.

## Not known

- Every frame of the per-tile path but one zoom frame a scene; every
  text page; anything off one Apple GPU.
- Whether a zoom frame's GPU saving reaches `frame_wall`: preparation
  is 43 to 46 of 62 to 75 ms, and design/019 already runs part of the
  flush under it.
- The present pipeline with n3, and with whatever follows it.
- The blend's cost with slots off the surface's tile grid; the cost
  of contended atomics as slots fill; long lists; clips.
- `cpu`'s and `simd`'s speed under rule I; how many goldens change.
- How often real scenes have segments with |dx|·dy ≥ 2^30 or band
  pieces 256 pixels wide: none in Tiger and Paris at these views; a
  diagonal longer than about 1,024 pixels is one.
