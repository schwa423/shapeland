# 012 — What Spinext retains: identity, ownership and staleness of intermediates
Status: Approved (2026-12-17, D-58): decisions only; see "What approval covers"
Answers: OQ-31 (b), (c) and its question of the flattening rule, as a
proposal to the owner; OQ-32; D-33 (the persistent key index); the
interface D-32 left for this design; the build of D-37 item 1.
Records the owner's decisions D-53 to D-56. Architecture document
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

1. **A second preparation, specified exactly in integers.** Flattening
   at a level is one shared CPU function in `spinext-core` that stores
   a path's points as signed integers on a per-path power-of-two grid;
   the transform (2×2 part, translation with its fractional part,
   R20's rounding) is an integer matrix and offset with a per-fill
   shift, every intermediate fitting 64 bits, one stated rounding at
   the end (D-56). `cpu` and `simd` run it on the CPU, `metal` on the
   GPU, and integer arithmetic gives every one the same bits, so every
   implementation still produces the same bytes for the same input
   (D-54). Today's preparation stays beside it. Proposed SPEC wording
   below; only the owner amends the SPEC. The GPU's 64-bit multiplies
   are timed first, against a float kernel used only as a speed
   reference (D-56).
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

Four experiments can run before anything is built: the integer
transform's GPU time against a float kernel's, the transform-change
frame as it costs today, a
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
- **Level**: a bound s on the Frobenius norm ‖M‖_F of the 2×2 parts a
  flattened path may be used under (Q4).
- **Flattened path**: a path's curves replaced by points for a level,
  stored as integers on the path's grid (below), with its origin, grid
  exponent, fill rule and control-point box. Handle `FlatId`.
- **Grid**: the per-path power of two g = 2^e, in path units, on which
  stored points are integers relative to the origin o.
- **Shift**: the per-fill exponent k by which the integer matrix and
  offset are scaled; the final step divides by 2^k.
- **First preparation**: SPEC section 3 as it is (`prepare`, R17 to
  R22). **Second preparation**: flattening at a level, then the exact
  integer transform and rounding of the stored points.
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
| Flattened path at level s | `FlatId` | renderer | renderer pool; lifetime by the layer | never; refused for M with ‖M‖_F > s |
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
  preparation and rasterize; refused when ‖M‖_F > s, by R19b's own
  checks, or by the range checks. `rasterize(&PreparedFill)` stays for
  the first preparation.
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

**Conclusion: propose a second preparation beside the first.
Flattening at a level is one shared f64 function that stores a path's
points as 32-bit integers on a per-path power-of-two grid; the
transform is an integer matrix and offset scaled by a per-fill shift,
every intermediate an exact integer below 2^63 in magnitude, with one
rounding at the end (D-56). `cpu`, `simd` and `metal` therefore produce
the same segments, and "the same bytes for the same input" holds, the
level being part of the input. The distance bound is the property a
level guarantees, not the rule's wording.**

All f64 steps below use SPEC section 3's conditions (binary64, each
operation correctly rounded to nearest-even, in the order written, no
fused multiply-add). "Scaled by 2^j" means multiplication by a power of
two, exact whenever the result is a normal number. "rnd(v)" is R20's
rounding of an f64 to the nearest integer, ties toward +∞, computed
exactly as R20 states.

### Flattening at a level (shared, CPU, f64)

`flatten(path, rule, s)` computes, per path:

1. **Points.** Each curve's P_1 ... P_n by R19's formulas applied to
   the untransformed control points, with n = max(1, ⌈√((m·s)·K)⌉),
   m as R19 computes it from those control points, K = 1/(4τ) for a
   quadratic and 3/(4τ) for a cubic, τ = 15/256 px (the margin below).
   Since ‖M u‖ ≤ ‖M‖_F·|u| ≤ s·|u|, this n is at least the count R19
   would take under M at tolerance τ [I, R19 with s·m for m].
2. **Box.** x_min, x_max, y_min, y_max over every point of the path
   (end points and control points), exact.
