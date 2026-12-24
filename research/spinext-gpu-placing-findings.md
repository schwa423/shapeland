# Findings: placing a zoomed scene's shapes on the GPU

Status: Findings (2026-12-24)
Charter: [spinext-gpu-placing.md](spinext-gpu-placing.md) · Review:
`spinext/reports/review-gpu-placing.md` · Probe: `spinext/steps/run0.md` ·
Reading and arithmetic only; nothing was built, run or timed. Web sources
for section 6 are search results; no page was opened.

## Summary

**Most of what the CPU does per shape on a zooming frame is bookkeeping,
not placing, and it goes away with a contract, not with a kernel.** Of the
18.5 ms the CPU builds on a Paris zoom, 4.4 to 4.8 ms is arithmetic that
belongs to a shape (offset, box and cull 1.9 to 2.3; the placement's
integers and bounds about 2.5). The rest, about 14 ms, exists because each
shape is its own customer of the retention layer and of the renderer: an
88-byte key hashed into two maps, a raster id, a pool slot, a queue entry,
table rows, a place item, a release. On such a frame no key can hit and
every raster lives one frame.

**Recommendation: if the probe (`run0`) passes its rule, write a design for
a *run*: a retained list of instances drawn under one transform. The CPU
keeps one short pass per frame (the 64-bit float arithmetic, the bounds, the
chain cut, the sums); the layer and the pool treat the run as one tenant;
the GPU makes the table rows by prefix sums.** The GPU's own part is the
smaller one: the tables it would take over cost the CPU about 1.8 ms today.
Do not move the float arithmetic to the GPU: Metal has no 64-bit float, so
byte-identical placing there means emulating doubles in integers or changing
`SPEC.md`, and the CPU would learn of errors only after the GPU ran.

| Frame (Paris, 1280 × 800) | Today, ms | Its GPU time, ms | With a run, ms | Saved, ms |
|---|---|---|---|---|
| steady zoom, rotation, fractional pan | 24.1 | 10.6 | 13 to 15 | 9 to 11 |
| the same at 2048 × 2048 | 29.7 | 16.7 | 19 to 21 | 9 to 11 |
| zoom back in to a held level | 19.2 | 10.4 | 12.6 to 14.5 | 4.7 to 6.6 |
| deep zoom (31 shapes of 50,620 in view) | 7.6 | 2.4 | 5.2 to 7.2 | 0.4 to 2.4 |
| pan by whole pixels, inside the guard rectangle | 4.1 | 2.6 | 3.1 to 3.4 | 0.7 to 1, if the sort is sized by a bound (section 4) |
| pan that leaves the guard rectangle | not timed | | worse than today unless a block can take rows | a loss of up to about 7 ms of GPU work |
| cold level crossing | 72.8 and 41.9 | 14.8 and 11.8 | not sized | under 10 [G]; the hitch stays |
| first frame, a frame after a scene edit | | | | none |

Today and GPU [M, `spinext/reports/data/j7-direct/a/summary.tsv`,
`bench-second`; the zoom rows with cpu1's A, `cpu-savings-1.md`]. With a
run [I]: the GPU's time, 0.3 ms of wake-up, 0.3 of encoding, 0.1 to 0.5 of
new kernels and a short pass of 1.5 to 3 ms. It assumes the GPU keeps its
pace with no CPU work to run under, which the probe tests.

**Against the state of the art this closes a gap; it does not open a lead.**
Compute Vello draws the same scene and views, encoded once and appended
under the view's transform, in 10.4 ms with 2.9 ms of CPU [M,
`spinext/reports/vello-scenes.md`]. A run brings Spinext from 2.3 times
that frame to 1.2 to 1.4 times. The two figures are from different nights
and builds (8 and 16 runs), and Vello's pixels are only near, with no
guarantee on capacity. After a run the frame is the GPU's, and the next
gain has to come from GPU work (design/023 and its like).

**Biggest obstacle:** the raster pool and the layer serve one raster at a
time. A run needs a block of rasters as one tenant, and the design has to
say what a block does when part of it leaves or enters (a pan past the
guard rectangle, an edit in the middle of the list).

**Least sure of:** that the GPU keeps its 10.6 ms when it no longer runs
under the CPU's work (OQ-45); and the short pass's cost.

## Which scenes gain

