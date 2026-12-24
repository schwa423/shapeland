# Findings: placing a zoomed scene's shapes on the GPU

Status: Findings (2026-12-24)
Charter: [spinext-gpu-placing.md](spinext-gpu-placing.md) · Reading and
arithmetic only; nothing was built, run or timed. Web sources for section 6
are search results; no page was opened.

## Summary

**Most of what the CPU does per shape on a zooming frame is bookkeeping,
not placing, and it goes away with a contract, not with a kernel.** Of the
18.6 ms the CPU builds on a Paris zoom, about 2.5 to 4.5 ms is arithmetic
that belongs to a shape (its offset, its box, its placement, its bounds).
The rest, about 14 ms, exists because each shape is its own customer of the
retention layer and of the renderer: an 88-byte key hashed into two maps, a
raster id, a pool slot, a queue entry, three table rows written by the CPU,
a place item, a release. On such a frame no key can hit, every raster lives
one frame, and every table row is a prefix sum away from the row before it.

**Recommendation: write a design for a *run*: a retained list of instances
in GPU memory, drawn under one transform, with the CPU keeping only the
arithmetic in 64-bit floats and the GPU doing the bounds, the allocation
and every table. Run the probe of section 7 first; it needs no kernel.**
Do not move the float arithmetic to the GPU now: Metal has no 64-bit float,
so byte-identical placing there means emulating IEEE doubles in integers or
changing `SPEC.md`, for about 1 ms more.