3. **Origin.** o_x = (x_min·0.5) + (x_max·0.5), likewise o_y.
4. **Half-extent.** h = the largest of (x_max − o_x), (o_x − x_min),
   (y_max − o_y), (o_y − y_min).
5. **Exponent.** e = 0 if h = 0; else e = E − 29, where E is the integer
   with 2^(E−1) ≤ h < 2^E, read exactly from h's representation. Then
   g = 2^e satisfies h·2^−29 < g ≤ h·2^−28.
6. **Stored points.** For every stored vertex P (the `MoveTo` point,
   line end points, each P_i), q_x = rnd((P_x − o_x) scaled by 2^−e),
   likewise q_y; the difference is one rounded f64 operation. Stored as
   signed 32-bit integers.
7. **Per-path figures.** Q_x = max |q_x| and Q_y = max |q_y| (exact),
   the stored segment count (one per consecutive pair of vertices,
   closing pairs included), the box, o, e, s.

Range: every vertex lies in the control points' hull in exact
arithmetic, so |P − o| ≤ h up to the few f64 roundings of R19's
evaluation; hence |q| < 2^29 + 1 and every stored coordinate fits a
signed 32-bit integer with a bit to spare [I]. Precision: about 29
significant bits per coordinate; the grid's rounding moves a point by
at most g/2 ≤ h·2^−29 per coordinate [I, step 5].

### The transform (exact, integers)

**Per fill, on the CPU, once per (M, t)**, t the translation in pixels
with its fractional part. First the checks: M and t finite; ‖M‖_F =
√((m00² + m01²) + (m10² + m11²)) ≤ s; R17 and R20's range by Q3. Then,
for k = 39, 38, ..., 35, the first k for which all of the following hold
is the fill's shift:

