# Review of design/019 (Draft): a frame's rasterize chains committed early (r019)

Reviewer's pass before the owner reads it. Read only: no cargo, no GPU,
no timing. Tree at `4eb22e2` (crates as `f86083a`); line numbers are
this tree's. pf1 and pf3 are `spinext/reports/paris-profile-2.md` and
`second-loop-profile-2.md`; FS3 is the preliminary probe run.

## Verdict

Not ready for the owner as written; ready after the five Must-fix items.
No unsafe ordering was found: every buffer an early chain shares is
GPU-written and tracked, or CPU-written and guarded by a value.
The gain is overstated: the windows count the flush's own CPU work as
overlap (about 9, 16 and 6 ms, not 13, 20 and 9), so three of the four
falsification lines fall inside the corrected ranges. Two claims are
wrong ("no wait added anywhere", "commit order gives every ordering")
and one decision is missing (what may depend on GPU timing).

Counts: 5 must fix, 10 should fix, 5 minor.

## Must fix

**M1. Summary, section 1's table, "Predictions": the windows include
the CPU work of the flush itself.** The draft takes the whole render
call (6.9 ms full redraw, 5.3 ms retained) as window after T2 and adds
it to every T1 window. pf1 splits that call: `flush_queue` is 5.5 of the
6.9 ms (`write_tables`' staging copies 3.45, `learn_complete` 1.81);
frame tables, place items and encoding are 1.6 (pf1 lines 91-94,
106-109; at 2048 × 2048 3.66, 1.91, 1.69, lines 283-286). pf3: 0.27 own,
1.74 learn, 3.25 "flat rows, chains, encoding, validation, rest" (lines
38-40). Under the design that work runs before each early commit
(`renderer.rs` 1711-1730: tables, encode, commit), not after it. Also
`rasterize_all` validates every fill before queueing any (3278-3280),
so 2.2 of the 16.9 ms precede the first T1. Recomputed from the same
shares, scaled as the draft scales them [I]:

| ms before the frame's commit | draft | recomputed |
|---|---|---|
| full redraw 1280 × 800: T1; T2 | 13; 5.9 | about 9.2; 1.4 |
| full redraw 2048 × 2048: T1, T1; T2 | 20, 14; 6.2 | about 16.4, 10.2; 1.5 |
| retained zoom: first T1; T2 | 8 to 10; 4.5 | about 6 to 6.5; 1.2 to 1.6 |

So: (a) "a full redraw's first chain, cold, is 10.4 to 10.8 ... inside
its 13" fails at 1280 × 800. (b) Spill, with the draft's own chain
times: about 0.6 to 4.7 and 2.9 to 4.8 ms (draft 0 to 0.9, 0 to 1.8);
retained about 2.7 and 11.3 (draft 0, about 8.6). (c) `frame_wall`
after f3 about 54 to 59.5, 63 to 66, 27 to 29, 39.5 to 41 (draft 53 to
56, 60 to 63.5, 24.5 to 27, 35.5 to 37.5): the "shown false by" lines
57.5, 65.5 and 28.5 lie inside these, 39.5 at the lower edge. (d) T2
buys about 1.5 ms, not Q1 (b)'s "1.5 to 3.5 ms per block". **Fix**:
rebuild the table and predictions with `flush_queue`'s CPU before each
commit; name the pf1 and pf3 rows that form each window.

**M2. "Predictions": not refutable as written.** (a) "Today" is one of
two states of the same block in judged tables: `bench` Paris 1280 × 800
zoom reads `frame_wall` 63.3 to 63.9 with `gpu_cb_plain` 13.0 to 13.1
(`vello-scenes`, `h1-bench`) and 66.6 to 66.7 with 15.6 to 16.7
(`q5b-bench`, `h2-bench` and its repeat, 16 runs each). The lines are
absolute, so one build passes or fails by the day's state; the first
chain's "cold" cost is the slow state's (FS3), "Today" the fast one's.
(b) "The onset is ... between 20 and 50 ms with a busy [thread]" leaves
out FS3's Tiger rows: spin, gap 20 ms, 4,142 and 3,732 µs against 1,499
and 1,490 at gap 0 (2.5 to 2.8 times). So "the retained zoom's flush,
11 to 21 ms after the last GPU work, has little ramp today" is
contradicted by rows already in the table. (c) Every chain time used is
FS3's, which the draft calls preliminary; findings section 8 item 1
asks for S1 to S3 before any draft. **Fix**: state each prediction as a
fall against the A side of the step's own `compare`, the state named by
A's `gpu_cb_plain`; quote Tiger's rows; send the design to the owner
after the quiet rerun, without the "if the rerun differs" table.

**M3. Section 2's conclusion, "one queue and commit order give every
ordering needed": not what Apple documents, and unsourced.** The draft
cites `renderer.rs` 30-35 and design/014, which state it unsourced (014
line 150: "The repository states ..."). Apple's `commit()` page orders
only the *start* of one queue's command buffers, and says a commit of a
buffer never enqueued enqueues it then
(https://developer.apple.com/documentation/metal/mtlcommandbuffer/commit()).
What puts a chain's writes before a pass's reads is hazard tracking:
for a tracked resource Metal delays writes until earlier reads finish
and holds later commands until writes complete
(https://developer.apple.com/documentation/metal/mtlhazardtrackingmode);
device-made resources are tracked by default, heaps are not
(.../mtlhazardtrackingmode/default). (Read in the pages'
`tutorials/data/...json` form.) I found no untracked or heap buffer and
no `enqueue()` call in `spinext-metal`, so the argument holds, but it
must be the stated one. **Fix**: "hazard tracking on every shared
buffer, commit order fixing which use is earlier"; list the buffers
(pool entries, row words, headers, `PoolState`, the spare set, chain
scratch, piece keys, the sorter's internal buffers, flat scratch, the
arena) as device-made and tracked; mark "completes in commit order" as
an assumption nothing here needs.

**M4. Section 5 "Waits. None added" and the goal "no wait added
anywhere": false when a release falls between an early flush and the
frame's render.** `fold` sets `compact_pending` when holes exceed live
(`batch.rs` 1413-1421), and live counts learned rasters only
(1360-1362), so releasing last frame's rasters while this frame's are
flushed and unlearned makes a compaction due at once. The render's
`flush_queue` then runs on `compact_pending` alone (`renderer.rs` 1648)
and `settle_for_compaction` waits until the largest ready-at of the
unlearned rasters (2449-2455; `batch.rs` 1442-1448): the frame's own
early flush. Today that render waits for nothing. The bench and the
window release after the wait (`bench_blocks.rs` 520-523, `window.rs`
621-627) and are not hit; a caller that releases before rendering loses
the overlap to a blocking wait counted in `FrameLog::waits`. I9 to I11
do not see it. **Fix**: say so in section 5 and the amended rule 1; add
the case to `gpu_early.rs` and the model; or have the render defer a
compaction whose settling would wait for the same frame's early flush,
a rule the owner must see.

**M5. Missing decision: what may depend on GPU timing.** The guard
("an early set free at one poll") makes each T1's and T2's outcome
depend on whether an earlier command buffer has completed. Today's
`FlushLog`, `FrameLog` and `PoolLog` depend on timing only in `waits`
and in whether staging set 1 is made, for a caller that does not wait.
After f2 these vary run to run: `early`, `early_deferred`, how chains
group into flushes, `command_buffers`, `buffers_created`, flat
`dispatches` (one transform per flush), `PoolLog::grows`. The draft
treats them as fixed: it predicts "`early` 3 and 3 with
`early_deferred` 2", makes both block items, and keeps
`frame_oracle.rs` 889-893 (equal logs of two renderers) because "both
renderers meet the same T1s", which does not give the same outcomes
(whether Tiger's second-preparation bound reaches 2^21 there is under
"Not known"). The gain is two-valued for the same reason: on the
retained zoom at 2048 × 2048, T2 succeeds only if the first early flush
has completed 4 to 5 ms after its commit; when the GPU is slow (the
demo's cold frames, M2's slow state) T2 is deferred, three of five
chains ride with the frame and nothing retries. **Fix**: list what
stays deterministic (rasters, pixels, `fills`, `chains`) and what does
not; make `early` and `early_deferred` rows, not items; state the gain
when T2 is deferred; say what the oracle compares if a T1 can fire.

## Should fix

**S1. Section 1, T1 in `queue_fill`: "before the fill is queued" does
not fit the code.** The fill's piece bound is known only after
`queue_walk_segments` has appended its segments to the queue's list
(`renderer.rs` 1523-1526), which a flush swaps and clears (1744-1747).
Say which: the fill's tail moved after the flush, a flush of a queue
prefix, or a bound taken before the copy. The mutation "T1 after the
closing fill is queued" depends on it. `place_flat` has the bound first.

**S2. Section 1, "the open chain as the plan will cut it": two cases
break the tracker.** A `release` of a queued fill removes it
(`drop_queued`, 2465-2482), so a running sum is stale and T1 can flush a
partial chain: a third case that adds a chain. A fill over the capacity
does not close the open chain in the plan (743-747). State that the
tracker is rebuilt on a drop and skips such a fill, and that a chain
closed by key width (668-673) triggers nothing.

**S3. Q1 lacks the option the numbers favour.** A flush at the end of a
batch call whose queue is over the floor adds the layer's `finish` to
the last flush's window (2.7 to 4.1 ms; pf3 line 35, pf1 lines 78-80)
with no API and no caller, where T2 after the build buys 1.5 ms (M1).
The draft's reason against it (every test's logs) is answered by the
floor, as for `submit()`. Add it as Q1 (d), with its cost: a frame of
two batches may cut one more chain.

**S4. Section 3, Q3: "up to 28 MiB a set" assumes one chain a flush.**
After a deferred T1 the next early flush carries every chain queued
since; the set grows to hold them (1710) and keeps that size (rule 3).
Worst case each early set holds a whole frame's tables, about twice the
draft's figure on a Paris full redraw [I]. Give both in Q3.

**S5. Section 8: `prepare_wall` also stops being comparable.** It is
build plus release (`bench_blocks.rs` 540-543); T1 moves the staging
copies, the encoding and a due compaction's learn (3.45 + 1.81 ms on a
full redraw) from the render call into the build. Steps judged on
`prepare_wall` (design/018's h3, in flight) need to know. Say also
which row holds `submit()`'s CPU.

**S6. Step f1, "existing model tests unedited", binds the model.**
`tests/timeline_model.rs` 903-997 matches `Event` with no wildcard and
954-966 checks every `SetChoice` against sets 0 and 1: a new `Event`
variant does not compile, an early choice reported as `SetChoice` fails
I7. `Model::render` (`model/timeline.rs` 812) names no raster, so I11
cannot be stated; as written it holds by construction and catches
nothing. Decide the model's events here (a `Guarded` variant under
`Event::Write` would pass); drop or restate I11. "The model's I9" for
the busy-set mutation should read I10.

**S7. Section 7, the `flat-metal` blocks.** `FrameChainsBase` runs at
the default capacity (T1 on), `FrameChainsPlus` at a forced one (T1
off) (`flat_metal/chains.rs` 133-156; `workloads/mod.rs` 239-245): the
pair prices one more chain, and after f2 only one side overlaps. The
items `dispatches_*` and `command_buffers_*` (`gpuflat.rs` 381-382)
change on Paris, against "the group sum equals today's count".
`force_piece_capacity` sets a field, no flag (`renderer.rs` 4681-4687):
define "forced". Name the pair's fate.

**S8. Testing plan: three mutations lack a test that can fail.** "An
early flush taking set 0 (the staging case's buffer count)": no listed
case counts the buffers of sets 0 and 1. "Both early sets busy ...
deferred" and "`early` ≥ 2": a Glyph or Line chain runs in well under a
millisecond, so both are races; no hook makes a set busy. "The guard
ignoring a busy early set" must run only where the I2 assertion
precedes the write (debug builds, 1698-1703, or the model); otherwise
kernels read tables being rewritten (`steps/g3.md` 61-65's intent).

**S9. Rule 1's amendment gives no bound.** Say at most one command
buffer per chain plus one for T2, following the piece bound only (D-84).
The cost of a second and third unwaited command buffer is "Not known";
f0 can measure it before f2.

**S10. Alternatives, "A worker thread: D-40".** D-93 (2026-12-21) has
the demo lend two threads; D-40 forbids owned threads, not lent ones.
Say why a lent thread does not carry the staging copies (the renderer
is one thread's: `SharedTimeline` is `Rc<RefCell>`, 856).

## Minor

1. Section 7: `FlushLog` is also built at `batch_hooks.rs` 158-161 (a
   struct update, so new fields compile).
2. Predictions: passes "6.3 to 7.6": the move frame is 6.5 (VS2048
   6,527). FS3's frames after a waited flush read up to 5.7 and 8.7.
3. Context: "the real flush is 13.8 to 14.4 and 21.3 to 22.5" quotes
   the by-stage blocks; FS3's other real blocks read 12.3 to 14.8 and
   19.5 to 24.1.
4. Section 5: an abandoned frame's early rasters, released unlearned,
   are pending and make the next compacting flush wait (014 Q2 (a)).
5. Length, 635 lines. Cut: Context's S1 to S3 figures to four lines
   and a pointer; disagreements 3 and 4 into section 4 and step f2; one
   of section 1's table and the predictions table; the rerun table;
   section 7's test list as a table. About 450 lines.

## Checked and found right

- Code at the lines cited: the frame's command buffer and its flush;
  the bench's and window's order; one commit per frame after the
  request loop (`frame.rs` 1182, `layer.rs` 373, 630-727); every entry
  point queues through `queue_fill` or `place_flat`; batches validate
  before queueing; `release` never flushes; `FlushLog`'s stale comment;
  `flush_no_wait`; the model test's use of `STAGING_SETS`.
- Safety. Staging tables, flat rows, unread counts rows: per set,
  written only when free (1698-1703, 1910-1915). Growth: a GPU copy of
  the whole old buffer (`batch.rs` 1490-1513), headers for every slot
  (1476). Compaction: GPU copy into the spare set, table under its own
  busy-until, refused unless all is learned (1543-1546); the guard keeps
  that from waiting; a cancelled one leaves chains, never an empty
  buffer. Scratch, piece keys, the sorter's buffers: GPU-written,
  replaced when grown. The arena: CPU writes past the used words only,
  compaction into a new buffer (`flat.rs` 591-598). A released raster an
  earlier frame reads; a refused batch or render after an early flush;
  `commit_flat`'s unwind; two renders in flight: as the draft says.
- Byte equality. Greedy cuts depend only on the previous cut, so the
  chains, key widths and inputs are today's; entries are appended in
  chain order, so with one queue the pool layout is too; doubling ends
  at the same capacity; slots are assigned at queueing.
- Data: every VS, VS2048 and FS3 (Paris S1, S2, S3) figure quoted;
  pf1's and pf3's shares; `g0-counts`; Tiger under the floor; the
  quoted statements of designs 007 and 014; D-84, D-93, D-40.
- Rules: no kernel, `SPEC.md` or `COUNTERS.md` change; no dispatch
  count follows fills, paths or segments; test steps first, on a side
  branch; nothing built before approval. Existing `spinext-metal` tests
  that pin command buffers, waits or logs run under one chain or a
  forced capacity: none needs editing if "forced" is a flag (S7).

## Could not check

- Anything on the GPU or by running tests; whether Metal completes one
  queue's command buffers in commit order; how `compare` treats block
  items that differ between runs (M5); Tiger's second-preparation
  bounds in the oracle's and bench's views.
- The recomputed windows rest on pf1's and pf3's shares, which predate
  design/018's steps, as the draft's do; f0's rows would measure them.
- Designs 012, 013 and 017 beyond the lines 019 cites.

## Second pass

Of the revision at `9a01b3b` (520 lines), against the code there.
Nothing run.

**The first pass's items.** M1 fixed (T2's window is the layer's
`finish`, all after `rasterize_all`: `layer.rs` 373-387). M2 partly
(N6). M3 fixed. M4 fixed by a new rule, sound (below). M5 partly (N1).
S1, S2, S3, S5, S6, S7, S9, S10 fixed. S4 partly (N3). S8 partly (N5).

**Must fix**

- **N1. "For a waiting caller all four are fixed before the frame
  starts" (section 2) fails when a release falls between two triggers
  of one group.** The release sets `compact_pending` when holes exceed
  live, live counting learned rasters only (`batch.rs` 1360-1362,
  1413-1421); at the next trigger the guard asks whether `settle_value`
  is complete, and that is the group's own first early flush: GPU
  timing decides `early`, `early_deferred` and the grouping. Nor does
  the text say whether an early flush k ≥ 1 compacts when settling
  needs no wait. No caller in the tree does this (`layer.rs` 653-690;
  `frame.rs` 700-706 takes the rasters first, so `release_due_flat`
  releases flats only; bench and window release after the wait). Fix,
  one sentence: only a group's first flush may start a compaction; an
  early flush k ≥ 1 neither compacts nor is deferred for one. f1
  models it.
- **N2. Tiger at 2048 × 2048 under the second preparation is over the
  floor.** `g0-counts/counts.tsv`, `sum_p`: 648,353 to 651,889 (352,017
  to 353,411 at 1280 × 800); 2^19 is 524,288. So `bench-second`'s Tiger
  zoom there gets one T2 flush of the whole frame, as does
  `gpu_flat_scenes.rs`'s `renderer_tiger_2048x2048`. The predictions
  say "Tiger ...: no early flush; a slower verdict that repeats is a
  fault", quote prepared pieces only, and list these bounds as not
  known. It is FS3's worst gap (3.7 to 4.1 against 1.5 ms). Fix: a row
  for it (`early` 1; a ratio, or "stated, not judged").

**Should fix**

- **N3. Memory: no figure for the worst case.** By design/014 320-323
  (20 bytes a segment, 8 an item, 32 a fill) Paris writes 37.1 MB a
  frame at 1280 × 800 and 43.0 MB at 2048 × 2048; a full chain at 1280
  × 800 is 25.5 MB, as the document says (about 15 MB at 2048 × 2048).
  A waiting caller's sets sum to the frame's tables. "Each set grows to
  a whole frame's tables" is six sets, 220 to 260 MB written, against
  two today (74 to 86), doubling on top. State it, or let a deferred
  flush use sets 0 and 1 only. "About 2 MiB": not checked.
- **N4. A closing flush with nothing queued.** After T2 a `flush()`
  finds an empty queue; today it stores `FlushLog::default()` and
  forgets the last chains (`batch_hooks.rs` 148-153).
  `gpu_flat_scenes.rs` 263-275 (Paris, Tiger 2048) and
  `gpu_flat_bounds.rs` 469-483 (batches of 500, default capacity)
  assert `flat_chains >= 1` after it: they stand only by the group sum.
  Say so in section 7; f0's test pins it. The table's reason for
  `gpu_flat_bounds.rs` is not true of that case. The Summary's "chains
  hold the fills they hold today" contradicts section 1's three cases.
- **N5. Two test cases cannot pass as written.** Equality ("closes
  four chains ... `early` = 4, sets 0 and 1 hold no buffer") is f3's:
  with T1 alone the fill that closes the last chain stays queued, so
  f2 gives `early` 3 and the render writes set 0; the mutation "an
  early flush writing set 0" needs "early set k holds a buffer".
  Release before the render: `release` polls and learns when the
  released raster is unlearned (`renderer.rs` 3305-3312), so
  "compaction pending" is exact only if the released rasters outweigh
  the new frame's; the mutation "the closing flush compacting" is
  caught by `PoolLog::compactions`, not by a wait.
- **N6. Predictions.** Ratios recomputed from the falls and VS's A
  medians (63.33, 82.61, 33.40, 45.91 ms): 0.848 to 0.889, 0.776 to
  0.812, 0.775 to 0.820, 0.826 to 0.869, as stated. F by its mark is
  10.2 and 22.2 for `bench` (13.10 − 2.89; 28.70 − 6.53), not 9.6 and
  22.4; `bench` 1280's fall "7 to 9.6" is not min(F, W) − p (7.5 to
  9.2). Refutable at 16 runs: `frame_wall`'s intervals on these rows
  are 0.2% to 3.1% wide (`tl5-bench`, `h2-bench`; 0.7% to 2.8% at 8
  runs in `vello-scenes`, `g7-bench-second`), the falls 11% to 23%.
  Missing: the verdict when an interval straddles its threshold, and a
  floor (a ratio under 1 − F/`frame_wall` is not this mechanism).
- **N7. The window's gain is predicted, never measured.** The bench
  (`bench_blocks.rs` 504-545), the window (`window.rs` 608-627), the
  paced blocks (`paced.rs` 73-75) and the oracle wait per frame, and
  the wait covers every early flush (`renderer.rs` 1015-1020,
  `model/timeline.rs` 206-228): no caller in the tree has frames in
  flight with a batch call. But the window is paced, its GPU idle
  between frames, and the steps compare back-to-back blocks only. Fix:
  f4 reports a paced Paris pair or the window's readout before and
  after (not judged, D-44), or lists it under Not known.

**Checked and found right**

- Compaction is not starved. One due at a group's start is started in
  that group: by its first early flush made, or, if all are deferred,
  by the closing flush with design/014's wait. Only one that becomes
  due after the first early flush moves, by one group; the pool's peak
  for a caller that releases before each render rises by a frame's
  entries (worth a clause; "no early flush" should read "none made").
  No existing test of compaction timing has an early flush
  (`gpu_release`, `gpu_batch`, the oracle's gap 2 at `frame_oracle.rs`
  1482-1500: all under the floor).
- T2 changes no chain for the layer: prepared and flat fills never
  share one, and `commit_flat` makes one batch per queue. Other callers
  gain at most four chains a group; rasters are today's (section 7).
- `early` 2, 3, 3, 4 and `early_deferred` 0, 0, 0, 1 follow from
  `chains_actual` 2, 3 and `chains_p` 3, 5.
- `spinext-timing/tests` pin no `command_buffers`, `waits`, `chains` or
  `dispatches`. The `spinext-metal` tests that pin logs force a
  capacity or use small scenes as far as reading shows; only a run can
  tell whether a default-capacity case reaches 2^19 in one batch call.

**Verdict.** For the owner: ready once N1 and N2 are in the text; N3
to N7 are a few lines each and change no pick. For f0 to f2 on a side
branch: f0 can start; f1 needs N1's rule; f2 needs N1 and N5. A build
before approval needs the owner's say (`CLAUDE.md`, D-1).
