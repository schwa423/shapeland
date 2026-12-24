# 031 — Spinext: the next detail level made ahead of the zoom
Status: In review
Answers: none; amends design/017 ("Levels in the layer"), design/018
(section 2 (a) and (c)), D-40 (which cores lent threads may use) and
D-57 (no flattening threads) where "Amendments" says; no `SPEC.md` rule.

## Summary

**A zoom on a large scene shows one long frame each time it passes a
detail level: once per doubling inward, once per factor of four outward.
On Paris that frame is 72.8 or 41.9 ms where its neighbours are 25. The
frame is long because every path in view is flattened, checked and
uploaded inside it. This design does that work before the zoom arrives:
on a thread the embedder lends, as the zoom nears the level's edge. No
pixel changes; a frame never waits for the thread; a guess that is wrong
or late costs what today costs, never more on the frame.**

- **Two steps, each with its own stop.** *1a*: paths flattened and
  checked ahead, handed over at the crossing, which still uploads them.
  *1b*: also uploaded ahead, in small slices on the frames before, so the
  crossing is a frame like its neighbours.
- **What it gains** [I, section 6; the first row is measured]:

  | Paris 1280 × 800, outward crossing, ms | Today | After 1a | After 1b |
  |---|---|---|---|
  | without design/027 | 72.8 | 46 to 52 | 22 to 25 |
  | with design/027, view shown before | 42 to 50 | 33 to 42 | 22 to 25 |

  With design/027 accepted, 1a alone is worth 7 to 11 ms and 1b carries
  the case. Tiger gains at most 1.7 ms on a 4 ms frame.
- **What it costs.** Memory: one more level for the length of an
  approach, 10.6 MB of arena on Paris (4.7 with design/027) and about as
  much of bookkeeping. Steady frames: one poll a frame for 1a; for 1b
  a slice of at most 0.5 ms on the frames of an approach, none when the
  frame before was late. About 450 lines with tests [I].
- **What ends it:** any steady block slower on a repeated run; any
  frame's bytes changed; 1a under 15 ms (5 with design/027) on the
  deciding block; 1b's crossing more than 3 ms above a returning one.

| Question | Pick |
|---|---|
| Q1. Who says where the zoom is going | the layer infers it from the norms it is already given; a hint from the embedder is a later step |
| Q2. When to start | when the zoom enters the last half octave of its level's band, moving toward the edge |
| Q3. Where the work runs | one thread the embedder owns and lends; any core, efficiency cores included |
| Q4. A caller with no thread to lend | gets today's behaviour; no slices of flattening on the frame's thread |
| Q5. 1b's slice | 256 KB of arena a frame (about 0.5 ms), skipped after a late frame |
| Q6. What is dropped first under a cap | the level made ahead, then the kept level, then design/027's shared paths |
| Q7. Build order | 1a, judged, then 1b; both after design/027's verdict |
| Q8. The stops | as "What ends it" |

## Terms

design/017's, design/018's and design/027's terms stand. Added: **norm**,
‖M‖_F of the frame's largest transform, the number `begin_frame` takes;
**band** of a level ℓ, the norms it serves, (ℓ/4, ℓ]; **approach**, the
frames from the start of work ahead to the crossing or the cancel;
**ahead level**, the one level being made or held ahead; **lender**, the
embedder's thread and its queue; **ready**, a path whose flattening has
come back. Marks: [M] measured; [R] read, file and lines under
`spinext/crates/`; [C] computed; [I] inferred. "The findings" is
`research/spinext-cpu-frame-cost-findings.md`; PF3 is
`spinext/reports/second-loop-profile-2.md` (one run). Figures are Paris
at 1280 × 800 on one M1 Max, from the raw table `j7-direct` unless said.

## Context

- A cold crossing costs 68.1 ms of CPU against 18.7 for the same view
  with its level held; inward 38.2 against 11.1 [M]. The difference is
  the miss: `flatten` 20.5, `validate_flat` 3.2, the copy into the arena
  10.8, the layer's inserts 9.7 [M shares, I ms, PF3].
- The layer already keeps the level it left (design/018 (a)), so a
  reversal is short. It makes nothing before it is asked: `make` runs
  inside the request that misses [R, `spinext-retain/src/layer.rs`
  100-114; `spinext-timing/src/demo/frame.rs` 1083-1088].
