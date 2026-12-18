# 012 — What Spinext retains: identity, ownership and staleness of intermediates
Status: Draft
Answers: OQ-31 (b), (c) and its question of the flattening rule, as a
proposal to the owner; OQ-32; D-33 (the persistent key index); the
interface D-32 left for this design; the build of D-37 item 1.
Records the owner's decisions D-53 to D-55. Architecture document
under D-51: decisions, options with picks, a build order. Each piece
gets its own build design.

## Summary

The question every piece shares is answered first: **the renderer
issues a handle for everything it stores and keeps the memory in pools
it lays out; the retention layer above it decides what is created,
which levels exist, when anything is released, and when anything is
stale.** Staleness is a property of the inputs a handle was made from,
so the layer decides it without asking the GPU. Transforms are an
argument of raster generation: a raster is the baked form of a
flattened path under a transform, and no transformed path has a handle
(D-53).

The picks:

1. **A second preparation, specified exactly.** Flattening at a level is
   one shared CPU function in `spinext-core`; the transform of a
   flattened path (2×2 part, translation with its fractional part,
   R20's rounding) is specified bit for bit in 32-bit floats, run on the
   CPU by `cpu` and `simd` and on the GPU by `metal`. Every
   implementation still produces the same bytes for the same input
   (D-54). Today's preparation stays beside it. Proposed SPEC wording
   below; only the owner amends the SPEC. If an experiment shows the
   GPU does not give the CPU's bits, the conformant mode transforms on
   the CPU and the GPU transform becomes a fast variant under a
   distance bound (D-55: conformant and fast modes are a principle).
2. **Retained paths.** Flatten once per (path, level), keep the points
   on the GPU, and transform them there, one segment out per segment
   in, when a 2×2 part or translation changes.
3. **Persistent key index.** Deferred behind a measurement that asks
   what skipping place and sort outright saves, how often a frame
   allows it, and what a merge costs (D-53).
4. **Timeline.** One rising counter per renderer (D-53); ready-at and
   busy-until per retained buffer; `release()` never waits (D-37
   item 1).
5. **Threads.** None in the renderer (D-40). Flattening is a pure
   function the retention layer runs on threads the embedder lends,
   and none are added until a frame kind measures flattening as its
   long pole.

Four experiments can run before anything is built: GPU bit equality of
the 32-bit transform, the transform-change frame as it costs today, a
frame with place and sort skipped, and raster churn. The first piece
that makes a measured frame faster is the transform stage (piece 4);
pieces 1 to 3 are its foundation.

## Terms

SPEC's terms (path, fill, prepared fill, segment, raster, instance,
group, T, D_T) and design/006's (record, key, place item, candidate)
are used as defined there.

- **Intermediate** (D-37 item 13): a stage output kept across frames.
  OQ-28's notes use the word for pixel values between blends; here it
  means only stage outputs.
- **Retention layer**: D-32's layer holding caching policy. It is
  Spinext's adapter below Shapeland's renderer abstraction (D-53).
- **Handle**: an id the renderer issues for something it stores
  (`RasterId` today), never reused within a renderer's lifetime.
- **Level**: a bound s on the operator 2-norm ‖M‖ of the 2×2 parts a
  flattened path may be used under.
- **Flattened path**: a path's curves replaced by points in path units
  for a level, in the stored format below, with its fill rule and its
  control-point box. Handle `FlatId`.
- **First preparation**: SPEC section 3 as it is (`prepare`, R17 to
  R22). **Second preparation**: flattening at a level, then the exact
  32-bit transform and rounding of the stored points.
- **Transform stage**: the second preparation's transform, on the GPU
  in `metal`, feeding rasterize.
- **Persistent key index**: a frame's sorted keys kept between frames,
  changed keys merged in and stale ones removed.
- **Timeline value**: the counter value given to a command buffer at
  commit; **completed** once it and every earlier one have finished.
  **Ready-at**: a buffer's last writer's value. **Busy-until**: its
  last reader's.
- **Frame kinds**: *retained* (no fill new); *typing step* (a few fills
  new, small damage); *move* (whole-pixel offsets change); *transform
  change* (a 2×2 part or fractional translation changes); *full
  redraw* (every fill new).

Figures carry [M] (measured, with file and place) or [I] (inferred,
with its basis). "s4-perf" is
[s4-metal-performance.md](../spinext/reports/s4-metal-performance.md),
"s4-timing" [s4-timing.md](../spinext/reports/s4-timing.md), "fp1"
[flattener-profile.md](../spinext/reports/flattener-profile.md),
"s2-meas" [s2-measurements.md](../spinext/reports/s2-measurements.md),
"study" [gpu-sort-study-findings.md](../research/gpu-sort-study-findings.md).
s4-timing's stage rows come from a program without the thread profile;
its wall times are 1.60 to 2.27 times the companion run's (s4-timing,
"Against earlier figures"), so they serve for shares and orders of
magnitude.

