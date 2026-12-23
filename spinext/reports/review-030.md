# Review of design/030 (when a command buffer fails in mid-frame)

Reviewed: `design/030-gpu-failure.md` as committed at `05020d1` (Status: In review), by
`spinext/steps/r030.md`, against `research/spinext-gpu-failure.md` ("the study"), design/014, 016,
019, 025, 026 (section 5), 028, and the source: `spinext-metal` (`model/timeline.rs`, `metal.rs`,
`renderer.rs`, `batch.rs`, `batch_hooks.rs`, `raster.rs`, `images.rs`, `flat.rs`), `spinext-core`
(`error.rs`, `renderer.rs`), `spinext-retain/src/layer.rs`, the demo's window and presenter, and
`objc2-metal` 0.3.2 in the local cargo registry. Reading only; nothing built or run. Marks: [R] read
at the place cited; [I] inferred here. "Line n" is the design's; other numbers are the source's.

## (a) Verdict

**The course (B2, reset in place) is right, and I would build it after one revision.** After a
completed `recover()` I found no way for old pool, arena, image or target contents to be drawn.

The faults are earlier: between the moment the failure is seen and `recover()`. The design protects
that interval with a test at the head of each public call and the existing asserts. But a failure is
normally first seen *inside* a call, after that test, and the reads that matter most have no assert.
3 must-fix, 7 should-fix. The largest simplification is to take the retry policy out of the renderer.

## (b) Must fix

### M1. A failure first seen inside a call: half-drawn pixels returned as `Ok`, or a panic (lines 93-107, 113)

Section 1 says `poll` and `wait_until` set the latch "where they panic today ... and stop". It does
not say how the code that called them learns of it. Lines 104-107 rest safety on two things: "every
public call tests the latch first" and "every CPU read of GPU-written memory already asserts
completed ≥ ready-at". The second is false [R]. These reads have no assert, only a comment or a
preceding wait that panics today:

| Read | Where |
|---|---|
| the target, into the caller's `Target` | `copy_damaged`, `renderer.rs` 3157, 3630 |
| composite's error word | `renderer.rs` 3153; `FrameSlot::reclaim` 557-566; `ErrorWords::check` 963 |
| the target, through a token | `InPlace::pixels` 1207 |
| the merged count of a chunked fill | `raster.rs` `read_word`, after `commit` 287 |

Call sequences, taking the text as written:

1. **`render()` whose own command buffer fails.** The most ordinary case.
   `render` (latch clear) → `render_stages` → `issue` commits F → `wait_all` → `reclaim` →
   `wait_until(F)` latches and returns → error word read (0 if composite never ran) →
   `copy_damaged` copies the half-written target into the caller's `Target` → `render` returns
   `Ok(())`. This contradicts line 113 and the `Renderer` trait's "On error the target is
   unchanged". Line 66's "only after its wait returns" is true today only because the wait panics.
2. **`render_in_place` with both frame slots busy, F the older.** `poll_flushes` sees F running →
   `flush_queue` encodes the queue, and perhaps a compaction, into the frame's command buffer →
   `free_frame_slot` waits for F, latches, returns → the I2 assert at 3224 panics.
3. **A flush with both staging sets busy.** `take_staging_set` waits, latches → the I2 assert at
   2060 panics.
4. **A due compaction.** `settle_for_compaction` waits, latches, learns less than it needs →
   `encode_compact`'s "before the pool was learned" assert panics (`batch.rs` 1582).
5. **`raster_value`.** Waits, latches → `check_read` panics (`batch.rs` 1265).
6. **`rasterize_all` at a T1.** `early_guard`'s poll latches; early set k may well be free, so the
   early flush is committed after the latch, against "nothing committed".

Sequences 2 to 5 miss the first goal, "no panic".