- design/018 (c) left flattening ahead unbuilt: outward the paths are
  hard to predict, on the render thread it only moves the cost, a wrong
  guess wastes work. (b), threads inside the crossing frame, gained 10%
  and was dropped (D-125) for a cost on steady frames that came from
  cutting the placing loop in two, on frames where no thread ran.
- So: **the placing loop is not touched, and no frame joins a thread.**
- design/027 (shared levels) is being timed. Accepted, a path without
  curves is never made again; on Paris that leaves 14,744 of 50,620
  paths and 576,658 of 1,277,120 points for a new level [C, design/027].

## Goals / Non-goals

Goals: the crossing frame no longer than a returning one where the guess
holds; every frame's bytes equal to today's for the same views; steady
frames unchanged outside an approach; memory bounded; valid with and
without design/027. Non-goals: the first frame of a scene; a jump of the
view in one frame; the first preparation; clipped fills; any rule of
`spinext-core`; the renderer's interface.

## Design

### 1. What predicts the next level

**Conclusion: the layer's own rule, asked one step ahead. No model of
gestures.**

- `begin_frame` is a pure function of the norm and the two held levels
  [R, `layer.rs` 517-537]. For a zoom that moves smoothly the next level
  is therefore known: inward, 2ℓ; outward, the level the rule returns
  for a norm just under ℓ/4, which is ℓ/4 or a held ℓ/2 [C].
- **The trigger** (Q2), in octaves below the band's top (0 at ℓ, −2 at
  ℓ/4): work for the inward level starts when the norm is above −0.5 and
  rose over the last two frames; for the outward level when it is below
  −1.5 and fell. It is cancelled when the norm passes −1.0 the other
  way. Start and cancel are half an octave apart, so a pinch that
  trembles makes a level once, not once a frame.
- If the rule's answer is a level already held (the kept level, on a
  reversal), nothing starts.
- **Lead time** [C]: half an octave is 35 frames at 1% a frame, 7 at 5%,
  3.6 at 10%. The work is 23.7 ms of one performance core for all of
  Paris (6.8 to 10.7 with design/027), about three times that on an
  efficiency core [M, `spinext-paced-frames.md`: 2.5 to 3]. On Paris
  frames of 25 ms it is ready within three frames on any core.

| Motion | What happens | Cost against today |
|---|---|---|
| steady zoom in or out | ready before the edge | crossing short |
| a pinch that reverses inside the last half octave | level kept ahead until −1.0, then dropped | memory for those frames; lender's time once |
| a pinch that reverses after the crossing | the kept level serves (design/018) | none |
| a fling, 10% a frame or more | ready in part; the rest is flattened in the frame | between today's frame and the short one |
| a jump past a band in one frame | no guess | today's frame |
| zoom out with a pan | paths outside the predicted view miss | those paths, as today |

- **Which paths.** The caller chooses: the layer does not know the
  view. Inward, the paths in view now contain those in view at the edge
  [I]. Outward, the caller culls against the view scaled to the edge's
  norm about its centre (at most 1.41 times wider), with its guard
  rectangle. With design/027 on, only paths with curves.
- **The bound on a wrong or late guess.** On the frame: nothing; a path
  not ready is flattened in the frame exactly as today, and the lender is
  never waited for. On the lender: at most one level's flattening per
  entry into a trigger zone. In memory: section 5's cap.

### 2. Step 1a: flattened ahead, uploaded at the crossing

**Conclusion: the only code that changes on the frame's thread is the
`make` closure, which runs only for a path the layer does not hold.**

- **`spinext-retain`, no thread.** New setting
  `Layer::set_level_ahead(on: bool)`, default off; off, every count and
  byte is today's. `Layer::ahead_wanted(&self) -> Option<f64>`: after a
  commit, the level section 1's trigger asks for, `None` when off,
  cancelled or held. It reads the last two norms `begin_frame` was given.
- **The job.** A list of (path, the caller's shared pointer to its
  geometry, fill rule), the level, and a generation number. The lender
  runs `CheckedFlat::new(flatten(path, rule, level))` for each, both pure
  and in `spinext-core` [R, `spinext-core/src/flat.rs` 238, 676, 967],
  and sends results back in chunks of 512 paths. It checks a cancel flag
  between paths.
