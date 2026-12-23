# Review of design/025 (one slot a frame when a frame issues several renders)

Reviewed: `design/025-spinext-frame-slots.md` at `a72fd21` (Status: Draft, 375 lines), against
`spinext/steps/d025.md`, design/014, design/019, design/021, design/022 as amended by D-114,
design/023, design/024 section 2, the Vulkan findings (VF), and the code of `spinext-metal`.
Reading and small CPU models only; nothing built, timed or run on a GPU. Marks: [R] read at the
place cited; [C] computed here; [I] inferred here. A bare line number is the design's; "`renderer`
N" is line N of `spinext/crates/spinext-metal/src/renderer.rs`.

## (a) Verdict

**Ready after listed fixes: 6 must-fix, 8 should-fix.** The idea is sound: a slot is already a list
of table sets, sets need no kernel change, the frame of one render keeps its path, and no existing
test has to change. No pick is overturned.

The faults: the first page's gain comes from a model that puts the wait in the wrong place;
`begin_frame` waits too early and its wait is lost from the log; a third wait inside a frame is not
named; and three details of the slot's state, as written, allow an unguarded read or write.

## (b) Must fix

### M1. The gain on the first page is not the gain of removing this wait (24-30, 284)

Evidence. The model of `review-024.md` spreads the CPU's 3 ms evenly over the renders and waits
*before* each render's CPU work. I reproduce its 5.5 and 6.0 that way [C]. In the code a render
does its CPU work first: the flush, `frame_tables` and the place items (`renderer` 2905, 2929,
2934) come before `free_frame_slot`, which is in `issue` (3031) [R]. After the wait there is only
the writing of the tables and the encoding.

With the wait where it is, 4 ms of GPU, 0.3 an image and 0.1 ms of CPU after each wait [C]:

| k | CPU in the closing render, before its wait | Slot a render | Slot a frame |
|---|---|---|---|
| 1 | any | 4.3 | 4.3 |
| 2 | 0.3 ms | 4.6 | 4.6 |
| 2 | 1.0 ms | 5.2 | 4.6 |
| 2 | 1.5 ms | 5.7 | 4.6 |

At k = 1 the GPU draws the image while the CPU encodes the closing render, so nothing is lost
unless that encoding takes longer than the image. At k = 2 the loss is the closing render's CPU
time beyond the images' GPU time. Q5's rule (all fills first) moves CPU work ahead of the first
render, which shrinks the loss further. With the frame's GPU time varied by ±60%, k = 1 does gain:
4.32 against 4.64 [C]. So prediction 2 probably fails at k = 1 on a steady stream. Its "false if"
is also ambiguous ("not below 1.00 at either").

Text for 24-28: "What it is worth [C, a model, not a measurement]: on a steady stream, nothing at
k = 1 and, at k = 2, the closing render's CPU time beyond the images' GPU time (4.6 against 5.2 ms
a frame at 1.0 ms); more when frame times vary, and most at many images, where the CPU is held
through all but the last. `review-024.md`'s 5.5 and 6.0 put the wait before a render's CPU work;
the code has it after."

Prediction 2: "`frame_wall`, begun frame over none: not established above 1.00 at k = 1;
established below 1.00 at k = 2 on a stream whose closing render takes at least 1 ms of CPU before
its slot. False if either part fails in two comparisons (D-66)." The owner should see that the case
for the design is k ≥ 2 and uneven frames, not 20% at one image.

### M2. `begin_frame` should not take the slot; the first render should (121-124, 216)

Evidence, two faults with one fix.
- **It waits earlier than today.** Today the wait comes after the fills' CPU work. Section 4 has
  the caller call `begin_frame`, then queue all fills, so that work moves behind the wait. In the
  model with varied GPU time and 3.8 ms of CPU, a begun frame with *no* image runs 4.47 ms against
  4.08, and k = 1 runs 4.62 against today's 4.64: the gain is gone. Taking the slot after the fills
  gives 4.09 and 4.32 (three seeds agree within 0.05) [C]. An effects crate begins every frame, and
  most miss nothing, so this would slow ordinary frames.
