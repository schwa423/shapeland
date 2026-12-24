# 034 — Spinext: building the per-tile path and its coverage rule
Status: Draft
Answers: OQ-55. Bears on OQ-38, OQ-56, OQ-61, OQ-62, OQ-83, OQ-84, OQ-92.
Basis: D-151, D-100, D-109, D-112, D-139, D-140, D-142; design/023 (the rule, the probe, section 5);
the CPU study of the rule (branch `spinext-pt1`, "the study"); the probe (branch `spinext-pt0`);
`research/spinext-per-tile-open-points.md` (OP); in `spinext/reports/`: `per-tile-zoom-trimmed.md`,
`per-tile-pan-trimmed.md`, `per-tile-pieces-count.md`; `spinext/steps/pt0k.md`;
`research/spinext-vulkan-feasibility-findings.md` (VF). Would amend, in its steps: `spinext/SPEC.md`,
`spinext/COUNTERS.md` and the files under "What approval covers"; design/006 and 007 (the rasterize
stage); design/026 (when its steps start).

## Summary

**What is being built.** Spinext's GPU renderer (`metal`) today turns each shape into small
*pieces*, one for each pixel an edge passes, sorts all of them by pixel and sums them into a compact
*raster* that it keeps; a frame then sorts the visible (shape, tile) pairs and draws. This is the
**sort-based path**. The **per-tile path** keeps a shape as squares of 16 × 16 pixels (**slots**),
each empty, wholly covered, or 256 *coverage bytes*; a frame lists, for each tile of the screen, the
shapes over it, sorts each short list where it lies and blends the bytes. No sort runs over the
whole frame. **Rule I** is a new rule for the coverage of a pixel an edge crosses: the exact area on
one side of the edge within each pixel row, rounded down once at each pixel-column line. It needs no
64-bit arithmetic and no ordering of cut points, which is what makes the per-tile path fast, and it
changes the bytes of slanted edges by a few levels (of 255). The owner adopted both (D-151). Judged
on one Apple GPU, the probe drew the twelve zoom frames at 0.79 to 0.995 of the sort-based path's
time and ordinary pans at 0.81 to 0.91 [M].

**How: two tracks, then one comparison.**

1. **The rule, in one merge.** The rule's text is a step of its own (r0), shown to the owner before
   anything merges. On a side branch `cpu` (the reference renderer), then `simd`, then `metal`'s
   sort-based path move to the rule, each held to the one before byte for byte. `spinext` receives
   them as one merge commit and never holds two rules; both paths then share the new goldens.
2. **The per-tile path, born on rule I**, behind a setting, the sort-based path staying the default.
   Every existing test holds it to the sort-based path's bytes as well as to `cpu`'s. Ten steps take
   it from the probe to all `spinext` has gained since: images, effects, frame slots, recovery, paints.
3. **One judged comparison** of the two paths on one rule decides whether the sort-based path stops
   being the default. What then becomes of it (removed, parked, kept) is the owner's: Q3.

**Cost.** About 3,000 lines for the rule and 16,000 for the path, against the probe's 12,000 [I]; 17
steps, tests by another agent before each that builds; about 8 hours of GPU time at gates. Changed
for good: 292 of 729 goldens by at most 7 levels and 128 of 171 raster fixtures [M, the study];
`simd` 6 to 12% slower [S]; one corpus image past its limit; 1.71 of today's memory on one Tiger row.

| Question for the owner | Pick |
|---|---|
| Q1. When per-tile starts | its CPU model at once on the rule's branch; its kernels after the merge |
| Q2. The comparison's rule | design/023's, with four named changes |
| Q3. The sort-based path after the comparison | removed, with a tag; parked and kept are costed |
| Q4. A tile with more than 2,048 shapes over it | merged in passes whose number the shape count bounds |
| Q5. The slow frame when a pan leaves the prepared area | keep the prepared segments of the shapes on its edge |
| Q6. When the Vulkan port may start | table and planner after step t2; per-tile kernels after the comparison |

