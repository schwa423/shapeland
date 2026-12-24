# 025 — Spinext: one slot a frame when a frame issues several renders
Status: Approved (2026-12-23)
Answers: OQ-57. Bears on OQ-54 (what an effect's owner may learn from
frame timing). Basis: D-116; design/024 section 2; design/014 (the
timeline); design/019 (early chains); design/022 as amended by D-114.
Amends: design/014's per-buffer table (a slot's busy-until is set by
every render of its frame, not by one render) and design/019's rule
on compaction (section 2, narrowed inside a begun frame).
design/024's calls are unchanged.

## Summary

**`metal` keeps the tables the CPU writes for a render in one of two
slots, and a third render in flight waits for the oldest. A frame
that renders k images issues k + 1 renders, so with the frame before
still on the GPU it stops at its second. This design makes a slot
belong to a frame: after `begin_frame`, each render up to the frame's
own writes its tables into a set of its own inside one slot and
commits its own command buffer at once. The frame's first render
takes the slot where a render takes it today, the one slot wait a
frame can have. A render outside a begun frame is a frame of one
render on today's path and buffers. No kernel, no `SPEC.md` rule, no
trait of `spinext-core` and no existing test changes.**

**The case for it is two or more images a frame, or uneven frames.
It is not a gain at one image on a steady stream.** In a model [C,
`spinext/reports/review-025.md` M1 and M2; a model, not a
measurement; 4 ms of GPU a frame, 0.3 an image]:

| Stream | Slot a render | Slot a frame |
|---|---|---|
| k = 1, steady | 4.3 ms | 4.3 |
| k = 2, closing render's CPU before its slot 0.3 / 1.0 / 1.5 ms | 4.6 / 5.2 / 5.7 | 4.6 |
| k = 1, GPU time varied ±60% | 4.64 | 4.32 |

- At k = 1 the GPU draws the image while the CPU prepares the frame's
  own render; nothing is lost. At k = 2 the loss is the CPU time the
  frame's own render spends before its slot, beyond the images' GPU
  time. How long that is on a real frame is not measured [N]; the
  tracer's `frame_tables` and `place_items` slices would show it.
- A caller that waits for each frame before starting the next has no
  frame in flight behind it, so it gains little at any k [I].