- **Its wait is lost.** `reclaim` counts into `frame_log.waits`, and every render starts with
  `self.frame_log = FrameLog::default()` (`renderer` 2886) [R]. The wait at `begin_frame`, and an
  abandoned frame "counted in the frame log", are erased by the first render. `waits_made` covers
  only the render call (2847). Predictions 1 and 4 and f2 would read 0 whatever happened.

Text: "**`begin_frame`** opens the frame and never waits. The frame's first render with a damaged
tile takes the slot, in `issue`, where a render takes it today: the one possible slot wait of the
frame, counted in that render's log." In section 2: "`slot_waits` and `set_waits` are kept a frame,
from `begin_frame` to its close, in a log of their own that a render does not reset;
`FrameLog::waits` stays a render call's." Change 31-32's "at `begin_frame`", 141, and 230-233 to
match.

### M3. A third wait inside a frame: a due compaction (17, 36-41, 153, 286)

Evidence. A flush that is not early compacts when its group made no early flush (`renderer` 1787),
and a due compaction alone makes a flush, with no fill queued (1905-1908). It first waits until
every unlearned raster is complete (`settle_for_compaction`, 1914) [R], which includes the ones the
frame's own first render just wrote. Two ordinary sequences reach it with every fill queued first:
- the caller releases a raster between two renders of the frame, and the fold makes the holes exceed
  the live size (`batch.rs` 1422);
- the frame's fills were flushed early and a release inside the group made a compaction due. The
  first render leaves it "to the next group" (design/019 section 5), which is now the *same frame's*
  second render.

So "that render carries the one flush and the others none" is false, and the wait is neither a slot
wait nor a set wait, so neither counter shows it.

Text, section 2: "**Compaction.** In a begun frame only the first render's group may compact. A
compaction that falls due later stays due for the next frame's first group, where design/019 would
have put it. The pool's peak may rise by a frame's entries." Add to f1 and f2: "a release between
two renders of a begun frame, making a compaction due, adds no wait." Add a counter or say that
`FrameLog::waits` minus the two is the rest.

### M4. The slot's busy-until must be set at every commit, not at the close (113-114, 128-131, 168, 172)

Evidence. `reclaim` returns at once, without waiting, when `busy_until` is `None` (`renderer` 535)
[R]. If an open slot holds none until the closing render:
- `wait_all` does not wait for the frame's image renders. `sort_alone` (5244) and the stages below
  `Stages::Place` (3028) then write the sort's buffer from the CPU while the GPU reads it, and
  `skip_stat` reads counts still being written.
- **A closing render may have no value.** With no damaged tile it issues nothing (2915) and its
  token's `value` is `None`; `wait` then waits only for `earlier`, collected from slots with a
  busy-until (1479-1486) [R]. An image can be remade while the frame's own damage is empty, so "that
  value covers every image render of the frame" (173) fails: the caller returns with the slot's
  tables and images in use.

Text: "Each render of the frame sets the slot's `busy_until` to its value at commit; an open slot
is never chosen for another frame. A render with no damaged tile takes no set and commits no render;
as a closing render it closes the frame at the last value committed, and its token's `earlier` holds
that value. `wait_all` on an open slot waits, checks its sets and leaves the frame open."

### M5. The error word and the token's guard belong to a set (158-161, 183-184, 198-199)

Evidence. `RenderSet` as given has `value` but not `unread` or `generation`. Both are a slot's today
(`renderer` 442-445, 1498) [R].
- **Reuse at the bound.** Past 64 sets a render rewrites a set's counts buffer in the middle of a
  frame. A token of that set's earlier render compares the *slot's* generation (1093), finds it
  unchanged, and reads the counts of another render, perhaps while the GPU writes them. The earlier
  render's own word, if its token was dropped, is overwritten unread.
- **`render` as the closing render** reads its own words after the wait and leaves `unread` false
  (3301) [R]; a flag for the slot would then hide the image renders' words, or hide this one's.

Text: "`RenderSet { instances, groups, passes, used_passes, value, unread, generation }`. A set is
reclaimed as a slot is today, at the slot's reclaim or at its reuse inside a frame: wait for its
value, check its error words if unread, raise its generation."

### M6. f2's must-pass has a wrong count and no hook that could show it (260)