## Terms

- **Tile**: 16 × 16 pixels of the surface. **Slot**: a tile of a raster's own grid. **Slot word**: 4
  bytes a slot: empty, solid, or where its bytes lie. **Block**: a slot's 256 bytes. **Record**: 16
  bytes, a segment listed under a slot it crosses.
- **Chain**: the fixed sequence of dispatches that turns a batch of shapes into slots. **Pool**: the
  two buffers of slot words and blocks.
- **Prepared** shape: the CPU transforms and flattens it and uploads segments. **Placed** shape: its
  flattened outline is held on the GPU (design/017) and a kernel transforms it.
- **Guard**: the surface grown by half its size each way; shapes are kept for it, so a pan makes no
  raster until the view reaches its edge. **Trimming**: cutting a shape's slots to the guard.
- **Key**: a (shape instance, tile) pair. **z list**: a tile's keys in drawing order. **Blend**: the
  per-tile drawing stage.
- **Golden**: a stored hash of a scene drawn by `cpu`. **Fixture**: stored values from the
  prototype, a second implementation of `SPEC.md`.
- **Judged**: 16 runs a side, alternated, on mains power; the ratio's interval decides; a "slower"
  verdict repeats before it counts (D-66). Marks: [M] measured, judged or counted by a program; [S]
  measured roughly; [C] computed; [I] inferred; [N] not known. **Every time is from one Apple GPU.**

## Goals / Non-goals

Goals: every protected file the rule changes, by name; no commit of `spinext` on two rules; per-tile
with every feature of `spinext`; the comparison and what follows. Non-goals: coverage in fewer bytes
(OQ-84); a tighter tile bound (OQ-83); the port (design/026); other sources of coverage (OQ-61).

## Design

### 1. The rule's text, and what changes in protected files

**Conclusion: step r0 produces the text and this table with final counts, and nothing else. Nothing
merges before the owner has read it.**

The text is design/023 section 1's R24 to R26 with the study's two corrections: R26's clause "i = r"
is dropped if r0 proves it implied (it decided no case in the study), and section 2's worked case
there reads q = 1,022.

| Protected file | Change | Count |
|---|---|---|
| `spinext/SPEC.md` | new text: R8, R24 to R27, R36 (steps 2 to 4, "Observed"), example 9.2. Reworded: R28 to R31, R34, R35, P1 to P4, R47 item 2, section 9's opening, example 9.9 | 17 rules, 2 examples |
| `spinext/COUNTERS.md` | `pieces`: the keys a band piece emits | 1 definition |
| `spinext/spec-check/` | the prototype's rasterizer and worked examples | written anew from the text |
| `fixtures/raster.json`, `fixtures/frame.json`, `fixtures-clip/frame-clip.json` | regenerated by the prototype | 128 of 171, 15 of 52, 13 of 23 [M] |
| `fixtures-image/frame-image.json`, `goldens/goldens-images.txt` | regenerated | [N]: they postdate the study; r0 counts them |
| `goldens/goldens.txt`, `goldens-flat.txt` | regenerated by `cpu` | 292 of 729 each; 59,301 of 26.8 million pixels, at most 7 levels, mean 1.4 [M] |
| `goldens/images/` | stored pictures | 14 of 19 [M] |
| `corpus-exceptions.txt` | `M-C.svg` and `invalid-transform.svg` now pass and leave. `M-A-trimmed.svg` fails against resvg, the outside renderer the corpus is checked against: 83 pixels beyond tolerance, limit 80 | two lines out. **The new entry is asked of the owner separately** (D-13); not covered here |
| testkit: `conformance/accuracy.rs`, `clips.rs`, `fixtures/examples.rs` | the bound's constant (129 to 132 of 8192 a segment); example 9.2 | 3 files |
| Tests whose text pins pieces or the walk | `spinext-cpu/tests/counters.rs`; `spinext-metal/tests/`: `model_items.rs`, `gpu_items.rs`, `stage_checks.rs`, `stage_check/mod.rs`, `model_batch.rs`, `model_anchor.rs`, `model_narrow_walk.rs`, `gpu_narrow_walk.rs`, `narrow_walk/mod.rs`; unit tests in `spinext-cpu/src/{rasterize,lib,coverage}.rs`, `spinext-simd/src/{raster,kernels}.rs`, `kernels/vector_tests.rs`, `spinext-core/src/raster.rs`, `spinext-timing` (`flat_bounds.rs`, `flat_bench/counts.rs`) | 19 files |

