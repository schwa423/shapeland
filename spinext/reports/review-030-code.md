# Review of the code of design/030 (a command buffer that fails in mid-frame)

Reviewed: branch `spinext-gf` at `7d796f0c` against `spinext` (merge base `2f572b4c`; no crate has
changed on `spinext` since), steps g1 to g4. Reading only: nothing built, run or timed. Marks:
[R] read in the source; [I] inferred. Paths are under `spinext/crates/`.

## Verdict

**The code is safe to merge: no must-fix found.** Two things stand before the merge itself:

- **g4's timing gate has no result yet.** The design asks that `frame_wall` is not established
  above 1.00; no data for this branch is in the tree.
- S1 below is worth doing before that run, since it is the one per-raster cost added.

## Should fix

### S1. The id lists of the batch calls lost their exact size (`spinext-metal/src/renderer.rs:4143, 4315, 4349`)

`collect::<Result<_, _>>()?` has a lower size hint of 0, so the `Vec` of ids starts at 4 and doubles
[I, from how `std` collects a `Result`]; before, the iterator's length was exact. A batch of n
rasters now makes about log2(n) allocations and copies in place of one, on a good frame. Small, but
it falls on frames that make every raster again, where page faults have changed verdicts before.
Remedy: `Vec::with_capacity(fills.len())` and a loop with `push(...?)`.

### S2. `take_render_times` reads GPU-written words while a failure is latched (`spinext-metal/src/renderer.rs:6460, 6577`)

`Probe::take` asks only each command buffer's own status. For a render the GPU completed, though it
is lost, it reads the key count (and the markers) from the counts buffer. The demo does this on its
failure path: `spinext-timing/src/demo/window.rs:1123`, after the failed `try_wait` of line 1121.
Section 1 says no GPU-written byte is read on the error path. The effect is a wrong number in the
title at worst. No test calls it while failed. Remedy: return nothing while `timeline.check()`
fails, and add it to `calls_refused` in `gpu_failure.rs`.

## Small

1. **The error's text is lost to callers that print the `Error`.** `render: GpuFailed` is all that
   the timing workloads now say when the failure is met inside a call (`workloads/game.rs:1202`,
   `cards.rs:478`, `bench_blocks.rs:123` and others). Before, the panic had Metal's text, which is
   what tells slow work stopped by the system from a fault. `failure()` has it; one helper that adds
   it would do.
2. **A wait without a limit comes before `recover()`'s limited one.** After a failed frame of the
   cards, `Player::start_over` (`demo/window.rs:531`) calls `MetalPasses::take_times`
   (`spinext-effects/src/gpu.rs:249`), which waits for every pass by `waitUntilCompleted`. If one
   never ends, the 2 s limit is never reached. The player is dropped just after, so its times need
   not be taken when the renderer has failed. Ordinary waits have the same hole (OQ-76).
3. **An error word set and not yet read at a recovery is dropped in silence**: `FrameSlot::reset`
   moves the generation on, so a surviving token returns `Ok`. The comment says so; the design
   does not. Accept, or add a sentence to the design.

## What was checked and holds [R]

**Paths to the latch.**
- Every valued commit goes through `SharedTimeline::commit`; every commit without a value, but the
  test hooks', through `commit_and_wait`, which latches. The last command buffer of a chunked fill
  is committed in `raster.rs` and given its value by the caller with nothing between.
- Every `?` on the way up lies where no encoder is open, so no encoder is dropped unended.
- `render_stages` records its value with the target's writers before it passes up the poll's error;
  a failed band, which has no value, sets the writers' `lost`. So no older token reads a lost target.

**After `recover()`.** I went through the renderer's fields one by one:

| Kept thing | After a recovery |
|---|---|
| Raster pool | slots, holes, pending releases, due compaction, marks without a value: cleared; state written 0 |
| Held outlines (arena), flat queue, unread rows | cleared; capacity and next id stay |
| Images | held, ranges, uploads, pending growth copy, held-back ranges: cleared; a new image is zeroed |
| Staging, early and frame-slot buffers | busy-until at most issued, so free; the group and open chains start again |
| Queues, bounds, flush values, skip stats, target | dropped |
| Probe | open entries and lost flushes dropped, completed ones stay |

Nothing is freed twice: ids become unknown and nothing is released through the old ones. Nothing is
reused early: the reset refuses while any command buffer in flight still runs. A command buffer
encoded and never committed is only dropped.

**A good frame.** One look at the latch a public or token call and a wait; one branch a commit. No
buffer, dispatch, poll or wait is added. S1 is the exception.

**The demo.**
- Ids live only in the stage's cache and in the player (with its effects' kept images and passes);
  both are emptied. `SecondBuilt` holds counts, the presenter keeps no target.
- The give-up rule counts from the end of the last recovery to the begin of the failing frame, so a
  frame that hangs for seconds still counts as soon. A frame that fails again and again with more
  than a second of good frames between is retried for ever, as the design's advice allows.
- After giving up, `moving()` is false and `shown` is set, so the link pauses and the thread waits
  for events. A new renderer clears it; a new scene does not.
- `render_main`: the link starts paused, as `is_paused` says, and is now dropped before the state
  it feeds. No other code paused it.

## Tests

- Every case of section 5 is there. The sweeps fail each command buffer in turn and check that the
  failed values are exactly 1 to the last issued, so none is skipped; the cases that need a race
  are repeated and fail if the race never comes. The random model runs demand minimum counts.
- No existing test was loosened. The one restated, `keep_flush_panics_on_an_error`, is the one the
  design names. No file that existed under `tests/` changed.
- Protected files: only `spinext-core/src/error.rs`, `renderer.rs` and design/014, all named by the
  design. Goldens, fixtures, conformance checks, `corpus-exceptions.txt`, `SPEC.md` and
  `COUNTERS.md` are untouched.

Not covered:

- `render_stages`' last poll meeting the render's own failure (`renderer.rs:3489`): known, it
  cannot be forced with today's hook. A hook that waits before that poll would force it.
- `recover()` refusing at 2 s on the real renderer, and the demo giving up for it
  (`demo/window.rs:1068`). The design asks the limit of the model only.
- A true Metal error status through `Statuses::outcome`: only its two parts are tested, `keep_flush`
  and `completion`.