Evidence. 65 image renders and the closing one are 66 renders on 64 sets: two are over the bound, so
two reuses, not one. `FrameLog::waits` counts only waits that blocked, so even that number depends on
the GPU's speed. No hook holds a slot. `hold_early_set` only makes a guard refuse; it does not make a
wait block, so its copy for a slot makes `begin_frame` pick the other one and proves nothing about
today's count [R, `renderer` 1833, 5063].

Text: "`hold_frame_slot(i, held)`: a held slot is passed over as busy. With one held, k = 1, 2 and 63
make 0 set reuses and no reclaim after the frame's first; k = 64 and 65 make 1 and 2 reuses, each one
wait made, blocked or not. That a slot a render waits where this does not is shown in the model
(f1), where completions are delivered by the test."

## (c) Should fix

**S1. The bound of 5 is measured against the wrong thing (202-205, 287).** A blurred subtree is not in
the closing render, only its image is. A frame that is one blurred node has one instance in its
closing table and everything in a fragment, so "at most 5 times the closing render's tables" can fail
by any factor. Backdrop regions are also left out: each draws what is beneath it once more, up to 4
regions [R, design/022 section 6]. And a set keeps the largest table it ever held, doubled. Text: "at
most 5 times the tables of the same scene drawn without effects, and 4 more where backdrop regions
overlap, before doubling." Prediction 5 against that baseline, bytes *written* a frame; bytes *held*
reported.

**S2. Early chains do change when fills are queued between renders (146-148, 371-372).** The rule is
settled by reading. Each render closes the group, so the next group's first early flush wants early
set 0 again. If the frame's first group still runs it, the guard refuses and defers the whole group
(`renderer` 1838) [R]. No wait and no wrong byte, but design/019's overlap is lost from the second
group on, and those fills go to sets 0 and 1. Say so; it is a second reason for Q5's rule. Drop the
item from "Not known", and give f1 the case.

**S3. The probe's stage samples are a slot's (273-275).** There is one sample buffer a slot
(`renderer` 5592), and `complete(slot)` assumes one open entry a slot (5743) [R]. An image render
would overwrite the samples or leave an entry open. Text: "image renders are recorded without stage
marks, or a set has its own sample buffer; an entry names slot and set."

**S4. "Amends nothing approved" (6).** design/014's per-buffer table says `issue` sets a slot's
busy-until and one render uses it; M3 narrows design/019's rule on compaction. Name both. design/021
says `spinext/TRACE.md` lists every slice and argument and a test holds the code to it, so section
5's two arguments and the `begin_frame` slice change that file. No step does this. Put it in f2, or
after design/021's t3.

**S5. f1 must add no variant to `Event` or `Guarded`.** `timeline_model.rs` matches every `Event`
without a wildcard (905-996) and checks `Guarded::Frame(i)` with i < 2 (931); both timeline tests
read `frames()` as two values [R]. Text: "a set's write is logged as `Guarded::Frame(slot)`;
`Model::frames` keeps its type; set reuse has records of its own."

**S6. f3 needs code the design does not name (261).** Nothing in the tree renders to an image, so the
stream is a new workload in `spinext-timing`. Say its scene, sizes, where the CPU time falls (M1
turns on it) and that it is opt-in, so no block list changes. Its GPU time is on top of the ordinary
blocks'; the 15 minutes should be split.

**S7. Say that `Blur` waits for f2 built, not for approval (72).** design/024 asked for "written and
approved before"; what e6 needs is the calls.

