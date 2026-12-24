# Findings: the CPU's share of a changing frame

Status: Findings (2026-12-23)
Charter: [spinext-cpu-frame-cost.md](spinext-cpu-frame-cost.md) · Reading
and arithmetic only; nothing was built, run or timed.

## Summary

**One change is large, and it is not a tuning.** Preparing the next detail
level before the zoom reaches it would turn the long frame of a level
change (72.8 or 41.9 ms on Paris) into the frame of a return to a held
level (21.7 or 19.2 ms): at most 51 and 23 ms off, measured as the
difference of two existing blocks. It changes memory and thread use, not
pixels, and needs a design. Everything else found is small.

**On the frame that repeats, the steady zoom, little is left that changes
no behaviour.** Its 20.4 ms of CPU is about 400 ns for each of 50,620
shapes, spread over a dozen steps of 0.3 to 5 ms; no step is done twice
for nothing at a cost above about 0.5 ms. My estimate for all the
behaviour-free items together is 1 to 3 ms of a 25.3 ms frame, with an
upper bound near 6.6. The record says to expect the low end: of ten
earlier steps chosen from profiles, four gave back most of the profile's
figure, three gave a third to 60% of it, two gave nothing and one made
the frame slower.

**Ranked, by what each could take off a whole frame (Paris, 1280 x 800):**

| # | Change | Frame it helps | Upper bound | Behaviour |
|---|---|---|---|---|
| 1 | Next level prepared ahead: flattened on another thread while the zoom approaches, uploaded in slices or at the crossing | cold crossing | 72.8 to 21.7 ms; 41.9 to 19.2 [M, block differences]. With only the flattening moved: about 24 ms off the dearer one [I] | pixels same; memory, threads and one layer rule change; needs a design |
| 2 | Shapes handed to the GPU while the frame is still placing the rest, not all at the end | returning crossing inward; cold crossing inward | 6.3 of 19.2 ms; 1.7 of 41.9; about 1 on a steady zoom; nothing elsewhere [M-derived] | pixels same; what an error half-way leaves behind changes; amends the retention layer's design |
| 3 | Per-shape bookkeeping on a frame whose every shape is new: the layer's maps skipped, the stored path found without a tree search, three copies dropped | steady zoom, rotation, returning crossing | about 10 of 25.3 ms if every old profile share were real (6.6 of it without a behaviour change) [I]; expect 1 to 3 | part changes none; skipping the maps changes a documented release order |

A fourth, for the first preparation only (the path the demo no longer
uses by default): decide culling on a cheap box and compute the exact one
only where the cheap one cannot tell. It changes no decision and would
take about 3.8 ms off the charter's deep-zoom frame (11.4 to about 7.6)
and at most 4.6 off the full redraw.

**The first measurement:** one traced run of the existing blocks
(`run --trace`, no build). Its slices split every frame below into
placing, commit, render call, wait and release, which today are inferred.
For change 1 the deciding block is a cold crossing whose paths are
flattened before the timed frame; the GPU-flattening study asked for the
same block.

**Least sure of:** the split inside a steady zoom's placing loop. The
only profile is one run, five merges old, and its largest row there (the
search for a held path, 4.6 ms) was not recovered when the tree was
replaced by a hash map.

## Conventions

[M] measured, table named · [R] read in the code, file and lines under
`spinext/crates/` · [I] inferred, basis given. Times are medians of 16 run
medians, side A (the present `spinext` tree) of the raw comparison
`j7-direct`, `spinext/reports/data/j7-direct` (2026-12-23),
Paris-30k at 1280 x 800, `metal` in place, back to back, no markers. The
machine is one M1 Max; nothing here is known for another GPU or for
Vulkan (D-103).

Terms. **Shape**: a fill, one path with a colour; Paris shows 50,620.
**First preparation**: the CPU transforms and flattens every path each
time the view's matrix changes. **Second preparation** (the demo's
default, `spinext-timing/src/demo/mod.rs` 182): a path is flattened once
per *detail level* and kept on the GPU, which transforms it each frame.
**Level**: a power of two; it changes once per doubling of the zoom
inward and per factor of four outward. **Cold crossing**: a frame whose
level is not held. **Returning crossing**: a frame back at the level left
last, which is kept. **Retention layer**: the map from a caller's key to
a raster held on the GPU (`spinext-retain`). **Early flush**: raster work
committed to the GPU before the frame's render call (design/019).
**PF1, PF3**: the sampling profiles `spinext/reports/paris-profile-2.md`
and `second-loop-profile-2.md`, one run each, of older trees.

