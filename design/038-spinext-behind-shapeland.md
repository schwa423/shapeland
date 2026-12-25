# 038 — Spinext behind Shapeland's renderer interface
Status: Draft
Answers: OQ-24. Bears on OQ-36, OQ-53, OQ-102, and D-37 items 3 and 4.

Marks: [R] read, in the code or document named; [M] measured, report
under `spinext/reports/`; [I] inferred here; [N] not known. Times: one
Apple M1 Max, frames back to back.

## Summary

`crates/render` says what to draw and has one renderer, Vello, on wgpu.
Spinext has three forms: `cpu` (the reference), `simd` (threads),
`metal` (GPU). It keeps a *raster* (a shape's coverage, made once)
between frames; a frame places *instances* (a raster at a whole-pixel
offset, with a colour). **Proposed: a crate of its own, in two moves.
First `simd` draws into bytes that today's engine uploads: Shapeland's
demo on the screen with no new GPU code. Then `metal` owns its target
and presents it itself.**

| # | Question | Pick | Reason | Cost |
|---|---|---|---|---|
| 1 | Where it stands | a new crate, `crates/render-spinext`; `crates/render` gains two traits that name no wgpu type | `crates/render` forbids `unsafe` [R] and Metal needs it; a renderer that writes bytes (Forma is one) then needs no wgpu | two traits to keep |
| 2 | Way to the screen | `simd`, `cpu`: bytes, uploaded by the engine. `metal`: presents alone | fewest copies; the pass exists and is tested in Spinext's demo [R]; nothing of wgpu's inner API | a second present path in the harness; a Vulkan port brings its own swapchain |
| 3 | What the interface must say | names for shapes; `frame` then `present`; an error for a lost GPU; the rest as today | section 3 | the list is sent whole each frame |
| 4 | Identity | the scene graph names a shape; the engine issues the name, as for images | an edit is a new name (design/012); no hashing of geometry | callers state shapes once and move them by transform |
| 5 | Choice and comparison | an environment variable at start; a second renderer may draw the same scenes off screen to be compared | one window, one present | the tolerance against Vello is the owner's, from a measured histogram |
| 6 | May wait | effects, sweep gradients, two windows, images from outside, strokes | none is in `Scene` today [R] | |
| 7 | Order | s1 shows the demo on `simd` | section 7 | |

Least sure: what the present pass and the upload cost; all of Vulkan.

## Context

- The seam: `Renderer::render(scene, target, damage)` draws into a wgpu
  texture view; `RenderTarget` and `Gpu` hold wgpu types with private
  fields, so no other crate can implement it [R, `renderer.rs`].
  `Engine` owns two frame images, copies last frame's *damage* (the
  rectangles a frame changes) forward between them, and copies the
  whole finished image to the surface [R, `engine.rs`].
- `Scene` holds solid fills of a rectangle or circle, and image
  items; gradient items are on branch `spinext-paint-core` [R].
- `metal` makes its own device and queue, keeps one target, a buffer
  of RGBA8 bytes, and writes only damaged 16 × 16 tiles [R,
  `spinext-metal/src/renderer.rs`]. Two frames may be *in flight*
  (issued, not finished on the GPU) [R, design/025].
- Spinext's demo presents alone: it waits for the render, then one
  render pass on its own queue reads the buffer onto the *drawable*
  (the image the window shows next), and waits for that pass: P1 of
  design/009 [R, `window/present.rs`].
- On `spinext-paint-core`, `spinext_tests.rs` puts `cpu` behind the
  seam, in tests: every shape rasterized each frame, the damaged
  rectangles copied into the target through a wgpu buffer [R].

## Goals / Non-goals

Goals: the harness's demo drawn by Spinext; rasters reused between
frames; a route that fits a Vulkan port (floor 1.3, D-135) and Forma
unmodified. Non-goals: the scene graph (M3); a text API; any change
to Spinext's rules or tests.

## Design

### 1. Where it stands

| Option | Cost |
|---|---|
| (a) A module of `crates/render`, beside Vello | lifts `forbid(unsafe_code)` there, or keeps `metal` out; one crate builds both renderers on every host |
| (b) A new crate on two new traits in `crates/render` (pick) | the traits; the harness depends on one more crate |
| (c) Three crates: interface, Vello, Spinext | (b), and Vello's tests move; nothing reaches the screen sooner |

The traits, in `crates/render`, with no graphics type:

- `PixelRenderer`: "draw this scene's damage into these bytes, keep the
  rest". The engine wraps one as a `Renderer` by the upload that
  `spinext_tests.rs` has. For `simd`, `cpu`, and a Forma port.