**A run is worth building for a large scene that zooms, turns or moves by
fractions as a whole: a map, a technical drawing, a design tool's canvas.
It does almost nothing for scrolling text and for games.** The saving is
about 0.2 µs a shape [I: 9 to 11 ms over 50,620], so it needs shapes in the
tens of thousands under one transform to be seen.

| Scene | Runs a frame | What a run can save | Source |
|---|---|---|---|
| Paris: map, drawing, canvas | 1 | 9 to 11 ms of 24 on every frame of a zoom or turn | the table above |
| side scroller, set i | 6 backdrop layers; 240 character parts of 3 shapes | under 0.5 ms: its whole CPU is 0.34 to 0.48 ms | `research/app-side-scroller.md` 147 |
| the meadow, as measured | several | under 0.5 of 2.58 ms; 2.11 of it is GPU | `spinext/reports/side-scrollers.md` |
| scrolled document | 1 a viewport | little: a scroll step is already 0.7 to 1.0 ms and makes few rasters | `research/app-ui-framework-text.md` 106-112 |
| k items moving over a zooming rest | up to 2k + 1 | the rest's share only | [I] |

- **Scrolling text.** A scroll by whole pixels places nothing today. And a
  run makes one raster a row, where today equal keys share one: a text
  desktop has 2,223 instances of 385 fills, and a fill a line costs 6.3
  times the segments [M, `app-ui-framework-text.md` 264-270]. Where phases
  repeat exactly a run would be slower than today. Glyph text stays on the
  keyed path.
- **Games.** Many small groups, each under its own transform. A run's 4 to
  19 dispatches cost 10 to 35 µs, so a run of its own breaks even near 50
  to 170 shapes [I, the review]. The dispatches must be shared by all runs
  of a frame, the transform looked up per row, or they grow with the
  scene's moving parts; even then the CPU has little to give back.
- **At a steady display rate** frames here take about twice as long as back
  to back [M, `side-scrollers.md`]; every figure above is back to back.
  Whether the saving reaches the screen at 60 Hz is not known.

## Conventions

[M] measured, table named · [R] read, file and lines on branch `spinext`,
2026-12-24, under `spinext/crates/` · [I] inferred, basis given · [G]
guessed · [W] a web search's result text. "The trace" is the traced run
behind `spinext/reports/cpu-trace-paris.md` (before cpu1); slice figures
not in that report are the review's, computed from the same trace. One M1
Max (D-103). Terms as `spinext-cpu-frame-cost-findings.md`. A **run**: a
list of instances whose paths, paints and order are unchanged, drawn under
one view. **Short pass**: one CPU loop over a run, described in section 3.

## 1. What each per-shape output is for, and who needs it when

| Output, per shape | Made at | Needed by | Before the GPU runs? | Read back? |
|---|---|---|---|---|
| Offset d and phase f, in f64 | `demo/view.rs` 331-355 | C; the instance's dx, dy; the offset limit of 2^20 | yes: an error must leave the target untouched (`SPEC.md` R7) | no |
| Control box under L, cull decision | `demo/frame.rs` 218-239, 1029-1048 | whether the shape is in the frame; each group's first instance | yes: the group table and the sizes below depend on it | `culled`: a counter |
| "Oversized", refusals G2 to G7, P over the piece capacity | `demo/frame.rs` 1049-1064; `spinext-core/src/flat.rs` 806-894; `renderer.rs` 4006 | routes the shape to the clipper, to R19 or to the CPU fallback | **yes, per shape** | errors and `refused`, as decisions |
| Key (fill, L, phase, clip, level) | `demo/frame.rs` 263-269, 1066-1075 | a hit; a duplicate in the frame | no: L is in the key, so none is held | no |
| Placement A, C | `flat.rs` 856-876 | the transform kernel's row | no | no |
| Corner box, P, I | `flat.rs` 929-1005 | row words, entries, the chain cut, key widths, place items | **yes, per shape in order** (below) | no |
| Raster id, header slot | `renderer.rs` 4037-4064; `batch.rs` 1339-1358 | the frame's rows; release | no, if the run owns a block | ids only to hand back |
| `FlatRow`, `BatchFill`, place item | `renderer.rs` 2237-2280; `model/packed.rs` 140-196 | kernels | no: a prefix sum over earlier rows | no |
| Counters and logs | `demo/frame.rs` 721-730 | HUD, tests, timing | no | the pass has them |