The four frames of the charter are these blocks:

| Frame | Block | Shapes drawn / paths flattened |
|---|---|---|
| steady zoom | `bench-second` zoom | 50,620 / 0 |
| crossing back | `bench-second` `crossing-back-out`, `-in` | 50,620 / 0; 20,592 / 0 |
| cold crossing | `bench-second` `crossing-out`, `-in` | 50,620 / 50,620; 20,592 / 20,592 |
| full redraw, nothing kept | `bench` zoom (first preparation) | 50,620 prepared, 1,096,914 segments |

The charter's "steady deep zoom, 8.4 of 11.4 ms" is `bench` deep-zoom,
the first preparation, 31 shapes in view of 50,620. The second
preparation draws the same views in 7.6 ms with 4.6 of CPU [M].

## 1. Where the time goes

### What is measured

| ms | steady zoom | back out | back in | cold out | cold in | full redraw | deep zoom, first | deep zoom, second |
|---|---|---|---|---|---|---|---|---|
| `frame_wall` | 25.31 | 21.72 | 19.21 | 72.79 | 41.86 | 56.51 | 11.38 | 7.61 |
| `frame_cpu` | 20.41 | 18.66 | 11.07 | 68.13 | 38.21 | 50.77 | 8.44 | 4.60 |
| `prepare_wall` (build and release) | 19.05 | 17.32 | 10.33 | 66.78 | 37.40 | 49.43 | 8.29 | 4.47 |
| `early_bubble` (frame start to first GPU commit) | 13.42 | 12.22 | 7.44 | 51.45 | 27.53 | 41.18 | none | none |
| `early_window` (from there to the render call's return) | 6.51 | 6.15 | 3.10 | 15.37 | 9.13 | 9.10 | | |
| `early_cpu` (the early flushes' own calls) | 2.75 | 2.13 | 1.69 | 1.85 | 0.80 | 4.51 | | |
| `gpu_flush` (GPU time of the early work) | 7.06 | 5.40 | 8.85 | 10.70 | 10.15 | 7.98 | | |
| `gpu_cb_plain` (GPU time of the render) | 3.46 | 2.75 | 1.59 | 4.05 | 1.61 | 5.01 | 2.15 | 2.36 |

What each row covers: `spinext-timing/src/workloads/bench_blocks.rs`
581-660 and 693-736 [R].

### What follows by arithmetic [I]

| ms | steady zoom | back out | back in | cold out | cold in | full redraw |
|---|---|---|---|---|---|---|
| waiting for the GPU, `frame_wall` less `frame_cpu` | 4.90 | 3.06 | 8.14 | 4.66 | 3.65 | 5.74 |
| of it beyond the render's own GPU time and 0.3 of wake-up | 1.1 | 0 | 6.3 | 0.3 | 1.7 | 0.4 |
| render call, `frame_cpu` less `prepare_wall` | 1.35 | 1.34 | 0.74 | 1.35 | 0.81 | 1.34 |
| build, bubble and window less the render call | 18.6 | 17.0 | 9.8 | 65.5 | 35.9 | 48.9 |
| release, `prepare_wall` less build | 0.5 | 0.3 | 0.5 | 1.3 | 1.5 | 0.5 |
| a miss, cold less returning, CPU | | | | 49.5 | 27.1 | |

- The wake-up figure is the move frame's: it waits 2.93 ms for 2.64 ms of
  GPU work [M].
- **Each frame is a build, a short render call, a wait.** The build is 89
  to 96% of the CPU time. The GPU gets its first work when 65 to 81% of
  the frame's CPU time is spent (the bubble), because the builder places every shape first and
  hands them all to the renderer in one call at the end
  (`spinext-retain/src/layer.rs` 630-727; `spinext-timing/src/demo/frame.rs`
  1154-1212) [R].
- **A miss costs about 34 ns a stored segment and about 120 ns a path**
  [I: two equations from the two cold blocks, 725,289 and 1,277,120
  segments; the two views differ, so the split is rough]. It is work per
  point, not per path.

### Inside the build: inferred only

No recorded table splits the build. The rows below are PF3's and PF1's
shares carried to today's totals, corrected for the steps merged since,
and checked against the bubble and window where they can be. Each is
[I]; the function named is the one I read.

**Steady zoom, 20.4 ms of CPU, per shape about 400 ns.**

| Part | ms | Where |
|---|---|---|
| placing loop: anchor to pixel offset, culling box, 88-byte key | about 2 | `demo/frame.rs` 995-1075, 1154-1189; `demo/view.rs` 331-355 |
| the layer's request: key looked up in two hash maps | 0.6 | `layer.rs` 544-554 |
| the held path found in a tree keyed by (path, level) | up to 4.6 by PF3; doubted, see section 2 | `layer.rs` 48, 118-128 |
| the placement's integers and bounds, in f64 and 128-bit integers | 2.5 | `spinext-core/src/flat.rs` 754-842, 877-915 |
| queueing: a record lookup, a pool slot, a queue entry a shape | 1.7 to 2.9 | `spinext-metal/src/renderer.rs` 3946-3963, 4005-4072 |
| early flushes: tables written, chains encoded | 2.75 [M] | `renderer.rs` 1993-2136, 2242-2310 |
| end of commit: a new map of held rasters, every old key retired | 2.7 | `layer.rs` 403-427, 816-828 |
| frame assembled, and copied for a possible move | under 1 | `demo/frame.rs` 1237-1266, 838 |
| render call: validation, frame tables, place items, encoding | 1.35 [M-derived] | `renderer.rs` 1543-1630, 3005-3480 |
| release of 50,620 rasters, one call each | 0.5 | `demo/frame.rs` 1505-1516; `renderer.rs` 3787-3801 |

The bubble (13.4 ms) is the placing loop plus a third of the queueing
and one flush, so the loop is about 11 to 12 ms [I].

**Crossing back** is the same work: the paths are held, but every raster
key carries the view's matrix, so every shape is placed and rasterized
again [R, `demo/frame.rs` 263-269, 1066-1075]. Outward it is a steady
zoom less 30,028 releases; inward it has 20,592 shapes and 30,028 culled.

**Cold crossing** adds the miss: `flatten` (20.5 ms of the dearer one by
PF3), the check `validate_flat` (3.2), the copy into the GPU's arena
(10.8), the layer's inserts (9.7 by PF3; the per-path fit above says under
6 for every per-path cost together).

**Full redraw, first preparation, 50.8 ms of CPU** [I, PF1 less what its
steps o1 and o3 gave back]:

| Part | ms | Where |
|---|---|---|
| placing loop | about 2 | as above |
| every control point transformed for the culling box | 4.6 | `demo/clip.rs` 99; `demo/frame.rs` 1022-1028 |
| the layer's maps and the misses dropped | 6.6 | `layer.rs` 325-353, 403-427, 816-820 |
| the path copied with its sub-pixel shift, a vector a shape | 3.5 | `demo/frame.rs` 1308; `spinext-testkit/src/scene.rs` 237-250 |
| `prepare`: three passes, square roots, rounding | 11.2 | `spinext-core/src/prepare.rs` 102-126 |
| allocation inside the request | 2.5 | `prepare.rs` 108-121 |
| each prepared shape validated again | 2.2 | `renderer.rs` 3758-3760 |
| queueing: segments copied, boxes, item tables | about 10 | `renderer.rs` 1723-1777, 3501-3613 |
| early flushes: segments copied again into staging | 4.51 [M] | `renderer.rs` 2166-2226 |
| render call, release | 1.8 | |

**Deep zoom.** All 50,620 instances are visited to keep 31. The first
preparation transforms every control point of every path to cull
(`demo/frame.rs` 1027-1028); the second transforms four corners
(`demo/frame.rs` 218-235, 1029). The two `prepare_wall` rows differ by
3.8 ms [M]; the rest of the two paths differs little for these views
(two or three shapes are placed where the first prepares them) [R], so
most of the 3.8 is taken to be the boxes [I].

### What no row covers

The inside of the placing loop; the layer's end of commit; the scene
check `Resolved::holds`; the release. Slices exist for all but the first
(`spinext/TRACE.md`: `resolve`, `place_instances`, `commit`,
`layer_commit`, `assemble`, `render_call`, `wait`, `release`), but no
recorded trace of these blocks was found.

## 2. Work that need not be done

**Conclusion: nothing large. The items below are real, each read in the
code; only the first two could pass 1 ms, and the first is doubtful.**

Second preparation, every frame that places shapes:

1. **The held path is searched for from the tree's root for every shape**,
   though frames ask for the same paths in the same order
   (`layer.rs` 118-121). PF3 put 4.6 ms on that line. Step q4 replaced
   the tree by a hash map and the frame got 4.9 ms *slower*
   (`spinext/reports/second-loop-speedups.md`) [M]: so the cost is at
   least partly the fetch of a 150-byte entry [I], which a tree visited
   in order does well. Remembering last frame's order and trying the next
   expected entry first would remove the descent, not the fetch. Bound
   4.6 [I]; my guess 1 to 2.
2. **On a frame whose matrix changed, no key can be held, yet each key is
   looked up, inserted into a new map, and each old key probed** (`layer.rs`
   553, 409-427). The matrix and the level, 40 of the key's 88 bytes [I,
   from its field types, `demo/frame.rs` 263-269], are the same for every
   shape of a frame and are stored in three structures a shape [R,
   `layer.rs` 235-239]. PF3: 2.7 ms for the end of
   commit, 0.6 for the lookups.