**The 60 tests.** With the rule swapped in, 60 tests in 13 targets fail [M]: `cpu` 20, `simd` 23,
`metal`'s CPU model 17. Most fail on stored data and pass once it is made anew; the files above also
need edited text. None is deleted or weakened; two gain a case (a cell run that emits no key; no
horizontal piece of cover 0). No GPU test ran in the study [N]: r4 lists those that pin values.

**The goldens, made anew and checked against more than ourselves.** A golden is `cpu`'s own output,
so equality with it says nothing about the rule. Each new golden passes five checks:

1. *Two implementations from the text.* The prototype is rewritten by an agent that has seen neither
   `cpu`'s code nor the study's; fixtures come from it; `cpu` must equal them (conformance check 1
   and the frame fixtures).
2. *The exact area.* For every fill of every golden scene each pixel's value is compared with the
   exact integral, in rationals: equal where no segment enters the pixel (R35), within R36's bound
   elsewhere. In the study the corpus is at most 5.18 levels from exact, 0.535 on average [M].
3. *What may change.* The 437 goldens with no changed pixel keep their hash. In the others every
   changed pixel is one a slanted segment enters, and none moves by more than 9 levels. A scene
   outside this stops the step.
4. *An outside renderer.* The corpus check against resvg passes with the exceptions list as amended.
5. *Tile sizes.* 4, 8 and 16 give equal bytes before a hash is written.

### 2. The switch in one go

**Conclusion: a branch `spinext-rule`, four steps, one merge commit. Following first parents,
`spinext` goes from every renderer on today's rule to every renderer on rule I.**

Order on the branch: prototype and fixtures (r1); `cpu` with the goldens (r2); then `simd` (r3) and
`metal`'s sort-based path (r4), independent of each other. After r2 the renderers not yet moved fail
the new fixtures: a state of the branch only, where each step checks the crates moved so far. r5
merges current `spinext` in, regenerates goldens that arrived meanwhile, runs the full check, merges.

**The sort-based path under rule I** (design/023 section 2): only what a segment emits changes;
keys, sort, sums, pool and drawing keep their form. The kernel is a port of the study's 32-bit cell
run, which gave slots' and carries' values at every pixel [M]. New in it: R26's closed form for
where the cover goes; a width test of its own (a band piece under 256 pixels wide takes one 32-bit
division, a wider one long division outside the loop); row cuts up to a row outside the run.
design/017's piece bound is proved again for keys first; measured, keys are 0.967 to 0.996 of
today's pieces [M].

**Kernel rules** (`pt0k.md`), for every kernel here: no real function call; no reciprocal by
`mulhi`; each kernel's test dispatches twice on realistic input, negative coordinates included, and
compares with the CPU, with shader validation and without.

### 3. Which is first: the sort-based rewrite, or per-tile

**Conclusion: the rule, with the rewrite, merges first; per-tile is then built on rule I only.**

| Order | Written twice | Per-tile's oracle while built | Risk |
|---|---|---|---|
| **Rule first (pick)** | nothing: the rewrite is needed in any order | `cpu`, and the sort-based path byte for byte on every existing GPU test | the rewrite stands before everything; the default path's speed moves at the merge |
| Per-tile first, on today's rule | a 64-bit coverage kernel, its model and tests, deleted at the switch | the same | four renderers moved in one merge, the largest and the riskiest |
| Per-tile first, on rule I | nothing | `cpu` only | two rules on `spinext`, behind the setting |

