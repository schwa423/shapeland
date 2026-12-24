# Review: placing a zoomed scene's shapes on the GPU

2026-12-24, by a reader who did not write it. Reviewed: `research/spinext-gpu-placing-findings.md` ("the findings") and `spinext/steps/run0.md`.
Nothing was built, run or timed.

[R] read, file and lines · [C] computed here from the named table · [J] judged. Code is under `spinext/crates/`. "The trace" is
`target/timing-data/cpu-trace`, two runs, Paris at 1280 × 800.

## Verdict
**The idea stands; the figure is its best case.** For a steady Paris zoom expect 13 to 15 ms, not 12.5 to 13.5, against 24.1 today: 9 to 11 ms
saved, and about 8 if the CPU's short pass is no faster than today's arithmetic [C, J]. Deep zoom saves far less than stated. The probe's two
rules can both pass on a result the findings themselves call not worth it. The gain belongs to scenes of ten thousand shapes or more under one
transform; games and documents get almost nothing.

| Paris frame, ms | today | findings | corrected [C, J] |
|---|---|---|---|
| steady zoom, 1280 × 800 | 24.1 | 12.5 to 13.5 | 12.8 to 14.7 |
| the same, 2048 × 2048 | 29.7 | 18.5 to 19.5 | 18.9 to 20.8 |
| back in to a held level | 19.2 | 12 to 13 | 12.6 to 14.5 |
| deep zoom | 7.6 | 4.2 to 5 | 5.2 to 7.2 |

Corrected = GPU time as measured + 0.3 wake-up + 0.3 encoding + 0.1 to 0.5 new kernels + a short pass of 1.5 to 3 ms (deep zoom: finding 3). It
still assumes the GPU keeps its pace, which run0 A is there to test.

## Must fix
**1. The probe can say yes wrongly.** G at most 13.0 and B at most 4 both pass. The frame is then 13 + 4 + 0.1 to 0.5 = 17.1 to 17.5 ms: 6.6 to 7
saved [C]. The findings end the idea when "less than 8 ms would be left to save". `run0.md` lowers the expected saving only by B's excess over 4,
but the expected saving assumes 1.5 to 2 ms for all the CPU's work. *Fix:* one rule on the sum G + B + 0.5, and the saving taken from the newest
base (24.1 or lower), not 25.3.

**2. It can also say no wrongly.** (a) The rule subtracts four slices: writing tables 0.93, frame tables 0.14, place items 0.71, validation 0.35,
together 2.13 [C, the trace]. The predicted span is 10.58 + 2.76 + 1.36 + 0.3 = 15.0, so G is predicted at **12.9**, on the line of 13.0, not at
11 to 11.5. That lower figure needs `settle` (0.71), `clear` (0.38) and `plan` (0.13) subtracted too: 11.7. A run needs none of the three. (b)
Placing runs before the timer with nothing on the GPU, so the GPU idles about 18 ms before the span; today it idles about 14, under a run about 3.
Whether that slows it is not settled: OQ-45 records 2 to 2.8 times after idling, `gpu-levels.md` no loss at 17 ms behind a spinning thread. *Fix:*
name the slices, and add an arm that keeps the GPU busy until the timer starts.

**3. Deep zoom is overstated.** The trace answers what the findings list as not known. Two pairs of frames differ mainly in how many shapes are
culled: (10.15 − 5.26) and (9.54 − 5.26) ms over 30,028 shapes. So a kept shape adds 143 to 163 ns, a culled one costs 37 to 46 ns, and visiting
all 50,620 costs 1.9 to 2.3 ms [C]. The other 1.7 to 2.2 of deep zoom's 4.08 ms is its 28 or 29 clipped shapes, which keep today's path under a
run. The saving is 0.4 to 2.4 ms, not 2.5 to 3.5. This assumes equal per-shape costs in the paired frames.

**4. "True sums" are not available to the pass as described.** Section 3 moves the corner box to the GPU. But Σ (rows + 1), the largest rows and
columns (key widths) and the candidate total all come from that box [R, `spinext-core/src/flat.rs` 929-975; `spinext-metal/src/flat.rs`
1257-1283]. The CPU must either compute the box, which is most of `validate_placed`, or use a looser box from the control box. The second is a
sound bound, not a true sum. Three sizes are not sums at all:
- *Chains.* The cut packs whole fills and also closes on key widths, a running maximum [R, `spinext-metal/src/flat.rs` 1262-1267]. Σ P over the
  capacity does not bound the count: greedy packing can need nearly twice as many. Too few encoded chains would be an internal error. *Fix:* the
  pass has P for each shape in order, so let it make today's cut; the cut kernel then goes away.
- *Bands.* Over 2^21 candidates, a frame is split by candidates per tile row, then by columns [R, `model/packed.rs` 213-300]. Paris has 186
  thousand, so it does not matter there, but `SPEC.md` allows surfaces of 2^26 pixels.
- *Groups.* Each group's first instance depends on which shapes were culled, and it orders the clip items and is read by the place kernel [R,
  `model/place.rs` 176-187, 248-268; `place.metal` 260]. Section 1's table leaves this out; Paris has 2,437 groups.