- **The frame.** At the start of a build the demo takes whatever chunks
  have arrived (it never blocks) into a vector indexed like its resolved
  instances. In `make`, a ready path is taken from the vector; otherwise
  `flatten` runs as today. `request_flat_checked` already refuses a
  witness whose level is not the frame's [R, `layer.rs` 108-112].
- **Order is today's.** Uploads happen at commit in request order
  [R, `layer.rs` 642-652], so flat ids, arena offsets, tables and bytes
  equal a frame with nothing made ahead.
- **Left in the crossing:** the upload and inserts, 20.5 ms without
  design/027, 5.9 to 9.9 with it [I, PF3 and design/027's split].

### 3. Step 1b: uploaded ahead in slices

**Conclusion: a third map in the layer, filled a slice a frame, which a
crossing to its level makes current as a reversal does today.**

- `Layer::upload_ahead(r, level, flats, budget_bytes) -> usize`, between
  frames: `upload_checked` for ready paths until the budget is spent;
  they enter an ahead map with their bytes summed apart. The renderer's
  interface is unchanged: `upload_checked` and `release_flat` exist.
- **At the crossing.** `begin_frame` records which of the three maps
  serves the frame, once; the request reads that choice instead of
  comparing levels per miss as it does now [R, `layer.rs` 556-559]. A
  path in the ahead map is a hit; one not yet uploaded is handed over as
  in 1a. At commit the ahead level becomes current, the level left
  becomes kept, the old kept level is retired: today's cold crossing,
  less its uploads.
- **The slice** (Q5). Upload and insert cost about 16 ns a stored
  segment [I: 20.5 ms over 1,277,120]; 256 KB of arena is 32,000
  segments, about 0.5 ms. Paris takes 42 slices without design/027, 19
  with it. A zoom of 1% a frame gives 35 frames; a faster one finishes
  the rest at the crossing, as 1a.
- **A frame rate near its limit.** The caller passes the budget, and 0
  when its last frame ran past its interval: the layer has no clock.
  0.5 ms is 2% of a steady Paris frame (25.3 ms) and 6% of an 8 ms
  frame that just fits 120 Hz, hence the late-frame rule.
- **The arena grows inside a slice** when it is full: a new buffer and a
  copy of the old one [R, `spinext-metal/src/flat.rs` 313-319, 516-521],
  16 MB or more on Paris, a millisecond or two [I]. Today that copy
  falls in the crossing frame. `la4` reports it; if it shows, the slice
  that would grow is deferred to the crossing.
- **Ids differ from today's** (paths are uploaded earlier), so tests that
  pin flat ids pin them per setting; pixels and raster values do not
  depend on ids.

### 4. Where the work runs

**Conclusion: one long-lived thread the embedder owns; Spinext's crates
gain none (D-40 stands on that).**

- The demo creates the lender with its window or stage: a thread, a job
  queue, a result queue. It is not scoped to a frame and is never
  joined by one, unlike h3's.
- **Efficiency cores are fine here** (Q3): no frame waits on the result,
  the output is the same bits on any core, and section 1's lead times
  hold at three times the work. D-40's expectation that lent threads
  avoid efficiency cores is narrowed to threads a frame waits for. The
  lender asks for no quality-of-service class above utility.
- **No thread to lend** (Q4): the setting stays off and frames are
  today's. Slicing `flatten` onto the frame's thread is not offered: it
  adds the miss to the frames before (24 ms over the approach) and wins
  only if the hitch matters more than the mean; design/018 (c) refused
  it and nothing since changes that.
- **The frame's thread pays, in 1a:** one non-blocking read of the
  result queue a build and one comparison in `ahead_wanted`. What a
  busy second core does to the frame is not known; `approach` measures it.

### 5. Scene changes, release, memory

- **A scene replaced** (`Stage::clear`, a reload): the generation number
  rises, the cancel flag is set, results of an older generation are
  dropped on arrival, and `take_all_flats` returns the ahead map's flats
  with the others. `forget_all` drops them unreleased, as it does the
  rest [R, `layer.rs` 768-785, 886-898].
- **A path added:** not in the job; it misses at the crossing and is
  flattened there. **Dropped:** its result is never asked for; in 1a it
  is freed with the vector at the crossing or the cancel; in 1b its flat
  is retired with the ahead level or, having become current, with that
  level as today.
- **A path edited under the same id** is the caller's fault today as
  well: a level's map would serve the old one. The contract is
  design/027's: an id names one content until the layer is cleared. A
  caller that edits bumps the generation.
- **No use after release.** The lender holds shared pointers to the
  geometry it reads, never a reference into the scene. A flat in the
  ahead map is named by no queued fill until its level is the frame's.
  Retired, it is tagged and released by `release_due_flat` like any
  other; its words become holes until the arena compacts [R,
  `spinext-metal/src/flat.rs` 376, 591-598].
- **No leaked arena space.** Every ahead flat leaves by one of three
  doors: it becomes current; it is retired at a cancel, a cap, or a cold
  crossing to another level (retired before that crossing uploads); or
  it is returned by `take_all_flats`. A test counts live and hole words
  after each.
- **How much.** 1a, on the CPU heap until the crossing: 8 bytes a point
  and about 0.3 KB a path [I, design/018]: Paris 10.2 + 15 MB, or 4.6 +
  4.4 with design/027. 1b, in the arena: one level, 10.6 MB (4.7).
  The arena's peak is already three levels, at a cold crossing's commit,
  and its capacity never shrinks (design/018 (a)); 1b holds that peak
  for the approach and does not raise it [I].
- **The cap** (Q6): `set_level_ahead` takes a limit in bytes, 16 MB
  assumed as in design/027. A job stops producing at the limit and what
  is ready stays usable. Under pressure the ahead level goes first (it
  has drawn nothing), then the kept level, then shared paths.

### 6. What the crossing still pays

| Row of the miss, ms [M shares, I ms, PF3] | Without 027 | With 027, all curve-free held |
|---|---|---|
| `flatten` | 20.5 | 5.4 to 9.3 |
| `validate_flat` | 3.2 | 1.4 |
| moved by 1a | **23.7** | **6.8 to 10.7** |
| the copy into the arena | 10.8 | 3.1 to 4.9 |
| the layer's inserts | 9.7 | 2.8 to 5.0 |
| moved by 1b as well | **44.2** | **12.7 to 20.6** |
| not in a row | 4.7 | 4.7 |

- One run's shares; a fit of the two cold blocks (34 ns a segment, 120
  ns a path [I, the findings]) puts the inserts lower. `ahead0` decides.
