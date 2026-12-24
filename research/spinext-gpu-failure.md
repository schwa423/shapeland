# When the GPU fails in the middle of a frame (OQ-71)

Status: findings from reading, 2026-12-23. Nothing was built or run.
Brief: part G of `spinext/steps/day-1223b.md`. Answers nothing yet: it
ends with a pick and questions for the owner.

Marks: [R] read in the source named; [M] measured, with its report;
[I] inferred here; [N] not known; "(memory)" an outside fact recalled,
not looked up; ° a threshold set here.

## Summary (two minutes)

A *command buffer* is one batch of GPU work the renderer hands over; it
either completes or ends in error. Today an error makes `spinext-metal`
panic at the next look at that command buffer's status [R, `metal.rs`
`keep_flush`; `model/timeline.rs` `poll`, `wait_until`]. This happened
in tests five times in two days: four times macOS stopped work it
judged too slow ("Impacting Interactivity"), and once the GPU hung,
with the test beside it failing as an "innocent victim" [R,
`spinext/PROGRESS.md`, entries of 2026-12-22 12:57 (the hang and a
stop), 2026-12-23 07:05, 08:36 and 10:06].

What reading the code shows:

- **The renderer already knows most of what a failure spoils.** A
  kept thing carries the *value* (a counter, one a command buffer) of
  its last writer; an image carries that of the last command buffer
  that named it, reads included [R, `images.rs` `Held`]. If the buffer with value F fails, everything written at
  F or later is suspect, and everything older is as it was. One
  exception is large: the raster pool (the one buffer all kept shapes'
  coverage lives in). When F holds a growth or a compaction of the
  pool, the CPU has already switched to the new copy, so every kept
  raster is suspect.
- **"The last good frame" is not inside the renderer.** It draws into
  one target buffer in place. A failed frame leaves that buffer half
  written. The last good frame is whatever the display still shows.
- **Vulkan has no failed command buffer, only a lost device**
  (memory): everything goes at once. A design that keeps part of the
  GPU's state after a failure could not be carried there.

Three courses were compared (section 3):

| Course | The app sees | Lost | A frame that does not fail pays |
|---|---|---|---|
| A. Error to the caller, nothing else | an error; it must rebuild all itself | everything, and the picture until the app acts | nothing |
| B. Keep the last good frame, drop what the failed work made, try once | one late frame; an error only if the retry fails too | by reach: only rasters at F or later (B1), or all GPU-held data (B2) | B1: a record kept at each growth and compaction; B2: nothing |
| C. Rebuild the renderer | as A, done by the app or a wrapper | everything, and the compiled kernels, ids and the timeline start again | nothing |

**Pick: B2, "reset in place".** On a failure the renderer does not
panic. It says so, the display keeps its last image, and one call
empties everything the GPU wrote (pool, images' texels, target) while
keeping the device, the compiled kernels, the buffers' sizes, the ids
and the timeline. The layer above forgets what it held and the next
frame makes it all again with full damage: that frame is the one
retry. A second failure soon after is final, and goes to the app as an
error. It costs a frame that does not fail nothing: the test for a
failed status is the one that panics today. B1 (keeping older rasters)
is a later step, to be taken only if a remake proves too slow.

Not known, and the design must not rest on it: what Metal does with
command buffers committed after a failed one; whether a stopped kernel
can have written outside its own outputs; how long macOS lets a
command buffer run. Nothing here is measured. All of sections 1 and 2
is Metal on an Apple GPU (D-103); section 5 is Vulkan.

## 1. How a command buffer can end badly

Metal reports a finished command buffer as completed or as error, with
an error object [R, `metal.rs` `completion`]. The renderer keeps only
the error's text. The kinds below are Apple's error codes as recalled
(memory), matched to what was seen here.

| # | Kind | Seen here | What it means for the work |
|---|---|---|---|
| 1 | Stopped for running long ("Impacting Interactivity", or a GPU timeout) | 4 times, and 1 hang [R] | the culprit wrote part of its output; the device lives |
| 2 | Innocent victim: another's work hung the GPU, and work in flight was thrown away | once [R] | none or part of it ran; a retry should succeed |
| 3 | Refused because the process caused errors before (memory) | no | nothing ran; a retry at once is refused too |
| 4 | Out of memory, page fault, invalid resource (memory) | no | a kernel reached memory it could not have; part ran |
| 5 | Device removed (memory; an external GPU, not an Apple one) | no | every object of the device is dead |
| 6 | Never finishes | no | no status ever comes; `wait_until` has no limit [R] and would hang |
| 7 | Completed, but a kernel reported a fault of its own | by test hook | the output of that pass or chain is wrong, within its bounds |
| 8 | No command buffer, encoder or buffer could be made | no | nothing was committed; an `expect` panics [R, `metal.rs`, `kernels.rs`, `batch.rs`] |

Kind 7 is three words the CPU reads after completion: composite's
error word, a flat chain's overflow word [R, `renderer.rs`
`error_word`, `read_flat_words`], and the per-tile probe's crowded
slot [R, `spinext/steps/pt0b.md`]. They differ from 1 to 6 in one way
that matters: they are the same every time, so a retry fails again.