`spinext` keeps a working default renderer at every commit in each row; only the first also keeps
one rule. Per-tile's CPU model needs `cpu` alone and starts on the rule's branch after r2 (Q1).

### 4. The per-tile path in the product

**Conclusion: one public `metal` renderer with a setting fixed at creation; the probe's stages; both
ways of making slots; kernels in three files.**

- **The setting.** `Path::SortBased` (default) or `Path::PerTile`; a renderer never holds rasters of
  both. An environment variable read at creation selects it in tests, so the existing GPU suites run
  under either path unedited. Suites that inspect the sort-based path's own buffers (stage checks,
  intermediates, sort stage, items, walks) are listed, with a reason each, and not run for per-tile.
- **Stages** (design/023 section 3): count, scan, carry, kinds, write and coverage make slots, in
  early command buffers as design/019's chains; keys, z list and blend draw.
- **Both ways of making slots are built, prepared first.** The `Renderer` trait and every
  conformance suite give prepared shapes: t2. The demo, the retention layer and nine of the twelve
  zoom rows give placed ones: t5. They differ in where count reads segments and in the bound of
  blocks: a walk of the outline for a prepared shape (1.25 to 1.47 reserved for each used [M]); 4
  blocks a subpath plus 4 for each 16 pixels of outline, or the box if less, for a placed one (1.6
  to 8.1 [M]).
- **Trimming** is in the product: without it two crossing rows read 1.29 and 1.37 of the sort-based
  path, with it 0.91 and 0.80 [M].
- **Errors, not panics.** The probe panics at a shape too large for a chain and at a failed chain.
  The product splits such a shape over chains and returns an `Error` through design/030's latch.

### 5. Memory

**Conclusion: the pool grows by a quarter; the bound is 1.25 of the sort-based pool's capacity on
every row but one; slot words keep room for pages.**

- **Growth** (D-140): when no free range holds a chain, both buffers are replaced at the larger of
  what is needed and 1.25 times their size. Replaying the probe's logged requests gives 0.51 to 1.14
  of the sort-based pool's capacity on eleven of the twelve zoom rows [C].
- **Tiger's exception**: 2048 × 2048 crossing a detail level reads 1.71 [C]. Its placed shapes
  reserve 7.1 blocks for each used, 91% from outline length [M]. OQ-83's bound (3 blocks for each 16
  pixels) gives 1.31 at best; not here.
- **Not timed** [N]: a replacement's copy. Growth by a quarter copies up to three times as much in a
  row's first frames (1,449 MB over nine frames at worst); old and new buffers exist together, up to
  973 MB on Paris 2048 × 2048 [C]. Typing copies about 4 times its content over a doubling [C]. t4, t8.
- **Pages of 128 MiB** (OQ-56): a slot word is 2 bits of kind and 30 of place, split between block
  index and page by one constant. Metal has one page of up to 4 GiB. A port sets 19 bits of index
  (2^19 blocks are 128 MiB) and limits a chain to one page, where Metal's may reserve twice that
  [C]. Choosing a binding by page in the blend is not built.
- **Coverage in fewer bytes** (OQ-84: only the 4 × 4 cells an edge can touch) would make blocks vary
  in length: the pool would hand out bytes and a slot would need a mask of its cells, 8 bytes for 4.
  Nothing is built for it; slot words are decoded in one kernel function and one Rust function.

### 6. What `spinext` has gained since the probe