**Fix.** Inside the crate, `wait_until`, `poll` and `commit_and_wait` give a `Result`, passed up with
`?` through `reclaim`, `take_staging_set`, `settle_for_compaction`, `flush_queue_as`, `issue`,
`render_stages`, `queue_fill`, `place_flat`, `add_on_cpu` and `raster::rasterize_into_pool`, most of
which return no `Result` today. No GPU-written byte is read on the error path. Leaving a call half
way is harmless *because* the reset drops everything; the design should say so, and list what a call
left half way holds: queues not cleared or cleared with the commit never made, `group`, the open
chains, `chunked_queued`, `staging_uncommitted`, `GpuPool::uncommitted`, `flat.unread` with no value,
an encoded command buffer dropped uncommitted. "Nothing committed" can hold only for a call that
*starts* failed; a chunked fill's flush commits several command buffers.

This is most of step g2's work and the design does not count it.

### M2. Public calls and a token missing from the table; the image token reports a lost render complete (lines 109-128)

The table is headed "call by call". Missing [R]:

- **`ImageRender`**, the token of `render_to_image` (`images.rs`, `is_complete` at 422). "Lost" is defined for
  `InPlace` only. Sequence: `t = render_to_image(..)` gets v; v fails; `recover()` sets completed :=
  issued; `t.is_complete()` is `poll() >= v`: **true**; `t.wait()` returns normally. While failed,
  `wait` has no stated behaviour.
- `render_to_image`, `image_pass`, and `ImagePass::commit`, which returns a bare `TimelineValue` and
  so has nowhere to put an error.
- `MetalRenderer::flush()` (`batch_hooks.rs` 186), which returns nothing, waits, then reads the pool.
- design/025's `begin_frame` and `abandon_frame` (approved; in the model, not yet in the renderer).
  Render 1 of a begun frame fails, render 2 gives the error, `recover()`: is the frame still open?
  It should be closed by the reset. Not said.

The same applies to any caller who compares values: `r.completed() >= token.value()` becomes true for
the failed render after a reset. `Intermediates::completed` says "has finished", which holds;
`MetalRenderer::completed` (1620) says "has completed", as does design/014's public surface, which
will be false. These texts are not in the list of texts touched.

### M3. `wait_until(v)` returning at once lets a half-drawn target be shown (line 116)

Sequence: `t = render_in_place(..)`; `r.wait_until(t.value())` returns at once, failed;
`r.in_place_buffer(&t)` gives the half-written target; the presenter draws it. Neither call reports;
today the first one panics. `in_place_buffer` is what the demo and the paced workload present
from [R, `demo/window.rs` 709, 770; `workloads/paced.rs` 96]. (The demo itself calls `token.wait()`,
which keeps its panic, so it is safe as written.)

The design already has the right rule for the token: the old call panics, the `try_` twin reports.
Apply it here: `wait_until` keeps its panic, the inherent `try_wait_until` reports.

## (c) Should fix

- **S1. F can be recorded too high (lines 100-102).** Value 5, a render in flight, has failed and
  nobody has polled. A chunked fill's intermediate command buffer then fails in `commit_and_wait`:
  the latch says F = issued + 1 = 6. The token at 5 is, by lines 125-128, not lost, so `try_pixels`
  waits on a stopped timeline or copies. Simpler and right: *while failed, completed is frozen, and
  every value above it is lost*. F is then only for the report. Poll must test the latch before its
  list, since the failed command buffer is not in it.
- **S2. g0's test cannot be written at g0.** "A scripted failure" is `ScriptedQueue`'s;
  `MetalRenderer`'s timeline is `Timeline<Statuses>`, a fixed type [R, `renderer.rs` 1020], so
  nothing can make its `Drop` meet a failure before hook 1, which is g2. Once g2 stops `poll` from
  panicking the fault is gone anyway. Merge g0 into g2. The case must run in a child process, as
  the GPU cases do, since its failure is an abort.
- **S3. No test looks at the failing call.** g3 checks pixels after recovery; g2 checks that good
  frames are unchanged. Sequence 1 of M1 passes both. Add, for each case: the call that first sees
  the failure returns `GpuFailed`, does not panic, and leaves the caller's `Target` byte for byte.
  Name a waited `render()` as a case, and one where the failure is met by each inner wait: frame
  slot, staging set, settling, `raster_value`.
