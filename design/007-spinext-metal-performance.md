# 007: Spinext's Metal renderer, restructured for speed
Status: Approved (2026-12-16); amended 2026-12-17 (D-37 item 7)
Answers: none. Amends [design/006](006-spinext-metal.md) under D-28;
takes up part of OQ-24 (a result that stays on the GPU) and OQ-30
(skipping keys beneath opaque content).

## Summary

design/006 built a Metal renderer that produces `cpu`'s bytes, and
left speed to a later milestone. Its structure cannot be fast: the
number of GPU passes, buffers and waits grows with the number of
fills, a frame allocates and uploads tables that did not change, every
call waits for the GPU and copies the whole surface back, and the sort
runs passes over key bits that never vary.
[The audit](../research/spinext-metal-cost-audit.md) measured it:
rasterizing 385 glyph fills takes 147 ms of which under 1 ms depends
on the pieces, and about 1 ms of every render is fixed.

D-28 sets the bar: at least competitive with Vello's GPU renderer on a
full redraw, faster when retained resources are reused. This doc
restructures the renderer to that bar and keeps everything design/006
established about correctness: the stages, the staged CPU model, byte
equality with `cpu`, the tests. The changes:

1. **A frame is one command buffer for its passes and the rasterize
   chains not committed early, and at most four early ones,** one per
   closed chain or tail (design/019). They hold a fixed number of
   compute passes per rasterize chain, with one chain per 2^21 pieces
   of the frame's bound on pieces (D-84): the rasterizing of every fill
   that is new this frame, then place, sort, segment and composite. How
   many early ones there can be follows the bound on pieces only. A
   fill whose own bound exceeds 2^21 pieces is rasterized in chunks, in
   command buffers of its own.
2. **Rasterize is deferred and batched.** `rasterize()` validates,
   queues the fill's segments and returns its id. The next frame
   rasterizes the queue in chains of at most 2^21 pieces of bound,
   each with one emit, one sort and one reduce, the fill's index in
   the top bits of the piece key, and writes the rasters straight into
   the raster pool on the GPU.
3. **Nothing is allocated or re-uploaded per frame** except the frame's
   own tables, written into buffers that persist.
4. **Keys are packed into the bits a frame uses,** so the sort runs
   only the passes those bits need (4 instead of 6 on the reference
   scene, 2 or 3 instead of 5 for pieces).
5. **The key capacity is sized before the pass** from a count the CPU
   already has, so no frame is rendered twice to find its size.