| Frame (Paris, 1280 × 800) | Today, ms | Its GPU time, ms | With a run, ms | Saved, ms |
|---|---|---|---|---|
| steady zoom, rotation, fractional pan | 25.3 (24.1 with cpu1's A) | 10.6 | 12.5 to 13.5 | 11 to 13 |
| the same at 2048 × 2048 | 31.3 (29.7) | 16.7 | 18.5 to 19.5 | 10 to 12 |
| zoom back in to a held level | 19.2 | 10.4 | 12 to 13 | 6 to 7 |
| deep zoom (31 shapes of 50,620 in view) | 7.6 | 2.4 | 4.2 to 5 | 2.5 to 3.5 |
| pan by whole pixels | 4.1 | 2.6 | 3.1 to 3.4 | 0.7 to 1 |
| cold level crossing | 72.8 and 41.9 | 14.8 and 11.8 | not sized | under 10 [G]; the hitch stays |
| first frame, a frame after a scene edit | | | | none: the list is built or edited |

Today and GPU columns [M, `spinext/reports/data/j7-direct/a/summary.tsv`,
`bench-second`, `frame_wall` and `gpu_frame`; `cpu-savings-1.md` for cpu1].
The last two columns [I]: the frame becomes the GPU's time plus 1.5 to 2 ms
of CPU, 0.1 to 0.5 ms of new kernels and 0.3 ms of wake-up (sections 3, 4).

**Against the state of the art this closes a gap; it does not open a lead.**
Compute Vello draws the same Paris zoom, its scene encoded once and appended
under the view's transform, in 10.4 ms with 2.9 ms of CPU, and in 11.9 ms at
2048 × 2048 [M, `spinext/reports/vello-scenes.md`]. A run brings Spinext
from 2.3 times that frame to about 1.2 to 1.3 times at 1280 × 800 and 1.6
times at 2048 × 2048. After it the frame is the GPU's, and the next gain
has to come from GPU work (design/023 and its like).

**Biggest obstacle:** every size the CPU fixes before a dispatch (pool room,
number of chains, key widths, the frame sort's capacity) comes today from
per-shape bounds the CPU computed; and the raster pool is a per-slot CPU
allocator. A run needs the pool to take a block as one tenant, and needs
true sums from the CPU's short pass in place of per-shape records.

**Least sure of:** that the GPU keeps its 10.6 ms when it no longer runs
under the CPU's work (its clock follows the load, OQ-45); and what the short
CPU pass costs (10 to 30 ns a shape is a guess).

## Conventions

[M] measured, table named · [R] read, file and lines on branch `spinext`,
2026-12-24, under `spinext/crates/` · [I] inferred, basis given · [G]
guessed · [W] a web search's result text. "The trace" is
`spinext/reports/cpu-trace-paris.md` (before cpu1). One M1 Max (D-103).
Terms as `spinext-cpu-frame-cost-findings.md`. A **run**: a list of
instances whose paths, paints and order are unchanged, drawn under one
view. **Short pass**: one CPU loop over a run that does only the float
arithmetic and a few sums.

## 1. What each per-shape output is for, and who needs it when

| Output, per shape | Made at | Needed by | Before the GPU runs? | Read back by the application or the layer? |
|---|---|---|---|---|
| Offset d and phase f, in f64 | `demo/view.rs` 331-355 | C of the placement; the instance's dx, dy | no, as values; yes in today's arithmetic (f64) | no |
| Control box under L, cull decision | `demo/frame.rs` 218-239, 1029-1048 | whether the shape is in the frame; the count `culled` | only as a sum bound (below) | `culled` is a counter: a frame late is enough |
| "Oversized", refusals G2 to G7, P over the piece capacity | `demo/frame.rs` 1049-1064; `spinext-core/src/flat.rs` 806-894; `renderer.rs` 4006 | routes the shape to the CPU's clipper, to R19 or to the CPU fallback | **yes, per shape**: these change which code makes the raster | errors and `refused`: yes, as decisions |
| Key (fill, L, phase, clip, level) | `demo/frame.rs` 263-269, 1066-1075 | a hit in the layer; a duplicate in the frame | no: L is in the key, so no key of a zooming frame is held | no; the layer needs only "this run, this view" |
| Placement A, C | `flat.rs` 856-876 | the transform kernel's row | no | no |
| Corner box, P, I | `flat.rs` 929-1005 | row words and entries reserved; chain cut; key widths; place items | **as sums and maxima**: Σ P, Σ (rows + 1), Σ n, the largest rows and columns, Σ candidate tiles | no |
| Raster id, header slot | `renderer.rs` 4037-4064; `batch.rs` 1339-1358 | the frame's instance rows; release | no, if the run owns a block of slots | the application holds ids only to hand them back |
| `FlatRow`, `BatchFill`, place item | `renderer.rs` 2237-2280; `model/packed.rs` 140-196 | kernels | no: each is a prefix sum over the rows before | no |
| Counters and logs (`SecondBuilt`, `FlushLog`, `PoolLog`) | `demo/frame.rs` 721-730 | HUD, tests, timing | no | a frame late, as the overflow words are read today (design/017 "Reporting") |

- **What the CPU must know before a dispatch is encoded** [R]: how many
  chains there are, since each is a fixed set of dispatches (`plan_flush`,
  `renderer.rs` 754-786; closed at 2^21 pieces of bound or 45 key bits,
  design/017 379-382); each chain's sizes; the pool's growth; and the
  frame sort's capacity and banding, from the candidate total
  (`renderer.rs` 3076-3094). All are sums or maxima over shapes.
- **What must stay a per-shape CPU decision**: only the three routes of
  the third row. On Paris's steady frames they select no shape: 0 refused
  [M, `gpu-transform-g7.md`]; on the deep zoom 29 of 31 shapes in view are
  clipped [M, design/017 486]. Each is monotone in the zoom for a given
  path, so a threshold per path found at upload would select them without
  visiting the rest [I]; the short pass finds them anyway.
- **Nothing has to be read back inside the frame** [I]. The retention
  layer's own need is to release what a run made and to reuse it on a
  whole-pixel move: both are per run.

## 2. Which frames qualify, and how a frame says so

- **Qualify**: a change of the view's matrix or fraction over unchanged
  content at a held level: `zoom`, `rotate`, fractional pan, the returning
  crossings. The frame kind is known in O(1) (`demo/view.rs` 518-538) [R].
- **Gain a little**: whole-pixel moves. Today's `shift` adds the pan to
  every instance and copies the frame (`demo/frame.rs` 857-922, 838), and
  the render call builds a place item a shape: 1.17 ms of CPU [M]. With a
  run the pan is one pair of numbers.
- **Do not qualify**: the first frame and scene edits (the list is
  written); cold crossings in their per-path part (flattening and upload
  stay per path on the CPU; the run's path references are rewritten).
- **Shapes outside a run inside a qualifying frame**: clipped, refused and
  over-capacity shapes; they keep today's path and are patched into the
  run's order as rows that name a finished raster. Group clips
  (`demo/frame.rs` 1193-1209) are placed like instances and fit a run.
- **How a frame is told.** The renderer holds, per run, rows in GPU
  memory: the path (by `FlatId`, through a table of arena bases, since
  compaction moves bases; design/017 142-146), its figures (stored box,
  L_x, L_y, n, subpaths, exponent), colour, opacity, group, clip. The
  application edits rows by difference and draws with (run, view). That
  replaces the walk that checks the scene each frame (`resolve`, 0.4 ms
  [M, the trace]; `demo/frame.rs` 396-423). A row edited while a committed
  command buffer reads it needs design/014's busy-until rule or a second
  copy [I].
- **In a scene graph** a run is the content under one transform node that
  did not change: the shape Flatland's sessions already have [I].

## 3. The kernels and their cost

The short pass writes one row a shape (offset, C, a flag: 24 to 32 bytes)
and keeps the sums of section 1. Then, per flush, a fixed sequence:

| Dispatch | Threads | Does |
|---|---|---|
| bounds | one a row | corner box by the vertex rule in `long` (as `flat.metal` 81-84), rows, columns, P, I; all 0 for a culled row |
| scans | three dispatches a quantity today (`batch.rs` 429-469), or three in all with a scan of several words | exclusive sums of n, P, rows + 1, I, live rows, candidate tiles |
| cut | one thread | chain ends: at most one search of 32 steps a chain over the summed P |
| tables | one a row | `FlatRow`, `BatchFill`, the slot's reservation, the place item and the frame's instance row |

- **Count**: 6 to 21 dispatches a flush, none per item [I]. A dispatch
  costs about 1.65 µs inside a frame; an indirect one 3.7 µs more [M,
  `spinext/reports/dispatch-cost.md`]: under 0.05 ms.
- **Work** [I, from measured rates]: the integer transform kernel costs
  32.5 ps a point beyond a fixed 10 µs [M, `xform-kernel.md`]; a prefix
  sum about 39 ps an element [I, `dispatch-cost.md`: four scans of 8
  million, 99.5 µs being 8% of them]. For 50,620 rows the bounds are a few
  times a point's work (128-bit products for P), the scans 2 µs each, the
  tables about 7.5 MB written. **0.1 to 0.5 ms of GPU time** [G for the
  upper end: no kernel here writes that many bytes a thread].
- **No new indirect dispatch is needed**: the short pass gives true bounds
  (Σ P over the shapes it kept, by exponent class, since A depends only on
  the matrix and the path's exponent; `flat.rs` 859-868 [R]), so chains
  are encoded for that bound and an empty one returns at once. A chain
  encoded and not needed costs its about 55 dispatches, 0.1 to 0.3 ms [I];
  the piece bound is 1.9 times the pieces on Paris (design/017 410-411).
- **The CPU that remains** [I, G]: the short pass at 10 to 30 ns a shape,
  0.5 to 1.5 ms; encoding and commits, under 0.3 ms (the deep zoom's
  flushes and render call are under 0.25 ms together [M, the trace]).

## 4. Kept rasters, levels, early flushes, failures, byte equality

- **Kept rasters.** A run's rasters are one block: slot i of the block is
  row i's raster, its entries and row words one range. A move reuses the
  block; the next changed view makes a new block and releases the old one
  in one call under design/014's values. That is the "raster lifetime
  class" design/033 leaves open (its "Not proposed", item 3). The pool
  today assigns, learns and releases slot by slot (`batch.rs` 1339-1358,
  1414-1460) and its compaction moves slots: it must learn to treat a
  block as one tenant. **This is the largest piece of new design** [I].
- **A full pass at the same L** (a pan that leaves the guard rectangle):
  today the keys hit. With a run, rows culled before and wanted now are
  made, the others kept; the GPU has last frame's flags [I]. Not sized.
- **Levels.** The level is the frame's, from ‖L‖ (`layer.rs` 513-533): no
  per-shape work. A run keeps a path reference per held level, as the
  layer keeps two maps (design/018).
- **Early flushes.** A run's whole raster work is committed at the start
  of the frame, so T1 and T2 have nothing to do for it; they stay for
  fills outside runs. design/033's S and M have no object on a run's
  frames (no miss to stream, no key to retire) and keep their value for
  frames that do not qualify [I].
- **Capacity failures.** A shape over the piece capacity is found by the
  short pass (P needs only the class's A and the path's sums) and takes
  today's fallback. Pool room, scratch and chains come from the pass's
  sums, which are true bounds. The clamps and the overflow word stay as
  the second guard; what the word means today is an internal error, and
  that does not change [I].
- **Byte equality.** In the recommended form every value that reaches a
  kernel is today's: d, f and C come from the same f64 code, run on the
  CPU; the corner box is the vertex rule, exact in `long` under G6 as the
  transform kernel already relies on (design/017 434-445); P and I are
  integer formulas (`flat.rs` 989-1005). `cpu` and `simd` serve a run by
  today's loop moved behind the same call. So pixels cannot change, and
  the new kernels are checked row for row against the CPU's
  `validate_placed`, as x12b checked the vertex rule [I]. What changes is
  below the pixels: ids, slots, chain cuts, `FlushLog` and `PoolLog`.
- **If the floats moved too**: `place`, the control box and G3 to G7 are
  about 40 double operations a shape; a kernel would emulate each in
  integers with exact rounding, or the rule would be restated in integers
  in `SPEC.md`, as the flattening study found for F2. It would also make
  errors and the three routes of section 1 visible only after the GPU ran.
  Gain: the short pass, about 1 ms. Not recommended.

## 5. Fit

- **design/023 (per-tile).** Its raster stages need per fill what a run's
  bounds kernel makes: the transform row, the box (for the slot table) and
  design/017's piece bound as record bound (design/023 section 3,
  "Sizes"). The allocation scan would hand out slot words, not row words.
  Two interactions [I]: design/023 says early commit is required because
  raster work hides under the CPU; with a run nothing hides, so its staged
  times become frame times and its comparisons would be redone on that
  footing. And a run makes design/023's question the next one, since the
  frame is then all GPU: 10.6 ms where the present pipeline's staged sum
  is 7.2 and the per-tile path's with rule I 6.2 [M, design/023 Summary].
- **Vulkan.** Nothing new is asked: no subgroup operation, no indirect
  dispatch; 64-bit integers as design/017 already needs (absent in about
  half of recent Android reports, where two 32-bit halves serve, OQ-38);
  the scan's 1,024-thread groups are today's open point (core Vulkan
  guarantees 128) [R, `spinext-vulkan-feasibility-findings.md`,
  `spinext-fewer-dispatches.md` section 6]. The run's rows and tables are
  about 10 MB for Paris, far under a 128 MiB binding [I]. One submit at
  the frame's start leans less on cheap unwaited commits than early
  flushes do (design/033 "Portability notes"). GPU rates are one Apple
  GPU's; nothing is known for another.
- **Fuchsia subset.** All of this is inside Spinext. What crosses the
  renderer abstraction is "this retained list under this transform", which
  a renderer without such kernels can serve by a CPU loop; no scene-graph
  crate sees a kernel or a table, and Forma is not touched [I]. What Forma
  itself offers for a transformed retained layer was not read [G].

## 6. What others do

- **Vello (compute).** The scene is flat streams; appending an encoded
  scene under a transform rewrites each stored transform on the CPU, a
  linear pass [W, docs.rs, `vello` `scene.rs`]; bounding boxes, binning,
  allocation and tiling are GPU stages with a constant 15 to 19
  dispatches, two of them indirect, and no readback unless the "robust"
  path reads a bump buffer [R, `research/gpu-2d-state-of-the-art.md`
  52-62]. Its Paris frame here: 10.4 ms, 2.9 of CPU [M]. Its fixed buffer
  sizes gave a wrong Paris frame in one configuration [M,
  `vello-scenes.md` "Limits"]: the capacity question of section 4, left
  open there. Vello keeps a linear CPU pass, as the recommendation does.
- **Rive.** The CPU writes records and segment counts per path per frame;
  the GPU makes the vertices; nothing is retained
  [R, `research/rive-renderer.md` 51-62, 125].
- **Spinel.** A raster is path × transform × clip, built on the GPU and
  retained; placing takes rasters one by one, and translation at placing
  was planned and never built [R, `research/spinel-like-renderer.md`
  26-48, 96-111]. Nothing in those notes is an instance list under one
  transform; a zoom means new rasters, commanded per raster by the host [I].
- **Game engines.** GPU-driven rendering culls instances in a compute
  pass, compacts the survivors by a prefix sum or an atomic counter and
  draws with a count the GPU wrote under a maximum the CPU set, with no
  readback [W: the Vulkan samples' multi-draw-indirect page at
  docs.vulkan.org; slides of Vulkanised 2026 at vulkan.org; `rend3`'s
  culling source at docs.rs]. The pattern "the CPU gives a maximum, the
  GPU the count" is section 3's bound.

## 7. The probe

**A staged frame, no kernel.** A block beside `bench-second`'s `zoom`:
with early flushes off and the tail floor at its maximum (the hooks
`set_early` and `set_tail_floor`, `renderer.rs` 5271 and 5296 [R]), the
frame's placing and commit run before the timer and leave every fill
queued; the timed span is the render call, which then carries the whole
flush, to the GPU's completion. Run once traced, then 16 runs.

- **It measures** what no table holds: the frame's whole GPU work started
  at once on an idle GPU, and the submit around it.
- **Read as** G = the timed span less the traced slices of table writing,
  frame tables, place items and validation, all of which a run removes.
  Predicted: span about 15 ms, G 11 to 11.5 ms [I: 10.58 + 2.8 + 1.4 + 0.3,
  `j7-direct` and the trace].
- **Rule, fixed now**, Paris 1280 × 800: **G at most 13.0 ms: the design
  is written. G at least 16.0 ms: the idea ends**, since less than 8 ms
  would be left to save for a new contract, a pool change and new
  kernels. Between: the owner decides. The same block at 2048 × 2048 and
  on `crossing-back-in` is reported, not judged.
- **Size** [G]: 100 to 150 lines in `spinext-timing`, on a side branch,
  nothing in a kernel, `SPEC.md` or an API; about a quarter of an hour of
  machine time.
- **Not settled by it**: the short pass's cost (a loop over Paris's
  anchors and figures timed alone would tell, about 60 lines) and the new
  kernels' time (a design's own experiment, as x12b was).

## Not known

- The GPU's time for this work when nothing overlaps it; the probe's point.
- How the 10.2 ms of placing divides between arithmetic and bookkeeping;
  the 2.5 to 4.5 ms above is the earlier study's estimate from a profile.
- How much of the deep zoom's 4.0 ms of placing is its 29 clipped shapes.
- The pool's block tenant: its effect on compaction and on `PoolLog`.
- The tip with cpu1's three savings together, and design/033's S, are not
  timed; the "today" column moves with them.
- Tiger: its steady frames have 0.1 ms of CPU; a run gives it nothing.
- Any of this on another GPU, or on Vulkan.
