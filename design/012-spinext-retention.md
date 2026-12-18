# 012 — What Spinext retains: identity, ownership and staleness of intermediates
Status: Draft
Answers (as proposals for the owner): OQ-31 (b), (c) and its proposal
to relax the flattening rule; OQ-32; D-33 (the persistent key index);
the interface D-32 left for this design; the build of D-37 item 1.
Architecture document under D-51: decisions, options with picks, a
build order. Each piece gets its own build design.

## Summary

The question every piece shares is answered first: **the renderer
issues a handle for everything it stores, keeps the memory in pools it
lays out, and never decides on its own that anything exists or goes
away; the layer above it (the retention layer) decides what to create,
which levels to keep, when to release, and when anything is stale.**
Staleness is a property of the inputs a handle was made from, stated
per kind below, so the layer can decide it without asking the GPU.

The picks:

1. **Relaxed flattening rule.** Propose that R19 and R47 item 1 move
   from bit for bit to a distance bound for every implementation but
   `cpu`, everything from prepared segments on staying bit for bit.
   Only the owner can change a rule's meaning; approving this document
   does not.
2. **Retained paths.** Flatten on the CPU once per (path, level) in
   path units, keep the polyline on the GPU, and transform it there,
   one segment out per segment in, when a 2×2 part or phase changes.
   GPU flattening of curves stays open behind the same handle.
3. **Persistent key index.** Not built now: its saving is mostly
   place's per-key time, a few tenths of a ms at most on whole-surface
   frames and near zero on typing frames. A sweep decides.
4. **Timeline.** One rising counter per renderer; ready-at and
   busy-until per retained buffer; it replaces three lists of command
   buffers and makes `release()` non-blocking (D-37 item 1).
5. **Threads.** None in the renderer (D-40). Flattening becomes a pure
   function the retention layer calls on threads the embedder lends,
   and none are added until a frame kind measures flattening as its
   long pole after design/011.

Build order: the timeline with non-blocking release; the intermediate
interface and a first retention layer holding rasters only; the rule
amendment and the test of a renderer's own flattener; retained
flattened paths with the GPU transform; the key index only if its gate
passes.

## Terms

SPEC's terms (path, fill, prepared fill, segment, raster, instance,
group, T, D_T) and design/006's (record, key, place item, candidate)
are used as defined there.

- **Intermediate** (D-37 item 13): a stage output kept across frames.
  OQ-28's notes use the word for pixel values between blends; this
  document means only stage outputs.
- **Retention layer**: the layer of D-32 that holds caching policy and
  drives the renderer's stages. It sits between Shapeland's renderer
  abstraction and Spinext.
- **Handle**: an id the renderer issues for an intermediate it stores
  (`RasterId` today). Never reused within a renderer's lifetime.
- **Level**: a bound s on the operator 2-norm ‖M‖ of the 2×2 transforms
  a flattened path may be used under. A path flattened at level s meets
  the flattening bound under every M with ‖M‖ ≤ s.
- **Flattened path**: a path's curves replaced by line segments in path
  units at a level, unrounded, with its fill rule. Handle `FlatId`.
- **Phase**: the fractional part, in [0, 1)², of an instance's device
  translation; the whole part is the instance offset (R12).
- **Transform stage**: the GPU stage that maps a flattened path under
  (M, phase) to device segments rounded as R20 says, feeding rasterize.
- **Persistent key index**: a frame's sorted keys kept between frames,
  changed keys merged in and stale keys removed, in place of placing
  and sorting every damaged key each frame.
- **Timeline value**: the renderer's counter value given to a command
  buffer at commit; it is **completed** when that command buffer and
  every earlier one have finished. **Ready-at**: the value of a buffer's
  last writer. **Busy-until**: the value of its last reader.
- **Frame kinds**: *retained* (no fill new); *typing step* (one or a few
  fills new, small damage); *move* (offsets change by whole pixels);
  *transform change* (a 2×2 part or phase changes); *full redraw*
  (every fill new).

