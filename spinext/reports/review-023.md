# Review of design/023 (a per-tile path under an integer coverage rule)

Reviewed: `design/023-spinext-per-tile.md` at `a4a965a` (Status: Draft, 565 lines), against
`spinext/steps/d023.md`, D-92, D-100, D-103, D-105, D-109, the GPU scaling follow-up (FU) with
its probe and data, the Vulkan findings (VF), `spinext/SPEC.md`, the kernels on `spinext`, and
the tables behind `spinext/reports/flush-overlap.md` (`data/019-bench`, side B).
CPU only; nothing timed. Marks: [R] read at the place cited; [C] computed here by programs
written before the writer's were read; [I] inferred here.

## (a) Verdict

**Ready after listed fixes: 8 must-fix, 9 smaller.** Rule I is sound: every property the text
claims for coverage held in my own derivation and under my own tests, and 32-bit arithmetic is
enough at every width. "Not yet" is the right answer on the rule.

The faults are in the case around it. The first page uses frame times that no longer exist; it
credits the rule with gains that belong to the path; the probe as specified does not time the
one thing the decision needs; and the section on the sort-based path misses a real difficulty.
No pick is overturned. Q3 needs its cost restated.

## (b) Must fix

### M1. The first page's frame times are from before design/019, and the overlap changes what the gain is worth

Evidence. The Summary and Context use zoom frames of 62.0 and 74.5 ms. On `spinext` they are
55.8 and 63.9 (`bench`), and 26.0 and 31.7 (`bench-second`) [R]. More important, the raster work
now runs under the CPU's preparation. Side B, Paris zoom, ms [R]:

| Block | `frame_wall` | `gpu_flush` | `early_window` | Flush not hidden | Passes after it |
|---|---|---|---|---|---|
| `bench` 1280 × 800 | 55.81 | 7.70 | 8.88 | none | 5.36 |
| `bench` 2048 × 2048 | 63.92 | 12.53 | 17.88 | none | 9.33 |
| `bench-second` 1280 × 800 | 25.95 | 7.37 | 6.87 | 0.50 | 3.82 |
| `bench-second` 2048 × 2048 | 31.66 | 9.61 | 7.67 | 1.94 | 7.51 |

Split the probe's gain the same way (FU 7 and 9, first run on n2, ms, staged) [C]:

| Paris | Raster part: present, rule I, per-tile today's rule | Frame part (z list and blend): present, per-tile |
|---|---|---|
| 1280 × 800 | 4.33, **4.83**, 7.15 | 2.87, 1.38 |
| 2048 × 2048 | 8.73, **7.36**, 11.69 | 6.54, 3.51 |

At 1280 × 800 rule I's raster part is *slower* than the present flush. The whole gain there is
the blend's, and the blend does not depend on the rule.

What it would mean in `frame_wall` [I]. The low figure takes the probe's staged times as they
are; the other scales them by how much slower the present stages run inside a frame.

| Block | Per-tile, rule I, saves | Per-tile, today's rule, saves |
|---|---|---|
| `bench` 1280 × 800 | 1.5 to 2.8 ms (3 to 5%) | 1.5 to −1.1 ms |
| `bench` 2048 × 2048 | 3.0 to 4.3 ms (5 to 7%) | the same |
| `bench-second` 1280 × 800 | 1.1 to 2.0 ms (4 to 8%) | 1.7 to −2.8 ms |
| `bench-second` 2048 × 2048 | about 5 ms (16%) | 0.2 to 0.9 ms |

This assumes that the per-tile raster stages can be committed early as chains are, which section
3 does not say, and equal CPU time. If they cannot, the path loses on every row above.

Fix. Replace the times. Add the first table and an estimate like the last, marked inferred. Say
in section 3 how count to coverage is cut into early commits (design/019). Name the frames where
raster time is still exposed, since they are where the rule can pay: `bench-second`,
`crossing-back-in` (flush 9.3 and 11.7 ms against windows of 3.4 and 3.0, in frames of 19.8 and
23.5), and Tiger's zoom (no early flush in `bench`).

### M2. The first page mixes what the rule buys with what the path buys