- A_ij = rnd(m_ij scaled by 2^(e+5+k)), each |A_ij| < 2^62;
- x_o = ((m00·o_x) + (m01·o_y)) + t_x (R18's order), and
  C_x = rnd(x_o scaled by 2^(5+k)); likewise y_o and C_y;
- |A00|·Q_x + |A01|·Q_y + |C_x| + 2^(k−1) < 2^63, likewise for row 1,
  evaluated exactly (in 128-bit integers on the CPU);
- |m00·o_x| + |m01·o_y| + |t_x| ≤ 2^36 px, likewise for row 1 (it bounds
  the f64 error of x_o, below);
- the error bound of the budget below, computed in f64 with ‖M‖_F in
  place of ‖M‖₂, is at most 2^−8 px.

If no k in 35..39 passes, the fill is in error, decided on the CPU
before anything is encoded (Q3).

**Per point**, integer operations only:

    S_x = (A00·q_x + A01·q_y) + C_x
    X   = (S_x + 2^(k−1)) >> k        (arithmetic shift: ⌊(S_x + 2^(k−1)) / 2^k⌋)

likewise Y. X is rhu(S_x, 2^k) of R3, ties toward +∞ as R20, and is the
vertex in subpixels. Because the per-fill check bounds the sum of the
absolute values, every product and every partial sum is below 2^63 in
magnitude, so nothing wraps. The rule therefore asks only that
intermediates fit a signed 64-bit integer: an implementation may use
native 64-bit integers or pairs of 32-bit words and gets the same bits
[I, integer arithmetic is exact].

Segments join consecutive rounded vertices, each subpath's closing
pair included. Zero-length segments are kept, so the stage writes one
segment per stored segment and needs no count or scan; a zero-length
segment is horizontal and contributes nothing (R23), so the raster
value is the one dropping it would give [I]. R21's count is the stored
count, known when the path is flattened.

### The overflow argument

**k = 39 passes for every similarity transform (rotation, reflection,
uniform scale) that meets R17; k drops by about log2 κ for a transform
of condition number κ; the fill is refused only when κ exceeds about
2^4, a strong shear or squash.** Derivation, all [I]:

- g·Q_j ≤ h_j + g/2, h_j the axis half-extent, so
  |A_ij|·Q_j ≤ (|m_ij|·2^(e+44) + 1/2)·Q_j ≤ 2^44·E_ij + 2^29, with
  E_ij = |m_ij|·(h_j + g) in pixels; and |C_x| ≤ 2^44·|x_o| + 1/2.
- The row's sum is then at most 2^44·(E_00 + E_01 + |x_o|) + 2^39, below
  2^63 when E_00 + E_01 + |x_o| ≤ 2^18 px.
- For M = σ·R (R orthogonal) under R17: two control points attaining
  the x extremes are 2h_x apart in path units and σ·2h_x apart on the
  surface, and R17 keeps both in a square of half-side 2^15 px, so
  σ·h_x ≤ 2^15.5, likewise σ·h_y; hence E_00 + E_01 ≤ 2^16.5 (1 + 2^−28).
  The origin is within √(h_x² + h_y²) of a control point, so |x_o| ≤
  2^15 + 2^16. The sum is about 2^17.6 < 2^18.
- For a general M with singular values σ1 ≥ σ2, the same steps give
  σ2·h_j ≤ 2^15.5, so E_ij ≤ κ·2^15.5 with κ = σ1/σ2, and the sum is
  about κ·2^17.6; k = 39 − ⌈log2 κ⌉ fits, and k ≥ 35 holds for κ up to
  about 2^4. The budget's grid term reaches its limit at about the same
  κ (below), so the two refusal conditions agree.
- Not closed: a fill R17 accepts with κ above that is refused by R19b.
  The retention layer can prepare it by the first preparation instead
  (Q3). The limit of about 2^4 is the worst case, a path reaching R17's
  2^15 px: the check is exact per fill, and at k = 35 the sum fits while
  E_00 + E_01 + |x_o| ≤ 2^22 px, so a path about 2,000 px across on the
  surface is refused only for κ of about a thousand [I].

### Error budget: what a level guarantees

With ‖M‖_F ≤ s, every point of the transformed curve lies within tol =
1/16 px of the polygon of the unrounded vertices S/2^k, before R20's
rounding, if τ + ε_int ≤ tol, where [I, one term per rounding]:

    ε_int ≤ ‖M‖₂·h·2^−28.5  +  2^(25−k)  +  2^−(k+6)  +  2^−50·Σ
             (grid)            (A)          (C)          (x_o in f64)

- grid: each stored coordinate moves by at most g/2 ≤ h·2^−29, so a
  point by at most h·2^−28.5, times ‖M‖₂;
- A: each entry is off by at most 1/2 unit, (Q_x + Q_y)/2 ≤ 2^30 units
  of 2^−k subpixel, that is 2^(25−k) px;
- C: half a unit, 2^−(k+6) px;
- x_o: three f64 roundings of terms summing to at most Σ = |m00·o_x| +
  |m01·o_y| + |t_x| ≤ 2^36 px.

At R17's extremes for a similarity at k = 39: 2^−13 + 2^−14 + 2^−45 +
2^−14 ≈ 2.4·10^−4 px. For a general M, R17 bounds only σ2·h, so the
grid term is at most κ·2^−13 at the extremes; at k = 35 and κ = 2^4.4
the sum is about 3.7·10^−3 px, just under 2^−8, which is why the
per-fill check computes the bound and refuses above it. For an ordinary path (a 20 px glyph near the surface's
origin, k = 39): about 6.1·10^−5 px, the A term dominating. All are
below 2^−8 px, so the level's flattening tolerance is τ = tol − 2^−8 =
15/256 px, which costs about √(16/15) ≈ 1.03 times R19's segment count
at the same scale [I, count ∝ 1/√τ]. The equality test also records
the largest error it sees, against this formula.

### Proposed wording

A proposal; only the owner amends the SPEC (D-54, D-56).

> **R10, added.** A fill prepared by R19b also carries a translation
> t = (t_x, t_y) in pixels, finite, applied after M; whole-pixel
> placement may still be the instance offset (R12).
>
> **R19b (second preparation).** A path is flattened at a level s by
> the shared function [steps 1 to 7 above]. Its prepared fill under
> (M, t), with ‖M‖_F ≤ s computed as stated, has the shift k and the
> integers A and C stated above; if no k in 35..39 passes the stated
> checks, the fill is in error. Each vertex is X = ⌊(S_x + 2^(k−1)) /
> 2^k⌋ with S_x = (A00·q_x + A01·q_y) + C_x, likewise Y, computed in
> exact integer arithmetic; every intermediate is below 2^63 in
> magnitude. The prepared fill is the closed polygon of each subpath's
> vertices; zero-length segments are kept. The level is an input: the
> same path, rule and (M, t) at two levels may give different
> segments, and both are conforming. R19 (the first preparation) is
> unchanged; a fill is prepared by either.
>
> **R21, added.** Under R19b the 2^20 limit applies to the stored
> segment count, known when the path is flattened.
>
> **R47 item 1, replaced.** Preparation: R19 to R20 and R19b bit for
> bit, each on the worked examples of section 9 and on generated
> paths, levels and transforms, including R19b's refusal boundary;
> errors for every limit of R7 and every malformed input.

### The experiment before the build

Two parts, under D-56:

- **(a) Implementation equality.** The GPU kernel against the CPU
  function on about 10^7 stored points from the corpus and the
  multi-app scenes at several levels, transforms (scales, rotations,
  shears up to the refusal limit) and fractional translations,
  including magnitudes near R17's limits and every k from 35 to 39.
  Pass: every vertex equal. Equality holds by construction; the test
  checks the implementation, not the hardware.
- **(b) Speed.** The integer kernel's GPU time, back to back, against a
  float version of the same kernel (stored points as 32-bit floats, two
  multiply-adds per coordinate, rounding not specified), used only as
  a speed reference, at about Line's 73,709 points and at ten times
  that. The kernels already use 64-bit integers (`long`, `ulong` in
  `rasterize.metal`, the 64-bit keys); the repository records that a
  64-bit division is emulated and was slow (s4-perf "Emit without a
  64-bit division per piece": a 32-bit float division in its place took
  emit from 188 to 83 µs), and records nothing on 64-bit multiplies.
  The integer form stands unless it is slower by more than the owner
  accepts (Q2); otherwise the choice returns to the owner (D-56).

The conformant mode's transform runs on the GPU; the CPU form is the
one `cpu` and `simd` run, not a fallback.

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
- The transform is exact on the GPU by construction, so it needs no
  fast variant for correctness. A float transform could be proposed
  later as one, under the distance bound, if experiment (b) or a later
  device shows it faster (OQ-37); nothing is proposed here.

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

Options: **(A)** CPU flatten at levels, transform on the GPU (pick):
topic 1's second preparation, one output per input, a fixed number of
dispatches per batch whatever the fill count, the number of batches
following the frame's bound on pieces (D-84's rule). **(B)** Curves on the GPU,
flattened at each transform change (Vello flattens every frame [state
of the art §1.1]; Spinel flattened on the GPU when it built a raster
[spinel-like-renderer §1]): no level, but a count, a scan and an
evaluation per batch, and a GPU flattener whose bits would have to
match a CPU one through square roots. **(C)** CPU counts, GPU evaluates
(Rive [rive-renderer §2.2, §6]): per-curve CPU work at every transform
change, the Wang counts being two thirds of prepare before D-48 [M,
fp1]. **(D)** Today: the first preparation at every change.