3. **The placed list is copied whole into a new vector at each commit**,
   50,620 entries of about 136 bytes, to change its type (`layer.rs`
   675-682).
4. **Five record lookups a shape in the renderer** (`renderer.rs`
   3952, 4006, 4037, 4065, 2106).
5. **The frame is copied for a possible next move** (`demo/frame.rs` 838),
   and again on every move (913).
6. **Each full frame walks three maps and the instance list to see that
   the scene has not changed** (`demo/frame.rs` 972-980, 396-423).
7. **Releases go one call at a time**, each testing whether to poll
   (`renderer.rs` 3787-3800).
8. **Each write of one table row asks the buffer for its length and its
   address** (`spinext-metal/src/batch.rs` 195-214, called a shape at
   `renderer.rs` 2266 and 2284). The same pattern in the pool's reads was
   worth 1.1 ms (step q5, kept) [M].

Items 3 to 8: under about 0.5 ms each [I, sizes and counts; none timed].

Cold crossing only:

9. **Each curve's segment count, three square roots, is computed twice**:
   once to size the output, once to fill it (`flat.rs` 312-329, 410-418).
   The first preparation keeps the counts (`prepare.rs` 175-201). About
   2 ms of 68 [I].
10. **A path is walked four times in `flatten`, then again by
    `validate_flat`, then copied into a word vector, then into the arena**
    (`flat.rs` 240-252, 281, 395, 676-748; `spinext-metal/src/flat.rs`
    507-527). Writing straight into the arena was tried and gained
    nothing (q5) [M].
