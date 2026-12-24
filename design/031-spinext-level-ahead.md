# 031 — Spinext: the next detail level made ahead of the zoom
Status: In review
Answers: none. Amends design/012 ("Threads for flattening"), design/017
("Levels in the layer"), design/018 (2 (a), 2 (c)), design/027
(`take_all_flats`' order); asks for D-40, D-57 (as D-93 left it) and
D-125 to be narrowed, as "Amendments" says. No `SPEC.md` rule.

## Summary

**A zoom on a large scene shows one long frame each time it passes a
detail level: once per doubling inward, once per factor of four outward.
On Paris that frame is 74.1 ms (42.3 inward) among frames of 25, because
every path in view is flattened, checked and uploaded inside it. This
design makes the next level from three quarters of an octave away:
flattened on a thread the embedder lends, uploaded in slices on the
frames before. No pixel changes. No frame waits for the thread.**

**What the frame can become** [M, `spinext/reports/level-ahead-probe.md`,
16 runs; the work done ahead is outside the timed frame]:

| Paris 1280 × 800, `frame_wall`, ms | Out | In |
|---|---|---|
| today: all made in the frame | 74.1 | 42.3 |
| flattened ahead, uploaded in the frame | 50.0 | 29.1 |
| flattened and uploaded ahead | 24.0 | 19.9 |
| the same view with its level still held | 21.9 | 19.3 |

**On top of design/027** (shared levels; timed three times, its main row
never formally judged, acceptance the owner's open decision). If it is
accepted, today's frame is its measured one [M,
`spinext/reports/shared-levels.md`]; the floor is taken to be the same
[I, so the gain too: the two were never timed together]:

| With design/027, ms | Its frame | With this design | Gain on top |
|---|---|---|---|
| out, shapes seen before | 43.5 | 24.0 | about 20 |
| out, new shapes | 60.9 | 24.0 | about 37 |
| in, new shapes | 31.4 to 33.7 | 19.9 | about 13 |

So it is still worth building with design/027 in place: the frames it
leaves are 12 to 35 ms above their neighbours (25.6 out, about 19 in),
and this design brings each down to them. Flattening ahead
alone would give about half of each gain [I] and leave a hitch.

**How much of it a zoom gets depends on its speed** [I from the rows
above; outward, the full lead, lender on a performance core]:

| Zoom a frame | Frames of lead | Slice, ms a frame | Uploaded at the edge: no 027 / 027 new / 027 seen | Crossing frame, ms, same three |
|---|---|---|---|---|
| today | | | none | 74.1 / 60.9 / 43.5 [M] |
| 1% (a doubling in 1.8 s) | 52 | 0.5 | all / all / all | 24 / 24 / 24 |
| 3% (0.6 s) | 18 | 1.7 | all / all / all | 24 / 24 / 24 |
| 5% (0.36 s) | 11 | 2.5 | 84% / all / all | 28 / 24 / 24 |
| 10% (0.18 s) | 5 | 2.5 | 34% / 46% / 76% | 41 / 34 / 26 |
| 20% | 3 | 2.5 | 8% / 11% / 19% | 48 / 41 / 32 |
| a jump in one frame | 0 | | none | today's |

- The measured frames are the bench's jump between norms 4.26 and
  1.065, not an edge a zoom crosses. A zoom that starts nearer the edge
  falls down the table the same way.
- **Two motions gain less:** a zoom that turns round after an upload
  (flattening ahead only: 50.0 ms without design/027), and a scene that
  changes every frame (nothing).
- **Cost on the frame's thread:** in an approach, a slice of at most
  10% of the frame's own recent time, and a submit and a cancel of
  constant size; otherwise one comparison a frame. A turn wastes one
  level's flattening on the lender, at most once per half octave.
- **Cost in memory:** a third level held from the first approach in a
  band until the level changes: Paris 27.3 MB of arena for 16.6 (about
  18 for 14 with design/027), up to 23 MB of results on the heap while
  they wait, and an arena that may end one doubling larger (section 5).
- **Order.** Both halves are built and judged as one step: flattening
  ahead alone leaves 50.0 ms outward, twice its neighbours, and about 34
  to 43 with design/027 [I]. The owner's word on design/027 comes first, since
  it sets what the lender makes and which rows are judged.
- **What ends it:** a zoom through an edge at 3% a frame whose longest
  frame is over 8 ms above its neighbours, or under 10 ms shorter than
  with the setting off; a steady block slower on a repeated run; any
  frame's bytes changed.

| Question | Pick | Gives up |
|---|---|---|
| Q1. Who says where the zoom goes | the layer infers it from the norms it is given | a jump is not helped; a hint for animations is left open |
| Q2. When to start | three quarters of an octave from the edge, moving toward it; nothing in the half octave between | most zooming holds a third level; a turn after an upload gets half the gain |
| Q3. Where it runs | one thread the embedder owns, any core | D-40, D-57 and D-125 narrowed; on an efficiency core 20% a frame is late |
| Q4. No thread to lend | today's behaviour | such an embedder gains nothing |
| Q5. The slice | what is left over the frames left, at most 10% of the recent frames' time | frames near their limit run up to 10% longer in an approach |
| Q6. Memory | one ahead level, kept until the level changes; results on the heap capped at 32 MB (assumed) | the arena may double once more, for good, without design/027 |
| Q7. Order | one step, after the owner's word on design/027 | no half is judged alone |
| Q8. Stops | as above | |

## Terms

**Norm**: ‖M‖_F of the frame's largest transform, what `begin_frame`
takes. **Band** of level ℓ: (ℓ/4, ℓ]. **Position**: log₂(norm/ℓ), 0 at
the top to −2. **Lender**: the embedder's thread and its queues. Marks:
[M] measured; [R] read, under `spinext/crates/`; [C] computed; [I]
inferred. "The probe": `spinext/reports/level-ahead-probe.md`.
Figures: Paris 1280 × 800, one M1 Max, 16 runs.

## Context, goals

- Of the 52.2 ms an outward crossing costs above the same view with its
  level held, flattening and checking are 24.2, the copy into the arena
  and the layer's inserts 26.0, and 2.1 remain; inward 13.2, 9.2 and
  0.6 of 23.0 [M, the probe].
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
| turns round after an upload (a nudge in past −0.75, then out past −1.25) | the second level is flattened ahead, not uploaded: 50.0 ms for 24.0 without design/027 [M]; accepted, section 5 |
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
- **With design/027**, if accepted, in D-121's automatic form (the
  layer finds curve-free paths itself): the lender mirrors which paths
  are shared,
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
  offered (design/018 (c): 29 ms added to the frames before [M, the probe]).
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

