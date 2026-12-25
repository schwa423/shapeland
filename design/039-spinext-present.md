# 039 — Spinext puts its own picture in the window
Status: Draft
Answers: D-37 items 3 and 4; the target half of OQ-24. Bears on OQ-36.
Basis: D-172, D-175, D-176; design/038 section 8.

Marks: [R] read in the code or document named; [M] measured, report
under `spinext/reports/`; [M, raw] measured, in raw tables under
`target/timing-data/` that no committed report quotes; [I] inferred
here; [N] not known; (memory) a platform fact recalled, not read.
One Apple M1 Max. *Paced*: one frame a display period; *back to back*:
no pause.

## Summary

After design/038 `metal` draws into its one *target* (a buffer of RGBA8
words kept between frames, damaged tiles only written), copies the
damage back to the CPU, and wgpu uploads it. **Proposed: `metal` keeps
its target, and one pass on its own queue draws it onto the window's
image (the *drawable*) with no wait on the CPU. As an option, a frame
whose damage is the whole surface is written by the last kernel
straight into the drawable.**

| # | Question | Pick | Reason; cost |
|---|---|---|---|
| 1 | Owner of layer, device, queue, loop | the new crate makes the `CAMetalLayer` on the renderer's device; the queue stays inside the renderer; the harness's main thread asks for a drawable each redraw | no wgpu on this path, paced as Vello's is today; about 10 lines of `unsafe` |
| 2 | The cut | one trait, `Presenter`, above engine, loop and surface | tests keep their own loop; the harness's three fields become one |
| 3 | The pass, its queue | today's triangle, in a command buffer of its own on the renderer's queue, by one new call shaped like `image_pass` | no wait; ordered against the next render; known to the timeline |
| 4 | Frames in flight (D-37 item 3) | one target; up to two frames in flight | one queue: a target a slot gains nothing |
| 5 | Damage (D-37 item 4) | age unknown: the whole surface. Age known: the tiles damaged since that image was drawn. The parameter stays | 73 µs [M, raw]; a port needs the union |
| 6 | A lost GPU | `FrameError::Lost` from `draw`; recover; a full frame | design/030; one bad frame may have been shown [N] |
| 7 | Skipped or late | nothing drawn; the damage is held for the next frame | no GPU work for a hidden window |
| 8 | Direct: what is written | `composite`'s last statement writes a texture | one line differs; `framebufferOnly` NO; a second compiled form |
| 9 | Direct: which frames | the app allows it; taken after 32° whole-surface frames in a row, left at the first other | a return costs one full frame, about 29 passes [I] |
| 10 | Direct: timing | both forms in one binary on the meadow: off screen back to back (judged), display-paced (reported) | D-44; probe d0 first |
| 11 | Shared window code | the pass and its shader once, in `spinext-metal`; display link and run bookkeeping stay `spinext-timing`'s | one shader to bound-check; `spinext-timing` moves in p3 |

° a threshold set here. Least sure: what a failed command buffer shows;
what `framebufferOnly` NO costs; every figure at 4K.

## Context

- The harness holds an `Engine`, a `FrameLoop<2>` and a `PresentSurface`;
  `present` copies an image to wgpu's surface texture. `FrameLoop`
  needs two images [R, `crates/harness`, `engine.rs`, `frameloop`].
- `render_in_place(frame, tile, damage)` commits a render and returns a
  token, `InPlace`, without waiting; `damage` replaces the frame's own.
  A frame with no damaged tile commits nothing [R, `renderer.rs`].
- `composite` runs one thread a pixel of each damaged tile, never reads
  the target, and writes it in its last statement. Metal's hazard
  tracking orders the target between command buffers [R].
- `image_pass` hands a caller a command buffer on the renderer's queue;
  its commit takes a timeline value and no slot [R, `images.rs`].
- `spinext-timing`'s window waits for the render, runs a pass on its
  own queue, and waits again (P1) [R, `window/present.rs`]. So
  measured, display-paced at 120 Hz: **73 µs of GPU at 1920 × 1080**
  (4 runs), 65 to 68 at 1280 × 800 (one run); with its wait 518 and
  477 to 486 µs [M, raw: `paced4-link`, `t3w`].