## What is retained today

**Conclusion: only rasters are retained, keyed by a renderer-issued id;
prepared fills, flattened geometry, instances and keys are rebuilt by
the caller or per pass. Flattening is the largest CPU cost of any frame
that makes fills; place and sort, mostly fixed cost, dominate the GPU
time of damage-sized frames.**

Inventory, from the code (`spinext-core`, `spinext-metal/src/renderer.rs`,
`batch.rs`, `model/packed.rs`):

| What | Keyed by | Owned by | Freed when |
|---|---|---|---|
| Raster: entry list, row words, header, in `GpuPool`'s shared buffers | `RasterId` (u32, never reused) → header slot | renderer | `release()`: slot freed after waiting for every committed flush (`sync_pool`); bytes reclaimed by a compaction at the next flush once holes exceed the live size |
| `RasterBound` and the pool's header mirror, CPU | header slot | renderer | overwritten on slot reuse |
| Queued fills' segments and cell runs, CPU | queue position | renderer | swapped out at the flush |
| Staging buffers for the flush, one set | none | renderer | never; grown by doubling; rewritten after waiting for the last flush |
| Frame-slot buffers, `SLOTS` = 2 sets | slot | renderer | rewritten after the slot's last render completes |
| GPU-only buffers (records, scratch, tile ranges, piece keys, sort) | none | renderer | never; grow-only; hazard-tracked |
| Target buffer | surface size | renderer | remade on a size change |
| Paths and `PreparedFill`s | caller's | caller | caller's |
| Instances, groups | position in the `Frame` of each render | caller | each render |
| Keys and records | packed per pass (`FrameKey`) | renderer, transient | next pass |

`cpu` and `simd` keep rasters in a `BTreeMap` by id. `metal` has one
command queue (`Kernels::new`) and tracks pending GPU work in three
lists: `flush_cbs`, each frame slot's `pending`, the target's `Writers`.

What each frame kind recomputes, `metal`, back to back:

| Frame kind | CPU work | GPU work | Cost |
|---|---|---|---|
| Retained, whole surface | validate; frame tables; place items from bounds; encode | place, sort, segment, composite | 0.98 to 1.12 ms wall in place, six scenes [M, s4-perf goal 2]; render command buffer 0.69 to 0.78 ms [M, s4-perf "Goals table"] |
| Retained, 640 × 400 | as above | as above over D_T | 0.70 to 0.75 ms [M, s4-perf goal 2] |
| Typing step | caller prepares the new fill (Line: 1,972 segments, 61 µs [M, fp1]); queue walks; old raster released | flush chain, then the four stages | 533 to 1,102 µs wall; place 102 to 292 µs, sort 131 to 321 µs at 20 to 2,587 keys; segment plus composite 98 to 201 µs [M, s4-timing item 1] |
| Move (scroll, drag) | offsets only | the four stages over the window | 1,430 to 1,967 µs wall; place 152 to 343 µs, sort 232 to 375 µs [M, s4-timing item 1] |
| Transform change | every changed fill prepared, queued, rasterized | flush chain and the stages | not measured as a kind; for every fill it is the full redraw |
| Full redraw | prepare; queue walks; frame | flush and render, one command buffer | Glyph, Line, Paragraph: 2.46, 5.62, 5.86 ms; prepare 0.46, 2.39, 2.52 ms, 52 to 72% of CPU [M, s4-perf "Where a full redraw's time goes"] |
| Full redraw, paths retained | queue walks; frame | as above | 1.96, 2.85, 2.89 ms [M, s4-perf goal 1] |

Queueing a fill walks its segments for the box, piece bound and item
table: 606 µs of Line's full redraw [M, fp1 "What metal does on the
CPU"]. Place and sort take 0.56 to 0.74 of the GPU time on all 66
damage-sized frames [M, s4-timing item 3], at nearly the same time for
74 keys as for 17,596 (Glyph T8: place 117 against 134 µs) [M,
s4-timing item 1].

## The identity and ownership model

**Conclusion (D-53): renderer-issued handles, memory in the renderer's
pools, lifetime and policy in the retention layer.**

| Thing | Identity | Named by | Memory | Stale when |
|---|---|---|---|---|
| Path (curves) | the layer's own | retention layer | layer, CPU | never: immutable; an edit is a new path |
| Flattened path at level s | `FlatId` | renderer | renderer pool; lifetime by the layer | never; refused for M with ‖M‖ > s |
| Raster | `RasterId` | renderer | renderer pool; lifetime by the layer | its inputs (source, level, rule, M, translation) change; a whole-pixel move changes only the instance offset |
| Instance | position in the `Frame` | layer | layer, per frame | not retained |
| Key, record | none | | renderer, per pass | rebuilt every pass |
| Timeline value | u64 | renderer | | never reused |