## Should fix
**5. The split, 2.5 to 4.5 against about 14.** The total is right: 10.2 + 2.9 + 2.2 + 2.8 + 0.4 = 18.5 [C, the trace]. "About 14" fits only the
upper end. Offset, box and cull alone are 1.9 to 2.3 ms (finding 3), and the older profile gives 2.5 for the placement's integers, so read 4.4 to
4.8 against about 14. The short pass at 10 to 30 ns a shape must then beat 37 to 46 ns while doing *more*: the constants, the checks G2 to G7 and
P. Only a better memory layout is offered as the reason. 30 to 60 ns is the safer guess [J]; run0 B settles it.

Of the bookkeeping, a run still does in some form:

| Today, ms [C] | Under a run |
|---|---|
| scene check, 0.44 | gone only if the caller promises what changed |
| encoding, chains, submits, about 0.8 | stays in part; 0.3 is fair |
| pool learning, 0.71; release, 0.53 | one entry a block, if the pool learns blocks |
| layer's commit, 2.9; handing over, 2.2 | gone |

**6. Which frames qualify: the application studies say few.**

| Scene | Runs | What a run can save |
|---|---|---|
| Paris, map or drawing | 1 | the table above |
| side scroller, set i | 6 backdrop layers, 240 character parts of 3 shapes | under 0.5 ms: all its CPU is 0.34 to 0.48 [R, `app-side-scroller.md` 147] |
| the meadow, as measured | several | under 0.5 of 2.58 ms: the rest is GPU [R, `side-scrollers.md`] |
| scrolled document | 1 a viewport | little: about 1 ms a frame already [R, `app-ui-framework-text.md` 112] |
| k items moving over a zooming rest | up to 2k + 1 | the rest's share |

- A run saves about 0.2 µs a shape and its 6 to 21 dispatches cost 10 to 35 µs. If each run has its own, it breaks even near 50 to 170 shapes [C].
  Dispatches must be shared by all runs, with the transform looked up per row, or their number grows with the scene's moving parts.
- *Paint order.* The findings cover only single shapes patched into one run. Several runs interleave (a character between two layers, a mover
  inside the scene) and a translucent group may span a boundary. Index bases by list length keep the order if culled rows stay as empty rows;
  compacting live rows, as section 3's scan suggests, makes each run's base depend on the GPU's count for the runs before it.
- *Shared rasters.* "Slot i is row i" makes one raster an occurrence. Today equal keys share one: a text desktop has 2,223 instances of 385 fills,
  and one fill a line costs 6.3 times the segments [R, `app-ui-framework-text.md` 269-270]. Where phases repeat exactly, a run would be slower
  than today.
- *Clips.* A windowed scene's clip rectangles are mapped again for each view [R, `demo/frame.rs` 246-252, 895, 1180]; section 2 stores the clip in
  the row.
- *Levels.* The layer has one level a frame, from the largest norm [R, `spinext-retain/src/layer.rs` 513-533]. Runs at different scales need their
  own.

**7. Whole-pixel pans keep their rasters, but not for free.** Section 2 says the pan becomes "one pair of numbers". The candidate total changes
with the pan, since each rectangle is cut by the surface, and it must be known before the dispatch. So either a pass over the shapes remains, or a
bound over the guard rectangle (4 times the surface) sizes the sort. Leaving that rectangle is the real cost: today every key still wanted hits,
but a block that is one tenant can neither drop rows nor take new ones. Remaking the run is about 7 ms of GPU, every 640 pixels of pan at this
width [C]. The findings say "not sized"; this decides the block's design.

## Holds
- **Nothing is read back inside the frame**, given finding 4's bounds. Across frames the pool still reads each block's true size before it can
  compact.
- **Capacity and errors.** `SPEC.md` R7 wants an error and an untouched target. G3 and G7 imply the vertex limit, so checking them for every shape
  on the CPU is enough, *if* the pass ends before anything is committed. The instance offset limit (2^20) must be in the pass as well; the
  findings do not list it.
- **Compute Vello.** Same scene file, same two alternating views (both blocks call `scripted_views` with `Zoom`), same `frame_wall`, both waited
  for, Vello given the whole scene [R, `workloads/baselines.rs` 1001, `bench_second.rs` 63]. Two limits belong beside the ratio: Vello's 10.4 is
  from 2026-12-20, 8 runs, and Spinext's 25.3 from another build and night, 16 runs; and Vello's pixels are only near, with no capacity guarantee.
  The ratio becomes 1.2 to 1.4 [C].

## What the design must answer
1. Many runs in one frame: shared dispatches, order, groups across a boundary.
2. What a block does when part of it leaves or enters: guard exit, a scene edit, an insertion in the middle of the list (which moves every later
   index).
3. Who promises the content is unchanged, and what a wrong promise draws.
4. Shared rasters, window clips and levels per run (finding 6).
5. From how many shapes a run is used, and what a small moving group does.
6. A steady 60 Hz: every figure is back to back, and paced frames here take about twice as long [R, `side-scrollers.md`]. Does the saving reach
   the screen?
