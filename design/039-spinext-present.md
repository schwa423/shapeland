# 039 — Spinext copies its render target into the window
Status: Approved (2026-12-25, D-179), picks 1 to 7, steps p1 and p2
Answers: D-37 items 3 and 4; the render-target half of OQ-24. Bears on OQ-36.
Basis: D-172, D-175, D-176; design/038 section 8.

Marks: [R] read in the code or document named; [M] measured, report
under `spinext/reports/`; [M, raw] measured, in raw tables under
`target/timing-data/` that no committed report quotes; [I] inferred
here; [N] not known; (memory) a platform fact recalled, not read.
One Apple M1 Max. *Back to back*: frames with no pause.

## Summary

Words as in `plan/glossary.md`: Spinext *draws* into its **render
target** (a buffer of RGBA8 words kept between frames; *target* for
short where one is just named), and *the copy* takes the finished
pixels to the **window image** (Metal: drawable; Vulkan: swapchain
image).

After design/038 `metal` draws into its one render target, sends the
damage back to the CPU, and wgpu uploads it. **Proposed: `metal` keeps
its render target, and one copy on its own queue takes it to the window
image with no wait on the CPU. Drawing straight into the window image is
described as the option D-172 asks for; it is approved later, by
itself.**

For approval now, macOS only:

| # | Question | Pick | Reason; cost |
|---|---|---|---|
| 1 (answered) | Owner of layer, device, queue, loop | the new crate makes the `CAMetalLayer` on the renderer's device; the queue stays in the renderer; each redraw the main thread reads the window's occlusion, then asks for a window image | no wgpu here, paced as Vello's is; about 10 lines of `unsafe` |
| 2 (answered) | The cut | one trait, `Presenter`, above engine, loop and surface, carrying what design/038's s2 and s3 need | tests keep their own loop; the harness's three fields become one |
| 3 (answered) | The copy, its queue | today's render pass of one triangle, in a command buffer of its own on the renderer's queue, by one new call shaped like `image_pass`; its shader compiled at first use | no wait; ordered against the next render; known to the timeline; no stored hash changes |
| 4 (answered) | Frames in flight (D-37 item 3) | one render target; up to two frames in flight, two sets of the lists the CPU writes | one queue: a render target a slot gains nothing |
| 5 (answered) | Damage (D-37 item 4) | age unknown: the window's whole area. Age known: the tiles damaged since that image was drawn. The parameter stays | 66 to 81 µs [M, raw]; a port needs the union |
| 6 (answered) | A lost GPU | `FrameError::Lost` from `draw`; recover; a full frame; `Lost` again, and a new try next frame, if recovery fails | design/030; up to two bad frames may have been shown [N] |
| 7 (answered) | Skipped | nothing drawn; the damage is held for the next frame | no GPU work, and no hang, for a hidden window |

Section 8 describes the direct form, with picks 8 to 11 of its own,
for a later approval after the per-tile decision.

Least sure: what a failed command buffer shows; every figure at 4K.

## Context

- The harness holds an `Engine`, a `FrameLoop<2>` and a
  `PresentSurface` [R, `crates/harness`].
- `render_in_place(frame, tile, damage)` commits a render and returns a
  token, `InPlace`, without waiting; `damage` replaces the frame's own.
  A frame with no damaged tile commits nothing [R, `renderer.rs`].
- `composite` never reads the render target and writes it in its last
  statement. The target is hazard-tracked [R].
- `image_pass` hands a caller a command buffer on the renderer's
  queue; its commit takes a timeline value [R, `images.rs`].
- Tests hold every source a new renderer compiles to stored hashes
  [R, `tests/gpu_image_plain.rs`, `tests/image_sources/mod.rs`].
- `spinext-timing`'s window waits for the render, runs the copy on its
  own queue, and waits again (P1) [R, `window/present.rs`]. The copy,
  display-paced, meadow at 1920 × 1080: **66 to 81 µs of GPU** over
  four runs, **1.4% of the frame's 5.11 ms in the same runs** [M, raw:
  `paced4-link`]. The GPU's clock was low there; back to back
  the copy is [N].

## Goals / Non-goals