- **S4. Hook 1 cannot reach a command buffer that has no value**, so section 1's F = issued + 1 path
  has no test, on the model either (it has no chunked fills [R]). Let the hook also count unvalued
  command buffers, or say the path is untested.
- **S5. Hook 2 hides two faults.** It waits for all in flight itself, so a `recover()` whose step 2
  is missing still passes on `metal`; only the model's F2 would notice, and the model is not the
  renderer's `recover()`. Put the check in `Timeline`'s own reset, which both use (it refuses if a
  status is still running). And its list omits the words whose bad value makes the renderer panic
  after the reset: composite's error word and the flat chains' `RC_OVERFLOW` rows. Add them, non-zero.
- **S6. After a refusal, loans do not come back (lines 136-141, 162).** Step 1 refuses before step
  2, so with a second failure in 60 renders nothing is waited for or published while the renderer
  lives; design/028 asks that every outstanding done value be passed. Also, for a loan open at the
  failure: `recover()` releases its image id, so `give_back_image` answers "unknown image" and the
  caller never gets a done value to hand the producer. Say which value it is (issued at the reset).
- **S7. "60 renders completed since the last reset"** does not say what a renderer that was never
  reset does at its fifth frame. It counts frames where the reason is time: on a screen that
  redraws once a minute, two innocent-victim failures 50 minutes apart are final for good. See (g).

## (d) Checked and found sound

- **After the reset, nothing stale is drawn.** Ids come from three counters that only rise
  (`next_id`, `flat.next_id`, `ImagePool::next_id`) [R]; validation refuses an unknown id before
  anything is encoded; a caller that forgets `forget_all()` gets `UnknownRaster`, not another shape.
  A caller that forgets full damage: `render()` writes only its damaged tiles, so the caller's
  `Target` keeps its last good pixels elsewhere; `render_in_place` shows zeros there, not old pixels.
- **Growth and compaction.** The table is right: the CPU's handles and bases move at encoding, so all
  slots go. Dropping them all needs no record.
- **Two in flight; early flushes.** Every busy-until is at most issued, so completed := issued frees
  them all, and step 2 comes first. "No busy-until touched" holds.
- **Buffers dropped while the GPU may run.** The queue's `commandBuffer()` retains what it uses
  (`kernels.rs` 651; no unretained form in the crates).
- **What the GPU wrote and is kept.** Only scratch rewritten before use. The sorter keeps no CPU
  state between encodings, so an encoded sort that is never committed does no harm [I].
- **The bounded wait is possible.** `MTLCommandBuffer` has `status()` and `waitUntilCompleted()`
  with no limit; the crate enables both. Polling status needs no new feature.
  `waitUntilSignaledValue_timeoutMS` needs the `MTLEvent` feature and `addCompletedHandler` needs
  `block2`; neither is enabled. The "(memory)" at line 140 can become [R].
- **`Drop`.** The abort at lines 63-65 is real [R, 4079-4098]. The other `Drop` in the path
  (`batch.rs` `Mapped`) only counts.
- **The layer.** `commit_flat`'s `unwind` panics if a release fails, so "`release` gives `Ok` while
  failed" is needed, and is right. `forget_all` empties what line 166 says; the layer has no images.
- **Good-frame cost.** A branch a call, a test in `poll`, one look at an empty list a finished command
  buffer. The `Result`s of M1 add a branch a wait, never one an item. Nothing measurable [I].
- **Hook 2 can write what it lists**: pool, state, arena, image pool and target are all shared storage.
- **The model cases** F1 to F4 can each fail for the fault named.

### `match` on `Error`