Where a failure is noticed today [R]: at every poll and wait of the
timeline (one place, `Timeline::poll` and `wait_until`), and at the
`commit_and_wait` calls, a dozen or so, that commit and wait in one go (a chunked
fill's earlier command buffers, the pool's growth below the default
stage selection, test hooks). Every command buffer not waited for at
once gets a value [R, `renderer.rs` module text; `raster.rs`
`rasterize_into_pool`], so none can fail unseen.

Two things found on the way [I, by reading; not run]:

- After the panic the failed command buffer stays at the head of the
  timeline's list. Any later poll panics again. `MetalRenderer`'s
  `Drop` polls when flat chains' overflow words are unread, so a
  failure with flat fills in flight panics inside the unwinding, which
  ends the process outright. `read_flat_words` guards against that
  with `thread::panicking()`; the poll before it does not.
- The Metal completion source never returns `Status::Failed`: it
  panics first. The `Failed` arm of `Timeline::poll` is reached only
  by the model's scripted queue.

## 2. What is true afterwards

Let F be the value of the first failed command buffer, and "later"
any value above F. The queue is serial, so every later command buffer
ran, if it ran, on what F left behind. **The rule: a thing is trusted
if its last writer's value is below F and nothing at F or later
writes it.** For the raster pool the values are already kept, and no
new bookkeeping is needed to apply the rule except at its growth and
compaction. For images they are not: an image's value is its last
user's, a reader included, so the rule as kept would drop images that
were only read (course B1 would need a writer's value; B2 does not).

| Kept thing | Written by | Value the CPU holds [R] | After a failure at F |
|---|---|---|---|
| Raster pool: entries, row words, headers | flushes (GPU); the CPU below the default stages | a ready-at per slot; the pool's layout value and last writer (`batch.rs` `SlotInfo`, `GpuPool`) | slots with ready-at ≥ F: lost. Older slots: intact *if* F and later hold no growth or compaction, see below |
| Pool's state (where the next raster goes) | advanced by kernels on the GPU | last writer; the CPU holds an upper bound (`end`, `exact`) | unknown once any flush at F or later ran. The CPU can write it again from what it knows of the trusted slots |
| The CPU's mirror of headers, sizes, holes | the CPU, by reading | per slot, learned or not | learned slots below F are right. Slots not yet learned, and pending releases at F or later, cannot be learned |
| Flat path arena | the CPU only; the GPU reads | none needed | intact, unless a kernel wrote outside its outputs [N] |
| Flush tables (staging sets), frame slots | the CPU; the GPU reads; counts and error words written by the GPU | a busy-until each | contents do not matter: rewritten before each use. Busy-until must be treated as passed |
| Scratch, piece keys, place records, tile ranges | the GPU, remade each use | none | do not matter |
| Images (design/024) | uploads staged by the CPU and copied by the GPU; renders into an image; a growth copy | a value per image and per staged buffer (`images.rs`) | texels written at F or later: lost. A growth copy at F or later: all texels lost |
| Images lent from outside (design/028, not built) | the producer | the done value the renderer publishes | the texels are the producer's and were only read. The release must still come, see below |
| Target buffer | every render, in place, damaged tiles only | the writers' values | if a render at F or later wrote it: not a frame at all. Full damage next |
| Damage | the caller | none in the renderer | what the app drew last is no longer what the target holds: the next frame's damage is the whole surface [R, `research/app-damage-swapchain.md`: a failed command buffer is `Full`] |
| Later command buffers already committed | | values above F | results untrusted whatever their own status. They must be allowed to finish before anything is reused |

**The pool's growth and compaction** are why "older slots are intact"
needs care [R, `batch.rs` `encode_grow`, `encode_compact`]:

- A compaction copies every held raster into spare buffers. The CPU
  swaps its handles and rewrites the mirror's bases when it *encodes*
  the copy, before the commit. If that command buffer fails, the CPU
  points at a half-written copy. The intact originals are still held,
  as the new spares, but the mirror no longer describes them.
- A growth copies into a larger buffer and the CPU drops the old one.
- So: with a growth or compaction at F or later, every raster is
  lost, unless the renderer had kept the old buffers and the old bases
  until that command buffer completed (course B1).

**How it is known that older data is intact.** By reasoning only: no
command buffer at F or later was told to write there. The rasterize
kernels' loops and indices are clamped to bounds the CPU wrote, and a
test checks each clamp with a wrong input [R,
`tests/gpu_bounded_loops.rs`; design/006 "Protecting the machine"].
That bounds what a kernel reading half-written pool data can do; the
same was not checked here for place, segment and composite [N]. There
is no checksum, and a read-back to verify would cost what a remake
costs. For kind 4 the reasoning is weakest: an index out of range is
undefined on Metal [R, design/026 section 3 table].

**Later frames already submitted.** design/014 and design/012 both
record that it is not known whether Metal runs command buffers
committed after a failed one [R, "Not known"]. Either way their output
is suspect. Their statuses still arrive, and the renderer must wait
for them (with a limit, kind 6) before it reuses any buffer: they may
still be writing.

**Lent images (design/028).** The design leaves this to OQ-71 in one
sentence: whatever is designed "must write the public event past every
outstanding done value before it goes on" [R, design/028 section 1].
A reset therefore ends with the timeline's completed value set to
issued and published, so that every producer gets its texture back. A
copy of outside content made at F or later is lost; the producer's
texture is not, so the copy is made again from it. If the thread that
owns the renderer dies instead, a producer waits for ever; design/028
already asks producers to wait with a limit [R].

## 3. The courses compared

**A. Error to the caller and nothing else.** The status becomes a
returned error; the renderer refuses every later call.

- The app sees: an error from whichever call first polled (a render,
  a `rasterize`, a release, a token's wait). The window shows its last
  image, or a torn one if the app presents the half-written target.
- Lost: everything, since nothing can be used. The app must hold the
  whole scene to start again; a layer in between cannot help it.
- Costs a good frame: nothing.
- It is the least code and it is what design/014's Q4 (b) and
  design/012's Topic 4 already describe as the next step: mark the
  value failed, report handles at or after it lost [R].

**B. Last good frame, drop the failed work's output, try once more.**

- The app sees: nothing, if the retry works, but one frame late (the
  display repeats its last image for one refresh or more). An error
  if the retry fails.
- *B1, by reach:* lost are the rasters and image texels at F or later;
  the rest stays. Costs a good frame: at each growth and compaction,
  the old buffers and a copy of the old bases kept until that command
  buffer completes. A compaction already keeps the old buffers as
  spares [R]; a growth's old buffer is alive that long anyway, since
  a command buffer retains what it uses [R, design/025 section 3].
  The copy of the bases is one pass over the held slots, at
  compactions only [I]. Not measurable in a frame; real in code: the
  pool's state must be rebuilt from the mirror, slots not yet learned
  sorted out, pending releases resolved, the image pool the same.
- *B2, whole:* lost is everything the GPU wrote. Kept: device, queue,
  compiled kernels, every buffer at its grown size, raster and image
  ids (never reused, so a stale id is refused, never mistaken), the
  timeline (values keep rising, which design/028 needs). Costs a good
  frame: nothing.
- The retry is the next frame, drawn with full damage after the layer
  above has forgotten its rasters. `spinext-retain` has the call
  already: `Layer::forget_all`, "its renderer was dropped" [R,
  `layer.rs`]. What the retry costs is a full redraw with nothing
  kept: 2.36 ms back to back and 6.38 ms paced at 16.7 ms on Glyph [M,
  `spinext/reports/s4-metal-performance.md`, goals table; an older
  build, 2026-12-16; other scenes not looked up]. Larger scenes pay
  their first frame again.

**C. Rebuild the renderer.** Drop it, make a new one.

- The app sees: as A, with the recovery written once in a wrapper.
- Lost: as B2, and also the compiled kernels (compile time not
  measured for this [N]), the buffers' grown sizes, and continuity:
  raster ids start again at 0 [R, `next_id`], so an id the app still
  holds names a different raster without any error; timeline values
  start again at 0, so a done value given to a producer is never
  reached unless the old renderer publishes on its way out.
- Costs a good frame: nothing.
- It is the only course there is when the device itself is gone
  (kind 5, and Vulkan).

**Also weighed.**

- *Falling back to the CPU renderer for the frame.* `cpu` and `simd`
  give the same pixels by the conformance suite [R, `renderer.rs`
  type text]. Correct and slow; it belongs to the app, after a final
  failure, not inside `spinext-metal`.
- *Retrying in smaller pieces.* A retry after kind 1 may be stopped
  again for the same reason. Committing each chain in a command
  buffer of its own for the retry frame would give macOS shorter
  pieces. Not proposed now: whether the stop is by command buffer or
  by kernel is not known [N].
- *Retrying kind 7.* Pointless, it is the same every time. The fault
  names a fill; that fill's batch is dropped and the app is told.

## 4. Testing without hanging the GPU

No test may run a kernel that runs long: that is what stops the
machine's other work, and what the cases of the summary were.

- **The seam.** `Timeline` is generic over its completion source [R,
  `model/timeline.rs` `Completion`], and the model's `ScriptedQueue`
  already has `fail(place, text)` with one test [R,
  `tests/timeline_model.rs`
  `a_failed_command_buffer_panics_where_first_seen`]. For the real
  renderer the same seam is a test hook, beside `force_error_word`:
  *report the command buffer with value v as failed, with this text,
  once it has really finished.* The GPU does all its work; only the
  renderer is told otherwise. In production the hook's list is empty
  and is looked at only where a finished status is classified.
- **Making the loss real.** Told-but-not-true would let a recovery
  pass that still reads lost data. A second hook, used with the first,
  overwrites from the CPU what the rule of section 2 calls lost (pool
  slots at v or later, the pool's state, the target, image texels)
  with a pattern, after everything in flight has finished. The check
  is then the suite's usual one: pixels after recovery equal `cpu`'s.
- **Cases.** A failure in: a flush alone; a render that joined a
  flush; an early flush with a later render in flight; a command
  buffer holding a compaction; one holding a growth; a render into an
  image; with a token unread; with a release pending; twice in a row
  (the final error); kind 7 by `force_error_word`. Kind 6 on the
  model only: a scripted command buffer that never finishes, against
  a wait with a limit.
- **Model first.** The states and the rule ("no read of anything at
  or after F; nothing reused before all in flight have finished") go
  into `model/timeline.rs` as invariants, tested on every host with no
  GPU, as I1 to I8 are.
- **That a good frame pays nothing.** The existing counters of a
  frame (command buffers, encoders, waits, bytes read back and
  uploaded) are pinned by tests and must not change; and one
  comparison in the timing harness, not established above 1.00.

Not testable here: what a truly stopped kernel leaves behind (kind 1
for real), and kinds 3 and 4.

## 5. What Vulkan adds

All of this is from memory, apart from the cited lines.

- **There is no failed command buffer.** A submit is accepted, or a
  call returns "device lost". After that the device and everything
  made from it is unusable; the app destroys it and makes another,
  sometimes on another physical device. Waits on a lost device return
  in finite time.
- So of the three courses only C exists there, and B2 is its nearest
  kin: "everything the GPU wrote is gone". B1 has no meaning on
  Vulkan. A shared rule for both renderers can only be: *after a
  failure, every raster and image content is lost; ids and the
  timeline go on.* On Vulkan the reset also remakes device, buffers
  and pipelines (a pipeline cache shortens that).
- The timeline semaphore that design/026 uses as the completed value
  dies with its device [R, design/026 section 5, "Completion"]. A
  point lent to a producer must therefore be written from the CPU
  side of a new device, or the producer's limit ends its wait.
- A lost device has happened to another renderer on phones: an index
  out of range in a shared array, a wild write on Mali, cost Vello a
  device on two Pixel models [R,
  `research/spinext-vulkan-feasibility-findings.md` section 3.7]. On
  Android, then, loss is more likely than on an Apple GPU, and kind 1's
  "stopped for being slow" has no reported form: a driver may kill
  the context instead [N].
- Vello's "robust" path is the one example in the repository's
  research of a renderer that plans for a bad frame: it reads a buffer
  of sizes back and runs the frame again with larger buffers [R,
  `research/gpu-2d-state-of-the-art.md`, Vello's retention]. That is
  kind 7 handled by a retry with a changed input. The research holds
  nothing on how Rive, Vello or Spinel treat a failed submit [N].

## 6. The pick, and its steps

**B2: reset in place; the display keeps its last image; one retry; a
second failure is final.**

Why not the others: A leaves every app to write the recovery and
shows a frozen or torn window until it does. C loses the compiled
kernels and, worse, lets old ids and old values mean something new. B1
saves a remake that should be rare, at the price of the most delicate
code in the renderer (the pool's state rebuilt from a mirror), cannot
be proven safe for kind 4, and cannot exist on Vulkan.

What happens, in order:

1. A poll or wait finds value F failed. No panic. The timeline
   records F, the text and the kind; the renderer is *failed*.
2. While failed, calls that would commit or read GPU data return an
   error. Tokens of renders at F or later report "lost", not pixels, and
   go on doing so after the reset, when completed has passed their
   values: the renderer must remember which values were lost.
   The caller does not present the target.
3. The caller calls `recover()`. It waits, with a limit°, for every
   command buffer in flight to finish; marks every raster id released
   and every image's content lost; writes the pool's state back to
   empty from the CPU; zeroes the target; sets completed to issued and
   publishes it (design/028's loans come back). Kernels, buffers and
   capacities stay.
4. The layer forgets its rasters (`forget_all`, or a form of it that
   keeps what the CPU holds). The next frame is made whole, with full
   damage.
5. A failure before 60° good frames have passed since the last is
   final: `recover()` refuses, and the app has its error.
6. Kind 7 takes the same road to the caller but no reset and no
   retry: the batch is dropped, the error names the fill.

Design steps it would need (a design doc first, D-1):

| Step | What | Must pass |
|---|---|---|
| g1 | Model: failed values, the lost rule, reset, wait with a limit, as invariants; scripted cases of section 4 | every host, no GPU |
| g2 | The two hooks; the timeline returns the failure where it panics; the renderer's failed state and errors; the `Drop` fault of section 1 fixed (its test needs the first hook) | a command buffer failed with flat rows unread gives an error, not an abort; existing tests unchanged but those that assert the panic; the frame counters unchanged |
| g3 | `recover()`; the layer's forgetting; the cases of section 4 against `cpu` | pixels equal after every case |
| g4 | The demo and the timing harness keep running through a hooked failure; report | a good frame's time not established above 1.00 |

Protected text it touches: the `Renderer` trait says such failures
panic and that `Error` has no variant for them [R,
`spinext-core/src/renderer.rs`]; design/014 Q4 (a) and design/019's
"Errors" say the same. Each would be amended, by name, in the design.

## 7. Questions for the owner

| # | Question | Pick |
|---|---|---|
| Q1 | Which course | B2, reset in place; B1 only after a measurement shows a remake is too slow |
| Q2 | How the failure reaches the caller: a new `Error` variant on the trait's calls (changes approved text), or a separate `health()` query with the trait's calls still panicking if it is ignored | the variant, with the query beside it |
| Q3 | How many retries, and when a failure is final | one; final if it comes again within 60° good frames |
| Q4 | After a final failure: an error and a still window, or the app draws with the CPU renderer (same pixels, slow) | the error; the fallback is the app's choice and may be shown in the demo |
| Q5 | The limit on a wait for work that never finishes | 2 s°, then treated as a final failure, since nothing can be reused safely |
| Q6 | Do kernel-reported faults (error word, overflow word, a crowded per-tile slot) use the same report | yes, as their own kind: no reset, no retry, the fill named |
| Q7 | Is a product on Fuchsia expected to survive a lost device at this layer, or does the session die and the system compositor show the last frame | not known to this study; it decides how much of g3 and g4 is worth building |

## Not known

- What Metal does with command buffers committed after a failed one,
  and whether a process that caused a stop is refused for a time
  (kind 3 is from memory).
- How long macOS lets a command buffer run, and whether the stop is
  counted by command buffer or by kernel.
- Whether a stopped or faulting kernel can write outside the buffers
  it was given. The pick assumes it can.
- The time to compile the kernels, and the cost of a whole remake on
  the large scenes with today's build.
- Metal can be asked, per command buffer, which encoder faulted
  (memory). Whether asking costs anything on a good frame is not
  known; it would help a report, not the recovery.
- How Rive, Vello and Spinel handle a failed submit.
