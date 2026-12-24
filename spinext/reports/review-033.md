# Review of design/033 (less CPU work in a frame that remakes many shapes)

Reviewed: `design/033-spinext-frame-cpu.md` at `c0f25b4` (In review, 531 lines), by
`spinext/steps/r033.md`, against design/015, 017, 018, 019, 031, 032, the findings
(`research/spinext-cpu-frame-cost-findings.md`), `cpu-savings-1.md`, the recorded tables, the code of
`spinext-cpu1` at `9bf5f8e`, and cpu2's uncommitted diff. Reading and arithmetic only; nothing built,
tested or timed. Marks: [R] read, lines under `spinext/crates/` on `spinext-cpu1`; [M] measured,
committed; [C] computed here from committed tables; [I] inferred here. "Line n" is the design's.

## Verdict

**Not ready: 3 must-fix, 8 should-fix, 7 small.** S is sound and its 6.3 ms are really there. I found
no use after release, and "same ids, queue, chains and pool layout for a waiting caller" holds. But:

- **M is very unlikely to pass its own rule on today's tree** (M1) [I]: the work it deletes lies behind
  the GPU on the very row that judges it. It has to come after S, not beside it.
- **An empty frame panics** as the calls are specified (M2).
- **More existing tests break than the one named**, and the approval text forbids touching them (M3).

F1 and half of F2 are already on record (S1), and M can delete more than it claims at no cost (S2).

## Must fix

### M1. M is hidden behind the GPU on `zoom`, so its rule very likely fails (lines 274-283, 351, 380-384, 402-404)

- M's work is the end of commit (`finish`), after the batch call and so after the first early commit.
  From that commit on, the GPU sets the pace of a steady Paris frame.
- Side A of `j7-direct`, `zoom` 1280 × 800 [M]: `early_bubble` 13.42, `gpu_flush` 7.06, `early_window`
  6.51. The render call returns at 19.93; the flushes end at 20.48 at the earliest [C]. `gpu_gap` is
  0.05: the render was already queued when the last flush ended. The same holds for `rotate` and
  `fracpan`, and by 2.3 ms at 2048 × 2048 [C].
- So making the CPU's tail shorter moves the render call earlier into a wait; `frame_wall` stays [I].
- **cpu1 has already run this experiment** [M, `cpu1-A` and `cpu1-B`, `zoom` 1280 × 800]:

| | `early_bubble` | `early_window` | `frame_cpu` | `frame_wall` |
|---|---|---|---|---|
| A, work before the first commit | 13.42 → 11.92 | 6.51 → 6.55 | -1.5 | 25.83 → 24.06, established |
| B, mostly work after it | 13.46 → 13.26 | 6.58 → 6.08 | -0.7 | 25.61 → 25.52, not established |

- Lines 37-40 record B's result but not its cause. F4 does not protect against it either.

*Fix.* Say that M helps `frame_wall` only where the CPU is the longer side after the first commit. With
S the first commit moves into the loop and the steady zoom becomes such a frame [I]. So: S first, M
after it, judged against S; if S is dropped, M is dropped or judged on `frame_cpu` as cpu2's items
are. "S and M are independent" (line 382) goes, and Q3 should say that it depends on Q1.

### M2. A frame that requests nothing panics at commit (lines 132-134)

"A frame is streamed from its first `request_streamed`", and `commit_streamed` panics on a frame that is
not. When every instance is culled, no request is made [R, `demo/frame.rs` 1046-1048, 1172-1175], and
the demo then calls `commit_streamed`. Panning the scene out of view would stop the demo. Today that
commit retires every held raster [R, `layer.rs` 356-357].
*Fix.* `commit_streamed` panics only on a frame holding a request made by the older calls; a frame
without requests may be ended by any commit. Add the case to N1 to N5 and to fc2-t.

### M3. Existing tests that S and M break are not listed, and the approval excludes them (lines 371-376, 390, 513-519)

S:
- `spinext-timing/tests/gpu_trace_renderer.rs` 264-265 requires a slice
  `.../commit/layer_commit/rasterize_checked_all` in `bench-second`; a streamed frame makes no such call.
- `spinext-metal/tests/gpu_trace_sites.rs` 86-108, 127 holds the renderer's rows of `TRACE.md` to a
  list written in the test, all under `layer_commit`, `render_call` or `frame`. Any row added under
  `place_instances` fails it. (`trace/tests/names.rs`, the "names test", needs no change.)

M:
- The oracle's order is in two places, not one statement: the stale list (545-549) and `take_all`
  (197-202), which `clear` compares id by id (978-983) before every scripted kind (1055).