One exhaustive match in the workspace: `impl Display for Error`, in `spinext-core/src/error.rs`
itself (352 on). Every other one I found has a wildcard, protected files included:
`spinext-core/tests/flatten.rs`, `src/path.rs`, `spinext-testkit` (`flat.rs`, `flat_reference.rs`,
`conformance/preparation.rs`), `spinext-metal/tests/gpu_batch.rs`,
`spinext-timing/src/workloads/flat.rs`. Found by search, not by the compiler. Line 254's "[N]" can go.

### Tests that assert today's panic

The four named are the only ones I found. The two `wait_each_*` tests in `renderer.rs` call the helper
with a closure of their own, so they can stay unchanged if the helper does.

## (e) Against the other designs

| Design | Finding |
|---|---|
| 014 | I1 to I3 hold. Q4 and "Failure" are amended by name. The public text of `completed` also changes meaning (M2) |
| 016 | nothing meets; it raised the same worry about exhaustive matches, answered above |
| 019 | section 5 is amended by name. T1's poll can latch inside a batch call: M1, sequence 6 |
| 025 | an open frame at a failure is not mentioned (M2) |
| 028 | S6. Its calls (`copy_into_images`, `borrow_image`, `give_back_image`, `import_image`) have no row while failed; it is in review and unbuilt |

## (f) The study against the design

Where they differ, and the design does not say so except for the first:

- The study keeps image ids and drops texels, and calls the arena intact; the design releases all ids.
- The study picks one report for kernel-reported faults too (its Q6); the design leaves them panics.
- The study says a good frame pays nothing; the design, one branch a call. The design is right.
- The study's g2 says "existing tests unchanged"; the design names four that change. The design is
  right.

The study's sentences that are wrong:

1. **"This happened in tests four times in two days: three times macOS stopped work ... and once the
   GPU hung"** (16-21, and its table's "3 times, and 1 hang"). `spinext/PROGRESS.md` has five: the
   hang and a stop on 12-22 (the 12:57 entry holds both), and stops in the 12-23 entries of 07:05
   (the sort's stress case, at 06:26), 08:36 and 10:06. So four stops and one hang. The 07:05 entry
   was missed. The design repeats it at line 45.
2. **"Every kept thing carries the value ... of its last writer"** (25-27) and "The values are already
   kept; no new bookkeeping is needed" (section 2). Not for images: `Held::busy_until` is the last
   command buffer that *named* the image, reads included [R, `images.rs` 49-53, 345]. It does not
   matter to B2; B1 would drop images that were only read, or need a new value.
3. **Its step g0** has S2's fault: that test needs the hook of g2.
4. **"Tokens of renders at F or later report 'lost'"** as the whole rule: after the reset the values
   alone can no longer tell. The design's epoch corrects it, for one of the two tokens (M2).

I found the rest of what I checked right: the `Drop` abort, `Status::Failed` never returned by the
Metal source, the encode-time swap, `forget_all`, Glyph's 2.36 and 6.38 ms, and the quotations of
design/012, 014 and 028.

## (g) What I would leave out

- **The 60-render rule and the "final" state.** Policy, and the app has better grounds for it: time,
  what failed, whether a CPU renderer is at hand. Q4 (b) is the better pick. `recover()` then fails
  for one reason, work still in flight, and may be called again; a slow stop is no longer a permanent
  loss. S6's first half and S7 go with it.
- **Everything of design/028** (`publish()`, loans marked, the bounded wait in `Drop`). None of it is
  built. One sentence is enough: a reset waits, then raises completed to issued, which `publish` will
  publish. Without loans, a failed renderer's `Drop` can return at once: command buffers retain their
  buffers, and today's `Drop` already returns without waiting when no flat rows are unread.
- **Step g0**, as a step of its own (S2).
- **The Vulkan recipe**, cut to its first sentence and its last.

Worth keeping although it looks like extra: hook 2. Without it every recovery test passes with old data.

## (h) Would I build it

Yes, revised: M1's `Result`s first, with S3's tests, since they alone turn a panic into an error the
app can handle; then the reset. The order of value is: no panic and an honest error; `recover()`; and
only if an app asks for it, any rule about when to give up.