Handles are the renderer's for now. Flatland's ids are chosen by the
client, to save a FIDL round trip (the owner, D-53); Spinext can adopt
that later with Flatland's rule that creating an object under an
existing handle is an error. Memory in the layer's own buffers was the
alternative; it would expose the pool's layout and compaction to the
layer and to whatever replaces Spinext.

### The interface to the retention layer

Every call returns without waiting unless named:

- `flatten(path, rule, level) -> FlatPath`: a pure function in
  `spinext-core`, not a renderer method; the layer runs it when and on
  which thread it chooses.
- `upload_flat(&FlatPath) -> FlatId`.
- `rasterize_flat(FlatId, M, t) -> Result<RasterId, Error>`: the second
  preparation and rasterize; refused when ‖M‖ > s or the range checks
  fail. `rasterize(&PreparedFill)` stays for the first preparation.
- `release(handle)`: forgets the handle at once; memory returns when
  the completed value reaches its busy-until.
- `render_in_place(frame, tile, damage) -> InPlace`, carrying its value.
- `completed()`, `ready_at(handle)`, `bytes(handle)`: queries.
- `wait_until(value)`: the one blocking call.

The renderer never decides which levels exist, when to reflatten, when
to re-rasterize instead of re-placing, what to evict, budgets, or
whether a frame waits. A Flatland-shaped client sees none of this, only
its session's resources (OQ-3, OQ-4); the protocol carries no caching
hints (D-53; Flatland gives none). The layer is below Shapeland's
renderer abstraction (D-53), so Spinext's stages never enter an
interface Forma must meet. Its first version holds rasters only, the
cache design/006 left to the caller, keyed by (path, rule, 2×2 part,
phase). It is also the caller that keeps a `Preparer` across frames,
which design/011's restructure needs (D-52).

### Raster lifetime classes

The owner raised frame-scoped rasters: a raster used for one frame,
allocated from a per-frame arena reset whole, its handle dying with the
frame, beside long-lived rasters as today. Decided: measure first
(D-53). It matters most with retained paths: every frame of an animated
scale or rotation makes rasters used once, so their allocation,
release and the compactions they cause recur each frame. Built, it
would be a contract (using a frame-scoped handle after its frame is an
error), not a hint. The experiment is in the measurement table.

## Topic 1: a second preparation, specified exactly

**Conclusion: propose a second preparation beside the first. Flattening
at a level is one shared f64 function; the transform and rounding of
its stored points are specified bit for bit in 32-bit floats with
explicitly fused operations, so `cpu`, `simd` and `metal` produce the
same segments, and the SPEC's "the same bytes for the same input"
holds, the level being part of the input. The distance bound becomes
the property a level guarantees, not the rule.**

### Flattening at a level (shared, CPU, f64)

`flatten` computes, in f64 with R19's operations and order, each
curve's points in path units, with Wang's count taken from the
untransformed control points scaled by s and a tolerance tol_s chosen
so that the bound below holds (R19's formula with s·m in place of m and
1/(4·tol_s) in place of 4). It stores:

- an origin o, f64: the centre of the path's control-point box;
- each subpath's vertices (the `MoveTo` point, line end points, and
  P_1 ... P_n of each curve) as 32-bit floats q = f32(P − o), the
  difference computed in f64 and rounded once to nearest-even;
- the control-point box, in f64, for the range checks;
- the count of stored segments, one per consecutive pair of vertices
  including each closing pair.

Precision of the stored points: a float of magnitude at most B has a
rounding error at most B·2^−24 [I, IEEE 754 single], B being half the
box's extent. Under M that is at most about D·2^−24 px, D being the
path's device extent; R17 bounds device coordinates by 2^15 px, so D is
at most 2^16 px and the error at most 2^−8 px at the extreme [I].

### The transform (exact, 32-bit)

Inputs per fill, computed once on the CPU by the shared function, in
f64 and each rounded once to f32: the subpixel matrix A = f32(32·m_ij)
and offset c = f32(32·((m00·o_x + m01·o_y) + t_x)) (likewise y), where
t is the translation in pixels including its fractional part.
Multiplying by 32 is exact, so A is 32 times f32(m) [I]. Per stored
vertex q, in 32-bit floats:

    X = fma(a00, q_x, fma(a01, q_y, c_x))
    Y = fma(a10, q_x, fma(a11, q_y, c_y))

each `fma` one correctly rounded IEEE 754 operation, nearest-even. The
vertex coordinate is the integer nearest X, ties toward +∞, computed as
R20 states (r = floor(X), f = X − r, r + 1 if f ≥ 0.5), exact in 32-bit
floats while |X| < 2^24 [I]. A segment joins consecutive rounded
vertices, the closing pair included; zero-length segments are kept, not
dropped, so that the stage writes one segment per stored segment and
needs no count or scan. A zero-length segment is horizontal and
contributes nothing (R23), so the raster value is the one dropping it
would give [I].