- What stays in every case: placing and rasterizing every shape, since
  every raster key carries the view's matrix: the returning crossing's
  21.7 ms (19.2 inward) [M].
- **With design/027 and without.** The design does not depend on it: the
  job is whatever the caller lists. What changes is the size of the job
  (14,744 paths for 50,620), the lead needed (a third), 1a's gain (7 to
  11 ms for 24), the memory (under half), and the cap's order (Q6).

### 7. The demo and the timing group

- `Stage::set_level_ahead(on)`, kept across a renderer switch as
  `set_levels_kept` is. The window turns it on after `la5` passes;
  `bench-second` and every existing stage keep it off.
- **Group `level-ahead`**, opt-in, Paris and Tiger at 1280 × 800, levels
  kept 2. Its stages take the setting from one constant, so `compare`
  judges two builds on the same blocks. Kinds, each beside the existing
  cold and returning crossings in one run:
  - `ready`: the job finished before the timed crossing (1a's best).
  - `uploaded`: also uploaded (1b's best).
  - `late`: half the chunks arrived.
  - `wrong`: the ahead level made, then a crossing the other way.
  - `approach`: a steady zoom frame while the lender works.
  - `approach-slice`: the same with a slice in each frame.
- The first two are `spinext/steps/ahead0.md`'s kinds (a probe).

### Amendments

- design/017 "Levels in the layer": add "a level may be made before a
  frame asks for it (design/031); it is held apart and draws nothing
  until `begin_frame` chooses it".
- design/018 2 (a): three maps, one choice a frame. 2 (c): replaced by
  this design. `take_all_flats`' order: current, kept, ahead, shared,
  retirees.
- D-40: lent threads a frame does not wait for may run on any core.
  D-57: "no flattening threads" becomes "none inside a frame".
- design/015, design/012, the `Renderer` and `FlatRenderer` traits:
  nothing.

## Steps

Each: tests first (their own agent), then the build; `check.sh fast`
every stage 0; one mutation of the builder's own caught and restored.

| Step | Does | Must pass |
|---|---|---|
| la0 | the probe `ahead0` (exists as a brief) | its own rules; nothing merged |
| la1 | `spinext-retain`: the setting, the trigger, `ahead_wanted`; no map yet | new `flat_layer_ahead.rs`: the trigger over scripted norms (section 1's table, row by row); off, every existing test unedited |
| la2 | the demo: lender, job, chunks, generation, the vector, `make` | frames, raster values, flat ids and `SecondBuilt` equal with the setting on and off under the scripted lender ("Testing plan"), on `cpu`, `simd`, `metal` |
| la3 | group `level-ahead` with `ready`, `late`, `wrong`, `approach`; judged run; report | "Predictions", 1a's rows |
| la4 | `spinext-retain`: the ahead map, `upload_ahead`, the cap, the map chosen once a frame; the demo's slices | pixels and raster values equal on and off; arena words live and holes as counted by hand after cancel, cap, cold crossing elsewhere and clear |
| la5 | kinds `uploaded`, `approach-slice`; judged run; the window; report | "Predictions", 1b's rows |

la4 starts only if la3 holds and the owner says so.

## Predictions

Paris 1280 × 800, `frame_wall`, judged, 16 runs a side.

| Row | Predicted | False if |
|---|---|---|
| `ready`, outward, without 027 | 46 to 52 ms (21 to 27 less) | under 15 ms less, or not established |
| `ready`, outward, with 027 on, view shown before | 7 to 11 ms less | under 5 ms less, or not established |
| `ready`, inward | 11 to 15 ms less (4 to 6 with 027) | under half the low figure |
| `late` | between `ready` and the cold crossing | above the cold crossing by more than 1 ms |
| `wrong`, and the crossing after it | the cold crossing's time | more than 1 ms above it |
| `uploaded`, outward and inward | within 3 ms of the returning crossing (21.7; 19.2) | more than 3 ms above it |
| `approach` | under 0.3 ms above the steady zoom | slower, established and repeated (D-66) |
| `approach-slice` | 0.4 to 0.7 ms above the steady zoom | more than 1 ms above |
| every `bench-second` and `bench` block, setting off | no verdict | slower, established and repeated |
| bytes of every check frame | equal to the setting off | any difference |
| arena capacity after the group | that of the cold blocks | larger |
| lender's time for one Paris level | 24 ms on a performance core (7 to 11 with 027) | over 40 (over 18) |

A failed first or second row ends 1a and with it the design, unless
`uploaded` in the probe stands more than 15 ms below `ready`, in which
case the owner decides whether 1b is built on 1a's code. A failed
`uploaded` row ends 1b and leaves 1a. A slower steady block, repeated,
removes whichever step brought it.

## Testing plan

- **Scheduling is the test's, not the clock's.** The lender is a small
  trait in the demo: submit a job, take ready chunks, cancel. The real
  one is a thread. The scripted one runs on the calling thread when the
  test says so: `run(k)` flattens the next k paths and queues their
  chunks. Every test and every check frame uses the scripted lender; the
  thread is used by the window and by `approach`.
- **Pixels identical** (la2, la4): one sequence of views (in, out,
  reverse inside the trigger zone, reverse after the crossing, a jump, a
  pan during a zoom out) drawn with the setting off and then on, with
  the scripted lender run to each of: nothing ready, one chunk, half,
  all, all and then cancelled. Frames byte for byte equal on `cpu`,
  `simd` and `metal`; in 1a flat ids and the flat store's hash equal as
  well; in 1b pixels and raster values.
- **One test with the real thread:** the same sequence, the frames
  equal whatever arrived; it asserts bytes, never timing.
- **Trigger** (la1): scripted norms for each row of section 1's table;
  a tremble of ±3% about −0.5 starts one job; a level already kept
  starts none.
- **Release** (la2, la4): a clear in mid-job drops late results (a
  result of the old generation delivered after the clear changes
  nothing); a path dropped from the scene is never uploaded in 1a and is
  retired with its level in 1b; live and hole words by hand; the cap.
- **Existing tests that must change: none.** The setting is off wherever
  they build a layer or a stage. **Protected files:** none;
  `spinext-core` is not edited.

## Portability notes

- **Core-portable:** the trigger and the maps are layer policy, pure
  logic with no thread and no clock. The lender is the embedder's; on
  Fuchsia it is a thread of the compositor's own choosing. Forma is
  untouched: nothing here is inside a renderer.
- **Assumed of this Mac** [I]: an idle core is nearly always free; CPU
  and GPU share memory, so an upload is a copy into a buffer the GPU
  reads in place; an efficiency core is about a third as fast.
- **Vulkan** (D-103): the renderer's interface is unchanged, so the port
  sees uploads at other times and nothing else. Where memory is not
  shared an upload is a staged copy with its own command, and a slice
  then has a GPU cost this design has not sized.
- **A phone:** fewer large cores, small ones five or more times slower
  [I, not measured], so lead time is the open figure; the frame's thread
  may itself be throttled, which makes moving work off it worth more
  (`spinext-paced-frames.md`). Memory is tighter: the cap is the knob. A
  performance hint session should name the render thread, not the
  lender. None of it is measured.

## Alternatives considered

- **Draw the old level past the crossing while the new one is made.**
  Inward it breaks the flattening rule: R19b's G2 refuses a placement
  whose norm exceeds the level [R, `flat.rs` 770-775], because a curve's
  segment count was chosen for that level; one octave past, the
  deviation from the true curve is up to twice the rule's bound [I: the
  count goes as the square root of the level]. Pixels would differ from
  `cpu` and `simd` at the rule's level, and by an amount that depends on
  when a thread finished. design/018 kept every frame inside its bound
  (2 (a), "Why the two conditions") and did not offer this. Outward
  nothing is broken, since a finer level is always allowed and costs
  only segments; but which frame changes level would then depend on the
  thread, so two runs would not draw the same bytes. Refused for that.
  A fixed wider band outward (ℓ/8) is deterministic and is the next
  entry.
- **Other level steps.** Finer (√2): each crossing still makes every
  curved path, twice as often. Coarser inward (×4) or a wider band
  outward: half the crossings, up to twice the segments on steady frames,
  and every golden frame at the affected norms changes. A change to
  design/017's Q5, not to this design; it does not shorten the frame
  that remains.
- **Flattening on the GPU.** Needs a whole-number flattening rule in
  `SPEC.md` and leaves a 39 to 46 ms frame
  (`research/spinext-gpu-flattening-findings.md`). 1b reaches 22.
- **Threads inside the crossing frame** (D-125), **slices of flattening
  on the frame's thread** (section 4): refused there.
- **The embedder states the motion** (a velocity, or a target level).
  Better for an animated zoom whose end is known, and no help for a
  pinch, which the norms already describe. Left as a hint to add when a
  client has such an animation (Q1).

## Open questions introduced

- OQ: a hint from the embedder for an animated zoom or a jump, and
  whether a scene's first frame can use the same lender.
- OQ: the ahead cap's figure, with design/027's.

## Questions for the owner

The Summary's table, with what each pick gives up:

- **Q1.** Inference needs two frames of motion before it starts; a jump
  is not helped.
- **Q2.** Half an octave means work started on a pinch that then stops
  short: memory held until the pinch backs out by another half octave.
- **Q3.** D-40 is narrowed. On an efficiency core a fling is more often
  late.
- **Q4.** A single-threaded embedder gains nothing.
- **Q5.** 0.5 ms on up to 42 frames before a crossing, against one
  frame of 20 ms more.
- **Q6.** A capped scene loses the short crossing first.
- **Q7.** If design/027 is refused, 1a is the larger step; if accepted,
  1a mostly exists to carry 1b.
- **Q8.** 15 ms is `ahead0`'s figure; 5 ms with design/027 is half of
  1a's low estimate.

## What approval covers

Steps la1 to la3 as written, the amendments' wording, the predictions and
what ends the design. la4 and la5 after la3's report and a second word.
Not: the setting's default in any client but the demo's window, the cap's
figure, any change to `SPEC.md` or to the level steps.

## Not known

- How the miss divides between flattening and uploading: one profile
  run and a two-block fit disagree; `ahead0` measures it.
- What a working second core does to the frame's own time.
- Lead times on any machine but this one.
- How often real zooming reverses inside the trigger zone.
- Whether the arena's growth inside a slice shows as a hitch.
- design/027's verdict.
