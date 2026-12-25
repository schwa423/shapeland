# 034 — Spinext: building the per-tile path and its coverage rule
Status: Approved (2026-12-24, D-156), each question as its option (a); Q3 is a leaning; its memory and steps t2 to t6, t8 to t10 and c1 amended by design/037 (D-174)
Answers: OQ-55. Bears on OQ-38, OQ-56, OQ-83, OQ-84, OQ-92.
Basis: D-151, D-153, D-84, D-109, D-112, D-122, D-139, D-140, D-142, D-148; design/023 (the rule, the
probe, section 5); the CPU study of the rule (branch `spinext-pt1`, "the study"); the probe (branch
`spinext-pt0`); `research/spinext-per-tile-open-points.md` (OP); in `spinext/reports/`:
`per-tile-zoom-trimmed.md`, `per-tile-pan-trimmed.md`, `per-tile-pieces-count.md`, `dispatch-cost.md`;
`spinext/steps/pt0k.md`. Would amend, in its steps: `spinext/SPEC.md`, `spinext/COUNTERS.md` and the
files of section 1's table; design/006 and 007 (the rasterize stage); design/026 (when its steps start).

## Summary

**What is being built.** Spinext's GPU renderer (`metal`) today turns each shape into small *pieces*,
one for each pixel an edge passes, sorts all of them by pixel and sums them into a compact *raster*
that it keeps; a frame then sorts the visible (shape, tile) pairs and draws. This is the **sort-based
path**. The **per-tile path** keeps a shape as squares of 16 × 16 pixels (**slots**), each empty,
wholly covered, or 256 *coverage bytes*; a frame lists, for each tile of the screen, the shapes over
it, sorts each short list where it lies and blends the bytes. No sort runs over the whole frame.
**Rule I** is a new rule for the coverage of a pixel an edge crosses: the exact area on one side of
the edge within each pixel row, rounded down once at each pixel-column line. It needs no 64-bit
arithmetic and no ordering of cut points, which is what makes the per-tile path fast. The owner
adopted both (D-151). Judged on one Apple GPU, the probe drew the twelve zoom frames at 0.79 to 0.995
of the sort-based path's time and ordinary pans at 0.81 to 0.91 [M].

**How.** (1) *The rule, in one merge*: on a side branch `cpu` (the reference renderer), then `simd`,
then `metal`'s sort-based path move to the rule, each held to the one before byte for byte; `spinext`
receives them as one merge commit, never holds two rules, and both paths then share the goldens. (2)
*The per-tile path, born on rule I*, behind a setting, the sort-based path staying the default; every
existing GPU suite holds it to that path's bytes and to `cpu`'s. (3) *One judged comparison* of the
two paths on one rule decides which is the default.

**What changes on screen:** slanted edges, by at most 7 levels of 255, on 0.2% of the goldens' pixels
(292 of 729 scenes); axis-aligned shapes not at all [M, the study]. **What the owner is asked again:**
the rule's merge (step r5, on the final list of changed files), making per-tile the default, and what
becomes of the sort-based path. **Not known:** any GPU run of the sort-based path under rule I; long
lists (section 6), designed here and never run; anything on another GPU. **Cost:** about 3,000 lines
for the rule and 18,000 for the path [I]; 17 steps; about 12 hours of GPU time at gates; `simd` 6 to
12% slower in a rough run [S]; 1.71 of today's memory on one Tiger row (D-140).

| Question for the owner | Pick |
|---|---|
| Q1. When per-tile starts | its CPU model at once, on a branch of its own; its kernels after the merge |
| Q2. The comparison's rule | design/023's, with four named changes |
| Q3. The sort-based path after the comparison (a leaning; decided after it) | removed, with a tag |
| Q4. Long lists: over 2,048 shapes on a tile, over 4,096 segments in a slot | a fixed number of dispatches for both, D-84 kept |
| Q5. Pans that leave the prepared area, which today would keep the old default | the cheap fix first, the second if a steady pan needs it; rows that still lose go to the owner |
| Q6. When the Vulkan port may start | table and planner after step t2; per-tile kernels after the comparison |

## Terms

