# 030 — Spinext: when a command buffer fails in mid-frame
Status: In review
Answers: OQ-71, for command buffers that end in error or never end;
kernel-reported faults move to OQ-75. Basis:
[research/spinext-gpu-failure.md](../research/spinext-gpu-failure.md)
(the study); design/014 (timeline), design/025 (frame slots), design/028
(lent images, in review), design/026 (Vulkan).

Marks: [R] read in the source; [I] inferred; [N] not known; (memory)
recalled; ° a threshold set here. Nothing was built or run.

## Summary

A *command buffer* is one batch of GPU work handed to the queue; it
completes or ends in error. Today an error makes `spinext-metal` panic
at the next look at its status [R, `model/timeline.rs` `poll`,
`wait_until`]. Proposed: the renderer
*latches* the failure; the call that meets it, and every call after,
returns an error without reading a byte the GPU wrote; and one call,
`recover()`, makes the renderer as new, keeping device, compiled
kernels, capacities, ids and the timeline. The app then redraws
everything.

## Terms

- **Timeline, value**: one counter a renderer; each committed command
  buffer gets the next value. *Issued* is the last given; *completed*
  rises only over a prefix of values all seen finished (design/014,
  I1) [R].
- **Ready-at, busy-until**: the value of the last command buffer that
  wrote, or used, a kept thing. The CPU reads pool memory only when
  completed ≥ ready-at (I3) and writes a frame slot or staging set
  (its tables for the GPU) only when completed ≥ busy-until (I2).
- **Raster pool**: the buffers of every kept shape's coverage. **Flat
  arena**: uploaded paths. **Image pool**: uploaded texels.
  **Target**: the one buffer renders draw into, damaged tiles only.
- **Token**: the handle of a render not waited for: `InPlace`, and
  `ImageRender` for a render into an image.
- **Lost**: a value above completed at a failure; a token whose
  render, or a writer of whose target, has such a value.

## Context

Five failures in tests in two days, four of them macOS stopping slow
work and one a hang, each a panic [R, `spinext/PROGRESS.md`]. From the
source:

| Kept thing | Validity rests on [R] | After a failure |
|---|---|---|
| Pool slot | its ready-at, and the pool's layout value (last growth or compaction) | written by a lost value: gone |
| Pool as a whole | `encode_compact` and `encode_grow` move the CPU's bases and handles when they *encode* | a lost growth or compaction: all slots gone; the CPU already points at the half-written copy |
| Flat arena | CPU writes only | intact unless a kernel wrote out of bounds [N] |
| Image texels | the last command buffer that *named* the image, reads included (`images.rs`) | written by a lost value: gone |
| Target | its writers' values | written by a lost value: not a frame |

Also [R]:

- Several reads follow a wait with no assert, safe today only because
  the wait panics: the target into the caller's `Target`
  (`copy_damaged`) and through a token (`InPlace::pixels`),
  composite's error word, a chunked fill's merged count (`raster.rs`).
- The failed buffer stays at the head of the timeline's list, so every
  later poll panics again; `MetalRenderer::drop` polls when flat rows
  are unread, so such a failure panics while unwinding and aborts.
- Raster, flat and image ids come from counters that only rise.

## Goals / Non-goals

Goals: no panic or abort on a failed command buffer; no GPU-written
byte read once the failure is seen; a retry; tests with no slow
kernel; nothing measurable on a good frame; a contract Vulkan can keep.

Non-goals: faults a kernel reports (error word, flat overflow word,
per-tile probe): they repeat on a retry and stay panics (OQ-75);
allocation failures; a limit on ordinary waits (OQ-76); when to give
up.

## Design

### 1. The latch, and errors passed up