- `Backend`: owns its target and its present: `frame(scene, damage)`,
  `present()`, `resize`, `support()`, the path and image calls,
  `read_pixels()`. `Engine` implements it as it works today, with the
  `FrameLoop` inside; the harness holds a `Box<dyn Backend>`.

The portable crates gain no dependency.

### 2. The way to the screen

| Way | Copies a frame | Waits | Needs |
|---|---|---|---|
| A. Bytes: the renderer writes memory, the engine uploads the damaged rectangles | the upload, 4.1 MB for a whole surface at 1280 × 800 [I]; the engine's whole-surface copy out [R]; for `metal` also a copy back, 0.07 to 0.11 ms [M, `s4-metal-performance.md`] | `metal`: one | nothing new |
| B. Shared memory: a Metal texture wrapped as a wgpu texture (`texture_from_raw`, `create_texture_from_hal`, both `unsafe` [R, wgpu 29.0.4]) | buffer to texture, at least 12 µs at 1280 × 800 and 38 at 2048 × 2048 [M, `image-probe.md`]; the copy out | one CPU wait a frame, two queues being unordered: about 200 µs warm, 740 µs after 20 ms idle [M, `research/spinext-metal-cost-audit.md` section 3] | Spinext on wgpu's device (no such constructor [R]); wgpu's inner API, which changes between versions [I] |
| C. Spinext presents alone, as its demo | one whole-surface pass, in no report [N] | the same wait under P1; none under P2 (the pass on the renderer's queue; design/009, not found built [N]) | a Metal layer on the window; `metal`'s target buffer and device, reachable today only through its testing hooks [R] |

Pick: A for `simd` and `cpu`; C for `metal`. With C the two frame
images and the forward copy go unused: one target that keeps its
pixels needs only the frame's own damage (D-37 item 3: one buffer,
read after the wait; item 4's union only with a target per drawable).

Vulkan and Android [I throughout; design/026 leaves presentation out
[R]]: under C the port owns a swapchain and ends each frame with one
pass onto its image; whether a compute kernel may write a swapchain
image differs by surface, so the pass is the portable form. Timeline
semaphores (core since 1.2) order two queues with no CPU wait. Under B
wgpu would bring the Android surface, B's one advantage. What a
whole-surface pass costs on a tile-based GPU is [N].

### 3. What the interface must say

| Matter | Today [R] | Options | Pick |
|---|---|---|---|
| Which items stayed the same | not said: coordinates inside each item | a flag an item; names (section 4); a kept list with edits | names; the list is still sent whole |
| Damage | rectangles, `&Damage` | as is; a bit a tile (`research/app-damage-swapchain.md`, B) | as is. Spinext takes up to 65,536 rectangles [R] |
| A frame in flight | no notion | a timeline value in the interface; `frame` then `present`, which waits; a callback | `frame`/`present`, at most one frame between them; no value crosses |
| A failed GPU | Vello's render panics | panic; an error and the caller draws again; the engine keeps all bytes to redo | `FrameError::Lost`: nothing is presented, the backend recovers (design/030), shapes survive (paths are on the CPU), images are written again, the next frame is full |
| Images fixed or changeable (OQ-102) | all changeable | a `use` field now; later | later, as D-161; nothing here closes it |
| A renderer lacks an item | `Scene::check` refuses the scene before the renderer sees it | refuse; skip the item; a placeholder | refuse; one `Support` struct holds every word, as on `spinext-paint-core` |

### 4. Identity

| Who names a shape | Pan, whole pixels | Zoom | Typing |
|---|---|---|---|
| (a) The scene graph: `Engine::create_path -> PathId`; an item is (path, transform, paint) (pick) | every raster found; offsets change. Tiger 0.82 ms, Paris 4.4 ms at 1280 × 800 [M, `gpu-transform-g7.md`] | every raster new, flattened paths kept by level: 1.9 and 48 ms [M, same] | glyphs found: 0.45 to 0.6 ms [M, `sort-passes.md`, via `research/app-ui-framework-text.md`] |
| (b) The renderer, by hashing each item's geometry | (a) plus a hash of every point every frame [N how much] | the same | the same |
| (c) Position in the list | holds | holds | an inserted item renames all after it |

The crate keys a raster by (name, the transform's 2 × 2 part, the
fraction of its offset), as Spinext's demo does [R, `demo/frame.rs`],
in `spinext-retain`'s layer, which releases what a frame did not ask
for. A pan by a fraction makes every raster new (1.85 and 47.5 ms
[M]); snapping stays the scene's policy. Vello ignores names.

Text is not in the interface: a layer above lowers it to named paths.
One path a (glyph, size, x phase), placed at whole pixels, is the
default; one path a line where positions leave that grid
(`plan/background.md`). A line gets a new name at each edit: 1,167
segments a keystroke against none [M, `s2-measurements.md` 5c].

### 5. Choice, and two side by side

`SHAPELAND_RENDERER=vello|spinext-simd|spinext` at start; `metal`
only on macOS. Alternatives: a key at run time (two presents on one
window); a build-time choice (no comparison).

Comparison: the second backend draws the same scene off screen, in
full, every n-th frame; `read_pixels` of both are compared.

- Spinext against Spinext's `cpu`: byte for byte.
- Spinext against Vello: the one existing test counts pixels more than
  4 levels of 255 apart and allows 500 of 30,000 [R, `spinext_tests.rs`].
  How the two differ at edges is [N]. Step s3 records a histogram on
  the demo's scenes; the owner sets the limits. Alternative: exempt
  pixels near an edge, which hides a moved edge.

### 6. What waits

Effects (`Scene` has no effect item [R]); sweep gradients (no
renderer draws one [R]); two windows (`metal` has one target [R]);
images from outside (design/028); strokes; shapes beyond Spinext's
coordinate limits, which are refused; P2; BGRA output (OQ-36: the
present pass swaps red and blue [R]).

### 7. Steps

| Step | What | Must pass |
|---|---|---|
| s1 | `PixelRenderer`; the new crate with `simd` behind it, every shape rasterized each frame as in `spinext_tests.rs`; the environment variable | a damaged frame equals a full one, bytes; `SHAPELAND_CHECK_BLITS=1` holds; **the bouncing shapes show in the harness's window** (the owner's eyes) |
| s2 | `PathId`, path items, the retention layer | the same pictures as s1, bytes; a whole-pixel move makes no raster (counted) |
| s3 | comparison mode; the histogram | Spinext equals `cpu`; the report, for the owner |
| s4 | `Backend`; `Engine` behind it | every existing test unchanged |
| s5 | `metal` presenting alone; its buffer and device given outside the testing hooks | presented pixels equal `cpu`'s with red and blue swapped (design/009's t3 check); resize draws in full |
| s6 | `Lost` and recovery | a planted failure: nothing presented, then a full frame equal to `cpu`'s |
| s7 | images; gradients once `spinext-paint-core` is merged | their existing tests, on Spinext |