11. **A second tree of segment counts is written at every upload and read
    only in a rare case** (`layer.rs` 264, 458, 590-593). design/018 (d)
    left it: q4 moved the frame by about 1 ms.

First preparation only:

12. **Control points are transformed for the culling box, then again by
    `prepare`.** The four-corner box contains the exact one (the transform
    is monotone in each coordinate [I]), so it decides alone whenever it
    lies wholly outside or wholly inside the guard rectangle and under
    the oversize limit; the exact box is needed only for the rest. Same
    decisions. Up to 3.8 ms on the deep zoom [M difference], 4.6 on the
    full redraw [I].
13. **The path is copied to shift it** before `prepare`, which then
    transforms each point (`demo/frame.rs` 1308). The shift could be
    added in `prepare`'s first pass with the same bits; that is a new
    entry in `spinext-core`. Up to 3.5 ms and part of 2.5 of allocation.
14. **Segments are copied to the queue, then to staging**
    (`renderer.rs` 1727, 2176), and **the shapes the layer's own preparer
    made are validated again** (3758-3760). 3.5 and 2.2 ms by PF1; both
    need a design (which buffer a flush writes; a trusted type, as
    design/018 made for flat paths).

## 3. What could run elsewhere or earlier

**Earlier: the next level.** A cold crossing differs from a returning one
only in that the level's paths are not held. The layer already keeps a
second level (design/018, h1). If the level the zoom is heading for were
flattened before the crossing, the crossing would be a returning one.
design/018 2 (c) set this aside for three reasons: outward the paths
coming into view are hard to predict; on the render thread it only moves
the cost (44 ms over ten frames); a wrong guess wastes work and memory.
What has changed since:

