# 031 — Spinext: the next detail level made ahead of the zoom
Status: In review
Answers: none. Amends design/012 ("Threads for flattening"), design/017
("Levels in the layer"), design/018 (2 (a), 2 (c)), design/027
(`take_all_flats`' order); asks for D-40, D-57 (as D-93 left it) and
D-125 to be narrowed, as "Amendments" says. No `SPEC.md` rule.

## Summary

**A zoom on a large scene shows one long frame each time it passes a
detail level: once per doubling inward, once per factor of four outward.
On Paris that frame is 72.8 ms (41.9 inward) among frames of 25, because
every path in view is flattened, checked and uploaded inside it. This
design makes the next level from three quarters of an octave away:
flattened on a thread the embedder lends, uploaded in slices on the
frames before. No pixel changes. No frame waits for the thread.**

**What a user gets depends on how fast they zoom** [I; Paris 1280 × 800,
outward only, the full lead, lender on a performance core]:

| Zoom a frame | Frames of lead | Slice, ms a frame | Uploaded at the edge: no 027 / 027 new paths / 027 shown before | Crossing frame, ms, same three |
|---|---|---|---|---|
| today | | | none | 72.8 [M] / 58 to 62 / 41 to 49 |
| 1% (a doubling in 1.8 s) | 52 | 0.4 | all / all / all | 29 / 29 / 29 |
| 3% (0.6 s) | 18 | 1.4 | all / all / all | 29 / 29 / 29 |
| 5% (0.36 s) | 11 | 2.4 | all / all / all | 29 / 29 / 29 |
| 10% (0.18 s) | 5 | 2.5 | 41% / 57% / 93% | 41 / 35 / 29 |
| 20% | 3 | 2.5 | 10% / 14% / 23% | 47 / 42 / 35 |
| a jump in one frame | 0 | | none | today's |

- "027" is design/027 (shared levels), being timed; its columns rest on
  its *predictions*. 72.8 is the bench's jump between norms 4.26 and
  1.065, not an edge a zoom crosses. 29 sums the profile's rows; the
  measured returning crossing, 21.7 ms, is the floor: read "22 to 29".
  A zoom that starts nearer the edge falls down the table the same way.
- **Two motions gain less:** a zoom that turns round after an upload
  (flattening ahead only: about 49 ms without design/027), and a scene
  that changes every frame (nothing).
- **Cost on the frame's thread:** in an approach, a slice of at most
  10% of the frame's own recent time, and a submit and a cancel of
  constant size; otherwise one comparison a frame. A turn wastes up
  to 24 ms of one core, at most once per half octave of travel.
- **Cost in memory:** a third level held from the first approach in a
  band until the level changes: Paris 27.3 MB of arena for 16.6 (about
  18 for 14 with design/027), up to 23 MB of results on the heap while
  they wait, and an arena that may end one doubling larger (section 5).
- **Order.** The probe `ahead0` and design/027's verdict come first.
  With design/027, flattening ahead alone is worth 7 to 17 ms on a frame
  that stays a hitch, so both halves are judged as one step; without
  it, flattening ahead (24 ms) is judged first, then the upload.
- **What ends it:** `ahead0`'s rules; a zoom through an edge at 3% a
  frame whose longest frame is over 8 ms above its neighbours; a steady
  block slower on a repeated run; any frame's bytes changed.

| Question | Pick | Gives up |
|---|---|---|
| Q1. Who says where the zoom goes | the layer infers it from the norms it is given | a jump is not helped; a hint for animations is left open |
| Q2. When to start | three quarters of an octave from the edge, moving toward it; nothing in the half octave between | most zooming holds a third level; a turn after an upload gets half the gain |
| Q3. Where it runs | one thread the embedder owns, any core | D-40, D-57 and D-125 narrowed; on an efficiency core 20% a frame is late |
| Q4. No thread to lend | today's behaviour | such an embedder gains nothing |
| Q5. The slice | what is left over the frames left, at most 10% of the recent frames' time | frames near their limit run up to 10% longer in an approach |
| Q6. Memory | one ahead level, kept until the level changes; results on the heap capped at 32 MB (assumed) | the arena may double once more, for good, without design/027 |
| Q7. Order | as above | nothing built until two results are in |
| Q8. Stops | as above | |

## Terms

**Norm**: ‖M‖_F of the frame's largest transform, what `begin_frame`
takes. **Band** of level ℓ: (ℓ/4, ℓ]. **Position**: log₂(norm/ℓ), 0 at
the top to −2. **Lender**: the embedder's thread and its queues. Marks:
[M] measured; [R] read, under `spinext/crates/`; [C] computed; [I]
inferred. PF3: `spinext/reports/second-loop-profile-2.md` (one run).
Figures: Paris 1280 × 800, one M1 Max, raw table `j7-direct` unless said.

## Context, goals

- A cold crossing costs 68.1 ms of CPU against 18.7 for the same view
  with its level held [M]. The difference is the miss: `flatten` 20.5,
  `validate_flat` 3.2, the copy into the arena 10.8, the layer's inserts
  9.7, 4.7 in no row [M shares, I ms, PF3].
- The layer keeps the level it left (design/018 (a)) and makes nothing
  before it is asked [R, `spinext-retain/src/layer.rs` 100-114].
  Threads inside the crossing frame were dropped (D-125): cutting the
  placing loop in two cost steady frames 3 to 5%. So here **the placing
  loop is not touched and no frame joins a thread.**
- Goals: the crossing no longer than its neighbours where the lead
  allows; bytes equal to today's; every cost to the frame's thread
  bounded; valid with and without design/027. Non-goals: a first frame;
  a jump; clipped fills; `spinext-core`; the renderer's interface;
  Tiger in the window, whose stage is cleared as its stroke scale
  changes [R, `spinext-timing/src/demo/window.rs` 703-731].

## Design

### 1. The trigger

**Conclusion: the layer's own rule asked one step ahead, started three
quarters of an octave from the edge, with half an octave between the
two directions.**

- `begin_frame` is a function of the norm and the held levels [R,
  `layer.rs` 517-537], so for smooth motion the next level is known:
  inward 2ℓ; outward ℓ/4, or a held ℓ/2 [C].
- **Start:** inward when the position is above −0.75 and the norm rose
  by at least 0.05% in each of the last two frames (a rotation moves
  only its last bits); outward when below −1.25 and it fell likewise.
  Between the two nothing starts: Paris's home view, at −0.91 [C], is
  there, and a tremble about any position starts at most one job.
- **Cancel:** when the norm has retreated half an octave from its
  nearest approach. The lender stops; what is uploaded stays. The target
  changes only by a start the other way, half an octave off.
  `take_all_flats` and `forget_all` forget the norms.
- **The predicted view:** the view at the edge's norm about the zoom's
  centre, from the last two views. The caller keeps the rectangle each
  job was culled to. **A level is complete only for that rectangle:**
  when the predicted view leaves it, or a job was cut short, the caller
  submits another job at the same level and the lender skips what it
  has made. Inward, the lender makes the predicted view first, then the
  rest of the present view.

| Motion | What happens |
|---|---|
| reverses before the edge | job cancelled; what is uploaded stays; a second swing resumes with a job for what is missing |
| turns round after an upload (a nudge in past −0.75, then out past −1.25) | the second level is flattened ahead, not uploaded: about 49 ms for 29 without design/027 [C, section 6]; accepted, section 5 |
| drifts, or pans between two zooms | a further job for the new predicted view |
| hovers at an outward edge (from level 8: norms 1.9, 2.1) | two cold crossings, as today; the second has no lead |
| a jump past a band | today's frame; the ahead level is retired after it |
| rests inside an approach | the level stays held: the window calls `drop_ahead` only when the scene changes |

### 2. Flattening ahead

**Conclusion: on the frame's thread only the `make` closure changes,
and it runs only for a path the layer does not hold.**

- **Submit, O(1):** the job's number, level and predicted view, and a
  shared pointer to the resolved fills' table [R, `demo/frame.rs` 340-345].
- **The lender** culls, runs `CheckedFlat::new(flatten(path, rule,
  level))` (pure, `spinext-core` [R, `spinext-core/src/flat.rs` 238,
  676, 967]) and sends chunks of 512 paths, first a table from fill to
  place. Each job has its own cancel flag. It stops at the heap cap.
- **Poll, bounded:** the frame takes arrived chunks as pointers (at most
  99 for Paris) and copies nothing. A cancelled or finished job's chunks
  go back to the lender to be freed.
- **Handover.** `make` uses a ready path only if the job's number is the
  current one, its level equals the frame's bit for bit, its fills table
  is the frame's by address, and the result is not an error; otherwise
  it flattens at the frame's level, as today. The results hold the
  table's pointer until the frame lets go of them, so its address is
  not reused. A scene in which any fill or anchor changes every frame
  thus never gains and costs today's frame. The layer's refusal of a
  wrong level [R, `layer.rs` 108-112] is a last check, never expected:
  the demo would turn it into an R19 fill [R, `demo/frame.rs`
  1086-1112], which changes pixels.
- **With design/027** in D-121's automatic form (the layer finds
  curve-free paths itself): the lender mirrors which paths are shared,
  fed with each commit's curve-free misses, and makes every other path
  of the predicted view, curve-free ones never shown included. A clear
  or a switch of renderer empties the mirror. A stale one wastes lender
  time or leaves an ordinary miss.
