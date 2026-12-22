# Spinext GPU scaling: measurements after the findings

Follows [spinext-gpu-scaling-findings.md](spinext-gpu-scaling-findings.md)
(its section 8, items 1, 2 and 4). All runs on 2026-12-21 at a timing
gate: no agent building or using the GPU, one command at a time
(13:55:23 to 15:53:02 PST). Tables: `spinext-gpu-scaling-probe/data/`
and `spinext/reports/data/n1-bench/`.

## 1. The real flush against the staged sum: the GPU's performance state

Section 6 of the findings left the gap unexplained. Run `flush-scenes-4`
(two runs, `data/flush-scenes-4/{a,b}`) settles it. Paris, rasterize
flush, GPU ms, the two runs:

| | 1280 × 800 | 2048 × 2048 |
|---|---|---|
| Staged, back to back | 7.3 / 7.3 | 15.3 / 15.4 |
| Staged, after 5 ms asleep | 14.4 / 16.2 | 27 to 34 (5 to 100 ms) |
| Staged, after 50 ms of a spinning thread | 13.9 / 13.3 | 21.3 / 21.6 |
| Real flush in a frame | 13.6 / 13.6 | 19.6 / 19.7 |
| Real flush after about 4 ms of GPU load | 12.0 / 13.2 | |
| Real flush after about 14 ms of GPU load | 7.5 / 7.6 | 16.0 / 15.7 |

- The same dispatches cost up to 2 times more (2.8 on Tiger at
  2048 × 2048: 1.59 against 4.3 to 4.4 ms) when the GPU has been idle.
  Under 5 ms of idle is enough with the thread asleep; a spinning thread
  holds full speed for about 20 ms.
- About 10 ms or more of GPU load restores the staged figure. 4 ms does
  not.
- Inside a frame the first chain's emit stage carries most of it: 6.9
  to 7.4 ms against 2.75 staged (1280 × 800).
- The other candidate of section 6, the pool writing fresh memory, is
  not needed to explain the gap: warming alone closes it at both sizes.

What follows from it: a frame's GPU time depends on what the GPU did in
the 10 to 20 ms before, so (a) starting the flush while the CPU still
prepares (design/019) should gain more than its overlap alone, (b) a
keep-alive load is a candidate (OQ-45), and (c) back-to-back timing
understates a paced application's GPU time, which the paced blocks of
design/019 and the application blocks measure.

## 2. The atomics change (n1): faster, merged

`compare` of the commit before against n1 (`spinext/reports/data/n1-bench`,
16 runs a side, `bench`, ended 15:49:41). Whole-frame time, after ÷
before, with the 95% interval:

| Block | Before, ms | After, ms | Ratio |
|---|---|---|---|
| Tiger 1280 × 800 zoom | 2.68 | 2.46 | 0.920 [0.914, 0.930] |
| Tiger 2048 × 2048 zoom | 5.50 | 4.78 | 0.868 [0.849, 0.911] |
| Paris 1280 × 800 zoom | 66.33 | 65.35 | 0.985 [0.957, 1.031], not established |
| Paris 2048 × 2048 zoom | 80.62 | 75.69 | 0.939 [0.917, 0.992] |
| Paris 1280 × 800 deep zoom | 12.00 | 11.68 | 0.973 [0.955, 0.993] |
| Paris 2048 × 2048 deep zoom | 13.80 | 13.51 | 0.979 [0.968, 0.989] |

- GPU time of the frame's command buffer: Tiger 0.82 to 0.89 of before;
  Paris 2048 × 2048 zoom 26.86 to 22.42 ms (0.835 [0.767, 0.982]); Paris
  1280 × 800 zoom 15.98 to 14.73 ms, not established. The Paris intervals
  are wide because of section 1: the flush's time swings with the GPU's
  state from run to run.
- No whole-frame row is slower. Move frames, which make no rasters, are
  unchanged (0.997 to 1.016, none established).
- Small stage rows read slower with tight intervals: key sort and
  segment by about 0.01 ms, composite by 0.02 ms on the deep zoom and
  by 0.3 ms on one Paris block (fracpan at 1280 × 800, 2.08 to 2.38 ms).
  n1 touches none of those kernels; a shorter flush ahead of them leaves
  the GPU less warmed is the likely reading, not tested.

## 3. Cell runs per tile (D2): not competitive as an exact kernel

