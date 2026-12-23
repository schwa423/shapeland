# 025 — Spinext: one slot a frame when a frame issues several renders
Status: Draft
Answers: OQ-57. Bears on OQ-54 (what an effect's owner may learn from
frame timing). Basis: D-116; design/024 section 2; design/014 (the
timeline); design/019 (early chains); design/022 as amended by D-114.
Amends nothing approved: design/024's `render_to_image` keeps its
signature and gains a cheaper way to be called.

## Summary

**`metal` keeps the tables the CPU writes for a render in one of two
slots, and a third render in flight waits for the oldest. A frame
that renders k images issues k + 1 renders, so it waits for the GPU
inside itself. This design makes a slot belong to a frame: between
`begin_frame` and the frame's own render, every render writes its
tables into a set of its own inside the frame's slot and commits its
own command buffer at once. Two frames are in flight as now; the only
slot wait left is the one an ordinary stream already has, at
`begin_frame`. A render outside a begun frame is a frame of one
render and takes exactly today's path, with today's buffers. No
kernel, no `SPEC.md` rule, no trait of `spinext-core`, and no existing
test changes.**

What it is worth [C, a model, `spinext/reports/review-024.md` M1 and
N8; not a measurement]: with 3 ms of CPU a frame, 4 ms of GPU and 0.3
an image, a steady stream runs 5.5 and 6.0 ms a frame at k = 1 and 2
on two slots a render, against 4.4 and 4.7 on two slots a frame (4.1
with no image). design/022's allowance is 16 effects a display; under
D-114's (A) each blur that misses is one render and m + 2 passes, so
a frame may issue 17 renders and wait 15 times or more today [C].

What it costs: about 150 lines in `renderer.rs` and its model [I];
table memory for each render of a frame, kept between frames; two
calls for a caller that makes images by renders, none for any other.

Not solved here, and said plainly: **a second wait remains if a
caller queues fills between the renders of one frame.** Each render
flushes the fills queued before it, a flush takes one of two staging
sets, and a flush that finds both read by running flushes waits [R,
`renderer.rs`, the module's comment]. A caller that queues the whole
frame's fills before its first render flushes once (Q5).

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 The calls | state on the renderer: `begin_frame`, renders, the closing render | 2 |
| Q2 Where a render's tables go | a set of buffers a render, kept in the slot | 3 |
| Q3 Commits | each render commits its own command buffer at once | 2 |
| Q4 More renders in a frame than sets | 64° sets; beyond, a render waits for one of the frame's own and reuses its set | 3 |
| Q5 The staging-set wait | a rule for callers now; more staging sets only if a measurement asks | 2 |
| Q6 A render to an image outside a begun frame | allowed, as a frame of one render, as design/024 built it | 2 |

## Terms

- **Slot**: one of `SLOTS` = 2 sets of the buffers the CPU writes for
  a frame [R, `renderer.rs`, `FrameSlot`]. **Set**: the tables of one
  render inside a slot. **Closing render**: the frame's own, `render`
  or `render_in_place`. **Image render**: `render_to_image`
  (design/024). **Begun frame**: from `begin_frame` to its closing
  render or to `abandon_frame`.
- **Value, busy-until, reclaim**: design/014's. **Waiting caller**:
  design/019's.
- Marks: [R] read in the source named; [C] computed; [I] inferred;
  [N] not known; ° a threshold this design sets. VF:
  `research/spinext-vulkan-feasibility-findings.md`.

## Context

- design/024 section 2 names the wait and proposes this design; its
  prediction 7 measures the wait this design removes. design/022's
  step e6 (`Blur`) is not to animate before this is approved.
- Uploads and passes (`image_pass`) take no slot; only renders do.

## Goals / Non-goals

Goals: no slot wait inside a frame; nothing measurable for a frame
of one render; one rule for the per-tile path too. Non-goals: more
than two frames in flight; the staging sets (design/014); overlap of
a frame's renders on the GPU (they share the GPU-written buffers and
run in order); anything in `cpu`, `simd` or the trait.