6. **Keys beneath opaque content are skipped** (R41's exact shortcut),
   45 to 72% of keys on the reference scenes.
7. **The result can stay on the GPU:** a render that neither waits
   nor copies pixels back, beside the existing one that fills a CPU
   `Target` for tests.

A timing step comes first and last: the reference renderer and `metal`
in one program, same scenes, same cadence, so every step is judged by
numbers. The choices made at approval are at the end (Q1 to Q7).

## Context

- [design/006](006-spinext-metal.md): the renderer as built, steps
  s4-1 to s4-11 done and checked (`spinext/PROGRESS.md`).
- [The cost audit](../research/spinext-metal-cost-audit.md): counts of
  passes, dispatches, buffers and waits per fill and per frame, the
  fixed costs measured on the M1 Max, and a cost model.
- [The state of the art](../research/gpu-2d-state-of-the-art.md): how
  the best GPU renderers structure a frame, and the reference
  measurement of `vello_hybrid` (upstream's `vello_gpu`) on Spinext's
  multi-app scenes on this machine.
- D-28 (`plan/decisions.md`): the bar, and that what the number of
  dispatches, buffers and waits scales with is design, decided before
  a stage is built.

## Terms

- **Fill, raster, instance, key, record, tile, damage (D_T):** as in
  design/006 and `spinext/SPEC.md`.
- **Compute pass:** one Metal compute encoder; **dispatch:** one
  kernel launch inside it. Measured here: 3.4 µs of GPU time per
  pass, 1.5 µs per dispatch, 3 µs more for an indirect one.
- **Waited command buffer:** commit, then block until the GPU has
  finished. About 200 µs when the GPU is warm, about 740 µs after it
  has idled 20 ms.
- **Batch:** the fills queued since the last frame, rasterized
  together.
- **Full redraw:** a frame in which every fill is new: all are
  rasterized and the whole surface is rendered.
- **Retained frame:** a frame whose rasters all exist already.
- **Reference:** `vello_hybrid` (upstream's `vello_gpu`) at the
  revision the workspace pins, rendering the same scene to a texture,
  timed to GPU completion. It generates strips on the CPU and
  composites them on the GPU. The compute-shader Vello of the same
  revision is measured beside it.

## Goals / Non-goals

Goals:

1. **Full redraw** of each multi-app scene (Glyph, Line, Paragraph;
   plain and rounded windows; 1280 × 800) in at most the reference's
   time for the same frame: 3 ms on the Glyph scene. A first version
   within 2 to 3 times is accepted as a start; outside that, the run
   stops for Josh.
2. **Retained frames** faster than the reference's frame for the same
   content: with whole-surface damage, and with a 640 × 400 damage,
   where the target is 1 ms.
3. **Structure:** per frame, one command buffer for the passes and the
   chains not committed early, and at most four early ones, one per
   closed chain or tail (design/019; and more only for a fill over the
   sort's capacity), no buffer allocation in the steady state, and a
   fixed number of compute passes and dispatches per batch. The number
   of batches is the frame's bound on pieces divided by the sort's
   capacity (2^21 keys). Nothing else may make the dispatch count
   depend on the number of fills, paths, segments, instances, groups or
   keys (D-84). CPU work per frame is one pass
   over the frame's tables.
4. **Correctness unchanged:** every existing check passes; each
   changed stage equals the changed model byte for byte; pixels equal
   `cpu`'s.

Reference numbers and targets for the Glyph scene (M1 Max, quiet
machine, medians of 62; wall time of a waited frame, back to back and
then at one frame per 16.7 ms; every block warmed up or led in first
and run in both orders; data in
`spinext/reports/data/p4-reference/`, `metal` as of step p4):

| Frame | `vello_hybrid` | compute Vello | `metal` at p4 | Target, back to back |
|---|---|---|---|---|
| full redraw | 4.4 / 6.4 ms | 6.0 / 8.8 ms | 4.9 / 12.4 ms | 3 ms |
| retained, whole surface | 4.4 / 6.4 ms: it retains nothing | 6.0 / 8.8 ms | 1.4 / 4.2 ms in place; 1.6 / 4.9 ms with the copy back | below 3 ms |
| retained, 640 × 400 damage | 2.9 / 4.8 ms when its caller culls the scene to the region, 4.4 / 6.4 ms otherwise | not measured | 1.0 / 3.2 ms in place; 1.1 / 3.4 ms with the copy back | 1 ms |

`vello_hybrid`'s cost is CPU: 3.1 of its 4.4 ms, most of it
single-threaded strip generation, repeated every frame. Its GPU part
is about 0.35 ms per frame when frames are batched. That is what a
retained frame of `metal` competes with on the GPU side, so `metal`'s
own fixed cost per frame must stay well under it. The compute Vello
spends 0.96 ms of CPU and 1.9 ms of GPU per frame; the rest of its
waited wall time is in neither and is not explained, so its figure to
beat is taken as the sum, 2.9 ms. At one frame per 16.7 ms every
renderer is slower (the GPU and CPU clocks drop between frames), the
figures depend more on what ran before them, and the goals apply at
each cadence against the reference at that cadence.

Non-goals:

- Changing the blend arithmetic or the level type (OQ-28), the colour
  space (OQ-29), or painter's order itself (the rest of OQ-30).
- A persistent key index, render-time translation, flattening on the
  GPU: design/003's non-goals stand. The data in "Alternatives" says
  when each would be worth taking up.
- Handing the result to wgpu or a swapchain (the rest of OQ-24). The
  in-place render leaves pixels in a Metal buffer the renderer owns.
- Tuning the sorter's kernels. Its fixed cost per pass (about 32 µs)
  is reported, and what would lower it is listed, not built.

## Design

### Rules every stage obeys

**Conclusion: counts of GPU and CPU operations may depend on the
frame's shape only through data and through the frame's bound on
pieces, which sets the number of rasterize chains (D-84).**

1. One command buffer per frame for the passes and the chains not
   committed early, and at most four early ones, one per closed chain
   or tail; how many there can be follows the bound on pieces only
   (D-84, design/019). No wait inside a frame.
2. Dispatches per batch are a fixed number. The number of batches is
   the frame's bound on pieces divided by the sort's capacity (2^21
   keys). Nothing else may make the dispatch count depend on the
   number of fills, paths or segments; a loose bound is a cost to be
   measured and stated, not a violation (D-84). A stage that needs to
   treat fills, instances or tiles separately does so with one thread
   per item and an index in the data.
3. No buffer is created in the steady state. Every buffer persists
   and grows by doubling; a frame that grows one says so in the pass
   log.
4. The CPU writes per frame only what describes the frame (instances,
   groups, place items, the damage mask, parameters), into persistent
   shared buffers. Rasters, once made, are never uploaded again.
5. Sizes the GPU decides (piece counts, entry counts, key counts) are
   bounded on the CPU beforehand from counts it already has, so no
   pass is repeated to learn a size.
6. Each stage's section below states its expected cost, and the
   timing step compares it with the measurement.

### The frame

| Order | Stage | Compute passes | Runs when |
|---|---|---|---|
| 1 | rasterize the batch: the chains not committed early; at most four early command buffers, one per closed chain or tail, go before the frame's (design/019) | 1 (count, scan, emit) + sort + 1 (reduce) | fills are queued |
| 2 | place | 1 | always |
| 3 | sort keys | 1 | always |
| 4 | segment, with the opaque skip | 1 | always |
| 5 | composite | 1 | always |

Dispatches that depend on one another go in one serial compute pass
(the sorter already does this); the audit's 3.4 µs per pass against
1.5 µs per dispatch makes this a small saving, taken because it is
free. `render()` (the trait method) commits, waits once and copies the
damaged tiles into the caller's `Target`. `render_in_place()` commits
and returns a token; the pixels are in the renderer's target buffer
when the token completes.

### Rasterize: deferred, batched, written into the pool

**Conclusion: the fills queued for a frame are rasterized in chains
of about 20 dispatches plus one sort, one chain per 2^21 pieces of
bound, with the fill's index leading the piece key; the rasters land
in the pool at positions the GPU computes; neither the flush nor the
frame reads anything back.**

*Deferred.* `rasterize(fill)` and `rasterize_all(fills)` validate as
now (errors are decided on the CPU, before anything is encoded),
append the fill's segments and one word per segment naming the fill
to persistent staging buffers, record a CPU bound for the fill
(pieces: as design/006; rows: its y-range) and return the id. The
fill's raster exists on the GPU after the next frame's command buffer
completes, or after the early flush that carries it (design/019).
`raster_value()` of a queued fill first flushes the
queue in a command buffer of its own; only tests do that. `release()`
of a queued fill drops it from the queue (design/014, D-71).

*Waits outside a frame* (design/014). `release()` never waits and
never commits: a queued fill is dropped from the queue; a held
raster whose size is learned is folded at once, and one not yet
learned is folded once the flush that wrote it has completed. A
release polls the timeline only when a release is pending or the
raster is held and not learned (D-71, D-81). `raster_value()` waits
until the later of the raster's ready-at and the pool's layout value,
not for later flushes (D-72). A render with queued fills writes them
into one of two staging sets and waits only when both are busy. A
compacting flush makes one counted wait for the held rasters not yet
learned and the pending releases (design/014 Q2 (a), D-72).

*The piece key* is packed per batch, left-aligned, so that the sort's
passes cover only bits that vary:

| Field | Width | Meaning |
|---|---|---|
| fill | bits(batch's fill count) | index in the batch |
| row | bits(tallest fill's rows) | `py` minus the fill's first row |
| column | bits(widest fill's columns) | `px` minus the fill's first column |
| cover, area | 7 + 12, at the bottom | as design/006 |

The fill's first row and column come from a per-fill table the CPU
writes from the segments' bounds. The widths are frame parameters;
the kernels shift by them. The sort's `lo` is 64 minus the three
widths, so its passes are ⌈(fill + row + column bits) / 8⌉: 3 for the
Glyph scene's 385 fills (9 + 6 + 6 bits), against 5 per fill today.

*One chain for the batch.* Count and emit run one thread per segment
of the batch; the scan gives every segment its position; the sort
orders all pieces by (fill, row, column); reduce sums each run of
equal (fill, row, column) into an entry, drops zero entries, and
writes per fill the row table and header. Because the fill leads the
key, each fill's entries are one contiguous range, in the order the
model produces for that fill alone.

*Into the pool.* The pool's entry and row buffers live on the GPU and
are appended to in place: reduce writes the batch's entries at the
pool's end, read from a small state buffer the kernels update, and
writes each raster's header (bases, sizes, bounds, `open`) at the
slot the CPU assigned its id. The CPU keeps an upper bound of the
pool's end (exact after each read-back, above) and grows the pool by
doubling, with a GPU copy, before encoding a batch whose bound might
not fit. Released rasters leave holes; the pool is compacted by one
copy kernel when the holes exceed the live size (Q4).

*Bounds and chunks.* A batch is cut where the sum of piece bounds
would exceed the piece buffers' capacity (2^21), each cut being
another chain in the same command buffer. A single fill over that
capacity keeps design/006's chunked path, in a command buffer of its
own.

*Expected cost,* Glyph scene (385 fills, 41,609 pieces): about 20
dispatches (0.05 ms), one 3-pass sort at 2^15 keys (about 0.15 ms),
work proportional to pieces (under 1 ms by the audit's model, most
likely 0.1 to 0.3 ms): **0.3 to 0.6 ms of GPU time, no CPU wait**,
against 147 ms. CPU: one copy of 187 KB of segments.

### Render: what changes in each stage

**Frame tables.** Instances, groups, place items, the damage mask,
the damaged-tile list and parameters are written each frame into
persistent shared buffers (rule 4). The tile ranges are cleared by
the segment kernel, not uploaded as zeros. Expected CPU cost: about
0.1 ms for 2,223 instances, as measured today without the
allocations.

**Capacity without a measuring pass.** Place runs one thread per
candidate, an (item, tile) pair, and the CPU computes the number of
candidates when it builds the place items. A key is written for at
most each candidate, so the key and record buffers are grown to the
candidate count before the pass is encoded and a pass cannot
overflow. design/006's doubling after an overflowed pass goes away.
Bands remain for a frame whose candidates exceed the maximum
capacity (2^21), chosen from per-tile-row candidate counts the CPU
sums, and are all encoded in the one command buffer.

**Keys packed into the bits a frame uses.** A key's sorted part is
(tile row, tile column, instance index, slot). Each field gets the
bits the frame needs: rows and columns of the damage box in tiles,
the instance count, one bit of slot when the frame has a clip group.
The fields are packed left-aligned above the 21-bit record index, and
the sort's `lo` follows. On the Glyph scene at T16 that is 26 bits,
4 passes, against 43 bits and 6 passes; at a 640 × 400 damage 24
bits, 3 passes. (Amended by design/010, step sp1: the frame's sort
covers the tile row and column bits only, 2 passes in both cases.) The audit puts a pass at 44 to 131 µs at these
counts. Place, segment and composite take the shifts as parameters.

**The opaque skip (R41).** Place marks a key's record *solid* when
its raster covers the whole tile (every row's carry is full cover
under the fill rule and no entry lies in the tile), its colour and
opacity are opaque, it has no clip rectangle cutting the tile, and it
composites onto the root level: every group of its chain has opacity
255 and either no clip or a clip raster that covers the tile in the
same sense. Such a group has f_g = 255 throughout the tile and is
passed through (R48, R40). Segment, which already runs one thread per
tile, moves the tile's range start up to its last solid key, or back
from there to the clip key of the outermost clipped group on that
key's chain, since composite needs that group's clip key; the mark
carries that group's first instance, at which its clip key sorts.
Composite is unchanged and starts from the moved start. R41 allows
exactly this, so the bytes are `cpu`'s. The model counts what is
skipped; the audit's trial found 45 to 72% of keys beneath such a key
on the multi-app scenes.

**Composite** keeps design/006's kernel. Its time is work, 1.34 ms
for the whole surface in the audit's run before the skip; it is
profiled in the last step and is the first candidate for a later
design if the targets are missed (Q7).

**The result.** `render()` copies only the damaged tiles out of the
shared target buffer; today's copy of the whole surface first
(0.16 ms) goes. `render_in_place()` does not wait and copies nothing.

*Expected cost,* Glyph scene, whole surface, T16, back to back: place
0.4 ms, sort about 0.3 to 0.5 ms (4 passes), segment 0.05 ms,
composite 0.5 to 0.9 ms after the skip: **1.3 to 1.9 ms of GPU time,
about 0.15 ms of CPU**, against 2.0 ms of wall time today of which
0.8 ms is CPU. At a 640 × 400 damage: **0.4 to 0.6 ms of GPU time.**
A full redraw is the rasterize batch plus the whole-surface render in
one command buffer: **1.6 to 2.5 ms.**

### Measuring: cadence and the reference

The same render takes 2.0 ms back to back and 7.3 ms after the GPU
has idled 20 ms, and a waited command buffer costs 200 µs warm and
740 µs cold. A renderer in a frame loop idles between frames, so both
numbers matter. The timing program measures `metal` and the reference
in the same run, on the same frames, each at two cadences: back to
back, and one frame every 16.7 ms. Both are timed from the start of
the call to GPU completion, with no copy back to the CPU for either.

### The model and the layouts

`ModelRenderer` stays design/006's: the whole-renderer reference in
that design's form (unpacked keys, no opaque skip, bands chosen from
per-row key counts), compared with `cpu` by its own tests. The changed
stages are modelled beside it as stage functions (`model::batch`,
`model::packed`, `model::solid`): the batch's piece keys and their
order, the pool written in place, the packed keys, capacity and bands
from candidates, the solid mark and the moved range starts.
`spinext-core::layout` gains the packed forms as parameterized layouts
(field widths as data) and the batch tables. Each changed Metal stage
is compared with those functions byte for byte, as in design/006;
`metal`'s per-frame pipeline is checked stage by stage, not against
`ModelRenderer` as a whole. The stage functions are compared with
design/006's stages on the same frames and with `cpu` on pixels and
raster values; the keys the skip leaves out are counted by the model
and on the GPU (`keys_skipped`).

### Crates touched

- `spinext-core`: `layout` (packed keys, batch tables). The
  `Renderer` trait is unchanged.
- `spinext-metal`: `model` (the stage functions beside
  `ModelRenderer`), the rasterize, place and segment kernels,
  `renderer.rs`, `raster.rs`, `batch.rs` (the pool on the GPU), the
  timing examples (`reference_timing.rs`, `stage_timing.rs`,
  `paced_cpu.rs`).
- `spinext-sort`: none planned. If `lo` alone cannot express a sort
  (Q3), one interface addition.
- The root workspace's `vello_hybrid` is used by the timing example
  only.

## Steps

Each step is built by a builder and checked as design/003 and
design/006 say; tests of changed behaviour come first from a test
agent.

| Step | What | Passes when |
|---|---|---|
| p1 | timing program: `metal`, `vello_hybrid` and compute Vello, two cadences, to GPU completion | data committed; the goals table's reference numbers confirmed or corrected |
| p2 | persistent frame buffers; damaged-tile copy-back; `render_in_place` | all checks; no allocation in a steady frame (counted by a test) |
| p3 | model and layouts: batch piece keys, pool in place | model equals `cpu`; stage tests for the new forms |
| p4 | batched, deferred rasterize on the GPU into the pool | stage equality; raster values equal `cpu`'s; one chain per batch (counted) |
| p5 | capacity from candidates; packed keys; sort passes from bits | stage equality; pixels; pass counts as predicted |
| p6 | the opaque skip | pixels equal `cpu`'s; skipped keys equal the model's count |
| p7 | one command buffer per frame (batch and render together) | pixels; one command buffer and one wait per frame (counted) |
| p8 | timing against the goals; profile of composite | goals 1 and 2 met, or the gap reported with its cause |
| p9 | no piece walk on the CPU when a fill is queued (the test log's largest walk computed only when a hook asks); `render()`'s copy back in contiguous spans (per pixel row, one copy per run of adjacent damaged tiles; consecutive full-width tile rows as one range) | all checks, no existing test edited; copy-back cases for every way a full-width range ends, each shown failing a mutation (p9b) |
| p10 | diagnosis of a paced full redraw's CPU time by part (`examples/paced_cpu.rs`, two test hooks); no change to the renderer's path | the parts measured at both cadences, data and report section committed |
| p11 | the timing program's full redraw with flattening (`prepare`) inside the timed region, as Terms defines it (`full-new`); full run; report restated | the program's pixel checks, one mutation of the new check shown to stop the timing; goal 1 judged on that frame |
| p12 | a queued fill's box, piece bound, `RasterBound` and item table from two walks of its segments (the box and piece bound; then `open` and the items, which need the box), with no allocation per fill | every value equal to the reference functions' on fixed and 2,000 seeded random segment lists, a mutation for each; all checks |
| p13 | final timing run, after p12 and design/008's e4; report restated | every goal of designs 007 and 008 stated met or missed per scene at both cadences |

p9 to p11 followed p8 without Josh's being asked under Q7, and D-37
item 5 accepts them. p12 and design/008's e4 (the emit without a
64-bit division per piece) are what D-31 asked for; its "one bounds
walk" is the two walks of p12, since `open` needs the box. After
p13: the S4 panel review and report that design/006 planned, covering
both designs.

## Portability notes

Nothing here is Metal-specific in structure: one submission per
frame, batches with an index in the key, sizes bounded on the CPU and
a result left on the GPU are what a Vulkan port wants too. The
renderer boundary and the Forma constraint are untouched. The
in-place render is the first half of OQ-24.

## Testing plan

- Every existing check runs unchanged against `metal`: conformance,
  goldens, generated sequences, multi-app equality, the 200 repeated
  runs, the lifetime case.
- Stage tests compare each changed stage with the changed model; the
  forced-capacity tests are rewritten by a test agent for capacity
  from candidates and bands in one command buffer.
- New, each with a mutation: a batch equals the same fills rasterized
  alone (values, and entries byte for byte per fill); batches cut at
  the capacity; a queued fill released or read before a frame; pool
  growth and compaction; packed keys at every field width boundary;
  the solid mark's every condition (a tile one pixel short of
  covered, a translucent colour, a clip cutting the tile, a key
  inside a group of opacity below 255 or whose clip cuts the tile);
  counts of command buffers, passes and buffer
  allocations per frame, read from the renderer's log and asserted.
- GPU tests follow D-21 as before.

## Alternatives considered

- **Keep rasterize per fill and only lower its constants** (reuse
  buffers, skip sort passes). The audit's model leaves about 100 µs
  per fill, 40 ms for the Glyph scene: still 30 times `simd`.
- **A persistent key index** (keys kept sorted between frames).
  After this design, place plus sort is expected at 0.3 to 0.5 ms for
  a 640 × 400 damage; an index pays only if that is still the largest
  part of a retained frame, which p8 reports.
- **Per-tile lists instead of a sort** (binning as Vello's compute
  pipeline does). It removes the sort's passes but gives up the
  deterministic order that the byte-for-byte stage checks rest on,
  and the sorter exists. Reconsidered if p8 shows the sort dominant.
- **Front-to-back compositing with early out.** Not byte-identical at
  8 bits (OQ-30); the opaque skip takes the exact part of the gain.
- **Leave waiting and copy-back in the product path.** They are 0.2
  to 0.75 ms and 0.16 ms of every frame, and the reference has
  neither.

## Choices made at approval

Josh approved the pick in each, 2026-12-16 (D-29).

1. **Q1, the reference and the cadences.** `vello_hybrid` and the
   compute Vello at the pinned revision, all renderers timed to GPU
   completion with no read-back, back to back and at 16.7 ms. Pick:
   as stated. Open to a newer `vello_gpu` if you want the download
   approved.
2. **Q2, deferred rasterize.** A raster exists on the GPU only after
   the next frame, or after a flush. Pick: yes; it is what removes
   the per-fill command buffer, and only tests read rasters back.
3. **Q3, packed keys with widths as frame parameters,** instead of
   design/006's fixed fields. Pick: yes; it is what lets the sort
   skip passes with no change to the sorter.
4. **Q4, the pool on the GPU, append in place, compact when holes
   exceed the live size.** Pick: yes. The alternative, a free list
   reusing holes, saves copies and costs a CPU allocator.
5. **Q5, capacity from the candidate count,** dropping the
   grow-and-render-again path. Pick: yes; the buffers are larger than
   the keys need (measured in p5) and no frame is rendered twice.
6. **Q6, the opaque skip in this design,** not after it. Pick: in;
   it is exact, small, and about half the composite's keys.
7. **Q7, what happens if p8 misses the goals.** Pick: stop, report
   the gap by stage, and bring a composite or key-index design; do
   not tune past this doc's scope unasked.

## Open questions introduced

None new. OQ-24 and OQ-30 are each half-answered by this doc and stay
open for the rest.

## Not known, and which step finds out

- The reference's numbers on these scenes on a quiet machine, at
  both cadences: p1.
- How far the piece and candidate bounds overestimate: p4, p5.
- The sort's time at 3 and 4 passes on these keys, and whether keys
  in place order cost more than random ones (the audit could not
  separate that from GPU clock state): p5.
- Composite's time after the skip, and what it is made of: p8.
- Whether the 25 ms of per-fill time the audit's model did not
  explain disappears with the per-fill chain: p4.