Quiet run `d2-variants` (`data/d2-variants`, one run, ended 15:53:02).
GPU ms for every edge key of a first zoom frame, tile 16:

| Form | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Accumulate in the tile's threadgroup | 1.77 | 5.84 | 29.9 | 83.6 |
| Eight fills a round of barriers | 1.49 | 6.10 | 18.1 | 53.1 |
| One pixel a thread | 3.18 | 9.25 | 44.5 | 118.1 |
| Barriers only | 0.01 | 0.03 | 0.08 | 0.15 |
| Piece loop removed | 0.10 | 0.22 | 1.50 | 2.80 |
| Barriers removed, work kept (not a correct kernel) | 0.74 | 1.78 | 9.7 | 23.8 |
| Today: rasterize flush + composite | | | 9.7 | 19.9 |

- The quiet figures equal the busy-machine smoke values within 1%.
- The best correct form is 1.9 and 2.7 times today's cost on Paris.
  Even with its barriers removed the walk alone only ties today's whole
  flush and composite.
- The cost is the exact walk of cell runs into pieces (64-bit steps and
  a division a cut, `d2-kernel-audit.md`), done by a few threads of each
  group while the rest wait. Today's emit stage does the same walk with
  every thread busy.
- So option D2 of section 7 is withdrawn in the form measured: its
  predicted gain (0.3 to 2.7 and 1.2 to 7.2 ms) rested on an accumulate
  cost of 0.6 to 1.9 and 1.9 to 6.4 ms, and the measured cost is 10 to
  15 times that.

Not measured, and what would reopen it: a walk without the division
(N2 of section 7), which would also speed today's emit stage; or a
relaxed exactness rule for `metal`, which the spec does not allow and
which is the owner's call.

## 4. A closed form per tile, byte equality relaxed (preliminary)

Section 3's exact forms replay the spec's walk. Run `d2-float`
(`data/d2-float`, one run, 31 samples a row, 17:08 to 17:13 PST on a
machine other agents were using; the exact rows repeat the quiet run
within 3%) adds variants that do not: each pixel thread loops over its
key's records (one per run and tile: the run's part of its segment on
the true line, clipped to the tile's rows) and takes the area in closed
form, as the compute Vello's `fine` does. No threadgroup memory, no
barriers, no walk. GPU ms for every edge key:

| Form | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Best exact (eight fills a round) | 1.49 | 6.12 | 18.2 | 53.7 |
| Float, Vello's formula, 4 pixels a thread | 0.09 | 0.12 | 1.12 | 1.43 |
| Float, a better-conditioned formula, 4 pixels a thread | 0.10 | 0.13 | 1.25 | 1.59 |
| Float, 1 pixel a thread (conditioned) | 0.11 | 0.17 | 1.64 | 2.27 |
| 32-bit fixed point, 1 pixel a thread | 0.17 | 0.30 | 2.82 | 4.12 |

- 3.4 to 4.0 ps a (pixel, record) evaluation in the fastest form; 309
  and 420 million evaluations on Paris. 15 to 35 times faster than the
  best exact form.
- **The fixed-point form is order-independent**: each (record, pixel)
  term is a pure integer function, summed with wrapping adds, so the
  kernel equals itself whatever the order of records (its output hash
  repeats). It is 2 to 3 times slower than float.
- **Distance from the spec's exact value**, in levels of 1/2048 of a
  pixel, per key and pixel before the winding rule: at most 89 to 97
  (11 to 12 of 255); 92.3 to 94.6% of pixels equal; 3.3 to 5.3% differ
  by 4 levels or more.
- **That distance is the spec's own rounding, not the kernels'.** The
  same closed form in f64 over the walk's own cut points equals the
  exact value at every pixel; over the true line it has the kernels'
  histogram. Against that f64 true-line value the float kernels are off
  by at most 1 level (0.008 to 0.026% of pixels) and the fixed one by at
  most 3. The walk rounds each cut to a whole subpixel; a closed form on
  the true line cannot reproduce that without replaying the walk.
- Vello's formula cancels badly for near-vertical edges off any grid;
  on these scenes it loses nothing, because Spinext's points sit on the
  1/32 grid (R2).