## Design

### 1. What a slot is today

**Conclusion: a slot is already a list of table sets, one a band of a
render. What is counted a render, and waited for, is the slot.**

| A slot holds | Written | By |
|---|---|---|
| `instances`, `groups` | once a render | `place::frame_tables` |
| `passes`: a `PassBuffers` a pass (one, or one a band): items, bitmask, the place, segment and composite parameters, counts, the given count, the damaged tiles | once a pass | `issue` |
| `busy_until`, `reclaimed`, `issued`, `unread`, `generation` | at commit and at reclaim | the renderer |

[R, `renderer.rs`, `FrameSlot`, `PassBuffers`.] Each buffer is a
`Persistent`: kept between renders, replaced only to grow, by
doubling. Buffers only the GPU writes (keys, records, the sort's
tables, the target) are shared by every render and ordered by Metal's
hazard tracking.

- **A render** picks the first slot whose last render has completed,
  else the oldest, and reclaims it: `wait_until(busy_until)`, one in
  `FrameLog::waits` if it blocked; then the error words of a render
  whose token was dropped unread are checked [R, `free_frame_slot`,
  `FrameSlot::reclaim`]. In debug builds a write of a slot asserts
  that its last render has completed (design/014's I2).
- **What waits.** The third render in flight. For a frame of k image
  renders and its own, that is the frame's second render whenever the
  frame before is still running, and one more for each further image
  whose render the CPU issues faster than the GPU runs it.

### 2. A slot a frame

**Conclusion: three states of the renderer, two new calls, and the
slot's busy-until becomes the last value the frame committed.**

On `MetalRenderer`:

    pub fn begin_frame(&mut self);
    pub fn abandon_frame(&mut self);

- **`begin_frame`** reclaims a slot as a render does today (the one
  possible slot wait of the frame) and marks it open. With a frame
  already open it abandons that one first, counted in the frame log.
- **An image render in a begun frame** takes the slot's next set,
  writes its tables there, encodes its passes and commits its own
  command buffer, with a value, as design/024 says (Q3). It reclaims
  nothing and so cannot wait for a slot.
- **The closing render** (`render` or `render_in_place`) takes the
  next set likewise, commits, and closes the frame: the slot's
  `busy_until` is its value, which is the largest the frame issued,
  since values rise with commits (design/014's I1).
- **Outside a begun frame** every render is a frame of one render:
  it reclaims a slot, uses set 0 and closes it, which is today's
  code path. An image render there behaves as design/024 built it
  and may wait (Q6).
- **Order of commits** is call order on the renderer's one queue:
  image renders, the passes between them (each `image_pass` its own
  command buffer, design/024 O1), the closing render. Nothing here
  reorders them, and nothing joins two renders into one command
  buffer: a pass that blurs render 1's image must lie between render
  1 and the render that draws its output.
- **Two frames in flight.** Frame N + 1's `begin_frame` finds the
  other slot free or waits for frame N − 1's closing value. Frame N's
  sets are not written until its closing value completes, so I2
  holds with "the frame's last value" for "the render's value".
- **Early chains (design/019)** are per render call and write early
  staging sets, not slots: unchanged. Each render call still closes
  its group of early flushes.
- **Flushes and the staging sets (Q5).** A render joins the flush of
  the fills queued before it into its command buffer [R,
  `render_stages`]. If the caller queues every fill of the frame
  (the fragments' and its own) before the first render, that render
  carries the one flush and the others none. If it queues fills
  between renders, each render flushes, and the third flush in
  flight waits for a staging set. This design states the rule for
  callers and counts the waits apart (`slot_waits`, `set_waits` in
  the frame log) so that a report shows which one a frame met.
- **The error word.** Each set has its own counts buffers. An image
  render's are checked by its token's `wait`, or, if the token is
  dropped, at the slot's reclaim with the others, as an in-place
  render's are today.
- **An error part-way.** A render refused by validation (R7) has
  taken no set and encoded nothing; the frame stays open. Renders
  already committed stay committed and their images are written;
  design/024's rule for a refused render tells the caller what its
  image holds. The caller goes on, or abandons.
- **A frame begun and dropped.** `abandon_frame` closes the slot
  with the last value committed in the frame, or frees it at once if
  there was none. A caller that forgets is caught by the next
  `begin_frame`. A closing render is not required: a frame of image
  renders alone is closed by `abandon_frame`.
- **The last render and the caller's wait.** A waiting caller waits
  on the closing render's token as now; that value covers every
  image render of the frame, so one wait a frame is enough.

### 3. The memory of the tables

**Conclusion: a set a render, each its own buffers, kept and grown
as every buffer is. A frame of one render uses set 0, which is
today's buffers under today's names (Q2).**

    struct FrameSlot { ..., sets: Vec<RenderSet>, used: usize }
    struct RenderSet { instances, groups, passes: Vec<PassBuffers>,
                       used_passes: usize, value }

- **Growth inside a frame** is only ever of the set being written:
  no set of an earlier render of the frame is touched, so no buffer
  a committed command buffer reads is replaced or rewritten. A new
  set is ten small buffers a pass and two a render, made once.
- **Why not one buffer with the tables end to end.** A table that
  outgrows the buffer mid-frame would need the buffer replaced while
  earlier renders of the frame read it, and every kernel that reads
  a table would need a base offset or a binding at an offset. Sets
  need neither and change no kernel.
- **The bound (Q4).** `FRAME_SETS` = 64° sets a slot: design/022
  allows 16 effects and 4 backdrop regions a display, each at most
  one render a frame, and shadow pages beside them [C]. A render
  beyond it waits for the value of the frame's own oldest set and
  reuses it: one wait a render over the bound, counted, never a
  failure.
- **Bytes.** A set holds what its render's tables would be alone:
  48 bytes an instance, 32 a group [R, `spinext-core/src/layout.rs`]
  and the pass buffers. Fragments nested to design/022's depth of 4
  name an instance in at most 5 renders, so a frame's sets hold at
  most 5 times its own tables [I]. Sets beyond the first that no
  frame has used for 64° frames are dropped; set 0 never is.
- **The frame of one render** indexes `sets[0]` where it indexed the
  slot's fields. No buffer is made, moved or resized by this design
  on that path, and no byte more is uploaded.

### 4. What callers do

| Caller | Change |
|---|---|
| The demo, the timing harness, conformance, every test | none: no caller in the tree renders to an image |
| design/022's GPU crate (steps e5, e6) | `begin_frame`; all fills queued; fragment renders and passes; the frame's render |
| design/024's step i5 tests of `render_to_image` | none required; this design's tests run them inside a begun frame too and compare bytes |
| A caller with several displays or captures | one begun frame at a time on a renderer; a capture's render is an image render of that frame or a frame of its own |

`spinext-core`'s `Renderer` trait is untouched: `cpu` and `simd`
finish each call before returning and have no slot.

### 5. Other paths, the tracer, and other platforms

- **The per-tile path (design/023)** keeps "lists a frame slot". A
  set is "what the CPU writes for one render" whatever the stages
  are, so its lists go in the set as the sort-based path's tables
  do. Nothing here depends on which path a render takes.
- **The tracer (design/021).** `render_call` slices gain the
  arguments `slot` and `set`. `begin_frame` is a slice whose child
  `wait` appears only when it blocked, so a trace of a frame of 17
  renders shows one possible slot wait at its head, where today it
  shows up to 16 inside `render_call`s.
- **OQ-54.** Today one session's effect miss can make the whole
  frame wait for the GPU, a step in frame time any other session
  can see. With a slot a frame the step goes; what remains is the
  GPU time of the miss itself. The question stays open.
- **OQ-58** is not touched: a pass takes no slot under either
  answer.

| Assumed of Metal (D-103) | On Vulkan |
|---|---|
| A command buffer retains the buffers it reads, so replacing a grown buffer is safe | the port keeps a replaced buffer alive until the last value that read it completes, as it must for every `Persistent` already |
| Completion learned by polling a command buffer's status | a timeline semaphore signalled with each submit's value (VF 3.5 names it from memory); busy-until is a wait on that value. One semaphore serves slots and sets |
| Hazard tracking orders the renders of a frame on the shared GPU-written buffers | a barrier between consecutive renders' dispatches on those buffers, as between a render's own passes today |
| Shared memory the CPU writes without a flush | a flush of each set after it is written where memory is not coherent (VF: a Pixel 10's cached memory is not) |

Nothing asks for a feature the findings mark as absent on a Pixel 9
or 11. Whether many small command buffers a frame are cheap on a
tile-based phone GPU is not known [N].

## Steps

Tests first; each step waits for the one before; a failed must-pass
stops for the owner. f2 needs design/024's step i5 on `spinext`.

| Step | Does | Must pass |
|---|---|---|
| f1 | The timeline's model (`spinext-metal/src/model/timeline.rs`): a slot with several values, busy-until the last; new tests in a new file `tests/timeline_frames.rs`, on the CPU | the model gives 0 slot waits a frame inside a begun frame at k = 1, 2, 16 where a slot a render gives 1 or more; every test of `tests/timeline_model.rs` and `tests/timeline_early.rs` passes unchanged |
| f2 | `renderer.rs`: sets, `begin_frame`, `abandon_frame`, `slot_waits` and `set_waits`; `tests/gpu_frames.rs` | every existing test passes unchanged; in a begun frame with the other slot held by a hook, k = 1, 2 and 65 image renders count 0, 0 and 1 slot waits; bytes equal with and without a begun frame; an image render's error word is reported at reclaim; a refused render and an abandoned frame leave what section 2 says |
| f3 | Timing: `compare`, base against step, 16 runs alternated, on the ordinary blocks; then a steady stream at k = 1 and 2, images by renders, with and without a begun frame | no ordinary row established slower; predictions 1 to 4 |
| f4 | The report: each prediction against its row | fails if a prediction has no row |

GPU time at a timing gate [I]: f3 about 15 minutes.

**Existing tests and protected files.** None changes. Files that
name slots today and are expected to pass as they stand, because a
frame of one render keeps its path [I, by search, not each read in
full]: `tests/gpu_error_word.rs`, `gpu_frame_cost.rs`,
`gpu_packed.rs`, `gpu_render_times.rs`, `gpu_solid.rs`,
`gpu_staging.rs`, `timeline_early.rs`, `timeline_model.rs` in
`spinext-metal`, and `workloads/host.rs` and `workloads/mod.rs` in
`spinext-timing`. The test probe keeps its entries a slot for the
closing render and gains a method for a set, so `gpu_render_times.rs`
needs no edit. `FrameLog::waits` keeps its meaning (waits that
blocked); the two new counters are beside it. If f2 finds a test
that must change, it stops and names it.

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | A steady stream whose frames each make k = 1 or 2 images by renders inside a begun frame, fills queued first: slot waits a frame equal those of the same stream with the images made by passes | more |
| 2 | That stream's `frame_wall`, begun frame over none, is established below 1.00 at k = 1 and at k = 2 (the model gives 0.80 and 0.78) [I] | not below 1.00 at either, in two comparisons (D-66) |
| 3 | A frame of one render: `buffers_created`, `bytes_uploaded`, `command_buffers` and `waits` equal the base's on every ordinary block, and no `frame_wall` or `frame_cpu` row is established slower | a counter differs, or a row is slower in two comparisons |
| 4 | A frame that queues fills between its renders meets `set_waits` and no `slot_waits`; one that queues them first meets neither | a slot wait inside a begun frame, or a set wait with fills queued first |
| 5 | A slot's table bytes, with every set counted, are at most 5 times the closing render's tables on design/022's deepest allowed nesting [I] | more |
| 6 | Pixels do not depend on whether a frame was begun | a byte differs |

## Testing plan

- **The model first** (f1): slots as frames against slots as
  renders, over generated streams; I2 on every write of a set.
- **`metal`** (f2): a hook that holds a slot, as `hold_early_set`
  holds an early set in `tests/timeline_early.rs`; the bound;
  abandon after zero, one and several renders; a refused render
  mid-frame; two begun frames in flight rewriting one image.
- No new tooling. Mutations on the model only.

## Portability notes

All inside `spinext-metal`. Shapeland's scene graph, the renderer
boundary and Forma are untouched; `spinext-core` gains nothing.

## Alternatives considered

- **More slots.** `SLOTS` = 17 would cover design/022's allowance
  and nothing beyond it; every slot keeps a whole frame's tables for
  the largest render it ever held; and "two frames in flight" stops
  being what the number means.
- **One command buffer a frame.** Fewer commits; the GPU starts
  nothing until the frame's own render is encoded, and a pass
  between two renders has nowhere to go (Q3 (b)).
- **Tables end to end in one buffer:** section 3.
- **Image renders that write no tables** (a fragment drawn from the
  frame's own tables with a mask): a change to `place` and
  `composite`, and a fragment at another scale has other tables.

## Open questions introduced

- **OQ-60 — More staging sets, or a flush shared by a frame's
  renders:** asked only if prediction 4's rule proves hard for a
  caller to keep.

## Questions for the owner

**Q1. The calls.** (a) State on the renderer: `begin_frame`, then
renders as today, the closing render ends it; `abandon_frame` or the
next `begin_frame` ends a forgotten one (pick): batch calls, uploads
and passes need no new form. (b) A guard that borrows the renderer
and carries the renders as methods: a forgotten frame cannot
happen; every call made during a frame needs a twin on the guard.

**Q2. The tables.** (a) A set of buffers a render (pick): no kernel
changes; the first set is today's buffers. (b) End to end in one
buffer: fewer buffers; offsets in every kernel that reads a table,
and growth in mid-frame to solve.

**Q3. Commits.** (a) Each render at once (pick): the GPU works while
the CPU encodes the next; a pass may sit between renders. (b) One a
frame: k fewer commits; nothing runs early.

**Q4. The bound.** (a) 64° sets, then wait and reuse (pick): a
frame never fails, and the wait is counted. (b) No bound: memory
follows the worst frame ever seen. (c) A refusal: a failure outside
`SPEC.md`'s errors, which the renderer otherwise answers only by a
panic.

**Q5. The staging-set wait.** (a) A caller's rule, with the two
waits counted apart (pick): no code, and the effects crate is the
only caller. (b) Solve it here: design/014's staging sets reopened
for a wait no measurement has shown.

**Q6. An image render outside a begun frame.** (a) Allowed, as a
frame of one render (pick): design/024's tests and step i5 stand.
(b) An error: one way only; i5's tests change.

## What approval covers

This design with its picks; steps f1 to f4 in order, each on its
must-pass, after design/024's step i5; about 15 minutes of GPU time
at a timing gate; no existing test or protected file. Not covered:
`SLOTS`; the staging sets; any kernel; any change to design/024's
calls or to `spinext-core`.

## Not known

- Every time: the figures in the Summary are a model's.
- How large a frame's fragment tables are beside its own in a real
  scene; prediction 5's 5 is a bound from nesting, not a count.
- Whether design/019's early flushes behave as section 2 infers
  when one frame issues many render calls; f2's tests run it.
- Whether the effects crate can always queue its fills first: a
  fragment's fills may be known only after an earlier pass.
- The cost of 17 small command buffers a frame on any GPU.