- **Tile**: 16 × 16 pixels of the surface. **Slot**: a tile of a raster's own grid. **Block**: a
  slot's 256 bytes. **Record**: a segment listed under a slot it crosses. **Chain**: the fixed
  sequence of dispatches that turns a batch of shapes into slots. **Pool**: the buffers holding them.
- **Prepared** shape: the CPU transforms and flattens it and uploads segments. **Placed** shape: its
  flattened outline is held on the GPU (design/017) and a kernel transforms it.
- **Guard**: the surface grown by half its size each way; shapes are kept for it, so a pan makes no
  raster until the view reaches its edge. **Trimming**: cutting a shape's slots to the guard.
- **Key**: a (shape instance, tile) pair. **Blend**: the per-tile drawing stage. **Golden**: a stored
  hash of a scene drawn by `cpu`. **Fixture**: stored values from the prototype, a second
  implementation of `SPEC.md`.
- **Judged**: 16 runs a side, alternated, on mains power; the ratio's interval decides; a "slower"
  verdict repeats before it counts (D-66). Marks: [M] measured, judged or counted by a program; [S]
  measured roughly; [C] computed; [I] inferred; [N] not known. **Every time is from one Apple GPU.**

## Goals / Non-goals

Goals: every protected file the rule changes, by name; no commit of `spinext` on two rules; per-tile
with every feature of `spinext`; the comparison and what follows. Non-goals: coverage in fewer bytes
(OQ-84); a tighter tile bound (OQ-83); the port (design/026); other sources of coverage (OQ-61).

## Design

### 1. The rule's text, and what changes in protected files

**Conclusion: r0 gives the text with expected counts; r2 and r4 run every crate's tests and make the
list final; the owner's word before the merge is on that final list.**

The text is design/023 section 1's R24 to R26, R26's clause "i = r" dropped if r0 proves it implied.
Counts are the study's, on a tree older than the image item and over 13 test targets, none on the GPU.

| Protected file | Change | Expected |
|---|---|---|
| `spinext/SPEC.md`, with r5 | new text: R8, R24 to R27, R36 (steps 2 to 4, "Observed"), example 9.2. Reworded, values unchanged: R28 to R31, R34, R35, P1 to P4, section 9's opening, the derivations of examples 9.1 and 9.3 | 16 rules, 3 examples |
| `spinext/SPEC.md`, with t2 | R47 item 2: a renderer may hold a raster without a raster value (section 7) | 1 item |
| `spinext/COUNTERS.md` | `pieces`: the keys a band piece emits | 1 definition |
| `spinext/spec-check/` | the prototype's rasterizer and worked examples | written anew from the text |
| `fixtures/raster.json`, `fixtures/frame.json`, `fixtures-clip/frame-clip.json` | regenerated by the prototype | 128 of 171, 15 of 52, 13 of 23 [M] |
| `fixtures-image/frame-image.json` (38 cases), `goldens/goldens-images.txt` (40) | regenerated | [N] until r2 |
| `goldens/goldens.txt`, `goldens-flat.txt`; `goldens/images/` | regenerated by `cpu` | 292 of 729 each; 59,301 of 26.8 million pixels, at most 7 levels, mean 1.4; 14 of 19 pictures [M] |
| `corpus-exceptions.txt` | `M-C.svg` and `invalid-transform.svg` now pass and leave. `M-A-trimmed.svg` (83 pixels beyond tolerance against resvg, limit 80) enters on D-153's condition | two out, one in |
| testkit: `conformance/accuracy.rs`, `clips.rs`, `fixtures/examples.rs` | the bound's constant (129 to 132 of 8192 a segment); example 9.2 | 3 files |
| Tests whose text pins pieces or the walk | `spinext-cpu/tests/counters.rs`; `spinext-metal/tests/`: `model_items.rs`, `gpu_items.rs`, `stage_checks.rs`, `stage_check/mod.rs`, `model_batch.rs`, `model_anchor.rs`, `model_narrow_walk.rs`, `gpu_narrow_walk.rs`, `narrow_walk/mod.rs`; unit tests in `spinext-cpu/src/{rasterize,lib,coverage}.rs`, `spinext-simd/src/{raster,kernels}.rs`, `kernels/vector_tests.rs`, `spinext-core/src/raster.rs`, `spinext-metal/src/model/rasterize.rs` (example 9.2's six pieces), `spinext-metal/src/raster.rs` (the piece bound's exactness), `spinext-timing` (`flat_bounds.rs`, `flat_bench/counts.rs`) | 21 files |
| Stored hashes outside `goldens/` | `spinext-metal/tests/image_sources/mod.rs`: the hash of `rasterize.metal`'s generated source, or all five (below). `spinext-timing/tests/demo_second_checked.rs`: 14 frame hashes of a scene with slanted strokes | 2 files |
| Comments that state today's piece counts | `spinext-metal/tests/gpu_early.rs`, `spinext-timing/tests/gpu_flush_overlap_rows.rs` | comment only |