### 6. What the crossing still pays

| ms | Out, no 027 [M] | In, no 027 [M] | Out, 027 seen | Out, 027 new | In, 027 new |
|---|---|---|---|---|---|
| today's frame | 74.1 | 42.3 | 43.5 [M] | 60.9 [M] | 32.6 [M] |
| moved by flattening ahead | 24.2 | 13.2 | about 9 [I] | about 18 [I] | about 7 [I] |
| moved by uploading ahead | 26.0 | 9.2 | about 10 [I] | about 19 [I] | about 5 [I] |
| left | 24.0 | 19.9 | 24.0 [I] | 24.0 [I] | 19.9 [I] |

- The design/027 columns take its measured frame, assume the same
  floor, and split the difference as the outward and inward rows
  without it split. "Seen": 14,744 curved paths are made; "new": 35,864
  outward, 5,836 inward [M counts, `spinext/reports/shared-levels.md`].
- A frame lasts as long as its GPU work once the first commit is made
  (same report, `in-cold`; `spinext/reports/cpu-trace-paris.md`: 8.1 of
  19.3 ms of the returning frame is waiting), so CPU time moved out
  after that commit does not all show. The measured rows include this;
  the inferred ones may be high by a few ms.

### 7. The timing group

Group `level-ahead`, opt-in, Paris at 1280 × 800, levels kept 2; the
setting from one constant, so `compare` judges two builds.

- **`through`** carries the stop: a smooth zoom through one edge each
  way at 1, 3, 5 and 10% a frame, with the real thread, trigger and
  budget rule; also a zoom that drifts, and "zoom in, pan, zoom in".
  Rows: the longest frame; the median of the ten before.
- `ready`, `uploaded` (the probe's kinds, the ceilings); `cancel` (the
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
The probe's two rules have passed (24.2 and 26.0 ms against 15).

| Step | Does | Must pass |
|---|---|---|
| la1 | `spinext-retain`: setting, trigger, frames left, the ahead map, `upload_ahead`, `drop_ahead` | `flat_layer_ahead.rs`; every existing test unedited |
| la2 | the demo: lender, job, handover, slices | bytes equal on and off under the scripted lender, on `cpu`, `simd`, `metal` |
| la3 | the group; judged run, 16 a side, with design/027's setting as the owner decided it; report; then the window | "Predictions" |

## Predictions

Judged against the same sequence with the setting off; `through`
crosses at norms 2 and 0.5, not yet measured.

| Row | Predicted | False if |
|---|---|---|
| `through` 3%, longest frame | within 4 ms of the median of the ten before | more than 8 ms above it: ends the design |
| the same, against the setting off | out: 50 shorter without design/027; 20 (seen) to 37 (new) with it. In: 22; 13 with it | under 10 shorter outward: ends the design |
| `uploaded`, `ready` | the probe's 24.0 and 50.0 out, 19.9 and 29.1 in | more than 3 ms above |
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
- **Approval covers:** la1 to la3; the amendments; the predictions and
  stops. Not: the setting's default outside the demo's window,
  `SPEC.md`, design/027's acceptance.
- **Not known:** the two designs timed together; the lender's time for
  a level (on the frame's own thread 28.6 ms out, 14.9 in [M, rows
  `ahead_flatten`, `spinext/reports/data/ahead0-2`]); Paris's counts at norms 2 and 0.5; what a working second
  core and a shared allocator do to the frame; how often real zooming
  turns or jumps.

## Appendix: the slices

- **Cost.** Upload and insert: about 2.45 ns a byte [C: 26.0 ms over
  10.63 MB, the probe; as frame time, so I for a slice]. The demo keeps
  a running figure.
- **Size.** A level is 10.6 MB without design/027, 7.7 with it for new
  paths, 4.7 for paths seen before [C]. The cap on a 25.6 ms frame is
  2.5 ms, 1.03 MB: 10.3, 7.5 and 4.6 slices.
- **Lead.** 0.75 ln 2 ÷ ln(1 + rate) frames, two of them for the submit
  and the first chunks. The Summary's shares are (frames − 2) × 1.03 MB
  over the level's bytes; its crossing figures are section 6's "left"
  plus the share not uploaded of "moved by uploading ahead".
- **Other.** At 4 ms a frame the cap is 0.4 ms, 160 KB. A slice that
  grows the arena copies the buffer, 1 to 2 ms [I], as the crossing
  does today. Paths uploaded ahead get earlier flat ids; pixels and
  raster values do not depend on them.