- Uploads at the crossing are in request order [R, `layer.rs` 642-652]:
  flat ids, tables and bytes equal today's.

### 3. Uploading ahead

**Conclusion: a third map in the layer, filled between frames, made
current at the crossing as a kept level is today. Detail: Appendix.**

- `Layer::upload_ahead(r, level, flats, budget_bytes) ->
  Result<usize, Error>`: `upload_checked` for ready paths until the
  budget is spent. A path the target's map or the shared map already
  holds is skipped and nothing is uploaded for it. On an error what was
  uploaded stays and that path is left to miss.
- `Layer::drop_ahead(r, max) -> Result<usize, Error>`: from the first
  call the ahead map serves no frame; each call releases up to `max`
  flats. The renderer's interface is unchanged. The ahead level's
  segment counts live in a map of their own.
- **A changed scene** (the resolved table's address differs): the
  caller cancels the job and calls `drop_ahead` before any slice. A
  path in the ahead map is a hit and `make` is not asked, so without
  this a fill replaced under its id would show its old outline.
- `begin_frame` records which map serves the frame, once. At the commit
  the ahead level becomes current, the level left becomes kept, and the
  old kept level is retired after the commit succeeds (`commit_flat`'s
  promise on errors stands [R, `layer.rs` 620-629]).
- **Budget** (Q5): bytes left ÷ (frames left − 1), at most 10% of the
  median of the caller's last five frames, less their slices. The layer
  has no clock: it gives the frames left, the caller the time.

### 4. The lender

- One long-lived thread of the embedder's, joined when the window or
  stage is dropped, never by a frame. Spinext's crates gain no thread.
- **Any core** (Q3): no frame waits, the bits are the same, and three
  times the work [M ratio, `research/spinext-paced-frames.md`] fits
  every row of the Summary but the last two. No class above utility.
- **No thread** (Q4), or a lender that has panicked: submit fails and
  frames are today's. Flattening in slices on the frame's thread is not
  offered (design/018 (c): 24 ms added to the frames before).
- One job at a time per layer; two layers queue. One scale per layer
  is assumed, as today.

### 5. Memory and what a wrong guess costs

- **Mechanism.** One ahead level. Uploaded, it stays until the level
  changes or `drop_ahead`: a crossing to it makes it current; any other
  change of level, a return to the kept one included, marks it dropped
  and the caller releases it over the next frames. A second target in
  the same band is flattened ahead but not uploaded (uploading it would
  make the peak below the rule). The heap cap counts results not yet
  uploaded and stops the job (Paris: 10.2 MB of points, about 13 of
  records [C, `core/flat.rs` 29-48, 608-639]); design/027's cap and
  design/018's kept level are untouched.

- **Arena** [C, `spinext-metal/src/flat.rs` 313-319, 374-378]. Lasting:
  three levels live, Paris 27.3 MB, inside today's 32 MiB; two swings in
  one band add nothing. Peak: a jump while an ahead level is held
  uploads a fourth, 37.9 MB, so the arena doubles to 64 MiB for good
  (24.7 MB and no growth with design/027). In general one level above
  today's peak, so at most one doubling.
- **Frame's thread:** poll, slice, submit, cancel and bounded drops. A
  later flush may compact (17 MB copied, 1 to 2 ms [I]) as after any
  crossing. **Lender:** one level's work per start.
- **Release:** every ahead flat leaves by becoming current, `drop_ahead`
  or `take_all_flats` [R, `layer.rs` 768-785]. The lender holds shared
  pointers, never a reference into the scene. A released record stays
  while a queued fill names it [R, `metal/src/flat.rs` 383-386].

### 6. What the crossing still pays (outward, ms)

| Row [M shares, I ms, PF3; 027's split] | No 027 | 027, new paths | 027, shown before |
|---|---|---|---|
| today's frame | 72.8 [M] | 58.4 to 61.5 | 41.3 to 49.2 |
| `flatten` + `validate_flat`, moved by flattening ahead | 23.7 | 15.2 to 17.2 | 6.8 to 10.7 |
| copy + inserts, moved by uploading ahead | 20.5 | 14.6 to 15.7 | 5.9 to 9.9 |
| left, by these rows | 28.6 | 28.6 | 28.6 |
| left, by the returning block | 21.7 [M] | | |

- "New paths": only view B was shown, so 21,124 curve-free paths are
  made with the 14,744 curved ones [C, design/027]. "Shown before" is
  its best case. The 7 ms between the last two rows is the 4.7 in no
  row and the waiting.

### 7. The timing group

Group `level-ahead`, opt-in, Paris at 1280 × 800, levels kept 2; the
setting from one constant, so `compare` judges two builds.

- **`through`** carries the stop: a smooth zoom through one edge each
  way at 1, 3, 5 and 10% a frame, with the real thread, trigger and
  budget rule; also a zoom that drifts, and "zoom in, pan, zoom in".
  Rows: the longest frame; the median of the ten before.
- `ready`, `uploaded` (`ahead0`'s kinds, the ceilings); `cancel` (the
  frame of a cancel and of a `drop_ahead`); `wrong` (a jump the other
  way with an ahead level held, and a return to the kept level with
  one held); `approach`
  (steady zoom frames with the lender working).

### Amendments

- design/012 "Threads for flattening": the embedder's lender runs them
  between frames; no deadline, since no frame waits. design/017,
  design/018 2 (a): three maps, one choice a frame; 2 (c) replaced.
  design/027: `take_all_flats` returns current, kept, ahead, shared,
  retirees; a curve-free flat uploaded ahead is shared at once.
- For the owner: D-40 (a lent thread no frame waits for may use any
  core); D-57 as D-93 left it and D-125 ("drop the multithreaded
  flattening") narrowed to flattening inside a frame.

## Steps

Tests first (their own agent); `check.sh fast`; one mutation caught.

| Step | Does | Must pass |
|---|---|---|
| la0 | `ahead0` and design/027's verdict | *uploaded* within 3 ms of the returning crossing, else nothing is built. Without 027: *flattened ahead* 15 ms shorter (its own rule). With 027 that rule does not apply |
| la1 | `spinext-retain`: setting, trigger, frames left; and, with 027 or after la3, the ahead map, `upload_ahead`, `drop_ahead` | `flat_layer_ahead.rs`; every existing test unedited |
| la2 | the demo: lender, job, handover; the slices with la1's map | bytes equal on and off under the scripted lender, on `cpu`, `simd`, `metal` |
| la3 | the group; judged run, 16 a side; report; then the window | "Predictions" |

Without design/027, la1 to la3 run twice: flattening ahead, judged,
then the upload on the owner's word.

## Predictions

Judged against the same sequence with the setting off; `through`
crosses at norms 2 and 0.5, not yet measured.

| Row | Predicted | False if |
|---|---|---|
| `through` 3%, longest frame, both halves | within 4 ms of the median of the ten before | more than 8 ms above it: ends the design |
| `through` 3%, flattening ahead only, no 027 | 21 to 27 ms shorter | under 15 shorter |
| `through` 10% | between the 3% row and today's | above today's by more than 1 ms |
| `through`, median of the ten before | up to 10% above steady zoom | more |
| `approach`, `cancel`: longest frame | under 1 ms above steady zoom | over 2 ms |
| `wrong` | the cold crossing's time, plus under 3 ms | more |
| every `bench` and `bench-second` block, setting off | no verdict | slower, established and repeated (D-66) |
| bytes of every check frame | equal | any difference |
| arena after `through` without a jump | today's capacity | larger |

## Testing plan

- **Scheduling is the test's.** The lender is a trait in the demo; the
  scripted one makes the next k paths on the calling thread when told.
  Every test and check frame uses it, but one that asserts bytes only.
- **Bytes:** one sequence of views (in, out, a reversal before and after
  an edge, a jump, a pan while zooming out) with the setting off, then
  on with the lender run to nothing, one chunk, half, all, and all then
  cancelled: frames equal on `cpu`, `simd` and `metal`.
- **Stale results:** a jump with another level ready; a cancel, then a
  job the other way whose predecessor's chunk arrives late; an instance
  inserted in mid-job; an error result: today's bytes and `refused`.
- **Trigger:** each row of section 1's table; a rotation at fixed scale
  starts nothing; a tremble of ±3% about −1, −0.75 and −1.25 starts at
  most one job; Paris's home view at rest and nudged starts none.
- **Incomplete level:** a drift and "zoom in, pan, zoom in" under the
  scripted lender: a second job is submitted, no path is made or
  uploaded twice, and the crossing misses nothing in view.
- **Changed scene:** a fill replaced under its id after an upload shows
  its new outline at the crossing; the ahead map is dropped first.
  `upload_ahead` of a path already held, in the target's map or shared,
  uploads nothing and leaves live and hole words as they were.
- **Memory:** two swings in one band leave the arena's capacity; live
  and hole words by hand after a cancel, a drop, a jump and a clear.
- **Budget rule:** frames of 25 ms on an 8.3 ms display get slices.
  Existing tests that change: none. Protected files: none.

## Portability notes

- Core-portable: trigger and maps are layer policy, no thread, no clock.
  The lender is the embedder's. Forma is untouched.
- Assumed of this Mac [I]: a free core; memory shared with the GPU (an
  upload is a copy); an efficiency core a third as fast. Vulkan (D-103):
  same interface; without shared memory a slice is a staged copy, not
  sized here. A phone: lead times and caps are open. Nothing measured.

## Alternatives considered

- **Draw the old level past the edge.** Inward R19b's G2 refuses it [R,
  `core/flat.rs` 770-775]; outward the frame that changes level would
  depend on the thread, so two runs would differ.
- **Other level steps** (each crossing still whole; golden frames
  change); **flattening on the GPU** (a `SPEC.md` rule and a 39 to 46 ms
  frame, `research/spinext-gpu-flattening-findings.md`).
- **The lender builds the arena's words**, or **the arena never grows
  for a level ahead**: both change the renderer's interface.
- **A hint from the embedder:** for animations; later.

## Open questions, approval, not known

- **Open questions introduced:** a hint for an animated zoom or a jump;
  the two caps' figures.
- **Approval covers:** la0's rules; la1 to la3 in the order the two
  results give; the amendments; the predictions and stops. Not: the
  setting's default outside the demo's window, `SPEC.md`.
- **Not known:** the miss's split (`ahead0`); Paris's counts at norms 2
  and 0.5; what a working second core and a shared allocator do to the
  frame; how often real zooming turns or jumps; design/027's verdict.

## Appendix: the slices

- **Cost.** Upload and insert: about 2 ns a byte [I: 20.5 ms over
  1,277,120 segments]. The demo keeps a running figure.
- **Size.** A level is 10.6 MB without design/027, 7.7 with it for new
  paths, 4.7 for paths shown before [C]. The cap on a 25.3 ms frame is
  2.5 ms, 1.27 MB: 8.4, 6.1 and 3.7 slices.
- **Lead.** 0.75 ln 2 ÷ ln(1 + rate) frames, two of them for the submit
  and the first chunks. The Summary's shares are (frames − 2) × 1.27 MB
  over the level's bytes; its crossing figures are section 6's "left"
  plus the share not uploaded of "copy + inserts".
- **Other.** At 4 ms a frame the cap is 0.4 ms, 200 KB. A slice that
  grows the arena copies the buffer, 1 to 2 ms [I], as the crossing
  does today. Paths uploaded ahead get earlier flat ids; pixels and
  raster values do not depend on them.