| Gained | What per-tile must do | What may break |
|---|---|---|
| Images (design/024) | the blend reads texels as composite's image form, from one shared source of colour functions | composite's generated source must keep its hash; the 5% allowance on other pixels is judged again |
| Renders into an image (design/022) | keys, z list and blend take a pool image as target | lists sized for the surface |
| Shadows, blur, frosted glass | nothing in their passes; frosted glass adds a render a frame | per-render scratch (next row) |
| Frame slots (design/025) | keys, lists and counts in a set of their own for each render; two frames in flight | the probe has one set and one frame |
| Held outlines, shared levels (design/017, 027, 032) | count reads the transform's rows; the block bound uses the held level's length | a shared level's length is not the drawn outline's: the bound must scale it |
| Early flush; shapes sent while placing (design/019, 033) | units close on the same triggers; a frame undone returns its ranges | the probe assumes one batch call a frame |
| Independent dispatches side by side (design/026 m1) | nothing: measured in a test only | none; a chain's by-slot and by-segment dispatches are later candidates |
| Images from outside (design/028) | every per-tile command buffer takes a timeline value | a pool copy ordered wrongly against a release |
| Paints (design/029, being built) | each kernel step lands in the blend through the shared colour source | a step written for composite alone |
| Failure recovery (design/030) | `recover()` drops pool, chains, staging sets; chain errors join the latch | a lost chain's ranges freed twice |
| One map a frame (design/033) | ranges freed in any release order | a chain freed before its last raster |
| Trace markers, counters (design/021) | a slice for each stage; `bytes` as stored (D-68) | counters that name entries |

### 7. Long lists: more than 2,048 keys in a tile, and crowded slots

**Conclusion: both are built (t6) before the comparison, since R7 and the suites reach both. Neither
was in the probe: designed here, never run [I].**

- **Keys.** The z list sorts a tile's keys in 16 KB of shared memory, 2,048 keys. A longer list is
  sorted in runs of 2,048 and merged pass by pass, a thread a key finding its place in the sibling
  run by binary search: no shared memory, no barrier. Passes encoded: ⌈log2⌈n / 2,048⌉⌉, n being the
  frame's instances and clip keys, known to the CPU: none for Tiger (182 shapes), 5 for Paris
  (50,620), at most 10 under R7. Each runs over flagged tiles only (deepest seen: 161 on Paris). An
  idle dispatch is taken at 10 us [I]: up to 0.05 ms of Paris's 3.6 ms pan.
- **A crowded slot.** Coverage loops over at most 4,096 records a dispatch. A slot over that is
  finished by further dispatches that resume at a record index, its 256 sums in 1 KB of scratch.
  Their number is ⌈s / 4,096⌉ − 1, s being the segments of the chain's largest fill: none for small
  fills, at most 255.

### 8. What a retained raster is, and what is lost

**Conclusion: a raster is a box of slots in its own grid, their slot words, and blocks where an edge
passes; it serves every whole-pixel offset. Its winding values are gone, and no known plan needs
them.**

Kept: its box in tiles, the range of its slot words, its fill rule, whether it is open, its chain,
the timeline value from which it may be read. Not kept: its segments (a placed shape's held outline
stays, under design/017).

| Lost with the sorted pieces | Used today by | Any known plan |
|---|---|---|
| Winding sums a pixel (cover, area) | the drawing stage, once | none: gradients and images colour a coverage byte (design/029); effects work on images |
| `raster_value()` | conformance check 2; the timing harness's counts | **OQ-55 answered:** a per-tile raster's conformance is its bytes against coverage made from `cpu`'s raster value by R32 or R33; `metal` on this path returns a new `Error::Unsupported` |
| Joining two kept rasters by adding values | nothing | masks (group clips, a shadow mask of several casters) join at the segments: one fill of several outlines, which the placed way makes without the CPU |
| The fill rule applied late | nothing: the rule is the prepared fill's (R10) | none |

- **Other sources of coverage (OQ-61), graded identity (OQ-62)**: both name coverage bytes as their
  seam, and slots are that seam (8 bits for wide soft ramps stays with OQ-61). **Damage (OQ-69)**: a
  tile's z list is "what is drawn into a tile".
- **Stage oracle**: record and list order come from atomic counters, so those compare as sets; slot
  words, blocks and pixels byte for byte (VF 5.2).

### 9. The comparison, and the sort-based path after it

**Conclusion: design/023 section 5's rule, with four changes.**