**S8. Q5's rule has more support than the text claims (373-374).** Under D-114's (A) a fragment's
fills are "the frame's own" [R, design/022 section 4's table], so they are known before any render.
Path-caster shadows are fills at another scale, also known then. Say this in section 2, and keep "may
be known only after a pass" for kinds not yet designed.

## (d) Notes

- **N1.** "Ten small buffers a pass" (189) is eight on the default path: `model_keys` and
  `model_records` are made only below `Stages::Place` [R, `renderer` 453-468].
- **N2.** In the model a steady stream of 17 renders waits 16 or 17 times a frame, the head's
  included [C]; "15 times or more" and "up to 16 inside" are fair.
- **N3.** Dropping sets unused for 64 frames (205-206) has no test and no question. Test it, or
  leave it out until bytes held are measured.
- **N4.** A fill over the piece capacity still waits for its own command buffers inside the render [R,
  `renderer` 42-45]. In a begun frame that wait also spans the images before it. One line.
- **N5.** On Vulkan the tables are only written by the CPU, so a Pixel 10 can use its coherent,
  uncached memory; the flush at 246 is needed only for cached memory [R, VF 3.6].
- **N6.** `host.rs` and `mod.rs` in `spinext-timing` (271-272) use "frame slot" for a pacing slot;
  they are unrelated and can leave the list.
- **N7.** `gpu_error_word.rs` imports `SLOTS` and names `frame_slot.unread = true;` in a "mutation
  checked" comment. The test stands; the comment goes stale once the flag moves to a set.
- **N8.** OQ-60 is not in `plan/open-questions.md` (it goes from 59 to 61); add it on approval.

## (e) Checked and found right

- **The wait removed exists:** two slots; the first free one, else the oldest after waiting for it;
  uploads and passes take none [R]. Only its place in the frame is misjudged (M1).
- **design/016 and design/019's waits,** which the writer had not read in full. design/016 is the
  second preparation and has no frame wait. design/019 adds none: an early flush is guarded and never
  blocks (I9), and its sets are apart from slots. The one consequence missed is compaction (M3).
- **The staging sets.** The third flush in flight waits. With fills queued first, two sets are enough:
  a begun frame's slot is free only once the frame two before is complete, its flush included.
- **A frame of one render** is today's path if `sets[0]` exists from the start: same buffers, bytes,
  command buffers, and wait in the same place. The set index is the only addition.
- **Growth.** A `Persistent` is replaced, never resized, and command buffers retain what they use
  (`commandBuffer()`, not the unretained form) [R, `kernels.rs` 580]. Growing one set touches no
  other. The shared GPU-written buffers may also grow between two renders of a frame, as between two
  frames today; their contents are not kept.
- **Order and values:** one queue, values in commit order; `wait_until(v)` waits for everything up to
  `v`, so the closing value does cover the image renders when there is one.
- **Existing tests.** My own search gives the same eight files of `spinext-metal`. None needs an edit,
  given S3 and S5. `FrameLog` is built by no literal, so new fields are safe.
- **Numbers.** 48 and 32 bytes (`layout.rs` 269, 317); 16 effects, 4 regions, depth 4; one render and
  m + 2 passes under (A); 0.80 and 0.78 follow from the quoted model; 64 sets cover the allowances, as
  shadows are a render a page and not a shadow.
- **design/023** does say "lists a frame slot", and a set holds those lists equally well. OQ-54,
  OQ-58 and the Vulkan table's first three rows agree with their sources.

Not checked: any behaviour on a GPU, the 150 lines, the 15 minutes, and how much CPU a real closing
render takes before its slot, which decides M1. An existing trace or profile of `render_call` split at
`issue` would answer that before f3.

# Second pass

Reviewed: the revised text at `8dde3fb` (408 lines), only where it changed, against the code, design/019
and the tracer's branch `spinext-trace`. Reading only. Line numbers are the revised design's.

**Verdict: ready after three fixes (P1 to P3); P4 to P7 are smaller.** M1, M2, M4 to M6 and S1 to S3,
S5, S7 and S8 are carried in correctly. What is left of M3 is P3, of S4 is P2, of S6 is P4.

## Must fix

**P1. Q7's second trigger cannot be read before f2, and would fire on harmless waits (297-298, 387).**
"Blocked slot waits in its frame log" needs `slot_waits`, which f2 builds. Until then there is only
`FrameLog::waits`, one render at a time, with set and compaction waits in the same number. And at k = 1
a GPU-bound stream shows a blocked wait every frame and loses nothing (the design's own table, 32).
Measure the loss: the GPU idle between a frame's last image render and its closing render, from
`RenderTimes::gpu_start` and `gpu_end`, which exist [R, `renderer.rs` 5453].
Text: "or e6's first animated run, with two or more images rendered a frame and frames in flight,
shows the GPU idle for 0.5 ms° or more in the median frame between its last image command buffer
(render or pass) and its closing render."

**P2. The tracer's two arguments contradict "no existing test changes" (8-9, 252-255, 283, 302).**
`render_call` is a slice of the harness, which does not know a slot [R, `spinext-trace`,
`bench_blocks.rs` 592]. The renderer's own slice after the slot is taken is `encode`, and
`gpu_trace_sites.rs` 74 pins its arguments to `passes` alone; `render_paths` (534) pins the slices, so a
new one breaks it too. `TRACE.md` is also not on `spinext` yet.
Text for 252-255: "**The tracer (design/021)** is not changed here. The frame's log and f1's model show
which render waited; a `slot` and `set` on the renderer's `encode` slice need an edit of
`gpu_trace_sites.rs` and are asked for apart." Drop `TRACE.md` from 8-9 and from f2 (283).

**P3. "Only the first render's group may compact" needs a sharper boundary (185-189, 282).** The rule
itself holds, see below. Two gaps:
- "First render" is defined at 137 as the first *with a damaged tile*. A render without one still
  flushes and closes its group [R, `render_stages`: the flush precedes the damage test]. Keyed on the
  slot's sets, the next render could compact and wait for that flush.
- An early flush with k = 0 in a later group also compacts (`early_flush` passes `k == 0`), and the
  guard refuses the whole group when a due compaction would wait (`renderer.rs` 1839-1841) [R].

Text: "In a begun frame only the first group closed by a render call that flushes may compact, whether
or not that render has a damaged tile; a render refused by validation closes none. In a later group
neither an early flush nor the render compacts, and the early guard ignores a due compaction."
Add both cases to f1.

## Should fix

**P4. The image stream does not fix what decides prediction 2 (287-293, 318).** "An existing ordinary
block's frame" is not named. Prediction 2 needs a frame that is bound by the GPU *and* has 1 ms of
CPU before the closing render's slot; if the chosen one has not, the prediction says nothing. And
`frame_wall` in the harness ends after the token's wait [R, `paced.rs`], which this stream does not make.
Text: "two named blocks, one whose closing render takes at least 1 ms before its slot and one under
it, both with more GPU than CPU time a frame; if no block qualifies, f3 says so and prediction 2's second
part is reported as not tested. `frame_wall` is here the time from one frame's start to the next's."

**P5. Two predictions fail f4 or flicker as written (319, 321).** `waits` counts waits that blocked, so on
a stream with frames in flight it follows the GPU's speed. Text for 3: "`waits` on blocks whose caller
waits, `waits_made` on the image stream". Prediction 5 has no row: no step draws nested fragments or
backdrop regions, and f4 fails without one. Text: "checked by e6's counters, not at f4", or drop it.

**P6. The frame's log has no stated life (193-197).** Say: "It is zeroed by `begin_frame`, readable after
the close until the next one, and covers render calls only." Also say at 161-165 that a slot's reclaim
makes one wait, on its busy-until, and then checks each set; a wait a set would raise `waits_made`.

**P7. Small.** 40: the CPU before the slot is `frame_tables` *and* `place_items`, two slices [R,
`spinext-trace`]; name both at 296, and leave the flush out. 395: "the two amendments" are three at the
top, two once P2 is done.

## Checked and found right

- **The compaction rule against design/019, and the pool's growth.** Its invariant I11 (a compaction only
  in a group's first flush) still holds; the new rule only narrows it. Holes do not grow without bound: a
  compaction due when a frame starts is always taken by that frame's first group, by its first early flush
  if that need not wait, else by the render, since a refused guard leaves the group with no early flush. So
  it is late by at most one frame that renders, and "by a frame's entries" (189) is fair. It keeps
  today's cost: with frames in flight that first render waits for the frame before.
- **`hold_frame_slot`.** With one slot held, a slot a render would reclaim the other at every render, so
  "no reclaim after the frame's first" can fail. The counts 0, 1 and 2 at k = 63, 64 and 65 are right.
- **Busy-until at every commit** makes the closing token's `earlier` right without new code.
- **Q7's pick** is sound: `Blur` is correct on a slot a render, and f1 costs no GPU time.