On a transform change of every fill of Line (a zoom frame), (D) costs
prepare, 2.39 ms [M, s4-perf] (0.56 to 0.59 ms after D-48 and
design/011 [M, fp1, scratch variant]), plus queue walks, 0.61 ms [M,
fp1]. (A) costs O(fills) on the CPU (k, A, C, box and piece bound) and
on the GPU one transform dispatch over about 74,000 segments plus items
found on the GPU (design/008's alternative: three dispatches), keeping 8
bytes per stored point, about 0.82 MB for Line at level 2 (102,113
stored segments [M, second-preparation.md "Segments"]). The frame
would approach "paths retained" less its queue walks, about 2.2 ms
against 5.62 ms today, plus the transform and item cost, which nothing
has measured [I, s4-perf less fp1's walks]. It also serves fractional
moves: s2's fractional scroll made 1,182 new fills over 29 steps [M,
s2-meas §2]. Rotation never needs a new level.

**Levels.** R19's count is ⌈√(c·m)⌉ with m linear in scale, so a level 4
times the scale in use carries at most about twice the segments, and
a power-of-two level kept until the scale falls to a quarter of it
covers every scale at that cost [I, R19; OQ-31; D-85 item 5]. Which levels exist is the layer's; the renderer refuses ‖M‖_F > s.

**What the CPU no longer sees, and where it comes from:** the box, from
the control-point box under (M, t), rounded outward (the curve lies in
its hull) [I], an overestimate that grows candidates by an amount to be
counted; the piece bound, from the stored segment count n and the sum
of |Δx| + |Δy|, times ‖M‖, plus ⌈n/16⌉ + 3n (a segment of any length
may cross one vertical and one horizontal pixel line) [I]; `open`, false for every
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

What must be stable across frames for an index: surface tile
coordinates and fixed widths in the key, where `FrameKey` packs tiles
relative to each pass's damage box (design/007); an instance ordinal
that survives insertion, local to a placement group (a subtree that
only translates, a contiguous z-interval by R15) and never merged
across groups (spinel-like-renderer §3 (e)), where `k` today is the
position in the frame; a merge on the full (tile, k, slot), design/010's
sp1 applying to the delta only; records addressed independently of key
positions; and a per-instance generation for stale removal (study Q7:
a flag-scan-compact pass of 2 to 4 dispatches).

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

Reasons: retention leaves flattening only in full redraws, typing
steps and new levels (a Line typing step flattens in 61 µs today, 14 µs
with the faster variant [M, fp1]); D-48 and design/011 should bring
Line's full redraw to about 3.8 ms against the reference's 4.56 ms
without threads [I, s4-perf with fp1's 0.59 ms variant]; and threads
give 2.16 times on Line at 1.05 times the CPU and nothing on Glyph [M,
fp1 "Threads"], while OQ-31's direction is not to spend every core.

## What to measure before each piece is built

**Conclusion: every piece has a smallest experiment in the harness's
terms (design/009: blocks, back-to-back rows judged, `compare` at 16
runs a side, D-44, D-45). The first four rows need no piece built.**

| Piece | Experiment | Pays if |
|---|---|---|
| Second preparation | topic 1's (a), the GPU kernel against the CPU function on about 10^7 points, recording the largest error against the budget; and (b), the integer kernel's GPU time against a float kernel's at 73,709 and 737,090 points, back to back | (a) every vertex equal; (b) the integer kernel within Q2's threshold of the float kernel |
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
   Depends on the owner's decision and experiment (b) (D-56).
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
- **Beyond Metal** (OQ-38, OQ-37). Metal's, in this design: one serial
  queue whose hazard tracking orders the GPU side (topic 4; a Vulkan
  port states the same order with barriers and a timeline semaphore),
  kernels compiled at start (the modes' compile-time switch), shared
  memory the CPU reads. What ports as it is: the exact transform, being
  integer arithmetic with every intermediate in 64 bits, is the same
  computation in any language; 64-bit integers in kernels are an
  assumption, and a backend without them carries each value as two
  32-bit halves and gets the same bits (D-56). Every idea this design
  defers or sets aside (the key index, raster lifetime classes, threads,
  a float transform as a fast variant) keeps its measurement as a
  harness block or comparison, so that a second device is a rerun
  (OQ-37).

## Alternatives considered

- **The transform in 32-bit floats**, specified exactly with explicit
  fused multiply-adds. Bit equality would rest on what a
  shading-language compiler does with products and sums (the
  repository records only that the Metal compiler may fuse a multiply
  and an add, `composite.metal`, and that kernels compile with default
  options, `metal.rs` `compile`) and on a correctly rounded fused
  multiply-add on every CPU (whether `core` offers one is not recorded;
  fp1 found `f64::sqrt` absent from it). Integers need neither (D-56).
  Under D-55 a float transform can still be proposed as a fast
  variant, with its own measurement.
- **A distance-bound rule for every implementation but `cpu`:** it
  gives up byte equality from paths, which the shared flattener and an
  exact transform keep (D-54).
- **Re-placing a retained raster at a fractional offset:** not exact;
  pieces re-sliced at a shift differ from fresh slicing
  (spinel-like-renderer §2), so fractional moves go through R19b.
- Memory in the layer's buffers,
  layer-chosen handles, protocol hints, a per-queue counter (D-53),
  topic 2's (B) to (D) and threads now: each with its reason where it
  is discussed.

## Questions for the owner

**Decided (2026-12-17, D-57): the pick on each question below.**

**Q1. The stored point format.** (a) Signed 32-bit integers, |q| <
2^30, the exponent e = E − 29 from the half-extent's binary exponent
(pick: about 29 significant bits, 8 bytes a point, products of a 64-bit
A and a 32-bit q bounded by one check). (b) 24-bit integers with e = E −
23: about 64 times coarser points, but six more bits of headroom for k,
so fewer refusals under strong anisotropy. (c) 64-bit integers: finer
than any need, twice the memory, and products that no longer fit 64
bits.

**Q2. The speed threshold for the integer kernel (D-56).** (a) The
integer form stands if its GPU time is at most 1.5 times the float
kernel's at ten times Line's points and at most 20 µs more at Line's
count (pick: the transform stage is one dispatch whose time is expected
small beside the stages around it, so a modest ratio costs little in a
frame). (b) Within 1.2 times at both sizes. (c) Any ratio, exactness
being worth it; only the transform-change frame's wall is judged.

**Q3. Limit checks and refusals under R19b.** (a) R17 on the corners of
the f64 control-point box under (M, t), R20's range on that box widened
by the budget, R21 on the stored count, and R19b's own refusal (no k in
35..39, or the budget above 2^−8 px); all on the CPU before encoding;
the retention layer prepares a refused fill by the first preparation
(pick: O(1) per fill per transform; only strongly anisotropic fills are
refused, and they still render). (b) Per stored point on the CPU,
O(points) per transform change. (c) No refusal: widen k's range and the
margin until every R17-valid fill passes, at more segments per level
for every path.

**Q4. What a level bounds.** (a) The Frobenius norm (pick:
rotation-invariant, so rotation never forces a new level; one
correctly rounded square root, so it is exactly specified; at most √2
times the 2-norm, so a level covers a little less anisotropic scale).
(b) The operator 2-norm: tighter, but its computation needs stating
exactly too. (c) The largest absolute entry: cheaper, but a 45°
rotation can exceed a level the unrotated transform met.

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
(D-54, D-56), after experiment (b) or the owner's call on its result;
piece 3's build design applies it. No fast variant is approved here (D-55: each
needs its own measurement and approval). It authorizes no
implementation and no change to code, tests, `COUNTERS.md` or other
documents: each piece needs its own approved build design (D-1, D-51),
and pieces 3 to 6 their experiments.

## Not known

- What a 64-bit integer multiply costs in a Metal kernel: the
  repository records 64-bit integers in use and a 64-bit division
  emulated and slow, nothing on multiplies. Experiment (b) answers.
- Whether the shading languages of other backends offer 64-bit
  integers in kernels (OQ-38): not recorded here; the rule needs only
  that a backend can carry 32-bit halves.
- The real ε_int, against the budget's loose bound; how often real
  content meets R19b's refusal (κ above about 2^4).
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