- The meadow (D-136's side-scroller, every frame whole): 2.58 ms back
  to back at 1080p, 2.11 of GPU; 6.84 and 6.21 at 4K; at 120 Hz GPU
  4.32 and 9.89 [M, `side-scrollers.md`].

## Goals / Non-goals

Goals: no copy back, no upload, no CPU wait on a `metal` frame; the
direct option, timed. Non-goals: `cpu` and
`simd` (design/038's upload stays); a frame scheduler; two windows;
any Vulkan code.

## Design

### 1. Owners

| Option | Cost |
|---|---|
| (a) The new crate makes the layer from the window's view, on the renderer's device (pick) | `raw-window-metal`, `objc2-quartz-core` and `unsafe` in `crates/render-spinext`, as in `spinext-timing`'s `open` [R] |
| (b) wgpu's surface stays; its layer is reached through wgpu's inner API | `unsafe` on an API wgpu does not promise; two owners of one layer |
| (c) The harness makes the layer | Metal types in the harness |

`MetalRenderer::device()`, a testing hook today [R], becomes
production API; the queue is never handed out. **Loop:** each redraw the main thread calls `nextDrawable`,
which waits for a free one (memory: up to 1 s, then nil; three by
default), as wgpu does beneath Vello (memory). The alternative, a
render thread on a display link, did not keep the frame's thread on a
fast core (76.5% of starts on an efficiency core [M, `PROGRESS.md`,
2026-12-24]) and sends scenes between threads; it waits for a
scheduler's design.

### 2. The cut

`Presenter`, in `crates/render`, names no graphics type:
`draw(scene, damage) -> Result<Shown, FrameError>`, `resize`,
`counters`; `Shown` is `Presented` or `Skipped`.

- `WgpuPresenter`: today's engine, loop and surface; Vello, `cpu` and
  `simd` unchanged.
- `SpinextWindow`, in `crates/render-spinext`: layer, `MetalRenderer`,
  retention layer, one target. No `FrameLoop`: one image has no age.

Rejected: a third way inside `Engine` (an optional wgpu device; tests
pass their own loop); `FrameLoop<1>` (the type forbids it [R]).

**Counters:** `pixels_blitted` stays 0; `pixels_copied_out` is the
surface a pass, 0 on a direct frame; new: `presents`, `skipped`,
`late`, `direct_frames`, `returns`. **`SHAPELAND_CHECK_BLITS=1`** has
no two images to compare; here it reads the target after each frame
and requires the bytes of a full render by `simd`.

### 3. The pass and its queue

| Option | Waits a frame | Cost |
|---|---|---|
| P1: wait, then a queue of our own | one: about 200 µs warm, 740 after 20 ms idle [M, `research/spinext-metal-cost-audit.md`] | built |
| P2, a command buffer of its own on the renderer's queue (pick) | none | `present_pass(&InPlace)` gives the command buffer and the target, refuses a token a later render has written over (the token lists its writers [R]); its commit takes a value |
| P2 inside the render's command buffer | none | `issue` carries a caller's encoder; a frame with early flushes has several buffers [R, design/025] |

The pass is today's: one triangle, a fragment reading the buffer, red
and blue swapped by the BGRA8 attachment, `framebufferOnly` YES [R,
`present.metal`].

### 4. Frames in flight, and what the target promises

`draw` returns when render and pass are committed. Frame N + 1 is
prepared while N is on the GPU; a third waits for a slot (design/025)
or a drawable. **The target holds frame N from its completion until
the next render is committed; a pass committed before then shows N.**
One queue and hazard tracking put render N + 1 after pass N, and a
queue runs its buffers in order, so a target a slot would buy no
overlap [I] and cost 8.3 MB at 1080p, 33.2 at 4K [I].

### 5. Damage

- **Age unknown (macOS)**: a drawable's past is not promised
  (design/002 [R]); the pass covers the surface.
- **Age known (Android, Fuchsia)**, not built: (1) the whole surface;
  (2) from the kept target, the tiles damaged since that image was
  drawn (`DamageHistory` has the union [R]); (3) no kept target, each
  image healed by rendering the union into it
  (`research/app-damage-swapchain.md`, idea A). (2) first: it needs no
  writable swapchain image. `Presenter` asks its surface for an age,
  `None` here.
- `render_in_place`'s `damage` stays: the frame's own on the kept
  target, the union after direct frames or by age.

### 6. A lost GPU

Nothing waits, so frame N's failure is met by frame N + 1's render or
pass (`GpuFailed`, design/030 [R]). `draw` returns `FrameError::Lost`,
presents nothing, recovers, forgets its rasters; the next frame is
full.

| Option | Cost |
|---|---|
| (a) `presentDrawable` in the pass's command buffer (pick) | whether Metal shows a drawable whose command buffer failed is [N]; if so, one bad frame, then one skipped |
| (b) Present from a completion handler, if completed | a second thread; late by its wake-up |
| (c) Wait for the render first (P1) | section 3's wait |

### 7. Skipped or late

| Case | What happens |
|---|---|
| No drawable (hidden window, display asleep) | nothing drawn; `Skipped`; the damage is held and joined to the next frame's |
| No damaged tile | no render, no pass |
| GPU done after the deadline | shown at a later refresh (memory); counted in `late` |
| Resize | new drawable size, new zeroed target [R], full frame |


### 8. Drawing straight into the drawable

**What the last kernel writes.** A second form of `composite`, chosen
by a define as its level formats are [R]: the last statement writes
`unpack_unorm4x8_to_float(word)` to a write-only BGRA8 texture; the
format swaps, and the bytes are the buffer's [I; the read-back checks
it]. Every tile is damaged, nothing being known of the drawable. The
render's destination, today the target or an image [R,
`render_unwaited`], gains a third; the present joins the render's
commit. The layer must be `framebufferOnly` NO (memory). Alternative:
`composite` as a fragment over a quad: works with YES and where a
swapchain image cannot be a storage image; a second kernel to keep
equal.