- Inward, the view at the crossing lies inside the present one, so the
  paths are known [I].
- The work per point is pure: `flatten` and `validate_flat` take no
  renderer (`flat.rs` 238, 676) and their output is `Send` (design/018).
  Only the copy into the arena and the layer's inserts need the frame's
  thread: about 20 of the 49.5 ms [I, PF3].
- If design/027 is accepted (being timed now), a path without curves is
  held once for all levels: 71% of Paris's paths. The work ahead falls to
  the 14,744 paths with curves.

**Across threads: why D-125 dropped it, and what that does not say.**
Threads at the crossing gained 10% (75.3 to 67.7 ms) and failed on the
steady frames: +0.8 to 0.9 ms of CPU, twice. The cause found was not
threading: no thread ran on those frames. The placing loop had been cut
in two to collect the misses, and the cut itself cost the time (two calls
and a 230-byte copy an instance; `spinext/PROGRESS.md`, 2026-12-22 08:26
and 21:29). And the gain was small because only `flatten` and its check,
about 24 of 68 ms, ran in parallel, still inside the frame. So the lesson
is: do not touch the placing loop, and do not join inside the frame. Work
done ahead meets both: it needs no change to the loop beyond the layer
finding a third map.

The steady zoom's placing loop (11 to 12 ms) is also pure for about 4.5
ms of it (offset, box, placement integers, bounds). Splitting it over
threads meets the same hazard as h3 for at most 3 ms [I]. Not proposed.

**Earlier within the frame.** The GPU idles for the bubble. If the layer
passed shapes to the renderer as they are placed, the first early flush
would be committed a third of the way through the loop. The bound is the
wait beyond the render's own GPU time: 6.3 ms on the inward returning
crossing, whose GPU work (10.4 ms) is as long as its CPU work; under 2
elsewhere.

**On the GPU.** Not repeated here. The cold crossing's ceiling block,
below, is the measurement that study asked for.

**At a steady display rate.** `spinext-paced-frames.md` found light
frames on efficiency cores at about six times the CPU time, and Paris
frames of 53 ms keeping their core. Of the frames here, the deep zoom and
the move (4.6 and 1.2 ms of CPU) are the ones light enough to be at risk
[I]; none of them has a paced row.

## 4. What each would save