Evidence. "The rule's gain on Paris is 1 to 4 ms" is the gain of rule I *and* the per-tile path
over the present path. The rule's own gain is rule I against today's rule in the per-tile path:
2.3 and 4.3 ms of staged GPU time (8.55 to 6.25, 15.20 to 10.92), all of it in coverage. After
the overlap it is worth nothing on `bench` at 2048 × 2048, 0 to 4 ms at 1280 × 800, and on
`bench-second` 0.3 to 4 and 4 to 5 ms [I, M1's two estimates].
A pan by whole pixels makes no raster, so its gain is the same under either rule. It is also the
largest relative gain in the document (about 1.5 of a 4.4 ms frame, 3.0 of 8.1, before M4). Yet
the Summary gives "no pan frame has been timed" as a reason to hold back *the rule*, and
prediction 1 (pan) is a condition for requesting it.

Fix. Two rows of worth on the first page: the path, under either rule; and the rule, given the
path. State that pans, and typing or scrolling once the new glyphs are made, say nothing about
the rule. The conclusion becomes sharper: the path is decided by pan frames, the rule by frames
that make many rasters.

### M3. pt0 does not measure what decides, and the request can pass without it

Evidence.
- pt0's rows are "GPU ms to pixels by stage, CPU ms a frame by table, bytes held". There is no
  `frame_wall`, and no run with preparation and early flushes. "Not known" lists whether the GPU
  saving reaches `frame_wall`; no step answers it. After M1 that is the whole question.
- Prediction 5 is read on `frame_cpu`, which pt0 does not record.
- "1, 2, 3 and 6 all hold" supports the request. None is a frame time; CPU (5), bytes (7) and
  `cpu`'s speed (8) are not conditions. Prediction 2 passes at 1280 × 800 with a gain of 0%.
- pt0 rests on work not on `spinext`: n3 and design/020's `text` group are on side branches [R].
- pt2's must-pass is empty, so pt2 cannot fail.
- No GPU time is given for pt0. The probe's last like command took about two minutes a run.
- Rule I is checked on "every listed pixel": a slot wrongly marked empty or solid is not listed.

Fix. Add whole frames: the per-tile path behind the harness's own zoom, `bench-second` zoom,
`crossing-back-in`, move and typing frames, with early commits, giving `frame_wall`, `frame_cpu`
and the exposed flush, under both rules. Request the rule only if rule I beats today's rule in
the per-tile path in `frame_wall` by a stated amount on named rows (for example at least 5% on
`bench-second` at 2048 × 2048, and nothing slower). Make 5, 7 and 8 conditions. Compare whole
surfaces with a CPU frame. State the branches needed and the minutes at the gate. Let pt2 fail
when a prediction has no row.

### M4. The pan figure leaves out a stage, and the key it assumes is not the one described

Evidence.
- **Two definitions.** "Terms" says a z list key is (instance, slot). Section 3 says the blend
  finds a pixel's slot through the raster's slot table, which needs keys of (instance, surface
  tile). With slots on the raster's own grid the first form multiplies keys: at an offset that is
  no multiple of 16, a slot lies under 2 surface tiles (pan in one axis) or 4 (both), so lists
  are up to 2 or 4 times as long, and a pixel rejects most of their keys. `bench`'s move is
  3 px in x. The probe's slots were on the surface's grid: one tile each.
- **The stage left out.** The probe's z list walks a list of non-empty slots which the *build*
  stage wrote that frame. A pan frame builds nothing, so something must walk 50,620 instances
  against their slot tables. That is today's `place`: 0.71 and 1.82 ms of the present move frame
  [R]. The inferred 1.4 and 3.5 ms have no counterpart.
- **Unlike figures.** The present's 3.05, 6.72, 0.67 and 1.88 are the rows with counters on. The
  first table uses the plain rows. Plain, the move frames are 2.86, 6.52, 0.54 and 1.65 ms [R].
  So on Tiger at 2048 × 2048 the inferred 1.66 is **no gain**, where the table shows 12%.

Fix. Choose one key. (Instance, surface tile) keeps lists as short as today's; then describe the
pass that finds which are not empty, reading up to 4 slot words each. Use plain rows. Give the
inferred figure as a lower bound that names what it lacks: that pass, the slot read, the damage
mask. Raise prediction 1 accordingly.

### M5. The sort-based path: the cover's pixel cannot be found where a key is made

Evidence. R26's q is "the least i such that T(i′) ≠ 0 for every i′ ≥ i". A `metal` thread emits
one cell run, 8 columns of a shallow segment (`ITEM_CELLS`), while a shallow band piece spans
many runs. T can be 1, 0, 1, 0 for a long way before it stays nonzero. For h = 1, w = 2,093,348
the first nonzero T is at pixel 46 and q at pixel 1,019, with up to 40 nonzero pixels between
two zeros [C]. A run that sees only its own columns placed the cover zero times, or more than
once, on 9,659 of 20,000 random band pieces with dx/dy above 4,096. With dx/dy at most 1,024, q is
always one of the first two pixels [C]. Section 2 says "one K a column line; no order test" and
does not mention the search.

Two more gaps there:
- `walk_fits_32()` admits |dx|·|dy| < 2^31, which does not bound h·d². The segment
  (0, 0) → (65536, 32), 2,048 px wide, is admitted and needs h·d² up to 1.4·10^11 [C]. The
  narrow kernel needs its own test (w < 2^13) with the long division kept outside its loop: FU 7
  measured 24.9 against 3.26 ms for a 64-bit fallback inside one.
- `walk()`'s proof that anchored cuts fit 32 bits assumes the cut lies inside the run. A band's
  row cuts now lie outside it. They still fit (the row line is at most a run's height plus one
  row from the anchor, so du·(V′ − q) stays far below 2^31 for a shallow segment) [I], but the
  proof must be redone.

Fix. Define q in closed form in R26: the least i with 32i ≥ xl and h·(64·(32i − xl) + 1024) ≥ w,
capped at the piece's last pixel; the pixel before it instead, if that is the piece's first
pixel and its T is not 0. Any choice gives the same V. On 40,000 band pieces up to 2^21 wide this
one gave |area| ≤ 2047, so 12 bits still hold [C]. Prove it, use it in section 2, and add the
two width tests there.

### M6. One proof is false as written, and three SPEC passages would become false

Evidence.
- **Proved 4** says "Σ_i T(i) telescopes to 64h". It does not. T is 64h in *every* pixel right
  of the piece, so the sum over a row has no end; over the crossed pixels it is something else.
  (0, 0) → (40, 32) has T = 819 and 1997, sum 2816, where 64h = 2048 [C]. What is true: the sum
  up to pixel I is K(32I + 32), the exact area left of that line but for one floor.
- "0 ≤ T(i) ≤ 64h, since K is a floor of an increasing function" gives only the left half. The
  right half needs the slope: the unrounded K rises by at most 64h over a pixel, an integer.
- "R27 to R35 … keep their wording, with reasons reworded" is wrong for two normative sentences.
  R31: "V/2048 is the integral … of the winding number of the polygon formed by the pieces", and
  R34: "V(i, j) = 2048·∫ w′". Under rule I both are off by up to one unit a band piece. R36's
  steps 2 and 3 rest on them, not only step 4. R27 and R29 speak of pieces "contributing to that
  pixel"; a band piece contributes to many.

Fix. State 4 as above. List R27, R29, R31, R34 and R36's steps 2 to 4 among the changes, with
the text of R31 and R34. The bound itself, 132/8192, is right.

### M7. Clips, even-odd fills, long lists and conformance reach no step

Evidence. Section 6 calls them "ported, never run", "not run", "unbuilt" and "designed by
analogy". pt0's frames are Tiger, Paris and text, with no clip and no even-odd fill, so after
pt2 the owner would decide on a path that has never drawn one. Also:
- "At most 9 more passes" is wrong under R7. 2^20 instances and 2^16 clip keys in one tile are
  544 runs of 2,048, so 10 passes; more if a key names a slot (M4) [C].
- `SPEC.md` R47 item 2 requires raster values equal to `cpu` "for every raster", in R30's form.
  A raster kept as bytes fails it as written. That is a further change to a protected document
  and its tests, shown only as OQ-55 and in a table cell; the first page counts "three rules".
- "There is no retry" and "a CPU bound a segment" do not cover fills prepared on the GPU, whose
  segments the CPU never sees. design/017 needed closed-form bounds for them.

Fix. Add an untimed step to pt0: the corpus, `frame.json`, `frame-clip.json` and one tile with
over 2,048 keys, whole frames against `cpu` under today's rule. Correct the pass count. Put R30
and R47 on the first page's cost list. Give the bound for GPU-prepared fills, or exclude them.

### M8. The memory table compares contents, while the design allocates by bound

Evidence. Section 4 gives 27.3 and 53.9 MB against the pool's 27.7 and 72.2 MB of entries and
concludes that (b) "holds no more than the pool does". Section 6 says that at 2048 × 2048 the CPU
"can only bound slots by a box's tiles (636,353 slots, 163 MB)". So by capacity it is 163 MB
against the pool's 256 MiB, which itself comes from doubling. Left out: the slot word, one a
tile of every raster's box, solid and empty ones included (0.7 and 2.5 MB at 4 bytes [C]);
growth, holes and compaction of a pool of byte ranges; and that a zoom frame may hold old and new
rasters together. Prediction 7 does not say whether it reads content or capacity.

The bound need not be that loose. An edge slot needs a record and records are bounded a segment,
so only row-uniform slots lack a bound of their own.

Fix. Two rows, content and capacity, for both paths; the slot words; a sentence on growth and
compaction. Prediction 7 on capacity, with the peak of a zoom frame.

## (c) Smaller items

1. **Record bound.** "Tile columns plus tile rows crossed, plus one" fails by one if "crossed" is
   read as R24's strict crossing: a band piece that ends on a tile's column line is listed in the
   next tile. With columns counted as ⌊x / 512⌋ of the ends it held on every polygon tried [C].
   Say which.
2. "Band" is a pixel row in "Terms", but count adds "the band's cover on the carry of the next
   column" a *tile row*. The carry needs one add a pixel row; say so, it is up to 16 a tile row.
3. R8 should gain h·(c − xl)² < 2^47 beside the area bound.
4. The file list misses `spinext-simd` (`kernels/vector_tests.rs`, `AREA_MAX` = 2016 << 20, and
   the comment in `raster.rs`) and `model_batch.rs`, which pins an area of ±2016.
5. "0.998 of today's pieces" leaves out pieces with cover 0, which `COUNTERS.md` counts and
   `walk()` emits. The ratio to sorted keys is a little lower.
6. A slot with very many records (a fill may have 2^20 segments) is one threadgroup's loop. Give
   its cost or a cut; the hang of n4 makes long dispatches a fair question.
7. Section 5's retirement test allows any `frame_cpu` rise and does not name the paced blocks.
8. The first table has no Tiger zoom frame times: 2.3 and 4.5 ms, with gains of 0.33 and 0.08.
9. Context: "nothing here rests on n4" holds, but the threshold for "present" will move if
    n4's skipped rows return: up to 40% and 30% of a move frame's GPU time, by its own upper
    bound. That bears directly on M2's pan gain.

## (d) What a reader of the first page alone would get wrong

- That the choice is 1 to 4 ms in 62 to 75. It is about 1.5 to 5 ms in 26 to 64, most of it
  from the blend (M1).
- That timing pans would speak for or against the rule (M2).
- That Tiger's pan at 2048 × 2048 gains, and that Paris's pan figure is a frame's (M4).
- That three rules of `SPEC.md` is the whole change (M6, M7).
- That 6.25 against 7.20 ms means rasterizing got faster at 1280 × 800. It got slower.

"Not yet" follows all the same, and more firmly on `bench`. It is not a "no": on
`bench-second` at 2048 × 2048, and on frames that return across a level, rasterizing is again
what the frame waits for.

## (e) Checked and found right

- **Rule I, derived here, then tested** on 456,328 closed polygons in four independent runs
  (1.42·10^9 pixels, 7.9·10^7 of them crossed), in five kinds: random, vertices on pixel lines,
  very shallow, steep along tile edges, vertices within one subpixel of tile corners; boxes of
  2.5 to 188 pixels; repeated vertices included [C]:
  - shuffled order, whole-pixel shifts and reversal: raster values equal, or exactly negated;
  - covers sum to zero in every row;
  - V from (cover, area) equals the sum of s·T at every pixel;
  - **no crack**: at all 1.34·10^9 pixels no segment crosses, V is exactly 2048 times the winding;
  - **cut at tile edges**: records a 16 × 16 slot plus a carry a pixel row give the same V at
    every pixel;
  - R36: a segment's error stays under 33 units of 1/2048 pixel; the largest seen is 32.
- **32 bits suffice.** The corrected `mulhi` form equals the floor in all 1,073,348,640 cases
  (`mulhi` alone differs in 2.41%); a long division written here in 32-bit operations was right on
  6·10^7 values of K up to w = 2^21 and 6·10^7 row cuts up to |dx| = dy = 2^21, signs and ties
  included [C].
- |area| ≤ 2047, reached; T left of q is 0 or 1; the 12-bit field and the 64-bit key's layout
  stand; no band piece emits outside the segment's box.
- The rules agree on vertical edges and on band pieces that cross no column line, by algebra.
- Example 9.2's new coverage: 84, 94, 11 and 104, 207, 193, 107, 17 [C].
- The probe's kernel is rule I but for its two roundings, as the text says [R].
- The probe's figures, the stage rows and FU's byte counts match their tables [R].
- 19 stored images; 1,293 lines of `rasterize.metal`.
- Compared with the writer's scripts, read afterwards: they cover the same properties on smaller
  sets with exact rationals. They do not cover evaluation by slot and carry, cell runs, vertices
  at tile corners, or the record bound.

Not checked: anything timed; how many goldens change; the claims about Mali and PowerVR beyond
their match with VF; the sources of the kept-segment bytes.

# Second pass

Reviewed: the design at `874417d` (594 lines), against the items above. Same rules and marks.

## Verdict

**Ready for the owner after four must-fix items, all in "Steps" and "Predictions and stop
figures".** The eight items of the first pass are fixed. The rule, its proofs and the first page
now stand. What is left is new: the stop figures are the part the owner approves as a contract,
and as written they can end the work by noise, or let a losing path go on. No pick changes.

## The eight items

| Item | State |
|---|---|
| M1 frame times, overlap | Fixed. The numbers match the tables and my estimates |
| M2 path and rule apart | Fixed |
| M3 the probe times whole frames | Fixed, but for how a row is judged: S2 |
| M4 the pan | Fixed: one key, plain rows, the keys stage priced. 2.1 and 5.3, 0.55 and 2.05 ms are right as lower bounds. The offset tried is too kind: S4 |
| M5 q in closed form, width tests, anchored cuts | Fixed |
| M6 proof 4, R31, R34 | Fixed. Proof 4 is right, and so is the new R31 clause: a floor counts only where the piece crosses that column line |
| M7 clips, even-odd, check 2, 10 passes | Fixed. Long lists stay unbuilt, and it says so |
| M8 content and capacity | Fixed |

**Proof 6 is right.** I followed each case and tested R26's text as written: every h, every
xl mod 32 and every w below 2,600 (2,662,400 band pieces), and 60,000 more up to w = 2^21.
T ≥ 1 from q on, 0 or 1 before it, 64h − T ≤ 2047, and q always exists [C]. One step needs a
clause: "left of q that rise is under 1" is argued for pixels the piece spans. The last,
partly covered pixel cannot lie left of q, because a failing condition means w > d + 32, so
the piece reaches past the pixel.

## Must fix

### S1. The pan's stop figures contradict the pan's own prediction

Prediction 1 in `frame_wall` terms (a move frame's wall time changes by its GPU time) [C]:

| | Predicted GPU ms | As a ratio of `frame_wall` | Stop |
|---|---|---|---|
| Paris 1280 × 800 | 2.1 to 2.7 | 0.83 to 0.96 | above 0.90 at both |
| Paris 2048 × 2048 | 5.3 to 6.2 | 0.85 to 0.96 | (GPU above 2.42 and 5.71) |
| Tiger 1280 × 800 | 0.45 to 0.6 | 0.90 to 1.08 | above 1.10 |
| Tiger 2048 × 2048 | 1.4 to 2.1 | 0.88 to 1.22 | above 1.10 (GPU above 1.85) |

- Paris can land inside its predicted range, make prediction 1 false and end the work.
- Tiger at 2048 × 2048 crosses 1.10 inside its range too. The Summary already allows a loss
  there. It would end a path that saves 1.2 ms on Paris for 0.2 ms on a 2 ms frame.
- A Paris pan at 0.93 is still a gain, yet it ends the work before pt0b, where the path with
  rule I is expected at 0.84 on `bench-second` at 2048 × 2048, its best row.

Fix. End at pt0a only if Paris's pan is not faster (interval not below 1.00) at both sizes. From
there to 0.90, or if a Tiger row is above 1.10, stop and ask the owner, with the loss in ms. Make
prediction 1's range and its "false if" agree.

### S2. No row is said to be judged how, and some thresholds are under the noise

The design gives thresholds but no number of runs, no interval and no rule for drift. "Hashes
equal over three runs" could be read as three timed runs. The harness judges nothing under 16
runs a side, alternated, and calls nothing inside 0.98 to 1.02 established (design/009). From the
committed 16-run comparisons, the chance that *some* one of 12 zoom and `crossing-back-in`
rows reads over the line when nothing changed [C, normal approximation, rows taken as independent]:

| Line | 16 runs, three quiet gates | 16 runs, `019-bench` | 3 runs, quiet gates |
|---|---|---|---|
| any `frame_wall` row above 1.02 | 0 to 7% | 82% | 20 to 38% |
| any `frame_wall` row above 1.03 | 0 to 1% | 64% | 5 to 20% |
| any `frame_cpu` row above 1.05 | 0 to 2% | 38% | 5 to 38% |

0.90 and 1.10 on a pan, and 0.95 for the rule, are well inside what 16 runs resolve: Paris move
intervals are about ±0.5%, and those of Paris at 2048 × 2048 on `bench-second` about ±0.5 to 1.5%.

The `frame_cpu` line is also too strict in kind. In `019-bench`, design/019 itself raised this
line's rows by 5 to 7%, three of them established (Tiger's `crossing-back-in` at both sizes,
about 7 to 9 µs; Paris's at 2048 × 2048), and the owner took it for the frame time (D-105).

Fix. 16 runs a side, paths alternated in the order of `compare`. A stop needs the whole interval
past its line, and a row under `drift` is run again, not read. Hold `frame_cpu` to Paris rows, or
give it a floor in µs, and let `frame_wall` decide where both are read.

### S3. The path can go on under a rule with which it loses

pt0b ends the path "under the better rule". The rule may then be ended by its own line, and "the
path may go on under today's rule". Example: on `bench-second` at 2048 × 2048 today's rule at
1.02 of the present and rule I at 0.98. The path passes (0.98); the rule fails (0.96 is above
0.95); what is left is the path at 1.02.

Fix. After the rule is decided, read the path's lines again under the rule that remains.

### S4. pt0a gives an honest pan only with two additions

It has what the first pass asked: the keys stage a (instance, tile), the slot read, the mask, the
opaque start, whole frames through the harness. By itself it can give an honest pan frame for
this scene and this offset. Two things would flatter it:

- **The offset.** `bench`'s move is ±3 px in x and 0 in y, so a tile meets two slots, never four.
  An opaque tile counts as solid only if every slot under it is solid. Add a pan in both axes.
- **The order.** pt0d, which first draws clips and even-odd fills, comes after both timed steps.
  If it changes a kernel, their rows are of another kernel. Time the blend with its clip and
  even-odd branches in, and run pt0d before pt0b; if it changes a kernel, pt0a is run again.

Two notes. "Lists are as long as today's" is a lower bound: today's `place` tests the tile's own
entries, the new stage whole slots, so some keys cover nothing. Report the key count beside
today's. And pt0a is the cheapest in GPU minutes, not to build: it needs count to coverage to
make the rasters it pans.

## GPU time

About 55 minutes is right, **if** the runs are 16 a side. `019-bench` took 100 minutes for 32
runs of 80 blocks, about 3 minutes a run. By the blocks' own frame times, pt0a's 4 blocks take
about 3 minutes for two sides, and pt0b's 12 about 15 to 24 for three [C]. The second pan and
one repeated comparison under drift would make it about 80; say so.

## The first page

It now gives a true picture. Three small additions:
- The last two columns are to be added for the path with rule I. Give the sum: about 1.5 to 2.8,
  3.0 to 4.3, 1.1 to 2.0 and 5 ms. A reader who sees only "−2.8" and "4" cannot tell.
- Name what ends the work, in a line. It is part of what is approved and stands only on the
  last pages.
- "One run on n2" should say that these are staged sums, not frames, beside "GPU ms".

## Smaller

1. "A segment's records are at most its pieces" is false: (500, 0) → (512, 10) has one piece and
   two records (it ends on a tile's column line). design/017's bound still holds, since it
   allows at least 3 a segment; give that reason. The CPU bound given beside it is right.
2. h·(64·(32i − xl) + 1024) reaches 4,295,063,552 at w = 2^21 and h = 32, just past 2^32 [C]. Add
   it to R8 and have a kernel compare 64·(32i − xl) + 1024 with ⌈w / h⌉, or the claim that 32
   bits suffice fails at the far end of the widest pieces.
3. A crowded slot, like a long list, should set the error bit in pt0d.