- **One hash, not five.** `image_sources/mod.rs` also stores the source hashes of `composite`,
  `place`, `flat` and `xform.metal`, whose shared header holds the piece key's area bias (2016, to be
  2047). r4 names the new bias in `rasterize.metal` alone; if it cannot, all five change, once.
- **The 60 tests.** With the rule swapped in, 60 tests of the study's 13 targets fail [M], most on
  stored data. None is deleted or weakened; two gain a case (a cell run that emits no key; no
  horizontal piece of cover 0).
- **Final list.** r2 and r4 run the tests of every crate, GPU tests included, on the moved tree. A
  failing test in a file not listed above stops the step and joins the list the owner sees.
- **D-153.** r2 compares `M-A-trimmed.svg`'s 83 pixels with the exact shape: listed if ours are at
  least as close as resvg's; back to the owner if not.

**The goldens, made anew and checked against more than ourselves.** A golden is `cpu`'s own output,
so equality with it says nothing about the rule. Six checks:

1. *Two implementations from the text.* The prototype is rewritten by an agent that has seen neither
   `cpu`'s code nor the study's; fixtures come from it; `cpu` must equal them.
2. *The rule's integers, exactly.* On the prototype's own output, in rationals: for each band piece
   and each column line, 0 ≤ exact doubled area − (sum of T) < 1, and each row cut equals the exact
   crossing rounded half up. r0's 20 hand cases, ties and negative coordinates among them, are stored
   as fixtures worked by neither writer. This catches a floor read as a rounding, which 3 would pass.
3. *The exact area.* Every fill of every golden scene, each pixel against the exact integral: equal
   where no segment enters it (R35), within R36's bound where R36's condition holds.
4. *What may change.* A golden with no changed pixel keeps its hash (437 of `goldens.txt` expected).
   Elsewhere every changed pixel is one a slanted segment enters, and none moves by over 9 levels.
5. *An outside renderer.* The corpus check against resvg passes with the exceptions as amended.
6. *Tile sizes.* 4, 8 and 16 give equal bytes before a hash is written.

### 2. The switch in one go

**Conclusion: a branch `spinext-rule`, four steps, one merge commit made with `--no-ff` and never
fast-forwarded. Following first parents, `spinext` goes from every renderer on today's rule to every
renderer on rule I.**

- Order on the branch: prototype and fixtures (r1); `cpu` with the goldens (r2); then `simd` (r3) and
  `metal`'s sort-based path (r4), independent of each other. Renderers not yet moved fail the new
  fixtures on the branch only. r5 merges current `spinext` in, makes anew any golden that arrived
  meanwhile, runs the full check and merges. A branch that merges after r5 (gradients, recovery,
  shared levels) takes `spinext` in first and makes its new goldens again.
- **The sort-based path under rule I** (design/023 section 2): only what a segment emits changes; the
  kernel is a port of the study's 32-bit cell run [M]. About 900 lines and a gate, for code that may
  live only until the comparison: it is what lets the two paths be compared on one rule.
- **Kernel rules** (`pt0k.md`), for every kernel here: no real function call; no reciprocal by
  `mulhi`; each kernel's test dispatches twice on realistic input, negative coordinates included, and
  compares with the CPU, with shader validation and without.

### 3. Which is first: the sort-based rewrite, or per-tile