### 8. Per-tile and the new coverage rule

Per-tile (design/034) changes how `metal` stores a raster and sorts a
frame; design/037 how coverage memory is taken; rule I moves slanted
edges by at most 7 levels on 0.2% of golden pixels [M, design/034].
None changes `spinext_core::Renderer`, `Frame` or the layer's calls
[R, design/034]. The crate uses only those, and its tests compare
Spinext with itself or with `cpu`, which change rule together. Only
the limits against Vello feel the rule.

## Portability notes

`PixelRenderer` is the seam for Forma, unmodified: a CPU renderer that
writes a buffer [I; its code was not read]. Names for paths belong to
the portable subset (Flatland's ids are the client's, D-53). The new
crate, wgpu and Vello are prototype-only.

## Testing plan

New files only: the new crate's tests; in `crates/render`, a test of
the upload adapter with a stub.

## Alternatives considered

In each section's table. Also: Spinext's picture as an image item of
Vello's scene (one more copy, and Vello's frame cost).

## Open questions introduced

- One target a window, or a renderer a window.
- The present pass: moved out of `spinext-timing` into a crate both
  use, or written twice.
- When Vello gets a crate of its own (option 1c).

## What approval covers

The picks; steps s1 to s7, each on its must-pass; in `spinext-metal`,
two accessors outside `testing`. **No protected file changes:** not
`spinext/SPEC.md`, `spinext/COUNTERS.md`, anything under
`spinext/spec-check/`, `spinext-testkit`'s sources, fixtures or
goldens (`goldens.txt`, `goldens-flat.txt`, `goldens-images.txt`), nor
any file under a Spinext crate's `tests/`. Shapeland's tests stay as
they are: `crates/render/tests/gpu.rs`, `tests/images.rs`,
`tests/goldens/static_scene.png`, `src/image_tests.rs`,
`crates/frameloop/src/tests.rs`, `crates/damage/src/model_tests.rs`.
A step that needs one of these stops and names the line. Not covered:
the limits against Vello; Vulkan work; merging `spinext-paint-core`.

## Not known

- The present pass's time and the upload's.
- Whether a test pins that `metal`'s buffer and device are reachable
  only through its hooks.
- Any figure on Vulkan, Android or a tile-based GPU.
- How Vello's edges differ from Spinext's, in levels.