Figures carry [M] (measured, with file and place) or [I] (inferred,
with its basis). "s4-perf" is
[s4-metal-performance.md](../spinext/reports/s4-metal-performance.md),
"s4-timing" [s4-timing.md](../spinext/reports/s4-timing.md), "fp1"
[flattener-profile.md](../spinext/reports/flattener-profile.md),
"s2-meas" [s2-measurements.md](../spinext/reports/s2-measurements.md),
"study" [gpu-sort-study-findings.md](../research/gpu-sort-study-findings.md).
s4-timing's stage rows come from a program without the thread profile;
its wall times are 1.60 to 2.27 times the companion run's (s4-timing,
"Against earlier figures"), so its stage figures are used for shares
and orders of magnitude, not as costs to compare across files.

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
| Raster: entry list, row words, header, in `GpuPool`'s shared buffers | `RasterId` (u32, never reused) → header slot (`MetalRenderer::rasters`) | renderer | `release()`: slot freed at once after waiting for every committed flush (`sync_pool`); bytes reclaimed by a compaction at the next flush once holes exceed the live size |
| `RasterBound` (box, `open`) and the pool's header mirror, CPU | header slot | renderer | overwritten when the slot is reused |
| Queued fills' segments and cell runs, CPU lists | queue position | renderer | swapped out at the flush; kept one flush for a test hook |
| Staging buffers for the flush, one set | none | renderer | never; grown by doubling; rewritten after waiting for the last flush |
| Frame-slot buffers, `SLOTS` = 2 sets (instances, groups, place items, parameters) | slot | renderer | rewritten after the slot's last render completes (`FrameSlot::reclaim`) |
| GPU-only buffers (records, place scratch, tile ranges, piece keys, sort buffers) | none | renderer | never; grow-only, ordered by Metal's hazard tracking |
| Target buffer | surface size | renderer | remade when the size changes |
| Paths and `PreparedFill`s | caller's | caller | caller's |
| Instances, groups | position in the `Frame` passed to each render | caller | each render |
| Keys and records | (tile, instance index, slot) packed per pass (`FrameKey`) | renderer, transient | next pass |

`cpu` and `simd` keep rasters as values in a `BTreeMap` by id. The
renderer has one command queue (`Kernels::new`) and tracks pending GPU
work in three lists: `flush_cbs`, each frame slot's `pending`, and the
target buffer's `Writers`.

What each frame kind recomputes, `metal`, Line scene unless named, back
to back:

| Frame kind | CPU work | GPU work | Cost |
|---|---|---|---|
| Retained, whole surface | validate; frame tables; place items from bounds; encode | place, sort, segment, composite | 0.98 to 1.12 ms wall in place, six scenes [M, s4-perf goal 2 table]; render command buffer 0.69 to 0.78 ms [M, s4-perf "Goals table"] |
| Retained, 640 × 400 | as above | as above, over D_T | 0.70 to 0.75 ms wall in place [M, same] |
| Typing step | caller prepares the new fill (Line: one fill, 1,972 segments, 61 µs [M, fp1 totals]); queue walks; old raster released | flush chain, then the four stages over 3 or 4 rectangles | 533 to 1,102 µs wall; place 102 to 292 µs, sort 131 to 321 µs at 20 to 2,587 keys [M, s4-timing item 1] |
| Move (scroll, drag) | new offsets only | the four stages over the window | 1,430 to 1,967 µs wall; place 152 to 343 µs, sort 232 to 375 µs [M, s4-timing item 1] |
| Transform change | every changed fill prepared, queued and rasterized again | flush chain plus the stages | not measured as a kind; for every fill it is the full redraw below |
| Full redraw | prepare every fill; queue walks; frame | flush chain and render, one command buffer | Glyph, Line, Paragraph: 2.46, 5.62, 5.86 ms wall with the copy back; prepare 0.46, 2.39, 2.52 ms (52%, 72%, 72% of CPU) [M, s4-perf "Where a full redraw's time goes"] |
| Full redraw, paths retained | queue walks; frame | as above | 1.96, 2.85, 2.89 ms [M, s4-perf goal 1] |

Two facts shape everything below. Queueing a fill walks its segments
on the CPU for the box, piece bound and item table: 606 µs on Line's
full redraw (52 + 142 + 412 µs) [M, fp1 "What metal does on the CPU"].
And place and sort take 0.56 to 0.74 of the GPU time on all 66
damage-sized frames [M, s4-timing item 3], at nearly the same time for
74 keys as for 17,596 (Glyph T8: place 117 against 134 µs) [M, s4-timing
item 1].

## The identity and ownership model

**Conclusion: renderer-issued handles, renderer-laid-out pools, all
lifetime and policy in the retention layer (I2).**