- **Sums are not enough for three sizes** [R]:
  - *Chains.* The cut packs whole fills and also closes on the key's
    widths, a running maximum of rows and columns
    (`spinext-metal/src/flat.rs` 1255-1273). Σ P over the capacity does not
    bound the count, and too few encoded chains would be an internal error.
    So the pass makes today's cut itself, from each shape's box and P.
  - *Bands.* Past 2^21 candidates a frame is split by candidates a tile
    row, then by columns (`model/packed.rs` 213-300). Paris has 186
    thousand; a frame over the limit takes today's path.
  - *Groups.* A group's first instance depends on which shapes were culled;
    it orders the clip items and the place kernel reads it
    (`model/place.rs` 176-187, 248-268; `place.metal` 260). Paris has 2,437
    groups; the pass fills that table.
- **Nothing is read back inside the frame**, given that the pass ends
  before anything is committed. Across frames the pool still reads a
  block's true size before it can compact. The retention layer's own need
  is per run: release what it made, reuse it on a whole-pixel move.
- **The three routes** select no shape on Paris's steady frames (0 refused
  [M, `gpu-transform-g7.md`]) and 28 or 29 of 31 in view on the deep zoom
  [M, design/017 486].

## 2. Which frames qualify, and how a frame says so

- **Qualify**: a change of the view's matrix or fraction over unchanged
  content at a held level: `zoom`, `rotate`, fractional pan, the returning
  crossings. The frame kind is known in O(1) (`demo/view.rs` 518-538) [R].
- **Do not qualify**: the first frame and scene edits; cold crossings in
  their per-path part (flattening and upload stay per path on the CPU).
- **Shapes outside a run inside a qualifying frame**: clipped, refused and
  over-capacity shapes keep today's path and sit in the run's order as rows
  that name a finished raster. Group clips (`demo/frame.rs` 1193-1209) are
  placed like instances and fit a run.
- **How a frame is told.** The renderer holds, per run, rows in GPU memory:
  the path (by `FlatId`, through a table of arena bases, since compaction
  moves them; design/017 142-146), colour, opacity, group. The CPU keeps
  the figures the pass reads, laid out in the same order. The application
  edits rows by difference and draws with (run, view); the scene check
  (0.44 ms, `demo/frame.rs` 396-423) goes only if the caller promises what
  changed, and the design must say what a wrong promise draws.
- **Several runs in a frame** interleave in paint order, and a translucent
  group may span a boundary. Index bases by list length keep the order if
  culled rows stay as empty rows; compacting live rows would make a run's
  base depend on the counts of the runs before it [I, the review].
- **Per run, not per row**: a windowed scene's clip rectangles are mapped
  again for each view (`demo/frame.rs` 246-252, 1180); and the layer has
  one level a frame from the largest norm (`layer.rs` 513-533), so runs at
  different scales need a level each.

## 3. The short pass, the kernels and their cost

**The pass**, per shape, in today's arithmetic: offset and phase; the
control box and the cull; the routes; C; the corner box, P and I
(`validate_placed`); the chain cut; each group's first instance; the
candidate total. It writes one row a kept shape (offset, C, box, P: about
48 bytes) and a list of chain ends.

**The GPU**, per flush, a fixed sequence: scans of n, rows + 1, P, I and
candidate tiles (three dispatches a quantity today, `batch.rs` 429-469, or
three in all with a scan of several words), then one dispatch, a thread a
row, that writes `FlatRow`, `BatchFill`, the slot's reservation, the place
item and the frame's instance row.

- **Count**: 4 to 19 dispatches a flush, shared by all runs, none per item
  and none indirect [I]. A dispatch costs about 1.65 µs inside a frame [M,
  `spinext/reports/dispatch-cost.md`].
- **GPU work** [I]: a prefix sum costs about 39 ps an element [I,
  `dispatch-cost.md`: four scans of 8 million, 99.5 µs being 8% of them];
  the integer transform kernel 32.5 ps a point beyond a fixed 10 µs [M,
  `xform-kernel.md`]. For 50,620 rows and about 7.5 MB of tables: 0.1 to
  0.5 ms [G for the upper end].
- **What the GPU takes off the CPU**: writing tables 0.93 ms, frame tables
  0.14, place items 0.71: about 1.8 ms [M, the trace, by the review]. The
  design may build the contract first and these kernels second.