- It holds its rasters in a map alone (183-184), so request order needs a new field there.

fc3:
- `EARLY_SETS` = 5 fails three cases of `spinext-metal/tests/gpu_early.rs`: every early set written
  (1501, 1659, 1979), `early` equal to `EARLY_SETS` in a group of four (1512), and the fifth trigger
  deferred (1961-1994).

*Fix.* List each by file and line under "Amendments" and in the approval text, or the steps stop where
line 518 says they must.

## Should fix

### S1. F1 and half of F2 are on record; the design waits for them and reasons from two chains (lines 197-203, 205-213, 348-349, 529)

- **F1.** `gpu_flush` less `early_window` is how long the flushes run past the render call's return, at
  least: 8.85 - 3.10 = 5.75 ms on `crossing-back-in` [C, `j7-direct`]. That passes "2 ms or more".
- **Chains.** `runs.tsv` has them per block (items `chains`, `early`): `crossing-back-in` 3 and 3 at
  1280 × 800, 5 and 4 at 2048 × 2048; every steady Paris kind the same [M]. So "two chains", "or one
  chain" and the "Not known" entry on 2048 × 2048 are out of date.
- With three chains the first closes between a third and a half of the **piece bound** [C]. What stays
  open is where that is in the loop. F2 counts drawn shapes, while 30,028 of the frame's 50,620 loop
  steps are culled; no slice shows where those lie. Say so, or add an argument to the early `flush`.
  *Fix.* Fill in F1 and the counts now; no known Paris frame then needs fc3 to start.

### S2. M keeps 50,620 probes that need not exist, and rejects the mark that would remove them (lines 252-254, 276, 290-297)

A held key is requested in the new frame exactly when some request found it held: a request probes the
held map unless its key is already in the frame's index [R, `layer.rs` 329-333, 546-550]. So the
frame's hits **are** the held keys to keep. With M's list, a hit knows its position. At commit, mark
those positions from the wants, then retire every unmarked one: no hash and no probe, no caller's
promise, no new call, and nothing to undo after a failure.

The frame-wide mark is rejected at "0.6 ms", which is the lookups alone; the retire probes sit in M's
2.7 [R, the findings, "Inside the build"]. Its likeness to o2 is weak too: o2 made four hashes of a key
one, while this drops an access to a table of several MB. The rejection can stand, since it needs a
promise from the caller, but on that ground and with the walk taken by the above.

### S3. The base figures of cpu1 are not what the design says (lines 64-65, 397-399)

All three cpu1 runs have `fe03a13` as side A, and the B sides `ea935af` and `6df14ed` are children of
`fe03a13` [R, `runs.tsv`, `git log`]. They were not timed "against the commit before", as
`cpu-savings-1.md` says. So "after step cpu1 a steady zoom takes about 20 ms" is no measurement: A alone
gives 18.9, B alone 19.9, all three were never timed. P1's base of 18.8 is B's side alone; A's is 19.2.
*Fix.* Correct the report. Time the tip once, or state P1 as a difference from its own side A.

### S4. S's drop rule leaves out the rows S changes most (lines 221-227)

It names `zoom`, `rotate`, `fracpan` and Tiger. It does not name Paris's cold crossings, where uploads
now lie between the fills, nor `crossing-back-out`, nor `crossing-back-in` at 2048 × 2048. Take
M's wording: any `frame_wall` row of `bench-second`.

One thing can move there. Whether the arena is compacted is decided at the first flush by holes against
live words [R, `spinext-metal/src/renderer.rs` 2021-2032, `flat.rs` 376-378]. Today all of the frame's
uploads are live by then; streamed, about a third are. A cold crossing that follows another can so copy
the arena where today it does not [I]. Pixels are safe. Line 191's list and P3 should name the arena.

### S5. fc3's place in the rules contradicts itself (lines 222-227, 349, 393)

S below 2.0 ms is not kept. fc3 is built when S is "kept or short by its rule" and "must add 1.0 against
S alone". If S gives 1.5 and fc3 adds 1.0, is the pair kept? Say: fc3 on a short S is judged as the pair
against the commit before S, at 2.0 ms.

### S6. A failed frame can stall for about a second (lines 171-187)

`release` of a queued fill searches the queue, removes from its front and rebuilds the open chain from
**every** queued fill [R, `renderer.rs` 1965-1986, 2874-2892]. Today a failed commit never does that
to placed fills, because the batch checks them all before it queues one (3944-3956). Streamed, up to a
chain is queued when a frame fails: about 17,000 fills on a Paris zoom, so about 1.4 × 10^8 visits and as
many moves of 96 bytes. That is near a second [I]. `abandon` followed by `Stage::build`'s releases does
the same.
*Fix.* State it, or drop the queued ones together with one rebuild. Test the count of visits.