**Why fused operations.** Separate multiplies and adds would be the
other order to specify. The repository records that the Metal compiler
may fuse a multiply and an add (`composite.metal`, the float16 level
comment), and its kernels are compiled with default options
(`spinext-metal/src/metal.rs` `compile`, options `None`); what those
defaults allow is not recorded here. Writing every product-and-sum as
an explicit `fma` leaves nothing to contract, and every intermediate is
one specified rounding. The CPU side needs a correctly rounded fma: an
instruction on aarch64; whether `core` (the crate is `no_std`) offers
it portably is not recorded here, and fp1 found the same for the
square root, which `core::arch` provided.

### Error budget: what a level guarantees

With ‖M‖ ≤ s, every point of the transformed curve lies within tol =
1/16 px of the polyline before R20's rounding, if

    tol_s·s + ε32 ≤ tol,   ε32 ≤ 2^−24·(3·D + 3·R)   [I]

where tol_s·s is the flattening error at the level under M, D the
path's device extent and R the largest device coordinate magnitude, in
pixels. The 32-bit terms are the stored points' rounding (about D), the
rounding of A (about D), the inner `fma` (about R + D), the outer `fma`
(about R) and of c (about R) [I, one half-unit each, bounded loosely].
At R7's and R17's extremes (D = 2^16, R = 2^15 px) ε32 is about 0.018
px, so tol_s·s ≈ 0.045 px and a level carries about 1.2 times R19's
segments [I, count ∝ 1/√tol]; for a 1,000 px path on a 1280 × 800
surface ε32 is under 0.001 px [I]. The precision experiment measures
the real ε32.

### Proposed wording

A proposal; only the owner amends the SPEC (D-54).

> **R10, added.** A fill prepared by the second preparation (R19b) also
> carries a translation t = (t_x, t_y) in pixels, finite, applied after
> M; whole-pixel placement may still be the instance offset (R12).
>
> **R19b (second preparation).** A path is flattened at a level s by
> the shared function [specified as above: f64, R19's order, the
> stored f32 points relative to the f64 origin]. Its prepared fill
> under (M, t), with ‖M‖ ≤ s, is the closed polygon of each subpath's
> vertices, each vertex computed from its stored point as
> X = fma(a00, q_x, fma(a01, q_y, c_x)) and likewise Y, in IEEE 754
> binary32 with round to nearest-even, A and c as defined, then
> rounded to the subpixel grid as R20 states. Segments of zero length
> are kept. The level is an input: the same path, rule and (M, t) at
> two levels may give different segments, and both are conforming. R19
> (the first preparation) is unchanged; a fill is prepared by either.
>
> **R21, added.** Under R19b the 2^20 limit applies to the stored
> segment count, known when the path is flattened.
>
> **R47 item 1, replaced.** Preparation: R19 to R20 and R19b bit for
> bit, each on the worked examples of section 9 and on generated
> paths, levels and transforms; errors for every limit of R7 and every
> malformed input.

The preamble's "every implementation must produce the same bytes for
the same input" stands, the input naming its preparation and, for
R19b, its level.

### The experiment that decides where it runs

Does the GPU give the CPU's bits? A kernel evaluating the two lines
above, compiled with fast math explicitly off, against the CPU
function, on about 10^7 stored points from the corpus and the
multi-app scenes at several levels, transforms (scales, rotations,
shears) and fractional translations, including magnitudes near R17's
limits, near zero, and products near rounding ties. Pass: every
rounded vertex equal. What Metal guarantees for 32-bit `fma`, rounding
mode and subnormals is not recorded in this repository; this is what
the experiment answers. Subnormals cannot change a rounded subpixel
unless the sum itself is below one subpixel's resolution [I].

The experiment also times the kernel compiled both ways (fast math off
and on), for the section below.