**Conclusion: the rule, with the rewrite, merges first; per-tile is then built on rule I only.**
Nothing is written twice, `spinext` keeps one rule and a working default at every commit, and
per-tile has two oracles while it is built: `cpu`, and the sort-based path byte for byte. Per-tile
first on today's rule would need a 64-bit coverage kernel, its model and tests, all deleted at the
switch, and would move four renderers in one merge. Per-tile first on rule I would put two rules on
`spinext`. Per-tile's CPU model needs only `cpu` under the rule: it starts after r2 on a branch of
its own, `spinext-pt-model`, and merges after r5 (Q1). The risk of the pick: the rewrite stands
before everything, and the default path's speed may move at the merge (stop figure in "Steps").

### 4. The per-tile path in the product

**Conclusion: one public `metal` renderer with a setting fixed at creation; the probe's stages; both
ways of making slots; growth by a quarter.**

- **The setting** is an argument at creation, `Path::SortBased` (default) or `Path::PerTile`; a
  renderer never holds rasters of both. Only the test hooks read an environment variable, so the
  existing GPU suites run under either path unedited and no stray variable changes a user's renderer.
  Until the step that builds it, per-tile answers an image, a paint or a second render in a frame
  with an `Error`, never with wrong pixels; the probe's panics become `Error`s too.
- **Both ways of making slots, prepared first**: the `Renderer` trait and every conformance suite
  give prepared shapes (t2); the demo and eight of the twelve zoom rows give placed ones (t5).
- **Trimming** is in the product: without it two crossing rows read 1.29 and 1.37 of the sort-based
  path, with it 0.91 and 0.80 [M]. Its cost is the subject of Q5.
- **Memory** (D-140): the pool grows by a quarter when full: 0.51 to 1.14 of the sort-based pool's
  capacity on eleven of the twelve zoom rows, 1.71 on Tiger 2048 × 2048 crossing a detail level, the
  agreed exception [C]. Not timed [N]: a growth's copy, up to 1,449 MB over a scene's first nine
  frames, old and new buffers alive together, up to 973 MB [C]. t4 times it; the comparison has rows.

### 5. What `spinext` has, and what the steps wait for

| | On `spinext`? | What per-tile does | What may break |
|---|---|---|---|
| Images; renders into an image; shadows, blur, frosted glass (design/024, 022) | yes | t7: the blend reads texels as composite's image form, from one shared source of colour functions; a pool image as target | composite's source hash, which must stay as r4 leaves it; lists sized for the surface |
| Held outlines (design/017); early flush (design/019) | yes | t4, t5: units close on the same triggers; the block bound comes from the placement's own piece bound | a batch call that is not once a frame |
| Images from outside, bookkeeping (design/028); trace markers (design/021) | yes | t4, t8, t9: every command buffer takes a timeline value; a slice a stage | a pool copy ordered wrongly against a release |
| Frame slots (design/025) | the CPU model only; the renderer's part waits for the owner (D-122) | nothing new: today's two sets a renderer, a render each | a third render in flight waits, as today |
| Paints (design/029) | no: being built on its branch | whichever of its kernel steps and t7 lands second adds the blend's form | a step written for composite alone |
| Shared levels (design/027, 032) | no: merges if its timing passes (D-148) | whichever of it and t5 lands second proves the bound for a shared level | none known |
| Failure recovery (design/030); fewer maps, shapes sent while placing (design/033) | no: on their branches | whichever of each and t8 lands second makes `recover()` drop pool and chains, and a frame undone return its ranges | a lost chain's ranges freed twice |

No t-step waits for a side branch. The rule for all three "no" rows: the later of the two carries
the join and its tests.

### 6. Long lists

**Conclusion: both limits of the probe are lifted with a fixed number of dispatches, so D-84 holds,
and no input that R7 allows fails. Designed here, never run [I]; step t6.**

- **Over 2,048 keys on a tile.** The sort handles 2,048 keys at a time in 16 KB of shared memory; a
  longer list is sorted in runs of 2,048. **Three further dispatches, in a frame with more than 2,048
  instances and clip keys, none otherwise**, each merge groups of 9 runs: a key finds its place by
  binary search in the 8 other runs of its group and is written to the other of two key buffers (the
  second as large as the first, 8 bytes a key). Three passes merge 729 runs; R7 allows 544. After the
  third pass the long tiles are in the second buffer, from which the blend reads them. A thread finds
  its tile by binary search in the tiles' starts; keys of short tiles are left where they are.