| Change | Frame, ms | Upper bound, ms | Lines (my estimate) | Risk | Behaviour |
|---|---|---|---|---|---|
| 1a. Next level flattened ahead on a lent thread, uploaded at the crossing | cold out 72.8; in 41.9 | 24; 13 [I, PF3's `flatten` and check, scaled by segments] | 300 to 500, with tests | a residue on steady frames, as h3; a third level's memory; a wrong guess outward | pixels same; amends design/017, 018 and D-57 |
| 1b. The same, uploaded in slices over the frames before | cold out; in | 51; 23 [M] | about 150 more | adds up to about 1 ms to each of some twenty steady frames [I] | as 1a |
| 2. Shapes passed to the renderer while placing | back in 19.2; cold in 41.9; steady 25.3 | 6.3; 1.7; 1.1 | about 150 | an error half-way must undo queued work | pixels same; amends design/015 ("misses are rasterized only at commit") |
| 3a. Last frame's order tried first for a held path | steady 25.3; back out 21.7 | 4.6 [I, doubted] | about 60, in `spinext-retain` | none to output; the gain may not be there | none |
| 3b. A frame-wide part of the key; maps skipped when it differs from the held frame's | steady; back; cold; full redraw | 3.3 [I] | about 200 | the documented order of retired rasters changes unless the old map is still built | no pixel; a documented order; amends design/015 |
| 3c. Items 3 to 8 of section 2 | steady; back | about 2 together [I] | 20 to 60 each | small | none |
| 4. Exact culling box only where the cheap one cannot decide | deep zoom, first, 11.4; full redraw 56.5 | 3.8 [M difference]; 4.6 [I] | about 40, in the demo | none seen; one proof of containment to write down | none |
| 5. Counts kept between `flatten`'s passes; the check folded into the last pass | cold out | 2 and 3.2 [I] | 80; a new `spinext-core` entry for the second | none to output | none |
| 6. Shift inside `prepare`; one copy of segments; trusted prepared shapes | full redraw | 3.5, 3.5, 2.2 [I, PF1] | 100 to 250 | the path is no longer the default | none in pixels; two need a design |

Under D-83 item 1 (no behaviour change, inside one function or data
structure): 3a, 3c, 4 and the first half of 5.

**How much to believe the bounds.** Earlier steps against their profile
figures [M, the two profile reports and `level-crossing.md`]:

| Step | What it did | Profile said, ms | Gave, ms |
|---|---|---|---|
| q1 | arena records in a vector, no tree | up to 11.5 | 9.4 |
| q3 | a running total, no sum a frame | 2.4 | 2.6 |
| q5, second item | the pool's reads once a buffer | 1.2 | 1.1 |
| q2 | culling box from four corners | 2.9 | 2.0 |
| o3 | two tree searches an instance resolved once | 4.8 | 2.9 |
| h2 | one validation, not two | 1.76 | 0.6 |
| o1 | three walks made two | 14.8 | 4.6 |
| o2 | one hash a key, not four | 6.6 | 0 |
| q5, first item | words written straight into the arena | about 4 | 0 |
| q4 | hash maps for two trees | 4.6 | 4.9 slower |

The steps that deleted a piece of work did best; the three at the bottom
kept the work and changed how a map or a copy was done. Changes 1, 2 and
4 are bounded by measured differences, not by profile shares. Change 3 is
bounded by shares, and 3a is a change to how a map is searched.

## 5. The cheapest measurements

1. **First, for everything: one traced run** of `bench` and `bench-second`
   on Paris at 1280 x 800 with the existing harness (`run --trace`;
   minutes, no build). It gives the wall time of `resolve`,
   `place_instances`, `layer_commit` and what it calls, `assemble`,
   `render_call` and its parts, `wait` and `release` for each frame kind,
   and where the GPU's slices lie against them. It confirms or kills:
   change 2 (the GPU idle through the bubble and busy past the render
   call's return on the inward returning crossing); the size of items 5
   to 7; the 11 to 12 ms of the placing loop.
2. **For change 1: one block**, a cold crossing whose paths are flattened
   and checked before the timed frame and handed over in its miss
   closures. Its frame is what 1a reaches. Rule to fix beforehand: if it
   is less than 15 ms shorter than today's cold crossing on Paris, 1a
   ends; if the returning block stays more than 15 ms below it, 1b is
   worth its slices. The GPU-flattening study names the same block as its
   own next step.
3. **For change 3a: build it and time it** (D-83 item 1): about 60 lines,
   judged on `bench-second` Paris. Kill it under 1 ms on the steady zoom.
   A sampling profile would not tell: that is the tool that put 4.6 ms
   there.
4. **For change 4:** the same, on `bench` Paris deep-zoom; predicted
   `prepare_wall` 8.3 to about 4.5 ms, false above 6.

What the data cannot answer, and the one measurement that would: how the
placing loop's 11 to 12 ms divides between the request, the path lookup
and the placement arithmetic (a trace with three more slices inside the
miss closure, or 3a's own A/B); what the slices of 1b cost a steady frame
(a steady block that uploads a fixed number of paths at another level
each frame); whether the paced deep zoom lands on an efficiency core (one
paced row of that block).

## Not known

- design/027's verdict (its timing was running while this was written);
  it decides how much of a cold crossing is left for change 1.
- Whether the first preparation's full redraw matters to anything but
  its own blocks, clipped shapes and refused ones: the demo's default is
  the second.
- Tiger: its frames are 2 to 6 ms with 0.1 ms of CPU on steady zooms
  (`level-crossing.md`); nothing here was sized for it.
- Any of this on another GPU, or on Vulkan.