### S7. A failed frame leaves design/019's group open (lines 179-187, 440-442)

The group closes only at a flush that is not early [R, `renderer.rs` 1879-1893]. After a frame that
failed behind k early flushes, the next frame starts at set k. It has 4 - k early flushes left, may not
compact, and its `FlushLog` includes the failed frame's. After four the next frame streams nothing. The
caller also did not wait for the failed frame, so it is no "waiting caller" in the next one. Pixels are
safe. "What remains after an undo" omits this, and the amendments omit design/019 section 5.

### S8. Two test statements cannot be met as written (lines 445-446, 145-147)

- "A commit of a frame no larger than the last allocates nothing": `Committed::rasters` is a new vector
  at every commit [R, `layer.rs` 409], and the batch returns another. Say "no map".
- `rasterize_checked` must have no `scope!`: a slice a shape is 50,620 in a thread's buffer of 65,536
  events, against a test's limit of 300 a frame (`gpu_trace_renderer.rs` 36, 226). Say so in the text.

## Small

1. **Passing the renderer in.** `full` is shared with the first preparation, whose renderer is only a
   `Renderer`, possibly `dyn` (`frame.rs` 747-755), and the commit closure already borrows it. The loop
   and the closure cannot both hold it. State the shape `full` gets; h3's lesson depends on it.
2. **F4** includes the placed list's second copy, which cpu2 deletes: read it on a tree with cpu2.
   **F1's two readings** differ by the wake-up, 0.3 ms: pick the second (last flush's end).
3. **cpu2** (lines 66-67) did not build the frame's copy or the joint release (`PROGRESS.md` 1258).
4. **M's memory**: about 24 MB against 27 at the commit's peak, but some 5 MB more between frames [C].
5. **"65 to 81%"** (line 74) covers other frames; the four in this table give 66 to 72% [C].
6. **`take_all`, `forget_all` under M** must empty the held index with the list. Give it a mutation.
7. **Images and blurs**: one line that S does not meet them. Their callers use no `Layer`
   (`cards/play.rs` 531-538), and the layer's frames have no paints (`frame.rs` 1265).

## Checked and found right

- **The arithmetic.** Every row of the table at line 77 is `j7-direct` side A; the waits recompute to
  1.1, 0, 6.3 and 1.7.
- **The 6.3 ms are waiting, not missing input.** On `crossing-back-in` the paths are held and the arena
  is ready; a chain needs only its own fills. The GPU has 10.4 ms of work and starts at 7.4. P1's range
  agrees with three chains [C].
- **Same ids, queue, chains and pool layout** for a waiting caller without prepared misses. T1 looks
  only at the open chain. The guard only polls. Nothing in the loop learns or folds, so the pool's
  estimated end and its growth do not follow GPU timing (`renderer.rs` 1917-1942, 4017-4028;
  `batch.rs` 1397-1447, 1545-1555). An empty `rasterize_all` does make T2 (3749-3766).
- **Release while a chain runs.** An in-flight raster becomes a pending release and folds once learned;
  a compaction settles first, and only in a group's first flush.
- **A flat released before its chain has run.** The words become holes. Uploads only append, and a
  growth or compaction goes to a new buffer while the command buffer keeps the old (`flat.rs` 306-407,
  503-528, 591-598). A queued fill keeps its path's record.
- **Every way out of `full`** after the first request (a missing anchor, NaN, `offset_i32`, a window
  clip, a group clip without points, a closure, the commit) reaches `request_streamed`'s undo or
  `build_with`'s `abandon` (`frame.rs` 821-824). A second `abandon` does nothing.
- **M after a failure.** Wants are resolved only after the last call that can fail, so the held list and
  index cannot disagree after a failed commit, an `abandon` or a key wanted twice.
- **`cpu` and `simd`** lose nothing: `simd`'s batch is a loop over single fills (`spinext-simd/src/lib.rs`
  313-322). `layer_model.rs` compares sets, as said.
- **6a, 6b, 6c rejected**: sound; no `bench-second` row can show them. **design/031, 032**: no
  conflict; uploads stay in request order and a marked flat is still shared at commit.
- **A hit's extra load** is weighed honestly.

## Not checked

- What the call a shape costs the loop, and whether the GPU slows between chains: only fc2 can say.
- That M reaches the wall once S is in; S6's second; S4's extra arena copy: all inferred, not run.
- Slices of a real trace: none of `bench-second` was found in the repository.