- **The pass's cost.** Today a culled shape costs 37 to 46 ns and a kept
  one 143 to 163 ns more [I, the review: `place_instances` 10.15 and 5.26
  ms on frames that differ by 30,028 culled shapes]. The pass does a culled
  shape's work and, for a kept one, the constants, the checks and the
  bounds, without maps or closures: 30 to 60 ns a shape, 1.5 to 3 ms [G].
  If it is no faster than today's arithmetic (4.4 to 4.8 ms) the zoom
  saves about 8 ms. `run0`'s part B measures it.
- **Of today's bookkeeping** [M, the trace]: the layer's commit (2.9 ms)
  and handing over (2.2) go; pool learning (0.71) and release (0.53)
  become one entry a block; encoding, chains and submits (about 0.8) stay
  in part, 0.3 assumed.

## 4. Kept rasters, pans, levels, early flushes, failures, byte equality

- **Kept rasters.** A run's rasters are one block: slot i is row i's
  raster, its entries and row words one range, released in one call under
  design/014's values. That is the "raster lifetime class" design/033
  leaves open ("Not proposed", item 3). The pool today assigns, learns and
  releases slot by slot (`batch.rs` 1339-1358, 1414-1460) and its
  compaction moves slots. **This is the largest piece of new design.**
- **One raster a row** gives up sharing between equal keys. Under a zoom
  of distinct shapes none are equal; for repeated glyphs see "Which scenes
  gain". A run is offered only where rows do not share.
- **Whole-pixel pans** keep the block, but not for free. The candidate
  total changes with the pan, since each rectangle is cut by the surface,
  and it sizes the sort before the dispatch: either a pass over the shapes
  stays, or a bound over the guard rectangle (4 times the surface) sizes
  it [I, the review]. **Leaving the guard rectangle is the real cost**:
  today every key still wanted hits, but a block that is one tenant can
  neither drop rows nor take new ones, and remaking it is the zoom frame's
  flush, about 7 ms of GPU, every 640 px of pan at this width. A block
  that can be extended by a second block for the rows that enter would
  avoid it; that is for the design, and it decides the block's shape.
- **Levels.** The level is the run's, from ‖L‖: no per-shape work. A run
  keeps a path reference per held level, as the layer keeps two maps
  (design/018).
- **Early flushes.** A run's raster work is committed when the pass ends,
  so T1 and T2 have nothing to do for it. design/033's S and M have no
  object on a run's frames and keep their value for frames that do not
  qualify [I].
- **Capacity and errors.** The pass has every per-shape bound, so sizes,
  the fallback for a shape over the piece capacity, and errors (R7: an
  error and an untouched target) are decided as today, before any commit.
  The kernels' clamps and the overflow word stay as the second guard.
- **Byte equality.** Every value that reaches a kernel is today's, from
  the same code on the CPU; the GPU adds only prefix sums and copies. `cpu`
  and `simd` serve a run by today's loop behind the same call. Pixels
  cannot change; ids, slots, `FlushLog` and `PoolLog` do. The chain cut is
  today's.
- **If the floats moved to the GPU**: `place`, the control box and G3 to
  G7 are about 40 double operations a shape, each to be emulated in
  integers with exact rounding, or restated in `SPEC.md` as the flattening
  study found for F2; errors, routes, chain cuts and group tables would
  then be known only after the GPU ran. Gain: the pass, 1.5 to 3 ms. Not
  recommended.

## 5. Fit

- **design/023 (per-tile).** Its raster stages need per fill the transform
  row, the box (for the slot table) and design/017's piece bound as record
  bound (design/023 section 3, "Sizes"): the pass's rows. The scan would
  hand out slot words, not row words. Two interactions [I]: design/023
  requires early commit because raster work hides under the CPU; with a
  run less hides, so its staged times come closer to frame times and its
  comparisons would be redone on that footing. And a run makes design/023's
  question the next one: 10.6 ms of GPU in the frame, where the present
  pipeline's staged sum is 7.2 and the per-tile path's with rule I 6.2
  [M, design/023 Summary].
- **Vulkan.** Nothing new is asked: no subgroup operation, no indirect
  dispatch, 64-bit integers only where design/017 already uses them
  (OQ-38); the scan's 1,024-thread groups are today's open point (core
  Vulkan guarantees 128) [R, `spinext-vulkan-feasibility-findings.md`,
  `spinext-fewer-dispatches.md` section 6]. Rows and tables are about
  10 MB for Paris, far under a 128 MiB binding [I]. One submit after the
  pass leans less on cheap unwaited commits than early flushes do
  (design/033 "Portability notes"). Rates are one Apple GPU's.