| Thing | Identity | Named by | Memory | Stale when |
|---|---|---|---|---|
| Path (curves, path units) | the layer's own | retention layer | retention layer, CPU | never: immutable; an edit is a new path |
| Flattened path at level s | `FlatId` | renderer | renderer pool; lifetime by the layer | never for M with ‖M‖ ≤ s; unusable (an error, not a fallback) above s |
| Device segments (under M, phase) | none | | renderer staging | consumed by the flush that makes the raster |
| Raster | `RasterId` | renderer | renderer pool; lifetime by the layer | its key (source, rule, M, phase) changes; a whole-pixel move changes only the instance offset (design/006 "Transforms above the renderer") |
| Instance | position in the `Frame` | retention layer | the layer, per frame | not retained |
| Key, record | none (transient) | | renderer, per pass | rebuilt every pass |
| Timeline value | u64 | renderer | | never reused |

Options considered for who names and owns:

- **I1, the renderer owns policy** (an internal cache with eviction).
  Rejected by D-32.
- **I2, handles and pools in the renderer, policy above** (pick). It is
  the form rasters already have (D-32 says so), the pool can compact
  without telling anyone (design/007 Q4), and the layout stays behind
  the renderer boundary, so Forma stays a drop-in.
- **I3, the layer owns raw buffers** and the renderer writes stage
  outputs at offsets the layer chose (D-32's wording read literally).
  Exposes layouts and compaction to the layer and to anything that
  would replace Spinext; loses.
- **I4, layer-chosen ids** mapped inside the renderer. Equivalent to I2
  plus a map; worth it only if the layer above is itself driven by
  client-chosen ids. How Flatland names its resources is not recorded
  in this repository: Q1.

### The interface to the retention layer

What the renderer exposes, every call non-blocking unless named:

- `upload_flat(&FlatPath) -> FlatId`: a polyline the layer flattened on
  the CPU (below), with its level.
- `rasterize(&PreparedFill) -> RasterId`: as today.
- `rasterize_flat(FlatId, M, phase) -> Result<RasterId, Error>`:
  queues the transform stage and rasterize; an error when ‖M‖ exceeds
  the level or R17's box check fails (topic 1).
- `release(handle)`: forgets the handle at once; the memory is reused
  when the completed value reaches the handle's busy-until.
- `render_in_place(frame, tile, damage) -> InPlace`, the token carrying
  its timeline value.
- `completed() -> u64`, `ready_at(handle) -> u64`, `bytes(handle) -> u64`:
  queries that never wait.
- `wait_until(value)`: the one blocking call.

The CPU flattener is not a renderer method: `spinext-core` gains a pure
function `flatten(path, rule, level) -> FlatPath` beside `prepare`,
which the layer runs when and where it chooses.

What the renderer never decides: which levels exist, when to
reflatten, when to re-rasterize instead of re-placing, what to evict,
memory budgets, which instances share a raster, or whether a frame
waits. It reports sizes and readiness; the layer acts.

What a Flatland-shaped client sees: none of this, only its session's
resources (pictures, nodes with transforms; OQ-3, OQ-4). The layer maps
them to handles and chooses levels from what the scene graph says, such
as a profile under which a subtree only translates (OQ-15); whether such
hints belong in the protocol is Q10.

## Topic 1: the relaxed flattening rule

**Conclusion: propose that `cpu` keeps R19 bit for bit as the reference
flattener, that every other preparation (SIMD, 32-bit, GPU transform of
a retained flattened path) meets a stated distance bound with shared end
points and determinism within one renderer, and that R47 item 1 tests a
renderer's own flattener by its read-back segments; items 2 to 11 stay
as they are, stated from prepared fills.**

Why: every option of topic 2 but today's yields segments R19 does not
(flattening at a level then transforming changes the count and each
point's rounding). A restructured or 2-lane f64 CPU flattener does not
need it (bit-identical [M, fp1]); `f32` evaluation moved vertices by at
most one subpixel [M, fp1 "Not worth making"].

### Proposed wording

This is a proposal; only the owner can change a rule's meaning.

> **R19 (flattening).** Let tol = 1/16 pixel. *Reference preparation*
> (the `cpu` implementation, and any implementation that claims it)
> replaces a curve as follows: [the present text, unchanged].
> *Any other preparation* replaces a curve segment by n ≥ 1 line
> segments through points P_0, ..., P_n such that: (a) P_0 and P_n are
> the images of the curve's end points under the same function that
> maps every other end point of the path, so that a curve's last point
> and the next command's first point are equal bit for bit; (b) every
> point of the transformed curve lies within tol of the polyline, and
> every P_i lies within tol of the transformed curve, both measured
> before R20's rounding; (c) the same path, rule, transform, phase and
> preparation inputs (for a retained flattened path, its level) give
> the same segments in the same implementation every time.
>
> **R21 (output), added sentence.** For any other preparation the
> 2^20 limit applies to the segments before R20 drops those of zero
> length, and must be decided before any work of the fill is encoded.
>
> **R47 item 1, replaced.** Preparation: reference preparation bit for
> bit on the worked examples of section 9 and R19 to R20; for any other
> preparation, its segments read back meet R19 (a) to (c), and frames
> rendered by `cpu` from those segments equal the implementation's own
> frames byte for byte; errors for every limit of R7 and every
> malformed input.

The SPEC's preamble ("the same bytes for the same input") would then
read "the same bytes for the same prepared fills"; frames from paths
agree across implementations only where both use reference
preparation.

### What stays pinned

- R46's "retained or rebuilt": (c) makes a retained flattened path give
  the same raster each time it is used under the same (M, phase).
- Joins and closure: (a) plus R20's closing pair.
- The bound: tol is unchanged; the relaxed rule spends no extra error,
  so a level must be flattened finely enough that (b) holds after its
  own arithmetic. Whether the bound should carry a margin for 32-bit
  arithmetic (a 32-bit float near 2^15 px has a spacing of 1/256 px
  [I, IEEE 754 single]) is Q4.
- R17 stays a CPU check before encoding; for a retained path, on the
  control-point box under M (Q5).
- R20 and everything after it: unchanged.

### The test of a renderer's own flattener

A test hook returns the unrounded points and the rounded segments of a
prepared fill. The check: (b) by an exact distance computation in f64
on every curve of the corpus and the multi-app scenes at several
transforms; (a) by equality of shared end points; (c) by preparing
twice and from a retained level twice; then the rounded segments go to
`cpu` as `PreparedFill`s (the existing entry) and the frames are
compared with the renderer's own byte for byte, which carries R47
items 2 to 11 over unchanged.

## Topic 2: paths retained and transformed on the GPU

**Conclusion: (A), CPU flattening at levels with a GPU transform
stage, built behind a measurement; (B), curves flattened on the GPU,
stays available behind the same `FlatId`.**

Options:

- **(A) CPU flatten at levels, retain, transform on the GPU.** The
  layer flattens a path once per level in path units; the GPU maps each
  stored segment under (M, phase) and rounds it: one output per input,
  so no count and no scan; one dispatch per batch whatever the fill
  count (D-28's rule).
- **(B) Curves on the GPU, flattened at each transform change** (Vello
  flattens every frame [state of the art §1.1]; Spinel flattened on the
  GPU when it built a raster [spinel-like-renderer §1]). No level, no
  range limit; a count, a scan and an evaluation per batch; a second
  flattener, in MSL, held to the bound.
- **(C) CPU counts, GPU evaluates** (Rive, [rive-renderer §2.2, §6
  item 2]). Per-curve CPU work at every transform change.
- **(D) Today**: CPU `prepare` at every transform change, segments
  uploaded. Bit for bit; needs no rule change.

What each costs and saves, on a transform change of every fill of Line
(the zoom-animation frame), all [I] unless marked:

| | CPU per frame | GPU added per frame | Memory kept |
|---|---|---|---|
| (D) today | prepare 2.39 ms [M, s4-perf] (0.56 to 0.59 ms with D-48 and design/011's restructure [M, fp1 experiments, scratch variant]) plus queue walks 0.61 ms [M, fp1] | none | none |
| (A) | box, piece bound and phase per fill: O(fills) | one transform dispatch over about 74,000 segments; items found on the GPU (design/008's alternative: three more dispatches) | about 8 B per stored point, about 0.6 MB per level of Line (73,709 points), up to twice that when used at a quarter of its level |
| (B) | as (A) | count, scan, evaluate per batch | curves: Line has 34,831 commands [M, fp1 totals] |
| (C) | Wang counts per curve: the counts were two thirds of prepare before D-48 [M, fp1] | evaluate | curves |

So on such a frame (A) removes about 0.6 to 1.2 ms of CPU after
design/011 (3.0 ms today), and the frame would approach the "paths
retained" frame less its queue walks, about 2.2 ms on Line against 5.62
ms today [I, s4-perf figures less fp1's walks], plus the GPU transform
and item cost, which nothing has measured. It also serves a phase
change: s2's fractional scroll made 1,182 new fills over 29 steps [M,
s2-meas §2], each re-prepared today. Rotation costs nothing, since the
2-norm does not change under it.

**Levels.** R19's count is ⌈√(c·m)⌉ with m linear in the transform's
scale, so a path flattened for 4 times the scale in use carries at most
about twice the segments, and levels a factor of 4 apart cover every
scale at that cost [I, R19's formula; OQ-31]. Which levels exist,
when a finer one is flattened ahead of a zoom, and when a coarse one is
dropped is the layer's. A level coarser than ‖M‖ is never used: it would
break (b). The renderer checks ‖M‖ ≤ s on the CPU and refuses.

**What the CPU no longer sees, and where it comes from.**

- The fill's box (rows and columns, for the pool's row words and place's
  candidates): the path's control-point box under M plus the phase,
  rounded outward; the curve lies in its control hull [I]. It
  overestimates, so candidates and key buffers grow by an amount to be
  counted.
- The piece bound: from per-level figures, the segment count n and the
  sum of |Δx| + |Δy| in path units, times ‖M‖, plus 2n [I].
- `open`: false for every fill made from a path, since R20 closes every
  subpath and a closed fill's rows sum to 0 [I, R20; COUNTERS "Per
  raster"].
- The item table: found on the GPU, the form design/008 Q3 named for
  this case.

**Pick: (A)**, for three reasons: there stays one flattener the project
trusts, the CPU one, testable against R19 at its own level; the GPU
stage is the simplest possible (one in, one out); and a polyline kept in
path units is the shape Forma retains too (OQ-23: Forma keeps flattened
lines and re-transforms them every frame), so the intermediate has a
counterpart on Fuchsia's renderer [I]. (B) is the next thing to try if
level memory or the policy proves costly; the handle hides which was
used.

Needs from the others: topic 1's rule (mandatory); the timeline, so the
layer knows when an uploaded level is usable and when a released one's
memory is free; the layer's policy. Nothing from the key index.

## Topic 3: the persistent key index

**Conclusion: do not build it now; measure place's and sort's per-key
cost first. Record what it would require, because two of those
requirements constrain other work now.**

What the data says:

- The saving is mainly place's (study, technique 6 and Q7). Against a
  two-pass look-back sort a merge saves little sort time; against the
  chosen path it saves dispatches, which design/010's sp2 and sp3 also
  save without an index.
- Place's time is mostly fixed. Glyph T8: 117 µs at 74 keys, 134 µs at
  17,596, 291 µs at 53,691 [M, s4-timing item 1]; that suggests about
  100 to 200 µs fixed and a few ns per key, about 0.1 to 0.2 ms at
  50,000 keys [I, from three rows of different frames]. The sort's
  proportional part was about 200 µs at 69,529 keys on 6 passes [I,
  study "Spinext's sort, restated"], about a third of that at sp1's 2
  passes [I].
- So on a whole-surface retained frame (about 1 ms) an index could
  remove at most a few tenths of a ms, and on typing steps, where
  `metal` is slowest against `simd` (533 to 1,102 against 46 to 250 µs
  wall [M, s4-timing "Which renderer is fastest"]), close to nothing:
  that cost is fixed, and an index adds fixed dispatches (stale removal,
  partition, merge: 4 to 6 [study Q7]).
- What an index skips is mostly span keys of large resting fills:
  0.68 to 1.00 of damaged keys belong to instances at rest, but in
  typing, scroll and drag those keys hold only 0.26 to 0.34 of the
  entries [M, s2-meas summary]. Every moved instance's keys change, so
  on a drag the delta approaches the run (study Q7 "Conditions").

What must be stable across frames for an index to work:

- **Key packing.** `FrameKey` packs tiles relative to the pass's damage
  box, widths chosen per pass (design/007). An index needs surface tile
  coordinates and widths fixed for its lifetime, rebuilt on overflow.
- **Instance order.** `k` is the position in the frame, so inserting
  one instance renumbers every later key. An index needs an ordinal
  that survives insertion: local to a placement group (a subtree that
  only translates, a contiguous z-interval by R15), groups concatenated
  in z-order and never merged across (spinel-like-renderer §3 (e)).
- **Item order.** design/010's sp1 sorts tile fields only, relying on
  place writing each tile's keys in (k, slot) order. A merge of two
  runs must compare the full (tile, k, slot); sp1 applies to the delta.
- **Record indices.** A key names its record by position; compaction
  moves positions, so records need a pool addressed independently.
- **Stale removal.** A per-instance generation, bumped when its raster,
  offset, clip, group or ordinal changes; a flag-scan-compact pass drops
  older keys (study Q7: 2 to 4 dispatches).

Pick: **defer, behind the gate below.** The two constraints that bind
now: design/010's later steps should not assume the per-pass packing is
permanent, and the instance identity the retention layer gives the
renderer should leave room for a stable ordinal.

## Topic 4: the timeline of stage outputs, and the layer above

**Conclusion: one timeline per renderer on its one queue; every
retained buffer carries ready-at and busy-until; CPU writes and memory
reuse wait on busy-until, CPU reads on ready-at, and the GPU side needs
nothing beyond commit order.**

What orders reads and writes across frames in flight:

- **GPU after GPU:** one serial queue (`Kernels::new`), so commit order
  is execution order, with hazard tracking on private buffers; nothing
  more is needed between frames (OQ-32's notes).
- **CPU writes into shared buffers** (frame slots, staging, the pool on
  growth or compaction): when completed ≥ busy-until. Replaces
  `FrameSlot::pending`, `flush_cbs` and `release()`'s waits; a second
  staging set (D-37 item 1) lets a frame queue fills while the last
  flush runs.
- **CPU reads** (`raster_value`, `InPlace::pixels`): when completed ≥
  ready-at. Replaces the `Writers` list.
- **Reuse after release:** when completed ≥ the handle's busy-until.
- **The layer's fallback:** `ready_at(handle) > completed()` says,
  without waiting, that a new level or raster is not there yet, so the
  layer keeps the old one (a finer level, the previous raster) a frame
  longer.

Options and pick:

- **Per renderer** (pick): one queue, one counter, pure bookkeeping
  testable without a GPU.
- **Per queue**: only once a second queue exists (a lower-priority
  queue for new paths, OQ-32).
- **A kernel object now** (Metal's shared event; Fuchsia's fences and
  Vulkan's timeline semaphores, OQ-32): only across queues, devices or
  processes.

A failed command buffer marks its value failed, and intermediates with
that ready-at or later are reported lost for the layer to recreate.
Until that piece's build design, internal errors still panic, as the
`Renderer` trait says.

**The layer above** is Spinext's adapter below Shapeland's renderer
abstraction (Q3), so Spinext's stages never enter an interface Forma
must meet. Its policy is pure logic over handles, sizes and timeline
values. Its first version holds rasters only: the cache design/006
left to the caller, keyed by (path, rule, 2×2 part, phase).

## Threads for flattening

**Decision: the renderer owns no threads (D-40) and gets no flattening
threads now. The flattener becomes a pure core function the retention
layer calls; if a frame kind later shows CPU flattening as its long
pole, the layer runs it on threads the embedder lends, with the
per-frame deadline passed through (D-40), in contiguous ranges of
fills whose outputs are concatenated in order (fp1's method).**

Reasons:

- Retention leaves flattening only in full redraws, typing steps and
  new levels. A Line typing step flattens in 61 µs today, 14 µs with
  the faster variant [M, fp1 experiments].
- D-48 and design/011 should bring Line's prepare from 2.39 to about
  0.59 ms on one thread [M, fp1 "hardware sqrt + buffers", scratch],
  so the full redraw's wall falls to about 3.8 ms against the
  reference's 4.56 ms, about 0.84 times [I, s4-perf "Where a full
  redraw's time goes" with fp1's variant]: design/007's missed goal is
  met without threads.
- Threads give 2.16 times on Line at 1.05 times the CPU and nothing on
  Glyph [M, fp1 "Threads"]; OQ-31's direction is not to spend every
  core.

## What to measure before each piece is built

**Conclusion: every piece has a smallest experiment in the harness's
terms (design/009: blocks, back-to-back rows judged, `compare` of two
builds at 16 runs a side, D-44, D-45); none is built on inference
alone.**

| Piece | Experiment | Pays if |
|---|---|---|
| Timeline and non-blocking release | a `b2b` block that releases one raster and queues one fill every frame (the typing pattern), recording `waits` and `frame_wall`; then `compare` of today against the built piece | the judged `frame_wall` row is established faster; otherwise it is still built for correctness of the interface, and says so |
| Relaxed rule | CPU only, in a scratch program: flatten the corpus and the multi-app scenes at levels in path units, transform in f32 and f64, measure the largest distance to the exact curve and count raster differences against R19's | the bound holds with the margin Q4 picks |
| Retained paths (A) | a new frame kind, *transform change*: every fill of Line and Glyph scaled by 1.1, timed today as `b2b` rows (CPU, wall, command buffer); a stage block timing one transform dispatch over Line's segments; candidates from per-path boxes against from segments, counted | the transform change frame's wall falls by more than the GPU transform and item finding add, by the A/B; candidates grow by less than the saving |
| Key index | a sweep of place and sort alone at 20 to 70,000 keys at fixed passes, giving fixed and per-key cost; a Merge Path prototype merging D sorted keys into N at D/N from 0.01 to 0.5 (study technique 6) | the per-key part of place plus sort on scroll and drag frames exceeds what removal and merge add, by a margin the owner sets |
| Threads | `prepare:` blocks (fph) after design/011, beside the full redraw's `b2b` rows | flattening is still the largest CPU part of a frame kind that matters |

## Build order

Each is a build design of its own (D-51), approved before it is built.

1. **Timeline and non-blocking release.** One counter, ready-at and
   busy-until on every retained buffer, a second staging set; the three
   command-buffer lists replaced. Depends on nothing. Lets a caller
   release and queue every frame without waiting on the GPU (D-37 item
   1), and gives the layer its readiness queries.
2. **The intermediate interface and a first retention layer.**
   Handles, `release`, sizes and readiness for rasters; the layer's
   raster cache keyed as design/006 says. Depends on 1. Lets Spinext sit
   behind Shapeland's renderer abstraction with its reuse policy outside
   the renderer (part of OQ-24).
3. **The relaxed rule.** The SPEC amendment as the owner words it, the
   test hook for a renderer's own segments, the conformance check.
   Depends on the owner's decision only. Lets any renderer flatten its
   own way while byte equality from segments on is still tested.
4. **Retained flattened paths and the transform stage.** `flatten` in
   the core crate, `upload_flat`, `rasterize_flat`, per-path bounds, items
   found on the GPU, levels in the layer. Depends on 1 to 3 and its
   experiment. Lets scale, rotation and fractional moves change no CPU
   geometry.
5. **The persistent key index**, only if its gate passes. Depends on 1,
   2 and a decided instance identity.

design/011 (the restructure of `prepare`) is independent of all five.

## Portability notes

- **Core-portable:** the identity model, the timeline's bookkeeping
  (pure logic, like design/001's buffer age), the retention layer's
  policy, and `flatten` in `spinext-core` (`no_std`). None depends on
  Metal. Fuchsia's counterpart of the timeline is its fences (OQ-32).
- **Prototype-only:** Spinext's stages and pools behind the handles,
  and the relaxed rule, a change to Spinext's own SPEC.
- **Forma** stays a drop-in behind Shapeland's renderer abstraction,
  unmodified: the retention layer is Spinext's adapter below that
  abstraction, so Forma never sees handles or timeline values. The
  retained flattened path is also Forma's own retained form (OQ-23).

## Alternatives considered

Each topic's losing options are given there with the reason: I1, I3
and I4; (B), (C) and (D); the index now; a per-queue counter or a
shared event now; threads now. One more: **re-placing a retained raster
at a fractional offset** is not exact, since pieces re-sliced at a shift
differ from fresh slicing (spinel-like-renderer §2), so phase changes go
through the transform stage instead.

## Questions for the owner

**Q1. Who names intermediates.** (a) The renderer issues handles, as
`RasterId` today (pick: one id space, never reused, no map). (b) The
layer chooses ids and the renderer maps them (worth it if the protocol
above uses client-chosen ids). How Flatland names its resources is not
recorded in this repository; which does Shapeland's protocol want?

**Q2. Who owns intermediate memory.** (a) Renderer pools, the layer
deciding lifetime from reported sizes (pick: layout and compaction stay
behind the boundary). (b) Buffers the layer allocates (D-32 read
literally). (c) (a) plus a budget the layer sets and the renderer
enforces by refusing to grow, never by evicting.

**Q3. Where the retention layer sits.** (a) Below Shapeland's renderer
abstraction, as Spinext's adapter (pick: Forma unaffected, abstraction
narrow). (b) Above it, generic over backends that report capabilities;
this would put Spinext's stages into the interface Forma must meet.

**Q4. The relaxed rule.** (a) Adopt the wording above with tol
unchanged (pick: no extra error is spent; a renderer flattens finely
enough). (b) Adopt it with a margin, for example tol' = 1/16 + 1/64 px
for 32-bit arithmetic. (c) Keep R19 bit for bit everywhere, which rules
out (A), (B) and (C) of topic 2. (d) Relax only for retained paths under
a GPU transform. Which bound do you want stated, and measured how?

**Q5. Where R17 and R21 are checked under the relaxed rule.** (a) R17 on
the path's control-point box under M, R21 on the count before zero-length
segments are dropped, both on the CPU before encoding (pick: O(1) per
fill per transform; refuses a few fills R17 per point accepts near the
2^15 px limit). (b) Keep R17 per control point, costing O(points) on
every transform change.

**Q6. Retained paths.** (a) CPU flatten at levels, GPU transform
(pick). (b) Curves flattened on the GPU at each transform change. (c)
CPU counts, GPU evaluates. (d) Today's CPU prepare per change.

**Q7. What a level bounds.** (a) The operator 2-norm of the 2×2 part
(pick: rotation-invariant, so rotation never forces a new level). (b)
The largest absolute entry: cheaper to state, but rotation by 45° can
exceed a level the unrotated transform met. And should the renderer
publish a recommended spacing (factor 4, at most about twice the
segments) or leave it wholly to the layer (pick: wholly to the layer)?

**Q8. Fractional translation.** R10 makes the caller fold a fractional
translation into the path. (a) `rasterize_flat` takes the phase and the
transform stage applies it before rounding (pick: a fractional scroll
then costs no CPU geometry). (b) Keep R10 as it is and fold on the CPU,
which needs per-point work on every phase change.

**Q9. The key index.** (a) Defer behind the sweep and merge experiment
(pick). (b) Design it now, from the requirements above. (c) Drop it in
favour of fewer dispatches in place and sort (design/010's direction
applied to place).

**Q10. What the protocol tells the retention layer.** (a) Nothing
beyond the scene; the layer infers motion from changes (pick for now).
(b) Hints from capability profiles (OQ-15): a subtree that only
translates, a transform that animates in scale, so levels are made
ahead. (c) Explicit cache controls for clients. Which does Flatland's
experience argue for? How Flatland treats transform changes of content
is not recorded here.

**Q11. The timeline's scope and failure.** (a) One counter per
renderer; a failed command buffer marks its value failed and loses the
intermediates written at or after it (pick). (b) One per queue from the
start. (c) Metal's shared event from the start. Should the toy kernel
offer a cross-session form (OQ-32), and is it wanted before there is a
second queue?

**Q12. Threads.** (a) None now; lent threads through the layer later,
with D-40's deadline (pick). (b) One or two extra threads for
flattening now (OQ-31 (b)). (c) A work-stealing pool the layer provides
now (OQ-31, Josh 2026-12-17).

**Q13. `simd`'s own pool**, which D-40 postdates. (a) Leave it, `simd`
being a test and baseline renderer (pick). (b) Move it to lent threads
with D-26's parallel `rasterize_all`.

## What approval covers

Approval records decisions only:

- the identity and ownership model (I2) and the interface principles of
  the retention layer as stated;
- the pick on each topic as the direction for its build design, and the
  build order;
- that threads are not added (D-40 stands).

It does not amend `SPEC.md`: the relaxed rule is a proposal, adopted
only by a separate, explicit decision of the owner (Q4, Q5, Q8), which
the build design of piece 3 then applies. It authorizes no
implementation, no change to code, tests, `COUNTERS.md` or other
documents: each piece in the build order needs its own approved build
design (D-1, D-51), and pieces 4 and 5 also need their experiments.

## Not known

- What the GPU transform stage, items found on the GPU, and the
  conservative per-path bounds cost in a frame; nothing measured.
- Place's and sort's split between fixed and per-key cost; the figures
  above come from three rows of different frames.
- A merge's time on an Apple GPU at Spinext's sizes.
- The largest deviation of a 32-bit transform of a level from the exact
  curve; fp1 measured only rounded-vertex differences (at most one
  subpixel).
- Whether Metal runs command buffers committed after one that failed.
- How Flatland names resources, signals their release, and treats
  transform changes of content: not recorded in this repository; for
  the owner (Q1, Q10).
- Where code and documents disagree about what is retained, the code
  read here wins: design/006 ("The pipeline") says `rasterize()` waits
  and reads back the raster's header; at `Stages::All` the code queues
  the fill and waits for nothing. `SimdRenderer` owns a thread pool
  while D-40 says Spinext owns none (Q13). `release()` waits for every
  committed flush, which D-37 item 1 has decided against but not yet
  built.
