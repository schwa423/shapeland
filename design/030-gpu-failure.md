# 030 — Spinext: when a command buffer fails in mid-frame
Status: In review
Answers: OQ-71, for command buffers that end in error or never end;
kernel-reported faults move to OQ-75. Basis:
[research/spinext-gpu-failure.md](../research/spinext-gpu-failure.md)
(the study); design/014 (timeline), design/025 (frame slots), design/028
(lent images, in review), design/026 (Vulkan).

Marks: [R] read in the source named; [I] inferred here; [N] not known;
(memory) recalled, not looked up; ° a threshold set here. Nothing was
built or run for this draft.

## Summary

A *command buffer* is one batch of GPU work handed to the queue; it
completes or ends in error. Today an error makes `spinext-metal` panic
at the next look at its status [R, `metal.rs` `keep_flush`;
`model/timeline.rs` `poll`, `wait_until`]. Proposed: the renderer
*latches* the failure, every call reports it as an error, and one call,
`recover()`, makes the renderer as new while keeping device, compiled
kernels, buffer capacities, ids and the timeline. The app then redraws
everything once. A second failure soon after is final. A frame that
does not fail pays one branch a call.

## Terms

- **Timeline, value**: one counter a renderer; each committed command
  buffer gets the next value. *Issued* is the last given; *completed*
  rises only over a prefix of values all seen finished (design/014,
  I1) [R].
- **Ready-at, busy-until**: the value of the last command buffer that
  wrote, or read, a kept thing. The CPU reads GPU-written memory only
  when completed ≥ ready-at (I3) and writes GPU-read memory only when
  completed ≥ busy-until (I2); both asserted [R, `batch.rs`
  `check_read`; `renderer.rs` module text].
- **Raster pool**: the buffers holding every kept shape's coverage.
  **Flat arena**: uploaded paths, written by the CPU only [R,
  `flat.rs`]. **Image pool**: uploaded texels. **Target**: the one
  buffer renders draw into, in place, damaged tiles only.
- **F**: the value of the first failed command buffer.
- **Token**: the handle of a render not waited for (`InPlace`).

## Context

Four failures in tests in two days, three of them macOS stopping slow
work, each a panic [R, the study, from `spinext/PROGRESS.md`]. Checked
in the source for this draft:

| Kept thing | Validity rests on [R] | After a failure at F |
|---|---|---|
| Pool slot | its ready-at, and the pool's layout value (last growth or compaction) | written at ≥ F: lost |
| Pool as a whole | `encode_compact` moves the CPU's bases and swaps to spare buffers when it *encodes*; `encode_grow` swaps its handle then too | a growth or compaction at ≥ F: all slots lost; the CPU already points at the half-written copy |
| Pool state | advanced by kernels; the CPU holds a bound | unknown |
| Flat arena | CPU writes only | intact unless a kernel wrote out of bounds [N] |
| Frame slots, staging sets | busy-until; rewritten before each use | contents do not matter |
| Image texels | a busy-until an image; a growth copy writes all (`images.rs`) | written at ≥ F: lost |
| Target | its writers' values | written at ≥ F: not a frame |

Also [R]:

- The failed buffer stays at the head of the timeline's list, so every
  later poll panics again. `MetalRenderer::drop` polls and waits when
  flat rows are unread, with no `thread::panicking()` guard (only
  `read_flat_words`, after it, has one): a failure with flat fills in
  flight panics while unwinding and aborts the process.
- `Renderer::render` copies damaged tiles into the caller's `Target`
  only after its wait returns: a failed frame leaves it untouched.
  `render_in_place` has no such copy.
- Raster, flat and image ids come from counters that only rise.

design/014 Q4 picked the panic because no test could make a command
buffer fail. design/028 section 1 leaves to this doc that the public
event pass every outstanding done value "before it goes on".

## Goals / Non-goals

Goals: no panic or abort on a failed command buffer; nothing read from
GPU memory at or after F; one retry; lent images come back; tests with
no slow kernel; nothing measurable on a good frame; a contract Vulkan
can keep.