- *Drawing a long tile.* The blend loops to the list's end, as composite does. In the last pass each
  opaque key's place is folded into its tile's word by an atomic maximum; the blend starts there, as
  it does for a short list. Without that, a tile with 50,000 shapes under one opaque panel would cost
  nearly nothing today and 10 to 50 ms here [I], with equal pixels.
- *D-84 and cost.* The count is none or three, whatever the scene holds beyond 2,048 shapes: it does
  not grow with fills, paths or segments. The CPU knows the frame's instances and clip keys, and with
  at most 2,048 no tile can be long. Idle cost: Tiger (182 shapes) nothing; Paris at most 18 us, three
  indirect dispatches at 5.9 [M, `dispatch-cost.md`], 0.5% of its 3.6 ms pan. At R7's limit of 2^20
  shapes on one tile the passes take 0.01 to 0.1 s, less than drawing that tile on either path [C].
- **Over 4,096 records in a slot** (no thread loops over more). The list of slots gets one item for
  each 4,096 records of a slot, all in the one coverage dispatch; an item carries its block and its
  first record, and an item of a crowded slot adds its 256 sums to scratch with atomic adds (sums do
  not depend on order, P1). **One further dispatch, in every chain**, turns that scratch into bytes.
  Scratch: 1 KB for each 4,096 records of a chain's capacity, 4 MB, cleared where used in each chain.
- **A shape too large for one chain** is made as several rectangles of its slots, each a chain of
  its own, the cover from the left carried in as trimming does. No sums cross chains. The rectangles
  are sized so that segments × (width + height − 1) is within a chain's records, and only a shape
  whose own bound passes a chain's capacity is split; one slot always fits (2^20 records of a
  chain's 2^24). Each part walks all the shape's segments, so such a shape may take more chains than
  its bound over a chain's capacity: a cost to be measured and stated, in D-84's words. Memory for
  its slots and blocks is as for any shape, and running out is an `Error`.

### 7. What a retained raster is, and what is lost

**Conclusion: a raster is a box of slots in its own grid, and blocks where an edge passes; it serves
every whole-pixel offset. Its winding values are gone, and no known plan needs them.**

| Lost with the sorted pieces | Used today by | Any known plan |
|---|---|---|
| Winding sums a pixel | the drawing stage, once | none: gradients and images colour a coverage byte (design/029); effects work on images; other sources of coverage (OQ-61) and graded identity (OQ-62) both name coverage bytes as their seam |
| `raster_value()` | conformance check 2; the timing harness's counts | **OQ-55 answered:** a per-tile raster's conformance is its bytes against coverage made from `cpu`'s raster value by R32 or R33; `metal` on this path returns a new `Error::Unsupported`, and R47 item 2 says so (t2) |
| Joining two kept rasters by adding values | nothing | masks (clips, a shadow mask of several casters) join at the segments: one fill of several outlines |

### 8. The comparison, and the sort-based path after it

**Conclusion: design/023 section 5's rule, with four changes; and one thing to decide before it.**