**What it saves** on a whole-surface frame:

| | 1920 × 1080 | 3840 × 2160 |
|---|---|---|
| The pass | 73 µs [M, raw]: 1.7% of the meadow's 4.32 ms of GPU at 120 Hz; at most 3.5% of 2.11 back to back [I] | [N]; by pixels at most 0.29 ms, 3% of 9.89 [I] |
| Bytes moved | 8.3 MB read, 8.3 written [I] | 33.2 and 33.2 [I] |
| Memory | none: the target is kept | none |

A kernel's write to a texture
against a buffer is [N] (reads: within 1.5% [M, `image-probe.md`]).

**Which frames.**

| Rule | Cost |
|---|---|
| (a) The app turns it on for good | a menu over a game redraws everything |
| (b) The app allows it; taken after 32° whole-surface frames in a row, left at the first other (pick) | a counter |
| (c) By the share damaged | a direct frame draws everything, so it wins only above 1 − 73/2110 = 0.965 [I]: (b) with a knob |

**Returning.** The target missed every direct frame, so the first
frame back is rendered in full: at most the meadow's 2.11 ms of GPU,
29 passes [I]; hence 32.

**Probe d0, before p3** (under 5 minutes, a probe branch, display-
paced, meadow at both sizes, 4 runs alternating): K, target and pass,
`framebufferOnly` YES; K′, the same with NO; D, direct. Rows: GPU a
frame with its pass, wall to the commit, missed frames; D's first
frame read back equals `cpu`. Rule: p3 is built as written if D is
below K by half a pass or more at both sizes; if D is above K at
either, p3 stops and the fragment form is asked about. If K′ is above
K by 3%° or more, the layer is NO only while direct is allowed.

**Timed** (p3), both forms in one binary. Judged: back to back, off
screen, into a private BGRA8 texture. Reported: display-paced, in the
window (D-44).

## Steps

| Step | What | Must pass |
|---|---|---|
| p1 | `present_pass`, `device()`; `Presenter`; `SpinextWindow` on the kept target | the first frame read back equals `cpu`, red and blue swapped; a damaged frame equals a full one; no wait counted; section 2's check holds |
| p2 | loss, skip, resize, counters | a stub that fails once gives `Lost`, then a full frame; a refused drawable draws nothing and its damage reaches the next frame |
| d0 | the probe | its rule |
| p3 | direct; `spinext-timing` on the shared pass; the timing | direct frames equal `cpu`; the frame after a return equals a full render; a report with both forms |

## Portability notes

Assumed of Metal (D-103): hazard tracking; `presentDrawable`; a
drawable a kernel may write. On Vulkan (floor 1.3, D-135), all from
memory, none read:

- A swapchain image is a storage image only if the surface's supported
  usage has the storage bit; only colour attachment is required. RGBA8,
  Android's usual format, must support storage; BGRA8 need not. Which
  phones offer it is [N].
- Android reports a current transform; a swapchain that does not match
  is rotated by the compositor at a cost. The pass rotates for
  nothing; direct maps (x, y) at the last write only [I].
- The acquired image's index gives its age by our own count; core
  Vulkan, as I recall, does not promise the old contents.
  `VK_KHR_incremental_present` tells the compositor the damage.
- Fuchsia: the client's own buffers, presented by id, so age and
  contents are known; whether a kernel may write them is [N].

`Presenter` is prototype-only; the age it asks for is portable.

## Testing plan

New files; p3 changes `window/present.rs`, which has no tests [R].

## Alternatives considered

In each section's table.

## Open questions introduced

- A render thread, display link and scheduler for Shapeland.
- `cpu` and `simd` through the same pass.
- Whether a failed command buffer's drawable is shown.

## What approval covers

Picks 1 to 11; steps p1, p2, d0, p3, each on its must-pass, after
design/038's s3. No existing test line changes: not `spinext/SPEC.md`,
`spinext/COUNTERS.md`, `spinext-testkit`, any golden, any file under a
crate's `tests/`, nor the tests of `crates/frameloop` and
`crates/damage`. A step that needs one stops and names the line. Not
covered: Vulkan; a display link in Shapeland; the thresholds marked °,
which the owner sets after d0.

## Not known

- The pass at 4K, and back to back at any size.
- A kernel's write to a drawable; `framebufferOnly` NO's cost.
- What Metal shows after a failed command buffer.
- The per-tile path's last kernel: not on this branch, not read.
- Every figure on Vulkan, Android or a tile-based GPU.