Non-goals: kernel-reported faults (error word, flat overflow word,
per-tile probe), which repeat on a retry and stay panics (OQ-75);
allocation failures; a limit on ordinary waits (OQ-76); a CPU fallback
(the app's choice); keeping rasters older than F.

## Design

Crates: `spinext-metal` (`model/timeline.rs`, `metal.rs`,
`renderer.rs`, `batch.rs`, `images.rs`, `flat.rs`), one variant in
`spinext-core`, no change in `spinext-retain`.

### 1. The latch

`Timeline` gains `failed: Option<Failure>` (F, the error's text).
`poll` and `wait_until` set it where they panic today, leave the failed
buffer in flight, and stop: **completed stays below F**. The Metal
completion source returns `Status::Failed`, which today it never does
(it panics first) [R]. Tokens share the timeline and so see the latch.
A command buffer committed and waited for in one call
(`commit_and_wait`, a dozen or more sites [R]) has no value; its
failure latches with F = issued + 1.

Why nothing stale can be shown before the reset: every public call
tests the latch first; behind that, every CPU read of GPU-written
memory already asserts completed ≥ ready-at, and completed cannot
reach F.

### 2. What the app sees, call by call

| Call | While failed |
|---|---|
| `rasterize*`, `upload_flat`, `rasterize_placed*`, `create_image`, `write_image`, `raster_value`, `render`, `render_in_place` | `Err(Error::GpuFailed)`; nothing committed; `render` leaves the caller's `Target` as it was |
| `release`, `release_flat`, `release_image` | `Ok` for a held id; bookkeeping only |
| `completed`, `ready_at`, `bytes` | the CPU's record; completed < F |
| `Intermediates::wait_until(v)` | returns at once (no error in its signature); the next call reports |
| `InPlace::is_complete` | false for a lost token |
| `InPlace::wait`, `pixels` | panic with today's text; new `try_wait`, `try_pixels` give `Err(GpuFailed)` |
| `failure()` (new) | `Some(&Failure)`: F, text, whether final |
| `recover()` (new) | section 3 |
| `publish()` (design/028) | publishes completed, still below F |
| drop | no panic; no wait without a limit |

`Error` is `Copy`, `Eq`, `Hash` [R, `spinext-core/src/error.rs`], so
the variant carries nothing; the text is in `failure()`. A token is
*lost* if its value, or any writer of its target up to the read, is at
or after F, or a reset happened since it was made (an epoch number in
the timeline).

The app, on `GpuFailed`: does not present; calls `recover()`; calls
the layer's `forget_all()`; creates and writes its images again; draws
with full damage. The display keeps its last image meanwhile.

### 3. `recover()`: the state after a failure

1. If fewer than 60° renders completed since the last reset, or the
   failure is final already: `Err(GpuFailed)`, failed for good.
2. Wait for every command buffer in flight to *finish*, completed or
   not: poll its status with 1 ms° sleeps, 2 s° in all
   (`waitUntilCompleted` takes no limit (memory)). Past the limit the
   failure is final: a buffer still running may write what is reused.
3. Release every raster, flat and image id. Raster pool, flat arena
   and image pool become a new renderer's at the kept capacities. The
   target is dropped; the next render makes it zeroed, as after a size
   change [R, `target_buffer`]. Queued fills, pending releases and
   unread words are dropped; loans (design/028) marked given back.
4. Completed := issued; in-flight list emptied; latch cleared; epoch
   raised; publish.

Why it is sound:

- **Nothing stale.** No id repeats, so a frame naming an old one is
  refused as unknown, an error the spec has. No id refers to anything
  the GPU wrote before. The target is zero, not half a frame.
- **I1 holds as written**: every value up to issued was seen finished,
  and "finished" covers ended in error [I, from I1's and `Status`'s
  texts]. I2 and I3 then hold with no busy-until touched.
- **Growth and compaction** need no record: every slot goes.
- **design/025** (a replaced buffer lives until the last value that
  read it completes) and **design/028** (a release is never seen
  before every reader of the content has finished) hold because step
  2 comes first; step 4 passes every done value. If step 2 times out
  nothing is published, and the producer's own limit ends its wait, as
  design/028 requires.

`forget_all` empties the layer without releasing (rasters, flats at
both levels, retirees), written for "its renderer was dropped" [R,
`spinext-retain/src/layer.rs`]; a reset is that to the layer. The
layer holds no images [I].

While failed, drop does step 2's bounded wait, publishes if all
finished, and reads no words.

### 4. Cost on a frame that does not fail

One test of the latch at each public and token call: a call, never an
item. Polls and waits are unchanged; the failed arm is where the panic
is. No buffer, table, dispatch or wait is added [I]. Checked twice:
the counters tests pin (`spinext/COUNTERS.md`) do not change; and
`frame_wall`, changed over unchanged, is not established above 1.00,
a slower verdict counting only if it repeats (D-66).

### 5. The test seam

No test runs a kernel that hangs or runs long.

- **Model.** `ScriptedQueue::fail` exists [R]; a buffer that never
  finishes is one the script never finishes; the limit's clock is a
  parameter. New invariants in `model/timeline.rs`, on every host:
  (F1) while failed, completed < F and no event reads GPU-written
  memory; (F2) a reset only with every in-flight buffer seen finished,
  leaving completed = issued; (F3) after a reset no earlier id is
  held, and no id is ever issued twice; (F4) the published value never
  exceeds completed.
- **Hook 1** (real renderer): report the command buffer with value v
  as failed, once it has really finished. The GPU does all its work.
  The hook's list is read only where a finished status is classified,
  and is empty outside tests.
- **Hook 2**, making the loss real: once all in flight has finished,
  overwrite pool, pool state, arena, image pool and target with a
  pattern. A recovery that reads old data then differs from `cpu`.

Cases: a failure in a flush alone; a render that joined a flush; an
early flush with a render in flight; a compaction; a growth; a render
into an image; a token unread; a release pending; flat rows unread at
drop; twice within 60 renders; never finishing (model only). Not
testable: what a truly stopped kernel leaves behind.

## Steps

Tests first; each waits for the one before; a failed must-pass stops.

| Step | What | Must pass |
|---|---|---|
| g0 | Drop: no poll or wait that can panic while unwinding | a scripted failure with flat rows unread: one panic, no abort |
| g1 | Model: latch, lost tokens, reset, limit, F1 to F4, the cases | every host, no GPU; I1 to I11 still pass |
| g2 | Hooks 1 and 2; the latch; `GpuFailed`; `failure()`; `try_` calls | existing tests pass except those named below; counters unchanged |
| g3 | `recover()`; the cases on `metal` against `cpu` | pixels equal after every case with hook 2 on; a stale id refused in each |
| g4 | The demo redraws through a hooked failure; timing; report | `frame_wall` not established above 1.00 |

## Portability notes

The contract names no Metal type; the core-portable subset gains one
`Error` variant; Forma is not involved.

Vulkan (D-103) has no failed command buffer, only a lost device, after
which everything made from it is dead (memory). A port keeps: the
variant and `failure()`; `recover()`'s contract (every id released,
none repeated, values keep rising, completed = issued); the layer's
part; the model with F1 to F4; hook 1, at the `Completion` seam
design/026 section 5 puts on a timeline semaphore [R]. It changes
step 3, which also remakes device, buffers and pipelines, and step 4,
which publishes to an object of the new device, since the semaphore
dies with the old [I]. This design keeps nothing the GPU wrote, so a
port gives nothing up.

## Alternatives considered

| Course | For | Against |
|---|---|---|
| A. Error only; all later calls refused | least code | every app writes the recovery |
| B1. Keep rasters older than F | a cheaper retry | old buffers and bases kept at each growth and compaction; pool state rebuilt from the CPU's mirror; unsound if a kernel wrote out of bounds [N]; impossible on Vulkan |
| **B2. Reset in place (this doc)** | no good-frame cost; ids and values go on | the retry is a whole first frame: 2.36 ms back to back on Glyph, an older build [the study]; larger scenes not looked up |
| C. Rebuild the renderer | the only course when the device is gone | kernels compiled again [N]; ids and values restart at 0: a stale id names another raster, a done value is never reached |
| Keep the arena and image ids over a reset | nothing uploaded again | rests on kernels never writing out of bounds [N]; untrue on Vulkan |
| The renderer widens the retry's damage itself | an app cannot forget | changes what damage means in `Renderer::render`; the zeroed target already keeps old pixels out |

## Protected files and approved texts touched

- `spinext-core/src/renderer.rs`: the trait's sentence that such
  failures panic and `Error` has no variant.
- `spinext-core/src/error.rs`: "Every error the specification
  defines", and the variant. An exhaustive `match` on `Error` in a
  protected test would need an arm; not searched for [N].
- `spinext-metal/tests/timeline_model.rs`,
  `a_failed_command_buffer_panics_where_first_seen`, restated as the
  latch. Unit tests: `keep_flush_panics_on_an_error` (`metal.rs`),
  `wait_each_panics_with_the_first_error`,
  `wait_each_stops_at_the_first_of_two_errors` (`renderer.rs`).
- Amended by this doc, not edited: design/014 "Failure" and Q4 (a);
  design/019 section 5 "Errors"; design/012 Topic 4. In design/028 (in
  review): section 1's bullets on a failed command buffer and a closed
  renderer.
- Not touched: `SPEC.md`, `COUNTERS.md`, the goldens, `cpu`, `simd`.

## Open questions introduced

- **OQ-75 — Kernel-reported faults as errors:** whether the batch is
  dropped and the fill named, in place of a panic.
- **OQ-76 — A command buffer that never finishes in an ordinary
  wait:** `wait_until` has no limit; one there is on every frame's
  path.
- **OQ-77 — Loss below this layer on Fuchsia:** whether a session
  survives a lost device, or dies while the system compositor holds
  the last frame.

## Questions for the owner

| # | Question | Options | Pick |
|---|---|---|---|
| Q1 | Which course | A; B1; B2; C | B2 |
| Q2 | How a failure reaches the caller | (a) `Error::GpuFailed` on calls returning `Result`, `failure()` beside it, `try_` twins on the token; (b) `failure()` only, calls panic if it is ignored; (c) `try_` twins of every call, the trait untouched | (a) |
| Q3 | What a reset releases | (a) every raster, flat and image id; (b) rasters only: arena and image ids kept, texels zero | (a) |
| Q4 | Retries and limits | (a) one retry, final within 60° renders, 2 s° for work in flight; (b) no rule in the renderer: it reports renders since the reset, the app decides | (a) |

Approval covers the picks, sections 1 to 5, steps g0 to g4, and the
changes under "Protected files", as listed and no further.

## Not known

- What Metal does with command buffers committed after a failed one;
  the design waits for them and trusts none.
- Whether a stopped or faulting kernel can write outside its buffers;
  the design keeps nothing the GPU wrote.
- Whether macOS refuses a process's work for a time after a stop
  (memory); if so the retry fails and is final.