**Not in those figures**, each needed before a comparison with today's
9.7 and 19.9 ms (flush plus composite, Paris): building the records on
the GPU (here on the CPU, untimed; scaled from the staged flush by
records over pieces, about 2.5 and 3.6 ms [estimate]); the incoming
cover of a tile from segments left of it (a prefix a fill and tile row,
as Vello's `backdrop`); tiles wholly inside a fill; the winding rule,
blending and output (today's composite alone is 2.0 and 4.5 ms); the
kept raster pool and move frames. A rough total on those estimates is
5.6 to 6.1 against 9.7 ms and 9.5 to 10.4 against 19.9 ms, before the
backdrop and interior work. Records grow 1.36 times between the two
sizes where pieces double.

What it means for the options: the cost of the per-tile form was the
walk, not the tiles and not byte equality as such. Two rules would
admit it: `metal` within a bound of the CPU backends (the bound is
about 12 of 255 a key, the spec's own rounding), or a different exact
rule, a pure integer function of segment and pixel such as the
fixed-point form, which every backend could compute alike. Either
changes `SPEC.md` and is the owner's call. Next measured: the records
and the backdrop built on the GPU and timed with the coverage in one
command buffer, and the difference after the winding rule in output
levels.

## 5. The spec's rule evaluated directly, and the whole per-tile path

**The exact form needs no walk.** R24's cut points are closed forms, so
a thread that owns a pixel can take the segment's cuts on that pixel's
own grid lines and nothing else. Variant `pixel_exact_direct` (run
`d2-direct`, 17:33 to 17:38 PST, preliminary) does that: at most 4 rhu
divisions a (pixel, record), 1.75 a pixel with 4 pixels a thread, all in
32 bits on 100% of these scenes' records (|dx|·|dy| < 2^30). It equals
the exact walk at every (key, pixel) of all four scenes. GPU ms, the
coverage of every edge key:

| Form | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Exact, walk replayed (eight fills a round) | 1.49 | 6.13 | 18.1 | 53.0 |
| Exact, direct, 4 pixels a thread | 0.59 | 0.97 | 8.13 | 12.39 |
| Fixed point (not the spec's value) | 0.17 | 0.30 | 2.82 | 4.12 |
| Float, Vello's formula | 0.09 | 0.12 | 1.13 | 1.43 |

**The whole path on the GPU** (run `d2-relaxed`, 18:37 PST,
preliminary, 31 samples): from the frame's segments and placements to
8-bit coverage a (placement, pixel) after the fill rule, in one command
buffer. Stages: clear; count (a thread an item, one count a column of
each tile row band the segment crosses, and the band's integer cover
added to the carry of the next column); scan; carry (a prefix along
each box row, the part Vello's `backdrop` plays, exact); write (a
16-byte record, the segment's end points, at an atomic rank); coverage
(a threadgroup a slot, exact direct or float over the same records,
plus the carry, then R32 and R33). Tiles wholly inside a fill are slots
with a carry and no record. GPU ms:

| | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Whole, exact coverage | 0.82 | 2.53 | 9.21 | 18.30 |
| Whole, float coverage | 0.34 | 1.08 | 3.36 | 6.88 |
| clear | 0.08 | 0.44 | 0.67 | 2.02 |
| count + scan + carry + write | 0.16 | 0.30 | 1.42 | 2.42 |
| coverage, exact | 0.56 | 1.72 | 7.09 | 13.87 |
| coverage, float | 0.10 | 0.35 | 1.26 | 2.44 |
| Today: rasterize flush + composite | | | 9.7 | 19.9 |

- **Exact output is the spec's**: 0 of 47.0 and 162.9 million
  (placement, pixel) values differ on Paris (edge, interior and empty
  slots), and its coverage hash is the same over three runs and with
  the items shuffled, although the records' order within a slot is not
  repeatable: the sums are integers.
- **Float output**: at most 8 of 255 after the fill rule (7 on Tiger
  1280), 2.9 to 4.6% of edge-slot pixels differ, interior and empty
  slots equal; its hash differs run to run (float sums follow the
  atomic order).
- Items grow 1.12 times and records 1.27 times between the two Paris
  sizes; slots 3.5 times, 38% and 60% of them empty (the placement's
  rectangular tile box), which is what clear pays for.

**Not in those figures:** blending in z order with groups and clips,
and the surface write (today's composite alone: 2.0 and 4.5 ms); the
list of placements a surface tile in z order; the CPU's frame tables;
a bound and a retry for the record buffer; and move frames, which today
skip the flush and here would pay the path each frame. On those, the
exact path is 11.2 and 22.8 ms against 9.7 and 19.9 [estimate]: no gain
as built. The float path is 5.4 and 11.4 [estimate].

**What decides it next:** the exact coverage kernel recomputes cuts for
every pixel (25 to 39 ps an evaluation against 4.5 to 7 for float). A
record's 16 row-band entries and 17 column cuts taken once a tile, in
threadgroup memory, would leave each pixel only compares and adds:
about 33 divisions a (record, tile) in place of up to 4 a (record,
pixel). If that brings exact coverage near the float kernel's 1.3 and
2.4 ms, the per-tile path is a gain with the spec unchanged.

## 6. Cuts taken once a tile, a cheaper clear, a list of slots

Run `d2-relaxed2` (2026-12-21, about 19:15 PST, preliminary, 31
samples; the rows of section 5 repeat within 1%, Paris 2048's exact
whole within 3%).

**Sharing the cuts loses.** A record's cuts on the tile's 17 row lines
and 17 column lines, taken once into threadgroup memory (34 rhu a
record, chunks of 32 to 160 records, three barriers a chunk), then a
pixel loop with no division: equal to the spec everywhere, and slower.
Coverage stage, GPU ms:

| Coverage kernel | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Direct, 4 pixels a thread, over the slot list | 0.47 | 1.03 | 6.81 | 10.98 |
| Cuts once a tile, 4 pixels a thread | 0.57 | 1.17 | 8.82 | 13.97 |
| Cuts once a tile, 1 pixel a thread | 1.14 | 2.33 | 22.55 | 32.55 |
| Row chains accumulated in threadgroup atomics | 0.94 | 3.02 | 14.96 | 28.87 |
| Float, over the slot list | 0.08 | 0.17 | 1.13 | 1.67 |

The divisions were not the cost: the fill of the cut tables alone is
0.35 ms on Paris 1280 and the pixel loop alone 8.3. What an exact
pixel pays for is R25's and R26's comparisons and classification of
the chain's parts, 25 to 39 ps an evaluation against 4.5 to 7 for the
float form's four operations.

**Clear and empty slots.** A blit fill in place of atomic stores:
0.03 and 0.13 ms on Paris in place of 0.64 and 2.02. A list of the
slots that have a record or a carry (one thread a slot, an atomic
append, then an indirect dispatch): 0.10 and 0.39 ms, skipping 38% and
60% of Paris's slots.

**The whole path to 8-bit coverage, GPU ms:**

| | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Exact, section 5's | 0.82 | 2.52 | 9.21 | 17.75 |
| Exact, blit clear and slot list | 0.69 | 1.49 | 8.41 | 13.89 |
| Float, blit clear and slot list | 0.30 | 0.61 | 2.73 | 4.60 |
| Today: rasterize flush + composite | | | 9.7 | 19.9 |

With blending (read from today's composite: its key walk, stacks,
blend and store kept, its entry walk replaced by a byte read; 1.5 to
2.0 and 3.5 to 4.5 ms [estimate]) and a per-tile list of slots in z
order (0.2 to 0.3 ms [estimate, from today's key sort]): exact about
10.7 and 18.7 ms against 9.7 and 19.9, float about 5.0 and 9.4. **The
exact per-tile path ties today's; a gain needs a cheaper coverage
value than R24 to R26 define.** From section 4's ratio (fixed point at
0.35 to 0.33 of the exact direct kernel's time), an integer rule of
that kind would put the whole path near 6.2 and 11.4 ms [estimate].

**Move frames** (by reasoning): coverage under R24 to R26 does not
change under a pan by whole pixels, so a placement's coverage bytes,
kept in its own tile grid, serve a pan with no count, write or
coverage; only blending runs, each pixel reading the placement-local
slot it falls in (today's composite indexes entries the same way).
What it keeps is a byte a pixel of every slot: 47 and 163 MB for
Paris's 50,620 placements.

## 7. Where the ranking of section 7 stands

1. The unexplained flush: explained (section 1).
2. Atomics: built, faster, merged.
3. Early flush (OQ-43): design/019, approved; in build.
4. D2: withdrawn in the form of section 3 (the walk replayed); open
   again as section 5's path: exact with the spec unchanged it ties
   today's (section 6); under a changed rule (section 4) it is about
   1.6 to 2.1 times faster [estimate]. The slope (time per piece × pieces per
   pixel of scale) is unchanged by anything above; N2 is the next
   kernel item, and it lowers the constant, not the slope.