- At many images (design/022 allows 16 effects a display; under
  D-114's (A) a blur that misses is one render and m + 2 passes) the
  CPU is held through all but the last render: 16 waits or more a
  frame, each short [C, the same report, N2].

Cost: about 150 lines in `renderer.rs` and its model [I]; a set of
table buffers for each render of a frame, kept; two calls for a
caller that makes images by renders.

**Two other waits inside a frame are not slot waits.** A flush that
finds both staging sets read by running flushes waits; so does a due
compaction. Section 2 keeps both out of a begun frame's later
renders: by a rule for callers (all fills queued before the first
render), and by letting only the first render's group compact.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 The calls | state on the renderer: `begin_frame`, renders, the closing render | 2 |
| Q2 Where a render's tables go | a set of buffers a render, kept in the slot | 3 |
| Q3 Commits | each render commits its own command buffer at once | 2 |
| Q4 More renders in a frame than sets | 64° sets; beyond, a render waits for one of the frame's own and reuses it | 3 |
| Q5 The staging-set wait | a rule for callers, counted apart | 2 |
| Q6 An image render outside a begun frame | allowed, as a frame of one render | 2 |
| Q7 When to build | approve now; f1 now; f2 when a trace or `Blur` shows the wait | Steps |

## Terms

- **Slot**: one of `SLOTS` = 2 sets of the buffers the CPU writes for
  a frame [R, `renderer.rs`, `FrameSlot`]. **Set**: the tables of one
  render inside a slot. **Closing render**: the frame's own, `render`
  or `render_in_place`. **Image render**: `render_to_image`
  (design/024). **Begun frame**: from `begin_frame` to its closing
  render or to `abandon_frame`.
- **Value, busy-until, reclaim**: design/014's. **Group, early
  flush, waiting caller**: design/019's.
- Marks: [R] read in the source named; [C] computed; [I] inferred;
  [N] not known; ° a threshold this design sets. VF:
  `research/spinext-vulkan-feasibility-findings.md`. RV:
  `spinext/reports/review-025.md`.

## Goals / Non-goals

Goals: no slot wait after a frame's first render; nothing measurable
for a frame of one render or a begun frame with no image; one rule
for the per-tile path too. Non-goals: more than two frames in
flight; more staging sets; overlap of a frame's renders on the GPU
(they share the GPU-written buffers and run in order); anything in
`cpu`, `simd` or the trait. Uploads and passes (`image_pass`) take
no slot and are untouched.

## Design

### 1. What a slot is today

**Conclusion: a slot is already a list of table sets, one a band of a
render. What is counted a render, and waited for, is the slot.**

| A slot holds | Written | By |
|---|---|---|
| `instances`, `groups` | once a render | `place::frame_tables` |
| `passes`: a `PassBuffers` a pass (one, or one a band): items, bitmask, the place, segment and composite parameters, counts, the given count, the damaged tiles | once a pass | `issue` |
| `busy_until`, `reclaimed`, `issued`, `unread`, `generation` | at commit and at reclaim | the renderer |

[R, `renderer.rs`.] Each buffer is a `Persistent`: kept, replaced
only to grow, by doubling. Buffers only the GPU writes (keys,
records, the target) are shared and ordered by hazard tracking.

- **A render does its CPU work first.** The flush of queued fills,
  `frame_tables` and the place items come before the slot is taken,
  in `issue`; after it only the tables are written and the passes
  encoded [R, `render_stages`, `issue`]. A render with no damaged
  tile takes no slot and issues nothing.
- **Taking a slot**: the first whose last render has completed, else
  the oldest, reclaimed: `wait_until(busy_until)`, one in
  `FrameLog::waits` if it blocked; the error words of a render whose
  token was dropped unread are checked; the slot's generation rises,
  which stops an old token reading the counts [R, `free_frame_slot`,
  `FrameSlot::reclaim`, `InPlace`]. A reclaim of a slot with no
  busy-until returns at once.
- **What waits.** With frame N's closing render in one slot, frame
  N + 1's first image takes the other and its second render waits
  for frame N to finish.

### 2. A slot a frame

**Conclusion: two new calls; a slot stays one frame's from its first
render to its closing render; every commit sets the slot's
busy-until; each set carries its own error-word state.**

    pub fn begin_frame(&mut self);
    pub fn abandon_frame(&mut self);

- **`begin_frame`** opens a frame and never waits. With a frame
  already open it abandons that one first.
- **The frame's first render with a damaged tile** takes the slot,
  in `issue`, where a render takes it today: the one possible slot
  wait of the frame, after that render's CPU work as now. An open
  slot is never chosen for another frame.
- **Each later render** takes the slot's next set, writes its
  tables, encodes and commits its own command buffer with a value
  (Q3). It reclaims no slot. **Each render sets the slot's
  `busy_until` to its value at commit**, so anything that waits for
  the slot (`wait_all`, the stages below `Stages::Place`, a token's
  `earlier`) waits for every render issued so far.
- **The closing render** closes the frame. With a damaged tile its
  value is the slot's last. With none it takes no set and commits no
  render; the frame closes at the last value committed, and its
  token's `earlier` holds that value, so a waiting caller's one wait
  still covers the frame's images.
- **`wait_all` on an open slot** waits for its busy-until, checks
  the sets' error words and leaves the frame open.
- **Outside a begun frame** a render is a frame of one: slot, set 0,
  close. That is today's path; an image render there may wait (Q6).
- **Order of commits** is call order on the one queue: image
  renders, the passes between them (design/024 O1), the closing
  render. Nothing joins two renders in one command buffer: a pass
  that blurs render 1's image lies between render 1 and the render
  that draws its output.
- **The error word and the token's guard are a set's.**
  `unread` and `generation` move from the slot to the set. A set is
  reclaimed as a slot is today, at the slot's reclaim or at its
  reuse inside a frame (section 3): wait for its value, check its
  words if unread, raise its generation. A `render` that closes a
  frame reads its own set's words as now and leaves the others to
  their tokens or to reclaim.
- **Flushes and the staging sets (Q5).** A render joins the flush of
  the fills queued before it. With every fill of the frame queued
  before its first render, that render carries the one flush; two
  staging sets are then enough, since the frame's slot is free only
  once the frame two before is complete, its flush included [RV
  (e)]. Fills queued between renders make each render flush: the
  third flush in flight waits for a set, and design/019's overlap is
  lost from the second group on, because that group's first early
  flush finds early set 0 still read and is deferred whole [R,
  `renderer.rs`, the early guard]. No byte differs. Under D-114's
  (A) a fragment's fills are the frame's own, and a path caster's
  shadow is a fill at another scale: both are known before any
  render [R, design/022 section 4]. Kinds not yet designed may not
  be.
- **Compaction.** A due compaction makes a flush with no fill
  queued and first waits for every raster not yet complete, the
  frame's own first render's included [R, `flush_queue_as`,
  `settle_for_compaction`]. In a begun frame only the group
  closed by its first render call may compact, whether or not that
  call flushes or has a damaged tile; a render refused by validation
  closes none. In a later group neither an early flush nor the
  render compacts, and the early guard ignores a due compaction.
  One that falls due later stays due for the next frame's first
  group. The pool's peak may rise by a frame's entries.
- **A fill over the piece capacity** still waits for its own command
  buffers inside the render; in a begun frame that wait also spans
  the images before it.
- **Counters.** `FrameLog` is reset by every render call and keeps
  its meaning. A log of the begun frame holds `waits` (all that
  blocked), `slot_waits`, `set_waits` and `set_reuses`; the rest of
  `waits` is a compaction's, a chunked fill's, a blocked set reuse's
  or a waited render's own. It is zeroed by
  `begin_frame`, readable after the close until the next one, and
  covers render calls only. A slot's reclaim makes one wait, on its
  busy-until, then checks each set.
- **An error part-way.** A render refused by validation has taken no
  set; the frame stays open. Renders committed stay committed;
  design/024's rule says what a refused render's image holds.
- **A frame begun and dropped.** `abandon_frame` closes the slot at
  its busy-until, or leaves it free if nothing was committed. A
  frame of image renders alone is closed this way.

### 3. The memory of the tables

**Conclusion: a set a render, each its own buffers, kept and grown
as every buffer is. Set 0 exists from the start and is today's
buffers (Q2).**

    struct FrameSlot { busy_until, reclaimed, issued,
                       sets: Vec<RenderSet>, used: usize }
    struct RenderSet { instances, groups, passes: Vec<PassBuffers>,
                       used_passes, value, unread, generation }

- **Growth inside a frame** is only of the set being written. A
  `Persistent` is replaced, never resized, and a command buffer
  retains what it uses, so no buffer a committed render reads is
  touched. A new set is eight small buffers a pass and two a render
  on the default path, made once.
- **Why not one buffer with the tables end to end.** A table that
  outgrows it mid-frame needs it replaced while earlier renders read
  it, and every kernel that reads a table needs an offset. Sets need
  neither.
- **The bound (Q4).** `FRAME_SETS` = 64° a slot covers design/022's
  16 effects and 4 backdrop regions a display, with shadows a render
  a page [C]. A render beyond it reclaims the frame's own oldest set
  (one wait made, blocked or not) and reuses it; never a failure.
- **Bytes.** 48 bytes an instance, 32 a group [R,
  `spinext-core/src/layout.rs`]. Against the same scene drawn
  without effects, a frame's sets hold at most 5 times its tables
  (nesting to depth 4), and 4 more where backdrop regions overlap,
  before doubling [I]. Each set keeps the largest table it ever
  held. Sets are not dropped; bytes held are reported at f3.
- **The frame of one render** indexes `sets[0]` where it indexed the
  slot. No buffer is made, moved or resized, no byte more uploaded,
  and its wait is where it was.

### 4. What callers do

| Caller | Change |
|---|---|
| The demo, the timing harness, conformance, every existing test | none: none renders to an image |
| design/022's GPU crate (e5, e6) | `begin_frame`; all fills queued; fragment renders and passes; the frame's render. Without `begin_frame` it runs correctly on a slot a render |
| design/024's step i5 tests | none; f2 runs them inside a begun frame too and compares bytes |
| A caller with several displays | one begun frame at a time on a renderer |

### 5. Other paths, the tracer, and other platforms

- **The per-tile path (design/023)** keeps "lists a frame slot"; a
  set holds those lists as it holds tables.
- **The tracer (design/021)** is not changed here. The frame's log
  and f1's model show which render waited; a `slot` and `set` on
  the renderer's `encode` slice need an edit of
  `gpu_trace_sites.rs` and are asked for apart.
- **The test probe** has one sample buffer and one open entry a
  slot. Image renders in a begun frame are recorded without stage
  marks, and an entry names slot and set; the closing render's
  entry is as now.
- **OQ-54.** One session's effect miss can today stall a frame that
  has another in flight, a step any session can see. A slot a frame
  removes that step, not the GPU time of the miss. Stays open.
  **OQ-58** is untouched: a pass takes no slot.

| Assumed of Metal (D-103) | On Vulkan |
|---|---|
| A command buffer retains the buffers it reads | a replaced buffer is kept until the last value that read it completes, as for every `Persistent` |
| Completion learned by polling | a timeline semaphore signalled with each submit's value (VF 3.5, from memory); one serves slots and sets |
| Hazard tracking orders a frame's renders on shared buffers | a barrier between consecutive renders' dispatches, as between a render's passes |
| The CPU writes shared memory without a flush | tables are only written by the CPU, so coherent uncached memory serves; a flush only where cached memory is used (VF 3.6) |

The cost of many small command buffers a frame on a phone GPU is
not known [N].

## Steps

Tests first; each waits for the one before; a failed must-pass stops
for the owner. f2 needs design/024's step i5 merged.

| Step | Does | Must pass |
|---|---|---|
| f1 | The model (`src/model/timeline.rs`): a slot of sets, busy-until at every commit, compaction only in the first group; new tests in `tests/timeline_frames.rs`, on the CPU. A set's write is logged as `Guarded::Frame(slot)`; no variant is added to `Event` or `Guarded`; `Model::frames` keeps its type; set reuse has records of its own | with completions delivered by the test: 0 slot waits after a begun frame's first render at k = 1, 2, 16 where a slot a render waits; a release between two renders that makes a compaction due adds no wait, nor does one after a first render with no damaged tile, nor an early flush with k = 0 in a later group; fills between renders defer the second group's early flush and wait for a staging set at the third flush; I2 on every write of a set; `tests/timeline_model.rs` and `tests/timeline_early.rs` pass unchanged |
| f2 | `renderer.rs`: sets, the two calls, the frame's log, `hold_frame_slot(i, held)` (a held slot is passed over as busy); `tests/gpu_frames.rs` | every existing test unchanged; with one slot held, k = 1, 2 and 63 make 0 set reuses and no reclaim after the frame's first; k = 64 and 65 make 1 and 2 reuses, each one wait made; bytes equal with and without a begun frame; a dropped token's error word is read at reclaim and at reuse; a closing render with no damage closes at the images' value; a refused render and an abandoned frame leave what section 2 says; `wait_all` in an open frame waits for its images |
| f3 | Timing: `compare`, 16 runs alternated, on the ordinary blocks; then the image stream below, begun against not | no ordinary row established slower; predictions 1 to 5 |
| f4 | The report: each prediction against its row; bytes held | fails if a prediction has no row |

**The image stream** is a new opt-in workload in `spinext-timing`
(no block list changes): the frames of two named blocks, one whose
closing render takes at least 1 ms of CPU before its slot and one
under it, both with more GPU than CPU time a frame, plus k = 0, 1, 2
and 8° images of 256 × 256° each rendered from a fragment of 64°
instances and drawn by an image item; all fills queued first; the
caller not waiting. If no block qualifies, f3 says so and prediction
2's second part is reported as not tested. `frame_wall` is here the
time from one frame's start to the next's. GPU time [I]: ordinary
blocks about 15 minutes, the stream about 10.

**When (Q7).** f1 follows approval. f2 is built when either an
existing trace shows a closing render spending 1 ms° or more of CPU
in `frame_tables` and `place_items` on a demo frame, or e6's first
animated run, with two or more images rendered a frame and frames in
flight, shows the GPU idle for 0.5 ms° or more in the median frame
between its last image command buffer (render or pass) and its
closing render (`RenderTimes::gpu_start`, `gpu_end`). Until then
`Blur` (e6) runs on a slot a render, which is correct.

**Existing tests and protected files.** None changes. Files of
`spinext-metal` that name slots and pass as they stand [RV (e), and
by search here]: `tests/gpu_error_word.rs`, `gpu_frame_cost.rs`,
`gpu_packed.rs`, `gpu_render_times.rs`, `gpu_solid.rs`,
`gpu_staging.rs`, `timeline_early.rs`, `timeline_model.rs`. A
"mutation checked" comment in `gpu_error_word.rs` names
`frame_slot.unread`, which moves to a set: the test stands, the
comment is reworded only with the owner's leave. `FrameLog` is built
by no literal, so new fields are safe. If f2 finds a test that must
change, it stops and names it.

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | In a begun frame, fills queued first: no slot wait and no set wait after the frame's first render, at k = 1, 2, 8 | either is counted |
| 2 | `frame_wall`, begun over not: not established above 1.00 at k = 1; established below 1.00 at k = 2 on a stream whose closing render takes at least 1 ms of CPU before its slot | either part fails in two comparisons (D-66) |
| 3 | A frame of one render, and a begun frame with k = 0: `buffers_created`, `bytes_uploaded`, `command_buffers`, and `waits` on blocks whose caller waits or `waits_made` on the image stream, equal the base's, and no `frame_wall` or `frame_cpu` row is established slower | a counter differs, or a row is slower in two comparisons |
| 4 | Fills queued between renders: `set_waits` and deferred early flushes, no slot wait after the first render | a slot wait |
| 5 | Table bytes written a frame are at most 5 times those of the same scene without effects (9 with overlapping backdrop regions) on design/022's deepest nesting [I]; checked by e6's counters, not at f4 | more |
| 6 | Pixels do not depend on whether a frame was begun | a byte differs |

## Testing plan

- **The model first** (f1): the test delivers completions, so a
  wait is a fact of the model and not of a GPU's speed.
- **`metal`** (f2): counts of reclaims and reuses, which do not
  depend on speed. No new tooling. Mutations on the model only.

## Portability notes

All inside `spinext-metal`; the scene graph, the renderer boundary,
`spinext-core` and Forma are untouched.

## Alternatives considered

Each against the design's pick. Numbers are the model's [C] unless
marked; nothing here is timed on a GPU.

| Alternative | For it | Against it |
|---|---|---|
| **Leave it: a slot a render** | No code in the renderer's most guarded part; bytes are right; no loss in the model at one image on a steady stream | At k = 2 a frame is 0 to 1.1 ms longer in the model, by how much CPU the closing render spends before its slot; at 16 images the CPU is held through nearly the whole frame; one session's effects can stall another's frame |
| **More slots** (17 for design/022's allowance) | The smallest change: one constant; no new call | A fixed number is wrong for the frame that has one render more; each slot keeps the largest whole-frame tables it ever held; frames in flight are no longer bounded by the slots, so latency can grow unless something else bounds it |
| **`begin_frame` takes the slot** | One obvious place for the wait; simpler to explain and trace | The wait comes before the CPU work that could overlap it: a begun frame with no image runs 4.47 ms against 4.08 |
| **One command buffer a frame** | One commit, one value, fewer command buffers, which may matter on a phone [N]; an error is the whole frame's | The GPU starts nothing until the closing render is encoded; an image is not usable or waited for before the frame ends; a pass from outside the renderer needs a way into the open command buffer |
| **Tables end to end in one buffer** | One allocation a slot; its waste is one tail, not one a set | An offset in every kernel that reads a table; outgrowing it mid-frame means a second buffer while renders in flight read the first |
| **A guard object in place of `begin_frame`** (Q1 b) | A frame cannot be left open or forgotten; the compiler says so | It borrows the renderer, so every call made inside a frame needs a second form on it; awkward for an owner that keeps the renderer in a structure |
| **Solve the staging-set wait here** (Q5 b) | No rule for callers to keep or break | design/014's staging sets reopened for a wait nothing has shown; the rule costs known effects nothing, since their fills are known before the first render |

**What this choice shapes later.** The parts that callers come to lean
on, and that are dear to change afterwards, are three: that a frame is
something a caller announces (Q1); that its fills are queued before its
first render (Q5); that renders of a frame run in call order, each
visible to the next with nothing said by the caller. The number of
sets, how tables are stored and when the renderer change is built can
change without a caller noticing.

## Open questions introduced

- **OQ-60 — More staging sets, or a flush shared by a frame's
  renders:** asked only if Q5's rule proves hard for a caller to
  keep. Entered in `plan/open-questions.md` on approval.

## Questions for the owner

**Q1. The calls.** (a) State on the renderer (pick): batch calls,
uploads and passes need no new form; a forgotten frame is closed by
the next `begin_frame`. (b) A guard that borrows the renderer: a
forgotten frame cannot happen; every call made in a frame needs a
twin on it.

**Q2. The tables.** (a) A set of buffers a render (pick). (b) End to
end in one buffer: offsets in every kernel, mid-frame growth.
**Q3. Commits.** (a) Each render at once (pick). (b) One a frame.

**Q4. The bound.** (a) 64° sets, then wait and reuse (pick). (b) No
bound: memory follows the worst frame seen. (c) A refusal.

**Q5. The staging-set wait.** (a) A caller's rule, counted apart
(pick): design/022's kinds can all keep it. (b) Solve it here:
design/014's staging sets reopened for a wait nothing has shown.

**Q6. An image render outside a begun frame.** (a) Allowed (pick):
design/024's step i5 stands. (b) An error: i5's tests change.

**Q7. When to build.** The gain is unproven at one image and rests
on a CPU time not yet measured. (a) Build f1 and f2 before e6: the
effects crate is written once; about 150 lines in the renderer's
most guarded code for a gain that may be small. (b) Approve the
design, build f1 now, f2 when a trace or `Blur` shows the loss
(pick): the rules are settled and checked in the model at no GPU
cost; `Blur` adds two calls later. (c) Do not approve until `Blur`
shows the wait: nothing spent; `Blur`'s author has no settled rule
on fills and compaction to write against.

## What approval covers

This design with its picks; the two amendments named at the top;
f1; then f2 to f4 on Q7's condition, each on its must-pass, with
about 25 minutes of GPU time at f3. No existing test or protected
file. Not covered: `SLOTS`; the staging sets; any kernel; any change
to design/024's calls or to `spinext-core`.

## Not known

- Every time: the Summary's table is a model's; and how much CPU a
  real closing render spends before its slot.
- How large a frame's fragment tables are in a real scene; whether
  a later effect kind can queue its fills first.
- The cost of 17 small command buffers a frame on any GPU.