Goals: no copy back, no upload, no CPU wait on a `metal` frame.
Non-goals: `cpu` and `simd` (design/038's upload stays); a frame
scheduler; two windows; Vulkan code.

## Design

### 1. Owners

| Option | Cost |
|---|---|
| (a) The new crate makes the layer from the window's view, on the renderer's device (pick) | `raw-window-metal`, `objc2-quartz-core` and `unsafe` in `crates/render-spinext`, as in `spinext-timing`'s `open` [R] |
| (b) wgpu's surface stays; its layer reached through wgpu's inner API | `unsafe` on an unpromised API; two owners of one layer |
| (c) The harness makes it | Metal types in the harness |

`MetalRenderer::device()`, a testing hook [R], becomes production
API; the queue is never handed out.

**Loop.** Each redraw, on the main thread: read the window's occlusion
state (as `spinext-timing`'s `window_visible` does [R]); if hidden,
`Skipped`; else `nextDrawable`. wgpu checks first too: `nextDrawable`
on a hidden window can hang for a second [R, `review-039.md`, citing
wgpu-hal 29.0.4]. The alternative, a render thread on a display link
(76.5% of frames start on an efficiency core, 91.2% after a sleep [M,
`PROGRESS.md`, 2026-12-24]), waits for a scheduler's design.

### 2. The cut

`Presenter`, in `crates/render`, without graphics types:

- `draw(scene, damage) -> Result<Shown, FrameError>`; `Shown` is
  `Presented` or `Skipped`;
- `put_path`, `drop_path`, `support()`, as `PixelRenderer` has them
  (design/038 s2);
- `read_back() -> Pixels`, the frame last drawn (s3's comparison);
- `resize`, `counters`.

Two implementations:

- `WgpuPresenter`: today's engine, loop and surface; Vello, `cpu` and
  `simd` unchanged.
- `SpinextWindow`, in `crates/render-spinext`: layer, `MetalRenderer`,
  one render target. It uses the scene translation, the clipper and the
  retention layer of design/038's `SpinextRenderer`, the same code.
  No `FrameLoop`: one image has no age.

Rejected: a third way inside `Engine` (an optional wgpu device).

**Counters:** `pixels_blitted` stays 0; `pixels_copied_out` is the
window's area a copy; new: `presents`, `skipped`. **`SHAPELAND_CHECK_BLITS=1`**
here reads the render target after each frame and requires the bytes of a
full render by `simd`.

**Damage after an error.** `Refused`: nothing happened, and the caller
still owes the damage, as with `run_scene` today [R]. `Skipped` and
`Lost`: the presenter holds it; after `Lost` it makes its next frame
full by itself.

### 3. The copy and its queue

| Option | Waits a frame | Cost |
|---|---|---|
| P1: wait, then a queue of our own | one: about 200 µs warm, 740 after 20 ms idle [M, `research/spinext-metal-cost-audit.md`] | built |
| P2, a command buffer of its own on the renderer's queue (pick) | none | `present_pass(&InPlace)` gives the command buffer and the render target, refuses a token a later render has written over (the token lists its writers [R]); its commit takes a value |
| P2 inside the render's command buffer | none | the renderer's `issue` carries a caller's encoder |

The copy is today's: a render pass of one triangle, a fragment reading the buffer, red
and blue swapped by the BGRA8 attachment, `framebufferOnly` YES [R,
`present.metal`]. Two changes:

- **Its size** goes with each copy by `setFragmentBytes`, not in a
  buffer rewritten at a resize: an earlier copy may be in flight.
- **Its source is compiled at the first `present_pass`**, not in
  `MetalRenderer::new`, and no kernel file is edited. Checked: the
  tests of the stored sources and hashes pass untouched; a new test
  counts the sources compiled by `new` (as now) and after one copy
  (one more).

### 4. Frames in flight, and what the render target promises

`draw` returns when render and copy are committed; a third frame
waits for a slot (design/025) or a window image. **The render target holds frame N from its completion until
the next render is committed; a copy committed before then shows N.**
One queue and hazard tracking put render N + 1 after copy N, so a
render target a slot would buy no overlap and cost 8.3 MB at 1080p [I].

### 5. Damage

- **Age unknown (macOS)** (design/002 [R]): the copy covers the
  window's whole area.
- **Age known (Android, Fuchsia)**, not built: (1) the window's whole area;
  (2) from the kept render target, the tiles damaged since that image was
  drawn; (3) no kept target, each window image healed by rendering that union
  into it (`research/app-damage-swapchain.md`, idea A). (2) first: it
  needs no writable window image. `blit_damage(age)` leaves out
  the frame's own damage [R]: record the frame, then ask with age + 1.
  `Presenter` asks its window for an age, `None` here.
- `render_in_place`'s `damage` stays: the frame's own on the kept
  render target, the union by age on a port.

### 6. A lost GPU

Nothing waits: frame N + 1 and its copy can be committed before
frame N's failure is met (`GpuFailed`, design/030 [R]). `draw` then
returns `FrameError::Lost`, presents nothing, calls `recover()`,
forgets its rasters and holds full damage. If `recover()` fails (a
command buffer still running after 2 s [R]), the next `draw` tries
again and returns `Lost` until it succeeds.

| Option | Cost |
|---|---|
| (a) `presentDrawable` in the copy's command buffer (pick) | whether Metal shows a window image whose command buffer failed is [N]; if so, up to two bad frames, then one skipped |
| (b) Present from a completion handler, if completed | a second thread; late by its wake-up |
| (c) Wait for the render first (P1) | section 3's wait |

### 7. Skipped

- Window hidden, or no window image given: nothing drawn; `Skipped`; the
  damage is held and joined to the next frame's.
- No damaged tile: no render, no copy.
- Resize: new window image size, new zeroed render target [R], full frame.
- A late frame is not counted: without a display link there is no
  deadline.

### 8. The option: drawing straight into the window image

Not for approval now. Picks: 8, what is written; 9, which frames;
10, the probe; 11, `spinext-timing` moves onto the shared copy with
this form, keeping its display link and bookkeeping.

**What it needs (8).**

- The last kernel writes a write-only BGRA8 texture where it writes
  the render target: `unpack_unorm4x8_to_float(word)`; the format swaps, and
  the bytes are the buffer's [I; a read-back checks it]. For
  `composite` that is its last statement and one binding, in both its
  forms (plain, with images). The per-tile path's last kernel is its
  blend (design/034 t3, t7), on a probe branch so far: it needs a form
  of its own, so this waits for that choice.
- **No kernel file is edited.** The direct form is made in Rust by a
  substitution that fails unless each text occurs exactly once, and is
  compiled at first use, as section 3's.
- Every tile is damaged. The render's destination, today the target
  or an image [R, `render_unwaited`], gains a third; the present
  joins its commit.
- The layer is `framebufferOnly` NO (memory); the blit check reads
  the window image.
- Alternative: the last kernel as a fragment over a quad: works with
  YES and without storage images; a second kernel to keep equal.

**What it saves** on a whole-window frame:

| | 1920 × 1080 | 3840 × 2160 |
|---|---|---|
| The copy | 66 to 81 µs, 1.4% of the frame [M, raw] | [N] |
| Bytes moved | 8.3 MB read, 8.3 written [I] | 33.2 and 33.2 [I] |

**Which frames (9).** (a) The app turns it on for good: a menu over a
game redraws everything. (b) The app allows it; taken after a run of
whole-window frames, left at the first other (pick). (c) By the share
damaged: it wins only when nearly all is damaged, so (b) with a knob.

**Returning.** The render target missed every direct frame, so the first
frame back is rendered in full. The run's length is the break-even d0
measures, a full frame over a copy: a scene alternating such a run
with one small frame then loses under one copy a frame [I].

**Probe d0 (10)** (under 5 minutes, a probe branch, meadow at both sizes):

- Judged: back to back, off screen, into a private BGRA8 texture; K
  (render target and copy) and D (direct) alternate frame by frame in one
  run. A frame's GPU time is the union of its command buffers' spans.
  D's first frame equals `cpu`.
- Reported (D-44): K in the window, `framebufferOnly` NO beside YES.
- Rule, fixed before: the direct form goes to the owner as written if
  D is below K by half of K's copy or more at both sizes; the fragment
  form is asked about if D is above K at either; anything between
  stops and asks.
- It also gives the break-even: K's full frame over K's copy.

## Steps

| Step | What | Must pass |
|---|---|---|
| p1 | `present_pass`, `device()`; `Presenter` with paths and read-back; `SpinextWindow` on the kept render target | the first frame read back equals `cpu`, red and blue swapped; a damaged frame equals a full one; no wait counted; the checks of sections 2 and 3 hold |
| p2 | loss, skip, resize, counters | a stub that fails once gives `Lost`, then a full frame; a recovery that fails gives `Lost` again, then recovers; a hidden window asks for no window image and its damage reaches the next frame; a resize with a copy in flight shows both sizes right |

Later, each by its own approval: d0; then the direct form, the timing,
and `spinext-timing` on the shared copy.

## Portability notes

Assumed of Metal (D-103): hazard tracking; `presentDrawable`; for the
option, a window image a kernel may write. On Vulkan (floor 1.3, D-135),
all from memory, none read:

- A window image is a storage image only if the surface offers
  that usage; RGBA8, Android's usual format, must support storage,
  BGRA8 need not. Which phones offer it is [N].
- A swapchain not matching Android's current transform is rotated by
  the compositor at a cost. The copy rotates for nothing; direct maps
  (x, y) at the last write [I].
- The image's index gives its age by our count; old contents are not
  promised. `VK_KHR_incremental_present` passes the damage on.
- Fuchsia: the client's own buffers, so age and contents are known;
  whether a kernel may write them is [N].


## Testing plan

New files only. Alternatives: in each section.

## Open questions introduced

- A render thread, display link and scheduler for Shapeland.
- `cpu` and `simd` through the same copy.

## What approval covers

Picks 1 to 7; steps p1 and p2, each on its must-pass, on macOS, after
design/038's s3. No existing test line and no stored hash changes: not
`spinext/SPEC.md`, `spinext/COUNTERS.md`, `spinext-testkit`, any
golden, any file under a crate's `tests/`, any kernel file, nor the
tests of `crates/frameloop` and `crates/damage`. A step that needs one
stops and names the line. Not covered: picks 8 to 11, d0 and section
8; Vulkan; a display link in Shapeland.

## Not known

- The copy at 4K, and back to back.
- A kernel's write to a window image; `framebufferOnly` NO's cost.
- What Metal shows after a failed command buffer.
- Any figure on Vulkan, Android or a tile-based GPU.