**If it fails**, byte equality survives (D-55): the conformant mode
runs R19b's transform on the CPU with the shared function and uploads
the segments, and the GPU transform becomes a fast variant under the
distance bound (stored points as above, the polygon within tol of the
curve, end points shared, the same inputs giving the same segments),
checked by reading its segments back and rendering them through `cpu`.
The CPU transform costs a few ns per point: fp1 measured rounding and
`Builder::vertex` at 3.3 ns per vertex for lines on Line [M, fp1 "By
input kind"], so about 0.25 to 0.4 ms for all of Line's 73,709 points
on one thread [I], plus the upload and the queue walks (0.61 ms [M,
fp1]) that GPU bounds would have removed. The experiment therefore
decides where the conformant mode's transform runs, not whether byte
equality from paths holds.

### Conformant and fast modes

**Decided (D-55): a renderer runs in a conformant mode, in which every
stage gives the specified bytes, or a fast mode, in which a stage may
run a variant that differs within a stated bound. Each fast variant is
added only where a measurement shows it faster, with its own
approval.** It is OQ-28 (E)'s pattern generalized:

- A fast variant is built from the same source by a compile-time switch
  of the kernel's functions. `metal` compiles its kernels at start
  (`spinext-metal/src/metal.rs` `compile`), so one binary runs both and
  the tests exercise both. Everything but the switched functions is
  shared and tested exactly.
- A fast variant is checked by its bound on read-back output and by a
  stored diff golden per hardware (its per-pixel difference from the
  conformant mode), so a change in a hardware implementation shows.
- The risk is that the mode that ships is not the one tested byte for
  byte. The answer: one source, shared stages, the bound check and
  diff goldens, and the conformant mode run in CI on the same scenes.
- For an affine transform and a rounding there may be nothing to gain
  from fast math [I]: two `fma` per coordinate leave little to
  relax. The experiment's timing of both builds says.

Where a fast variant could matter later, not designed here: curves
flattened on the GPU (topic 2's (B)) as a fast variant of preparation;
OQ-28 (E)'s wide blending levels; OQ-30's front-to-back compositing
order.

### Which preparation the retention layer uses

The second, for every path it keeps as a flattened path: anything that
may be drawn again under another 2×2 part or translation (scrolled,
animated, glyphs at subpixel phases). The first, for a fill made once
and never transformed again, for hand-built and test fills, and as the
reference SPEC section 9 already pins. The two give different bytes for
the same path and transform; both conform.

## Topic 2: paths retained and transformed on the GPU

**Conclusion: (A), shared CPU flattening at levels with the GPU
transform stage, measured first. GPU flattening of curves stays
possible behind the same `FlatId`.**

Options:

- **(A) CPU flatten at levels, transform on the GPU** (pick): topic 1's
  second preparation; one output per input, one dispatch per batch
  whatever the fill count (D-28's rule).
- **(B) Curves on the GPU, flattened at each transform change** (Vello
  flattens every frame [state of the art §1.1]; Spinel flattened on the
  GPU when it built a raster [spinel-like-renderer §1]). No level; a
  count, a scan and an evaluation per batch; a GPU flattener whose bits
  would have to match a CPU one too, through square roots.
- **(C) CPU counts, GPU evaluates** (Rive, [rive-renderer §2.2, §6]):
  per-curve CPU work at every transform change.
- **(D) Today**: the first preparation at every transform change.

On a transform change of every fill of Line (a zoom frame), [I] unless
marked:

| | CPU per frame | GPU added per frame | Memory kept |
|---|---|---|---|
| (D) | prepare 2.39 ms [M, s4-perf] (0.56 to 0.59 ms after D-48 and design/011 [M, fp1, scratch variant]) plus queue walks 0.61 ms [M, fp1] | none | none |
| (A) | A, c, box and piece bound per fill: O(fills) | one transform dispatch over about 74,000 segments; items found on the GPU (design/008's alternative: three dispatches) | 8 B per stored point: about 0.6 MB per level of Line |
| (B) | as (A) | count, scan, evaluate | Line's 34,831 commands [M, fp1] |
| (C) | Wang counts per curve (two thirds of prepare before D-48 [M, fp1]) | evaluate | curves |

(A) removes 0.6 to 1.2 ms of CPU from such a frame after design/011,
3.0 ms today; the frame would approach "paths retained" less its queue
walks, about 2.2 ms on Line against 5.62 ms today, plus the GPU
transform and item cost, which nothing has measured [I, s4-perf less
fp1's walks]. It also serves fractional moves: s2's fractional scroll
made 1,182 new fills over 29 steps [M, s2-meas §2]. Rotation never
needs a new level.

**Levels.** R19's count is ⌈√(c·m)⌉ with m linear in scale, so a level 4
times the scale in use carries at most about twice the segments, and
levels a factor of 4 apart cover every scale at that cost [I, R19;
OQ-31]. Which levels exist is the layer's; the renderer refuses ‖M‖ > s.

**What the CPU no longer sees, and where it comes from:** the box, from
the control-point box under (M, t), rounded outward (the curve lies in
its hull) [I], an overestimate that grows candidates by an amount to be
counted; the piece bound, from the stored segment count n and the sum
of |Δx| + |Δy|, times ‖M‖, plus 2n [I]; `open`, false for every
path-derived fill since R20 closes every subpath [I, COUNTERS "Per
raster"]; the item table, found on the GPU (design/008 Q3).

**Why (A):** one flattener, shared and on the CPU; the simplest GPU
stage; and a polyline kept in path units is the form Forma retains too
(OQ-23), so the intermediate has a counterpart on Fuchsia's renderer
[I]. Needs topic 1, the timeline, and the layer's policy; nothing from
the index.

## Topic 3: the persistent key index

**Conclusion: deferred behind a measurement (D-53). An index pays in
two ways: on a frame whose keys in the damage are unchanged it skips
place and sort outright, fixed cost included; on a small change it
replaces them by a delta place and a merge. The gate measures both.**

What the data says:

- Skipping place and sort removes 0.56 to 0.74 of the GPU time of
  every damage-sized frame [M, s4-timing item 3]. On typing steps,
  where `metal` is slowest against `simd` (533 to 1,102 against 46 to
  250 µs wall [M, s4-timing "Which renderer is fastest"]), segment and
  composite alone are 98 to 201 µs of a 375 to 773 µs sampled command
  buffer [M, s4-timing item 1].
- When keys in the damage are unchanged: a fade changes no instance's
  keys (rest share 1.000 [M, s2-meas §1]); a highlight or colour change
  likewise; and with a target per frame slot, the damage carried from
  the previous frame (design/001's buffer age) is re-rendered from keys
  that did not change [I]. How often frames are like that is what (b)
  below counts.
- On a small change the saving is per key. Place looks mostly fixed:
  Glyph T8 117 µs at 74 keys, 134 at 17,596, 291 at 53,691 [M,
  s4-timing item 1], suggesting 100 to 200 µs fixed and a few ns per
  key [I]. A merge adds 4 to 6 dispatches (study Q7), and against a
  two-pass sort it saves little sort time (study, technique 6).
- Rest instances hold 0.68 to 1.00 of damaged keys but, in typing,
  scroll and drag, only 0.26 to 0.34 of entries [M, s2-meas summary];
  on a drag every moved instance's keys change (study Q7).

What must be stable across frames for an index:

- **Key packing.** `FrameKey` packs tiles relative to the pass's damage
  box with widths chosen per pass (design/007); an index needs surface
  tiles and widths fixed for its lifetime, rebuilt on overflow.
- **Instance order.** `k` is the position in the frame, so inserting an
  instance renumbers later keys; an index needs an ordinal local to a
  placement group (a subtree that only translates, a contiguous
  z-interval by R15), groups concatenated in z-order and never merged
  across (spinel-like-renderer §3 (e)).
- **Item order.** design/010's sp1 sorts tile fields only, relying on
  place's (k, slot) order within a tile; a merge compares the full
  (tile, k, slot), and sp1 applies to the delta.
- **Record indices.** Keys name records by position; compaction moves
  positions, so records need a pool addressed independently.
- **Stale removal.** A per-instance generation, bumped when raster,
  offset, clip, group or ordinal changes; a flag-scan-compact pass
  (study Q7: 2 to 4 dispatches).

Constraints that bind now: design/010's later steps should not assume
per-pass packing is permanent, and the instance identity the layer
gives the renderer should leave room for a stable ordinal.

## Topic 4: the timeline of stage outputs

**Conclusion (D-53): one timeline per renderer; every retained buffer
carries ready-at and busy-until; CPU writes and memory reuse wait on
busy-until, CPU reads on ready-at; the GPU side needs only commit
order.**

- **GPU after GPU:** one serial queue, so commit order is execution
  order, with hazard tracking on private buffers (OQ-32's notes).
- **CPU writes into shared buffers** (frame slots, staging, the pool on
  growth or compaction): when completed ≥ busy-until. Replaces
  `FrameSlot::pending`, `flush_cbs` and `release()`'s waits; a second
  staging set (D-37 item 1) lets a frame queue fills while the last
  flush runs.
- **CPU reads** (`raster_value`, `InPlace::pixels`): when completed ≥
  ready-at. Replaces `Writers`.
- **Reuse after release:** when completed ≥ the handle's busy-until.
- **The layer's fallback:** `ready_at(handle) > completed()` says,
  without waiting, that a new level or raster is not there yet, so the
  layer keeps the old one (a finer level, the previous raster).

A per-queue counter is needed only with a second queue (a
lower-priority queue for new paths), and a kernel object (Metal's
shared event; Fuchsia's fences and Vulkan's timeline semaphores, OQ-32)
only across queues, devices or processes. A failed command buffer marks
its value failed, and intermediates with that ready-at or later are
reported lost for the layer to recreate; until this piece's build
design, internal errors still panic, as the `Renderer` trait says.

**Effect stages between vector passes** (OQ-32's note): a blur clipped
by a path, then translucent paths drawn above it, means a render that
stops, runs an effect on the pixels so far, and resumes. The timeline
already orders that on one queue: the effect's command buffer reads the
target after the first vector pass's value and the second pass after
the effect's, and the intermediates either reads keep their busy-until.
What it does not settle is cost: each such pause adds passes and
dispatches, which have decided performance so far (OQ-28). That is left
to the effects design; nothing here forecloses it.

## Threads for flattening

**Decision: the renderer owns no threads (D-40) and gets no flattening
threads now. `flatten` and `prepare` are pure functions the layer calls;
if a frame kind later shows CPU flattening as its long pole, the layer
runs them on threads the embedder lends, with the per-frame deadline
passed through (D-40), in contiguous ranges of fills whose outputs are
concatenated in order (fp1's method).**

- Retention leaves flattening only in full redraws, typing steps and
  new levels. A Line typing step flattens in 61 µs today, 14 µs with
  the faster variant [M, fp1].
- D-48 and design/011 should bring Line's prepare from 2.39 to about
  0.59 ms on one thread [M, fp1, scratch], so the full redraw falls to
  about 3.8 ms against the reference's 4.56 ms, about 0.84 times [I,
  s4-perf with fp1's variant]: met without threads.
- Threads give 2.16 times on Line at 1.05 times the CPU and nothing on
  Glyph [M, fp1 "Threads"]; OQ-31's direction is not to spend every
  core.

## What to measure before each piece is built

**Conclusion: every piece has a smallest experiment in the harness's
terms (design/009: blocks, back-to-back rows judged, `compare` at 16
runs a side, D-44, D-45). The first four rows need no piece built.**

| Piece | Experiment | Pays if |
|---|---|---|
| Second preparation | GPU bit equality, as topic 1 says; CPU only beside it: ε32 measured on the same points | every rounded vertex equal; ε32 within the formula |
| Retained paths (A) | a *transform change* frame kind (every fill of Line and Glyph scaled by 1.1) timed today as `b2b` rows; a stage block timing one transform dispatch over Line's segments; candidates from per-path boxes against from segments, counted | the frame's wall falls by more than the transform, item finding and extra candidates add, by A/B |
| Key index | (a) a frame with place and sort skipped, segment and composite run over keys already sorted, against today's, on retained, typing and 640 × 400 frames; (b) from S2's recordings, how often a frame's keys in the damage are unchanged or nearly so; (c) place and sort swept at 20 to 70,000 keys, and a Merge Path prototype at D/N from 0.01 to 0.5 (study technique 6) | (a) times (b), plus (c)'s saving on the rest, exceeds what index upkeep adds on the recordings' frames, by a margin the owner sets |
| Raster lifetime classes | a block that creates and releases N rasters every frame against one that keeps them, read beside the stage set's `compaction` rows and the pool's bookkeeping time | pool management is a measurable part of a transform-change frame |
| Timeline, non-blocking release | a `b2b` block releasing one raster and queueing one fill every frame, recording `waits` and `frame_wall`, then `compare` against the built piece | `frame_wall` established faster; built regardless for the interface, and the report says which |
| Threads | `prepare:` blocks (fph) after design/011 | flattening is still the largest CPU part of a frame kind that matters |

## Build order

Each piece is a build design of its own (D-51). The experiments above
run first and in any order.

1. **Timeline and non-blocking release.** Depends on nothing. Removes
   the CPU's waits on release and queueing (D-37 item 1); faster only
   where its experiment shows waits.
2. **The intermediate interface and a raster-only retention layer.**
   Depends on 1. Puts reuse policy outside the renderer, behind
   Shapeland's abstraction (part of OQ-24), and keeps the `Preparer`
   design/011 needs (D-52).
3. **The second preparation and its conformance checks.** The SPEC
   amendment as the owner words it (D-54), `flatten` and the transform
   in `spinext-core`, `cpu` and `simd` running it, R47 item 1's checks.
   Depends on the owner's decision and the bit-equality experiment.
4. **The transform stage in `metal`** with `upload_flat`,
   `rasterize_flat`, per-path bounds, items found on the GPU, levels in
   the layer. Depends on 1 to 3 and its experiment. **The first piece
   that makes a measured frame kind faster:** transform change and
   fractional moves.
5. **Raster lifetime classes**, if their experiment pays.
6. **The persistent key index**, if its gate passes.

## Portability notes

- **Core-portable:** the identity model, the timeline's bookkeeping
  (pure logic, like design/001's buffer age), the retention layer's
  policy, and `flatten` and the exact transform in `spinext-core`
  (`no_std`); none depends on Metal. Fuchsia's counterpart of the
  timeline is its fences (OQ-32).
- **Prototype-only:** Spinext's stages and pools behind the handles,
  and R19b, a change to Spinext's own SPEC.
- **Forma** stays a drop-in behind Shapeland's renderer abstraction,
  unmodified: the layer is Spinext's adapter below it, so Forma never
  sees handles or timeline values. The flattened path is also Forma's
  own retained form (OQ-23).

## Alternatives considered

- **A distance-bound rule for every implementation but `cpu`:** it
  gives up byte equality from paths, which the shared flattener and an
  exact transform keep (D-54); the bound survives only as a fast
  variant's check (D-55).
- **Re-placing a retained raster at a fractional offset:** not exact;
  pieces re-sliced at a shift differ from fresh slicing
  (spinel-like-renderer §2), so fractional moves go through R19b.
- Separate multiply and add (Q2), memory in the layer's buffers,
  layer-chosen handles, protocol hints, a per-queue counter (D-53),
  topic 2's (B) to (D) and threads now: each with its reason where it
  is discussed.

## Questions for the owner

**Q1. The stored point format.** (a) f32 relative to an f64 origin at
the control-point box's centre (pick: halves the magnitude, so about
2^−8 px of error at R17's extremes and far less for ordinary paths).
(b) f32 in absolute path units: simpler, but error grows with the
path's distance from its origin. (c) Integers in units of the level's
grid: exact storage, but a second rounding grid to specify.

**Q2. The operation order.** (a) Two explicit `fma` per coordinate, as
above (pick: nothing left for a compiler to contract). (b) Separate
products and sums in a stated order, with contraction and fast math
off: one fewer dependency on a correctly rounded fma in `core`, but
correct only under compile settings to be established. (c) Fixed
point in integers: stored points as signed integers on a per-path
power-of-two grid, A and c as integers with a per-fill shift chosen on
the CPU so that every product and sum fits 64 bits, the result shifted
with a stated rounding. Integer arithmetic is exact on every CPU and
GPU, so nothing depends on compile settings, on a correctly rounded
fma, or on subnormals, and the bit-equality experiment reduces to a
test; the kernels already use 64-bit integers (`ulong` keys in
`composite.metal`). It costs two exponents to specify (per path, per
fill) and 64-bit multiplies on the GPU, whose time is not measured
[I]. Its precision can be set at or above 32-bit floats' (24
significant bits per stored coordinate and more for A) [I].

**Q3. R17 and R21 under R19b.** (a) R17 on the corners of the f64
control-point box under (M, t), and R20's range on that box widened by
ε32; R21 on the stored count; all on the CPU before encoding (pick:
O(1) per fill per transform; may refuse a few fills within the box's
extent of the limits that a per-point check would accept). (b) Per
stored point on the CPU, O(points) per transform change.

**Q4. What a level bounds.** (a) The operator 2-norm (pick: rotation
never forces a new level). (b) The largest absolute entry: cheaper,
but a 45° rotation can exceed a level the unrotated transform met.

**Q5. Zero-length segments under R19b.** (a) Kept (pick: one segment
out per stored segment; the raster value is unchanged [I]). (b)
Dropped as R20 does, which needs a count and a scan on the GPU.

**Q6. When the mode is chosen** (D-55). (a) When the renderer is
created (pick: one binary, both modes in the tests and in CI, since
kernels are compiled at start). (b) At build time, by a cargo feature:
the fast variant's code absent from a conformant binary, but two
builds to test and ship.

**Q7. Standing picks, unless you object:** topic 2's (A); no flattening
threads (topic "Threads"); `simd`'s own rayon pool, which D-40
postdates, left as it is since `simd` is a test and baseline renderer,
or moved to lent threads with D-26's parallel `rasterize_all`.

## What approval covers

Approval records decisions only: the identity and ownership model and
the interface principles (with D-53's decisions as stated); the picks
on each topic as the direction of their build designs; the experiments
and the build order; that no threads are added.

It does not amend `SPEC.md`: R10, R19b, R21 and R47 item 1 are a
proposal, adopted only by a separate, explicit decision of the owner
(D-54), after the bit-equality experiment, which decides whether the
conformant mode's transform runs on the GPU or the CPU; piece 3's
build design applies it. No fast variant is approved here (D-55: each
needs its own measurement and approval). It authorizes no
implementation and no change to code, tests, `COUNTERS.md` or other
documents: each piece needs its own approved build design (D-1, D-51),
and pieces 3 to 6 their experiments.

## Not known

- Whether Metal's 32-bit `fma`, rounding and subnormal handling give
  the CPU's bits, and what the default compile options allow: the
  repository records only default options and that the compiler may
  fuse a multiply and add. The bit-equality experiment answers.
- Whether `core` offers a correctly rounded f32 fma on every target the
  crate builds for.
- The real ε32, against the formula's loose bound.
- What the GPU transform stage, items found on the GPU, and the
  per-path bounds cost in a frame.
- Place's and sort's split between fixed and per-key cost; how often a
  frame's keys in the damage are unchanged; a merge's time on an Apple
  GPU.
- What pool management costs per frame under raster churn.
- Whether Metal runs command buffers committed after one that failed.
- Where code and documents disagree about what is retained, the code
  read here wins: design/006 ("The pipeline") says `rasterize()` waits
  and reads back the raster's header; at `Stages::All` the code queues
  the fill and waits for nothing. `SimdRenderer` owns a thread pool
  while D-40 says Spinext owns none (Q7). `release()` waits for every
  committed flush, which D-37 item 1 has decided against but not yet
  built.