One binary, the setting off against on, both on rule I. Rows: `bench`, `bench-second`,
`crossing-back-in` (zoom and pan, Tiger and Paris, both sizes, prepared and placed), pans that leave
the guard, `first-heavy` (a scene's first frames), `text`, `typing`, `windows`, `cards`, the side
scroller, the multi-app scenes; paced blocks and peak memory (old and new pool together) reported
beside. **Per-tile becomes the default** if no `frame_wall` or `frame_cpu` row is established slower
with its interval wholly above 1.03, twice, and no capacity row is above 1.25.

1. *Tiger 2048 × 2048 crossing a level may read up to 1.73 in capacity*: D-140's 1.71, and the 0.02
   that t5 allows over the computed figure.
2. *A row above 1.03 whose GPU work is not above 1.00 and whose CPU time is not established higher
   goes to the owner, with its idle GPU time before the last command buffer and that buffer's time.*
   A frame that gives the GPU less to do can run at a lower clock (D-139, OP), but the same figures
   fit a frame that waits longer, a real fault. GPU work is compared with a fixed filler load on both
   sides while the CPU prepares, early commits kept.
3. *Rows for what `spinext` gained* (images, effects, text, typing, first frames). Their capacity is
   computed before the run (t9), so that a small scene's first pool size cannot break 1.25 by itself.
4. *Pans that leave the guard are judged with Q5's fixes in.*

**To decide before the run (Q5).** Such pans were judged once, all rows marked drift [M]:

| Per-tile over sort-based, `frame_wall` | CPU prepares | GPU places |
|---|---|---|
| Tiger 1280 × 800 | 1.125 | **1.062 [1.043, 1.076]** |
| Tiger 2048 × 2048 | 1.131 | **1.092 [1.061, 1.115]** |
| Paris 1280 × 800 | 1.239 | 1.009 |
| Paris 2048 × 2048 | 1.069 | 0.934 |

The cause is trimming: a trimmed shape is made again when the guard is (3 of Tiger's 182, 438 of
Paris's 50,620), where the sort-based path makes 0 or 1 [C]. **If the two placed Tiger rows repeat as
they read, the rule keeps today's default, over 0.05 and 0.18 ms.** The reports name two fixes.

- (i) Keep the prepared segments of the shapes on the guard's edge (1.5 MB on Paris). The prepared
  rows' preparation rises by 2.6 ms [M]; that this removes it is counted, not timed [I]. It does
  nothing for placed shapes. Built first.
- (ii) Keep a trimmed raster while the view is inside the rectangle it was cut to, and make the
  shapes near that edge again ahead (OP section 3, b; 60 to 100 lines; not built or timed). It
  reaches both ways, with limits: at most one extra chain a crossing on small scenes, a few a frame
  only where many shapes cross (a chain is at least 10 dispatches, 17 to 59 us, so three frames with
  a shape each can cost more in all than one frame with three); a pan fast enough to reach the edge
  first makes what is left in that frame, so the slow frame is rarer, not gone; old and new rasters
  of a shape are both held meanwhile. Built only if the steady pan below shows a frame worth it.
- **How (ii) is judged.** The `remake` rows jump half a surface a frame, so there is no frame ahead
  to spread work over: they are reported as the case it cannot help. Its row is a steady pan over
  several surfaces at a twelfth of a surface a frame, judged on its worst frame and its total, since
  a median hides one slow frame among many.
- "Trim only shapes larger than the guard" makes no Tiger shape again, at 17 to 50% more slots on
  the crossing rows [C].

**After the comparison** (D-151 leaves this until then; Q3 is a leaning):

| If per-tile is the default | In the tree | Running cost | Gives |
|---|---|---|---|
| **Removed (leaning)** | a tag on the last commit with both paths; the report; `spinext-sort`, a crate of its own | none | history: reviving it means carrying it over every paint and recovery step since |
| Parked | its code behind a cargo feature, off by default | CI has no GPU: it can compile the feature and run its CPU model tests, one job more. Its 20 or so GPU test files run only when the local full check is asked for the feature. Each later rule (paints, masks) is written twice, or the parked path refuses such frames and stops sharing their goldens. Shared code (timeline, images) changes under it unseen | a path that compiles, right as of its last asked run |
| Kept | both paths in every full check | 2,700 lines of kernels and model twins, 20 test files, about a third more gate time [I]; every later rule and kernel fault twice | a measured fallback and a second GPU answer |

**What removal loses**: `raster_value()` on `metal`, and conformance check 2 there, for good; the only
second GPU answer to hold a doubtful pixel against; and, should a phone's GPU prove slow at contended
atomic adds (none is measured), any fallback but the tag. Parked looks alive and is tested least.

## Questions for the owner

**Q1. When per-tile starts.** (a) Its CPU model on a branch of its own once `cpu` is moved, kernels
after the merge (pick): no day lost, one rule on `spinext`. (b) All of it after the merge: simpler, a
few days idle. (c) Kernels before the merge too: the merge then carries 10,000 lines more.

**Q2. The comparison's rule.** (a) Section 8's four changes (pick). (b) design/023's as written: the
Tiger memory row then keeps both paths whatever the times say. (c) No comparison, per-tile the
default once its tests pass: five hours saved, and nothing has judged images, text or typing.

**Q3. The sort-based path afterwards: a leaning now, the decision after the comparison.** (a)
Removed, with a tag (leaning): no running cost; loses what section 8 names. (b) Parked behind a
feature: compiled in CI, GPU-tested only when asked; it drifts, and each later rule is done twice or
refused. (c) Kept and fully tested: 2,700 lines, 20 test files, every later rule twice.

**Q4. Long lists.** (a) Section 6 (pick): three merge dispatches in a frame with more than 2,048
shapes, none otherwise, and one more dispatch a chain. D-84's sense holds: the count is none or
three, whatever the scene. Tiger pays nothing, Paris at most 18 us a frame (0.5% of its fastest), and
no depth that R7 allows fails. (b) Merge passes whose number follows the logarithm of the shape count
(5 for Paris, at most 10): more dispatches, and an exception to D-84's wording, for no gain. (c) An
error past either limit: free, and limits the specification does not have.

**Q5. Pans that leave the guard.** (a) The first fix of section 8 in step t9, the second if a steady
pan shows a frame worth it, judged on that pan's worst frame and total; a row that still loses goes
to the owner with its milliseconds, and does not by itself keep the old default (pick). (b) The
first fix only, and the two placed Tiger rows reported, not judged. (c) Nothing more:
if those rows repeat, the sort-based path stays the default. Beside all three: the frame takes 15 to
20 ms on Paris on both paths, mostly the demo's own walk of every shape (OQ-92).

**Q6. When the Vulkan port may start.** (a) Its table and planner (v0, v1) after t2, per-tile kernels
in GLSL after the comparison, when they stop moving (pick). (b) v0 and v1 now, on the sort-based
scan: part thrown away. (c) Nothing until the comparison. No phone can be measured in any of them.

## What approval covers

- **r0 at once**; r1 to r4 on `spinext-rule`; t1 on `spinext-pt-model`. **r5, the merge, only after
  the owner's word on r2's final list**, which is section 1's table with its counts filled in and
  any file the test runs added.
- With r5: the protected files of section 1's table, each changed only as its row says; the entry for
  `M-A-trimmed.svg` only if D-153's condition holds.
- t2 to t10 merged into `spinext` behind the setting, the default unchanged; with t2, R47 item 2 and
  one new `Error` variant in `spinext-core`; a stage in the check script; the comparison; about 12
  hours of gates; the picks of Q1, Q2, Q4, Q5 and Q6.
- **Not covered:** making per-tile the default; removing, parking or editing a sort-based test or
  kernel beyond r4; the renderer's part of design/025; design/026's v2 to v5 and its download.

## Steps (for the builders)

Before each step that builds, a different agent writes its tests and the mutations they must catch
(D-19); the builder may not edit them. A failed must-pass stops for the owner. Gate: minutes of GPU
time under the lock [I], the step's own runs; full checks are counted below.

| Step | Does | Must pass | Gate | After |
|---|---|---|---|---|
| r0 | The rule's text as a patch of `SPEC.md` and `COUNTERS.md`; section 1's table with expected counts; 20 hand cases. No code | a second reader finds the text and the study's code agree on the 20 cases | 0 | approval |
| r1 | Prototype, fixtures | check 2; example 9.2 reads 84, 94, 11 and 104, 207, 193, 107, 17 | 0 | r0 |
| r2 | `cpu`, testkit's constants, goldens; the final list, with three scenes' old and new pictures | checks 1 and 3 to 6; every crate's CPU tests run; D-153's comparison | 0 | r1 |
| r3 | `simd` | equals `cpu` on every suite; judged CPU time | 0 | r2 |
| r4 | Sort-based emit: CPU model, then kernel | key bound proved; model equals `cpu`, kernel the model; kernel rules; every crate's GPU tests run; judged against today's `spinext` | 55 | r2 |
| r5 | The merge | **the owner's word**; full check on the merged tree | 45 | r3, r4 |
| t1 | Per-tile's CPU model, long lists included | model frames equal `cpu` on fixtures, corpus, goldens at 4, 8, 16 | 0 | r2 |
| t2 | Raster part, prepared, run in order and waited for; the setting; R47 item 2 | each stage equals the model; kernel rules; bounds hold on every fill; no 64-bit integer or subgroup operation in kernel source | 15 | t1, r5 |
| t3 | Frame part: keys, lists, blend (plain), damage, clips, even-odd, open fills, tiles of 4 and 8 | render suites under both paths: 0 bytes from `cpu`; pans by amounts no multiple of 16 | 15 | t2 |
| t4 | Pool and chains: growth, ranges, early commits, timeline values, errors | lifetime and timeline suites; the replay of the probe's log gives the computed capacities; a copy timed | 15 | t3 |
| t5 | Placed shapes, trimming | placed suites; the block bound holds; all twelve rows' capacity within 0.02 of computed | 10 | t4 |
| t6 | Long lists | 2^20 shapes over one tile equal `cpu`, in at most twice the sort-based path's time; a long tile under one opaque shape draws only what is above it, by the skipped-key counter; 2^20 equal segments in one slot and a split shape equal `cpu`; idle dispatches under 1% of any pan | 10 | t4 |
| t7 | Images, renders into images, the shared colour source | image and effect suites under both paths; composite's hash as r4 left it | 10 | t3 |
| t8 | Two frames in flight, release order, images from outside, typing's copies | timeline and release suites under both paths | 10 | t4 |
| t9 | Demo, retention layer, harness sides, markers, Q5's fixes with the steady pan's row, capacities of the added rows | demo suites under both paths; 0 pixels differ over the bench views | 10 | t5 |
| t10 | Full check under both paths | 0 failures outside the named list | 90 | t6 to t9 |
| c1 | The comparison, its repeat, the report | every row of section 8; the rule applied | 300 | t10 |

- **At the same time, in worktrees of their own:** r3, r4 and t1; then t4 and t7; then t5, t6 and t8.
  Kernels are in three files (raster, frame, long lists) so that steps do not meet. Gates are one at
  a time.
- **Landing.** `spinext` takes a commit only after a full check (37 to 51 minutes lately). t2 to t9
  land in two batches, after t4 and after t8, each with a full check under both paths, about 150
  minutes more; t9 lands with t10's full check. In all: 100 for the rule, 95 for the steps' own
  runs, 240 for three full checks, 300 for the comparison: 735 minutes.
- **Stops.** r2: a golden outside check 4. r3: `simd` above 1.15 of today's on any of the study's five
  sets, twice (rough run: 1.06 to 1.12). r4: a sort-based `frame_wall` row above 1.03 of today's,
  twice (emit is under 10% of a flush [M]). t5: a capacity over its computed ratio by more than 0.02.
  t6: idle dispatches above 1% of a pan. Any step: a byte that differs from `cpu`; the sort-based
  path is a second witness, never a reason to accept such a difference.
- **Size** [I]: rule 3,000 lines changed; per-tile 18,000 (kernels 1,600, renderer 5,500, model
  4,000, tests 5,400, harness 1,500), against the probe's 12,000.
- **Kept for a port** (OQ-56, design/026): a slot's 4-byte word is 2 bits of kind and 30 of place,
  split between block index and page by one constant, so that pages of 128 MiB (2^19 blocks) need no
  new format; no 64-bit integer, no subgroup operation, at most 128 threads a group and 16 KB of
  shared memory, by t2's check of kernel source. Coverage in fewer bytes (OQ-84) would make the word
  8 bytes; it is decoded in one kernel function and one Rust function.

## Testing plan, portability, alternatives

- **Testing**: as "Steps" and section 1; mutations on CPU models only; the full check gains a stage,
  `metal`'s GPU suites under the per-tile setting.
- **Portability**: all inside Spinext; the renderer boundary does not change. Assumed of Apple GPUs
  (D-103): fast contended atomic adds (now also in crowded slots), cheap shared memory with barriers,
  one buffer of any size, a cheap GPU copy in unified memory, this machine's clock behaviour.
- **Alternatives**: per-tile first (section 3); a grid of pieces for large shapes (D-142; fails its
  rule at every size); crowded slots finished by dispatches that follow the largest fill (breaks D-84).

## Open questions introduced

- **OQ-93 — Per-tile's first frames:** what pool growth costs in time, and whether a first size taken
  from the scene avoids it.