- **Fuchsia subset.** All of this is inside Spinext. What crosses the
  renderer abstraction is "this retained list under this transform", the
  shape of content under an unchanged transform node; a renderer without
  such kernels serves it by a CPU loop, and Forma is not touched [I]. What
  Forma offers for a transformed retained layer was not read [G].

## 6. What others do

- **Vello (compute).** The scene is flat streams; appending an encoded
  scene under a transform rewrites each stored transform on the CPU, a
  linear pass [W, docs.rs, `vello` `scene.rs`]; boxes, binning, allocation
  and tiling are GPU stages with a constant 15 to 19 dispatches, two
  indirect, and no readback unless the "robust" path reads a bump buffer
  [R, `research/gpu-2d-state-of-the-art.md` 52-62]. Its fixed buffer sizes
  gave a wrong Paris frame in one configuration [M, `vello-scenes.md`
  "Limits"]. It keeps a linear CPU pass, as the recommendation does.
- **Rive.** The CPU writes records and segment counts per path per frame;
  the GPU makes the vertices; nothing is retained
  [R, `research/rive-renderer.md` 51-62, 125].
- **Spinel.** A raster is path × transform × clip, built on the GPU and
  retained; placing takes rasters one by one, and translation at placing
  was planned and never built [R, `research/spinel-like-renderer.md`
  26-48, 96-111]. Those notes show no instance list under one transform.
- **Game engines.** A compute pass culls instances, compacts survivors by
  a prefix sum or an atomic counter, and draws with a count the GPU wrote
  under a maximum the CPU set, with no readback [W: the Vulkan samples'
  multi-draw-indirect page at docs.vulkan.org; slides of Vulkanised 2026
  at vulkan.org; `rend3`'s culling source at docs.rs]. Their instances
  need no exact sizes before the draw; Spinext's chains and pool do, which
  is why the cut stays on the CPU here.

## 7. The probe (`spinext/steps/run0.md`)

**A. A staged frame, no kernel.** With early flushes off and the tail floor
at its maximum (`set_early`, `set_tail_floor`, `renderer.rs` 5271 and 5296
[R]), placing and commit run before the timer and leave every fill queued;
the timed span is the render call, which carries the whole flush, to the
GPU's completion. *G* is the span less the traced slices a run does not
need: writing tables, frame tables, place items, validation, settling,
clearing, planning. The GPU idles about 18 ms before that span (about 14
today, about 3 under a run), so a second arm keeps it busy until the timer
starts; the rule reads that arm.

**B. The short pass** of section 3 as a loop over Paris's 50,620 instances,
its results compared with the demo's own placing.

- **Predicted** [I]: span 10.58 + 2.76 + 1.36 + 0.3 = 15.0 ms; the seven
  slices 3.35; G about 11.7; B 1.5 to 3; T 13.7 to 15.2.
- **Rule, fixed before the run**, Paris 1280 × 800 `zoom`: T = G + B +
  0.5 ms, against the plain frame of the same run set. **T at most 16.0:
  a design is written. T at least 19.0: the idea ends.** Between: the
  owner decides. `deep-zoom` and 2048 × 2048 are reported, not judged.
- **Not settled by it**: the new kernels' time (a design's own experiment,
  as x12b was), and anything about the block.

## What the design must answer

1. Many runs in one frame: shared dispatches, order, groups across a
   boundary; from how many shapes a run is used at all.
2. What a block does when part of it leaves or enters: a guard exit, a
   scene edit, an insertion that moves every later index.
3. Who promises the content is unchanged, and what a wrong promise draws.
4. Shared rasters, window clips and a level per run.
5. Whether the saving holds at a steady 60 Hz.

## Not known

- The GPU's time for this work when nothing overlaps it, and whether an
  idle GPU slows (OQ-45 records 2 to 2.8 times after idling;
  `gpu-levels.md` no loss at 17 ms behind a spinning thread).
- The short pass's cost; the paired-frame split assumes equal per-shape
  costs in the two frames.
- The pool's block tenant: its effect on compaction and on `PoolLog`.
- The tip with cpu1's three savings together, and design/033's S, are not
  timed; the "today" column moves with them.
- Tiger: its steady frames have 0.1 ms of CPU; a run gives it nothing.
- Any of this on another GPU, or on Vulkan.