One binary, the setting off against on, both on rule I. Rows: `bench`, `bench-second`,
`crossing-back-in` (zoom and pan, Tiger and Paris, both sizes, prepared and placed), pans that leave
the guard, `text`, `typing`, `windows`, `cards`, the multi-app scenes; paced blocks beside. **The
sort-based path stops being the default** if no `frame_wall` or `frame_cpu` row is established
slower with its interval wholly above 1.03, twice, and no capacity row is above 1.25.

1. *Tiger 2048 × 2048 crossing a level may read up to 1.75 in capacity*: D-140.
2. *A row above 1.03 whose GPU work, with the GPU kept busy, is not above 1.00, and whose CPU time
   is not established higher, goes to the owner and is not decided by the rule.* A frame that gives
   the GPU less to do can run at a lower clock (D-139; OP).
3. *Rows for what `spinext` gained*: images, effects, text; typing never ran.
4. *Pans that leave the guard are judged with Q5's fix in.* Without it they read 1.01 to 1.24 with
   prepared shapes [M], for a cause outside the path.

"A raster at a time" (design/023's third outcome) is dropped: both kinds in one renderer need both
drawing stages in one frame.

| If per-tile becomes the default | In the tree | Running cost | Gives |
|---|---|---|---|
| **Removed (pick)** | a tag on the last commit with both paths; the report; `spinext-sort`, a crate of its own | none | history: reviving it is a rebase over all that followed |
| Parked | its code behind a cargo feature, off by default | CI has no GPU: it can compile the feature and run its CPU model tests, one job more. Its 20 or so GPU test files run only when the local full check is asked for the feature. Each later rule (paints, masks) is written twice, or the parked path refuses such frames and stops sharing their goldens. Shared code (timeline, frame slots, images) changes under it unseen | a path that compiles, right as of its last asked run |
| Kept | both paths in every full check | 2,700 lines of kernels and model twins, 20 test files, about a third more gate time a full check [I]; every later rule and kernel fault twice | a measured fallback and a second GPU oracle |

Parked looks alive and is tested least; if the path stays, kept is the form that can be trusted.

### 10. The Vulkan port (design/026)

**Conclusion: the port follows the per-tile path (D-151). Table and planner start once per-tile's
first kernels are on `spinext`; per-tile GLSL after the comparison.**

- No phone can be measured, and the layer on this Mac has 64-bit integers and subgroups of 32 (VF
  6.4), so a port cannot inform this design. What it needs is held now, by a check of kernel source
  in t2, t3 and t6: no 64-bit integer, no subgroup operation, at most 128 threads a group, 16 KB of
  shared memory, section 5's page bits.
- v0 (what each dispatch reads and writes) and v1 (planner; GLSL of scan and of the rules kernel,
  which gains rule I's divisions) start after t2: the scan they describe is then per-tile's. Per-tile
  GLSL waits for c1, when the kernels stop moving. v2 to v5 need the owner's second word and the SDK.

## Steps

Before each step that builds, a different agent writes its tests and the mutations they must catch
(D-19); the builder may not edit them. A failed must-pass stops for the owner. Gate: minutes of GPU
time under the lock [I].

| Step | Does | Must pass | Gate | After |
|---|---|---|---|---|
| r0 | The rule's text as a patch of `SPEC.md` and `COUNTERS.md`; section 1's table with final counts; three scenes' pictures. No code | a second reader finds text and the study's code agree on 20 hand cases | 0 | approval |
| r1 | Prototype, fixtures | the prototype's checks (design/023 "Checks"); 9.2 reads 84, 94, 11 and 104, 207, 193, 107, 17 | 0 | r0 |
| r2 | `cpu`, core's area bias, testkit's constants, goldens | section 1's five checks; `cpu`'s conformance; a ruling on `M-A-trimmed.svg` | 0 | r1 |
| r3 | `simd` | equals `cpu` on every suite; judged CPU time | 0 | r2 |
| r4 | Sort-based emit: CPU model, then kernel | key bound proved; model equals `cpu`, kernel the model; kernel rules; judged against today's `spinext` | 55 | r2 |
| r5 | The merge | **the owner's word on r0's text**; full check on the merged tree; the three renderers agree on every golden | 45 | r3, r4 |
| t1 | Per-tile's CPU model: slots, records, carries, kinds, coverage, keys, z list with merges, blend | model frames equal `cpu` on fixtures, corpus, goldens at 4, 8, 16 | 0 | r2 |
| t2 | Raster part, prepared, run in order and waited for; the setting; slot words with page bits | each stage equals the model; kernel rules; bounds hold on every fill; section 10's source check | 15 | t1, r5 |
| t3 | Frame part: keys, z list, blend (plain), damage, clips, even-odd, open fills, tiles of 4 and 8, a set a render | render suites under the variable: 0 bytes from `cpu` and from the sort-based path; pans by amounts no multiple of 16 | 15 | t2 |
| t4 | Pool and chains: growth, ranges, early commits, timeline values, errors | lifetime and timeline suites; section 5's ratios within 0.02 on the twelve rows; a copy timed | 15 | t2 |
| t5 | Placed shapes, shared levels, trimming | placed suites; the block bound holds; crossing frames equal `cpu` | 10 | t4 |
| t6 | Long lists, crowded slots | 2^20 instances over one tile; 2^20 equal segments in one slot; idle passes under 1% of a pan | 10 | t3 |
| t7 | Images, renders into images, the shared colour source | image and effect suites under the variable; composite's hash unchanged | 10 | t3 |
| t8 | Recovery, two frames in flight, release order, images from outside, typing's copies | design/030's and design/025's cases under the variable | 10 | t3, t4 |
| t9 | Demo, retention layer, harness sides, markers, Q5's fix | demo suites under both paths; 0 pixels differ over the bench views | 10 | t5 |
| t10 | Full check under both paths | 0 failures outside the named list | 90 | t6 to t9 |
| c1 | The comparison, its repeat, the report | every row of section 9; the rule applied | 180 | t10 |

**At the same time, in worktrees of their own:** r3, r4 and t1; then t3 and t4; then t5 to t8
(kernels in three files, raster, frame and long lists, so that they do not meet). Gates are one at a
time.

**Size** [I]: rule 3,000 lines changed (text 150, prototype 200, `cpu` 450, `simd` 400, emit and
model 900, tests and data the rest); per-tile 16,000 (kernels 1,600, renderer 5,500, model 2,000,
tests 5,400, harness 1,500). 17 steps, 13 test steps, 465 minutes of gates. Q3's outcome is a step
after c1; a paint step of design/029 that lands before t7 gains its blend form there.

## Stops

- r2: a golden outside check 3; a corpus failure beyond the one named.
- r3: `simd` above 1.15 of today's on any of the study's five sets, twice (rough run: 1.06 to 1.12).
- r4: a sort-based `frame_wall` row above 1.03 of today's, twice (emit is under 10% of a flush [M]).
- t4: a row's capacity over its computed ratio by more than 0.02. t6: idle passes above 1% of a pan.
- t3 to t10: a byte that differs from `cpu`. The sort-based path is a second witness, never a reason
  to accept a difference from `cpu`.

## Testing plan

As "Steps" and section 1. Mutations on CPU models only. The full check gains a stage: `metal`'s GPU
suites under the per-tile setting.

## Portability notes

All inside Spinext; the renderer boundary and Shapeland's crates do not change. Assumed of Apple
GPUs (D-103): fast contended atomic adds; cheap shared memory with barriers (the z sort); one buffer
of any size; a cheap GPU copy in unified memory (pool growth); this machine's clock behaviour. None
measured on a phone.

## Alternatives considered

- **Per-tile first, on today's rule; no rewrite of the sort-based path**: section 3.
- **A grid of pieces for large shapes** (D-142): fails its rule at every size (`per-tile-pieces-count.md`).
- **A tile over 2,048 keys as an error**: a limit R7 does not have.

## Open questions introduced

- **OQ-93 — Later passes for crowded slots:** whether a count read a frame late can replace the
  bound by the largest fill.
- **OQ-94 — Per-tile's first frames:** what pool replacement costs in time, and whether a first size
  taken from the scene avoids it.

## Questions for the owner

**Q1. When per-tile starts.** (a) Its CPU model on the rule's branch once `cpu` is moved, kernels
after the merge (pick): no day lost, one rule on `spinext`. (b) All of it after the merge: simpler,
a few days idle. (c) Kernels on the branch too: the merge then carries 10,000 lines more.

**Q2. The comparison's rule.** (a) Section 9's four changes (pick). (b) design/023's as written: the
Tiger row then keeps both paths whatever the times say. (c) No comparison, per-tile the default once
its tests pass: three hours saved, and nothing has judged images, text or typing.

**Q3. The sort-based path after the comparison.** (a) Removed, with a tag (pick): no running cost;
the port has a report, not a fallback. (b) Parked behind a feature: compiled in CI, GPU-tested only
when asked; it drifts, and each later rule is done twice or refused. (c) Kept and fully tested.

**Q4. More than 2,048 keys in a tile.** (a) Merge passes bounded by the shape count (pick): up to 5
idle dispatches a Paris frame, about 0.05 ms [I]. (b) An error: free, and a limit the specification
lacks. (c) Passes encoded only after a frame failed for want of them: one frame drawn twice.

**Q5. The slow frame when a pan leaves the guard.** (a) Keep the prepared segments of the shapes on
its edge, 1.5 MB on Paris: removes the 2.2 to 5.3 ms per-tile adds there [S] (pick). (b) Trim only
shapes larger than the guard: 17 to 50% more slots on crossing rows [M]. (c) Leave it and judge those
rows apart: the frame is 15 to 20 ms on both paths, mostly the demo's walk of every shape (OQ-92).

**Q6. When the Vulkan port may start.** (a) v0 and v1 after t2, per-tile GLSL after the comparison
(pick). (b) v0 and v1 now, on the sort-based scan: part thrown away. (c) Nothing until the
comparison: table and planner wait idle.

## What approval covers

- **r0 at once.** r1 to r4 on `spinext-rule`. **r5, the merge, only after the owner's word on r0's
  text and table.**
- With r5, these protected files, as section 1 lists them: `spinext/SPEC.md` (R8, R24 to R31, R34 to
  R36, P1 to P4, R47 item 2, section 9's opening, examples 9.2 and 9.9); `spinext/COUNTERS.md`
  (`pieces`); `spinext/spec-check/`; `fixtures/raster.json`, `fixtures/frame.json`,
  `fixtures-clip/frame-clip.json`, `fixtures-image/frame-image.json`; `goldens/goldens.txt`,
  `goldens-flat.txt`, `goldens-images.txt`, the pictures of `goldens/images/`; in
  `corpus-exceptions.txt` the removal of two entries; testkit's `conformance/accuracy.rs`,
  `clips.rs`, `fixtures/examples.rs`; the 19 test files of section 1's last row, edited only where
  they pin a piece's value, the walk or a constant.
- t1 to t10 merged into `spinext` behind the setting, the default unchanged; one new `Error` variant
  in `spinext-core`; a stage in the check script; c1; about 8 hours of gates; the picks of Q1 to Q6.
- **Not covered:** a new entry in `corpus-exceptions.txt`; making per-tile the default; removing,
  parking or editing a sort-based test or kernel beyond r4; design/026's v2 to v5 and its download;
  OQ-83, OQ-84, OQ-92.

## Not known

- Any GPU test of the sort-based path under rule I, and its speed there; image fixtures and image
  goldens under rule I; whether a shared level's length bounds the drawn outline's blocks.
- Long lists and crowded slots as designed; an idle dispatch's cost; a pool copy's time; typing and
  text pages on the per-tile path. Everything on another GPU.