`Timeline` (in `spinext-metal`) gains `failed: Option<Failure>` (the
value, the error's text). `poll` and `wait_until` test it first, set
it where they panic today, and return `Result`. **While failed,
completed is frozen, and every value above it is lost.** The failed
value is only for the report. Tokens share the timeline.
`commit_and_wait`, for command buffers that get no value, returns its
error to the same latch.

Inside the crate every caller of those three passes the error up with
`?`: `reclaim`, `take_staging_set`, `settle_for_compaction`,
`flush_queue_as`, `issue`, `render_stages`, `queue_fill`, `place_flat`,
`add_on_cpu`, `rasterize_into_pool`, most of which return no `Result`
today. **No GPU-written byte is read on the error path**: no error
word, no copy into a `Target`, no header.

A call left half way may hold a queue cleared with its commit never
made, the early-flush group and open chains, chunked fills queued,
staging and pool marks with no value, flat rows unread, an encoded
command buffer never committed. None is repaired: the reset drops
them all; until then the renderer only reports.

### 2. What the app sees

(a) the failure was latched before the call; (b) it is first seen
inside it; (c) after `recover()`.

| Call | (a) | (b) | (c) |
|---|---|---|---|
| `rasterize*`, `upload_flat`, `rasterize_placed*`, `create_image`, `write_image` | `Err(GpuFailed)`; nothing committed | `Err`; command buffers of the call may be committed already (a chunked fill, an early flush); no id returned | as on a new renderer |
| `raster_value` | `Err` | `Err`; no pool byte read | `UnknownRaster` for an old id |
| `release`, `release_flat`, `release_image` | `Ok` for a held id; bookkeeping only | `Ok`; nothing learned or read | unknown-id error for an old id |
| `render` | `Err`; caller's `Target` untouched | `Err`; `Target` untouched | draws; wants full damage |
| `render_in_place`, `render_to_image`, `image_pass` | `Err`; no token | `Err`; no token | old image ids unknown; the target is new and zero |
| `ImagePass::commit` | commits; its value is lost | never polls | |
| `begin_frame`, `abandon_frame` (design/025) | `Err` | make no wait | the reset closed any open frame |
| `flush`, `wait_until`, `InPlace::wait` and `pixels`, `ImageRender::wait`, `in_place_buffer` | panic, today's text | panic, today's text | panic for a lost token; `wait_until(v)` returns |
| their new `try_` twins | `Err` | `Err` | `Err` for a lost token |
| `is_complete`, both tokens | true only if complete before the failure | the same | false if lost, for good |
| `completed`, `ready_at`, `bytes`, `failure`, `is_lost(v)` | the CPU's record; completed frozen | `completed` latches and returns the frozen value | completed = issued |
| `recover` | section 3 | | `Ok`, nothing to do |
| drop | returns at once: no poll, wait or read | returns; no panic | as today |

Calls with no `Result` keep their signatures, so an ignored failure
is a panic, never a half-drawn frame: `wait_until` then
`in_place_buffer` cannot hand out a lost render's target. `Error` is `Copy`, `Eq`, `Hash` [R], so the variant
carries nothing; the text is in `failure()`.

After a reset, completed ≥ v says only that v's work has ended. A
token knows the rest; a caller comparing values asks `is_lost(v)`. The
timeline keeps the lost ranges, one a reset.

The app, on `GpuFailed`: does not present; calls `recover()`, then the
layer's `forget_all()`; makes its images again; draws with full
damage. The display keeps its last image meanwhile. When to
stop trying is the app's policy; advice: give up at a second failure
within a second or so.

### 3. `recover()`

1. Wait for every command buffer in flight to *finish*, completed or
   not: poll its status with 1 ms° sleeps, 2 s° in all
   (`waitUntilCompleted` has no limit [R, `objc2-metal` 0.3.2]). Past
   that, `Err(GpuFailed)`, nothing changed; it may be called again.
2. `Timeline::reset`: refuses if any status is still running; records
   (completed, issued] as lost; completed := issued; in-flight list
   emptied; latch cleared.
3. Release every raster, flat and image id. Raster pool, flat arena
   and image pool become a new renderer's at the kept capacities. The
   target is dropped; the next render makes it zeroed, as after a size
   change [R, `target_buffer`]. Everything section 1 lists as left
   half way is dropped; an open frame is closed.

Why it is sound:

- **Nothing stale.** No id repeats, so a frame naming an old one is
  refused as unknown before anything is encoded. A caller that forgets
  full damage gets zeros from `render_in_place` and its own last good
  pixels from `render`, never the failed frame's.
- **I1 holds as written**: every value up to issued was seen finished,
  ended in error included [I]. Every busy-until is at most issued, so
  I2 and I3 hold with none touched.
- **Growth and compaction** need no record: every slot goes.

`forget_all` empties the layer without releasing, written for "its
renderer was dropped" [R, `spinext-retain/src/layer.rs`]; a reset is
that to the layer, which holds no images.

**design/028** must add to itself: its calls report while failed,
`publish` after a reset publishes issued, and a loan open at a reset
is given back with that value.

### 4. Cost on a frame that does not fail

A test of the latch at each public and token call, one in `poll`, a
branch on each wait's `Result`: never one an item. No buffer,
dispatch or wait is added [I]. Checked twice: the
counters tests pin (`spinext/COUNTERS.md`) do not change; and
`frame_wall`, changed over unchanged, is not established above 1.00,
a slower verdict counting only if it repeats (D-66).

### 5. The test seam

No test runs a kernel that hangs or runs long.

- **Model.** `ScriptedQueue::fail` exists [R]; the limit's clock is
  a parameter. Invariants added to `model/timeline.rs`, on every host:
  (F1) while failed, completed does not move and no event reads
  GPU-written memory; (F2) a reset only with every in-flight buffer
  seen finished, leaving completed = issued; (F3) after a reset no
  earlier id is held, and no id is ever issued twice; (F4) a lost
  value is lost for good.
- **Hook 1** (real renderer): report the n-th command buffer committed
  from now as failed, once it has really finished. It counts those
  with no value too, so a chunked fill's inner ones are reached. The
  GPU does all its work.
- **Hook 2**, making the loss real: when armed, `recover()` after its
  step 2 overwrites pool, pool state, arena, image pool and target
  with a pattern, and the error words and flat overflow rows with
  non-zero. It waits for nothing itself; step 2's refusal is the same
  code on the model and on `metal`.

Each case checks: (1) the call that first meets the failure returns
`GpuFailed`, does not panic, and leaves the caller's `Target` byte for
byte; (2) pixels after the redraw equal `cpu`'s with hook 2 armed,
and an old id is refused.

Cases, by where the failure is met: a waited `render()`'s own command
buffer; a frame slot's wait; a staging set's wait; the settling before
a compaction; `raster_value`; the early flush's guard in
`rasterize_all`; a chunked fill's inner command buffer. By what
failed: a flush; a growth; a compaction; a render into an image. By
what was outstanding: an `InPlace` unread; an `ImageRender`; a release
pending; an open frame; flat rows unread at drop (in a child process:
its fault is an abort); work still running at `recover()` (model
only). Not testable: what a truly stopped kernel leaves behind.

## Steps

Tests first; each waits for the one before; a failed must-pass stops.

| Step | What | Must pass |
|---|---|---|
| g1 | Model: latch, lost values, reset, limit, F1 to F4 | every host, no GPU; I1 to I11 still pass |
| g2 | Hooks; `Result`s passed up (section 1); `GpuFailed`; `failure()`, `is_lost`, the `try_` calls; drop | every case's check 1; existing tests pass except the two named below; counters unchanged |
| g3 | `recover()` | every case's check 2 |
| g4 | The demo redraws through a hooked failure; timing; report | `frame_wall` not established above 1.00 |

## Portability notes

The core-portable subset gains one `Error` variant; Forma is not
involved. Vulkan (D-103) has only a lost
device (memory): a port keeps the contract, the model and hook 1, and
its `recover()` also remakes the device and what hangs from it. This
design keeps nothing the GPU wrote, so a port gives nothing up.

## Alternatives considered

| Course | For | Against |
|---|---|---|
| A. Error only; later calls refused | least code | every app rebuilds the renderer |
| B1. Keep rasters older than the failure | a cheaper retry | old buffers and bases kept at each growth and compaction; images have no last-writer value; unsound if a kernel wrote out of bounds [N]; impossible on Vulkan |
| **B2. Reset in place (this doc)** | ids and values go on; kernels kept | the retry is a whole first frame: 2.36 ms back to back on Glyph, an older build [the study]; larger scenes not looked up |
| C. Rebuild the renderer | the only course when the device is gone | kernels compiled again; ids and values restart at 0, so a stale id names another raster |
| A retry limit in the renderer | protects a careless app | the app has better grounds: time, what failed |

## Protected files and approved texts touched

- `spinext-core/src/renderer.rs`: the trait's sentence that such
  failures panic and `Error` has no variant.
- `spinext-core/src/error.rs`: "Every error the specification
  defines"; the variant; `Display`, the one exhaustive `match`
  [review-030].
- `MetalRenderer::completed`'s text and design/014's public surface:
  "has completed" becomes "has finished".
- Tests restated: `tests/timeline_model.rs`
  `a_failed_command_buffer_panics_where_first_seen`;
  `keep_flush_panics_on_an_error` (`metal.rs`).
- Amended by this doc, not edited: design/014 "Failure" and Q4 (a);
  design/019 section 5 "Errors"; design/012 Topic 4.
- Not touched: `SPEC.md`, `COUNTERS.md`, the goldens, `cpu`, `simd`.

## Open questions introduced

- **OQ-75 — Kernel-reported faults as errors**, in place of a panic.
- **OQ-76 — A limit on ordinary waits:** `wait_until` has none; one
  there is on every frame's path.
- **OQ-77 — Loss below this layer on Fuchsia:** whether a session
  survives a lost device.

## Questions for the owner

| # | Question | Options | Pick |
|---|---|---|---|
| Q1 | Which course | A; B1; B2; C | B2 |
| Q2 | How a failure reaches the caller | (a) `Error::GpuFailed` from calls returning `Result`; the others keep their panic and gain `try_` twins; `failure()` beside; (b) `failure()` only, every call panics if it is ignored; (c) `try_` twins of every call, the trait untouched | (a) |
| Q3 | What a reset releases | (a) every raster, flat and image id; (b) rasters only: arena and image ids kept, texels zero, which rests on kernels never writing out of bounds [N] and is untrue on Vulkan | (a) |

Approval covers the picks, sections 1 to 5, the steps, and the
changes under "Protected files" as listed.

## Not known

What Metal does with command buffers committed after a failed one;
whether a stopped kernel can write outside its buffers. The design
rests on neither.
