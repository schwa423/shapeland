# 038 — Spinext behind Shapeland's renderer interface
Status: Approved (2026-12-24, D-176), steps s1 to s3
Answers: OQ-24 (the scene mapping, and the picture's first way to the
screen). Bears on OQ-36, OQ-53, OQ-102, D-37 items 3 and 4. Picks 1
and 2 are answered (D-172), 3 to 8 too (D-175).

Marks: [R] read, in the code or document named; [M] measured, report
under `spinext/reports/`; [I] inferred here; [N] not known. Times: one Apple M1 Max, frames back to back,
1280 × 800 unless said.

## Summary

`crates/render` says what to draw and has one renderer, Vello, on wgpu.
Spinext has three forms: `cpu` (the reference), `simd` (threads),
`metal` (GPU). It keeps a *raster* (a shape's coverage, made once)
between frames; a frame places *instances* (a raster at a whole-pixel
offset, with a colour). **Proposed: one new trait for a renderer that
draws into bytes, a new crate that puts all three forms behind it, and
names for shapes issued above the renderers. `metal` putting its own
picture in the window is the next step, with a design of its own.**

| # | Question | Pick | Reason | Cost |
|---|---|---|---|---|
| 1 (answered) | Where it stands | a new crate, `crates/render-spinext`, on one new trait in `crates/render`, `PixelRenderer` | today's trait cannot be implemented elsewhere [R]; a renderer that writes bytes needs no wgpu type; Forma is one | one trait to keep |
| 2 (answered) | Way to the screen | bytes, uploaded by today's engine, for all three forms; `metal` by a copy back first | no new GPU code, no `unsafe`; runs wherever wgpu does, Android included | a copy back and an upload a frame; measured in s3 |
| 2b | Presenting alone | the next step after s3, by a design of its own | D-172; s3 times the copies so that its gain is known | section 8 |
| 3 (answered) | What the interface must say | names for shapes; a lost GPU and a refusal as errors of one call; the rest as today | section 3 | the list is sent whole each frame |
| 4 (answered) | Identity | an owner above the renderers issues names, in a crate without graphics; each renderer is told to put and to drop a path | two renderers then draw one scene; the scene graph can hold a name | callers state a shape once and move it by transform |
| 5 (answered) | Choice and comparison | an environment variable at start; a second renderer may draw the same scenes off screen | one window, one present | the limits against Vello are the owner's, from a histogram |
| 6 (answered) | Shapes past the limits | cut to the surface in the new crate | a scene is never dropped for one shape's size | Spinext's clipper moves to a crate both use |
| 7 (answered) | May wait | images and gradients on Spinext, effects, sweep, two windows, strokes | none is in the harness's demo | |
| 8 (answered) | Order | after `spinext-paint-core` is merged; s1 to s3 | section 7 | |

Least sure: what the copies cost; Vulkan.

## Context

- The seam: `Renderer::render(scene, target, damage)` draws into a wgpu
  texture view; `RenderTarget` and `Gpu` have private wgpu fields and
  `Engine::with_renderer` is private, so no other crate can implement
  it [R, `renderer.rs`, `engine.rs`]. `Engine` owns two frame images,
  copies last frame's *damage* (the rectangles a frame changes) forward
  between them, and copies the finished image to the surface [R].
- A window's frames are BGRA8 on Metal; headless tests use RGBA8 [R,
  `gpu.rs`]. Spinext writes RGBA [R, `spinext-core/src/target.rs`].
- `Scene` holds solid fills of a rectangle or circle, image items, and
  on `spinext-paint-core` gradient items [R]. The demo calls
  `run_frame`, which checks nothing and returns no error [R].
- All three forms implement `spinext_core::Renderer`, whose `render`
  writes a `Target` of bytes; for `metal` that is a copy back of the
  damaged tiles, 0.07 to 0.11 ms on a frame of new fills [M,
  `s4-metal-performance.md`].
- On `spinext-paint-core`, `spinext_tests.rs` puts `cpu` behind the
  seam in a test: a fixed size, no resize, the whole surface copied
  each frame [R].
- Spinext's demo cuts a fill larger than the coordinate limits to a
  rectangle around the surface [R, `spinext-timing/src/demo/clip.rs`].

## Goals / Non-goals

Goals: the harness's demo drawn by Spinext; rasters reused between
frames; a route that fits Forma unmodified and a Vulkan port (floor
1.3, D-135). Non-goals: the scene graph (M3); a text API.

## Design

### 1. Where it stands

| Option | Cost |
|---|---|
| (a) A module of `crates/render`, beside Vello | one crate builds both renderers on every host; `metal` later lifts `forbid(unsafe_code)` there |
| (b) A new crate on one new trait (answered) | the trait; a public constructor on `Engine` |
| (c) Three crates: interface, Vello, Spinext | (b), and Vello's tests move; nothing reaches the screen sooner |

`PixelRenderer`, in `crates/render`, names no graphics type:

- It is given the scene, the surface's size and the damage. It returns
  its own bytes, borrowed, the whole surface, and says their channel
  order.
- Inside the damage the bytes are the frame's. Outside they may be
  what they were or the frame's: so a renderer may draw one rectangle
  around the damage. Forma takes a byte slice, a channel order and one
  crop rectangle [R, `forma/src/renderer/cpu.rs`], and fits unmodified.
- `put_path`, `drop_path`, `resize`, `support()`; errors `Lost` and
  none other.

The engine wraps one as a `Renderer`: it uploads the damaged rows only,
at the size of the day, and swaps red and blue while copying when the
target's order differs. The portable crates gain no dependency.

### 2. The way to the screen

| Way | Copies a frame | Waits | Needs |
|---|---|---|---|
| A. Bytes, uploaded (answered) | the upload, 4.1 MB at most, 9.8 MB at scale 2 [I]; the engine's copy out [R]; `metal`'s copy back | `metal`: one | nothing new |
| B. A Metal texture wrapped as a wgpu texture (`texture_from_raw`, `unsafe` [R, wgpu-hal 29.0.4]) | buffer to texture, at least 12 µs, 38 at 2048 × 2048 [M, `image-probe.md`]; the copy out | one a frame, two queues being unordered: about 200 µs warm, 740 after 20 ms idle [M, `research/spinext-metal-cost-audit.md`] | Spinext on wgpu's device (no such constructor [R]); wgpu's inner API |
| C. `metal` presents alone, as Spinext's demo [R, `window/present.rs`] | one whole-surface pass, in no report [N] | the same one | section 8 |

On Vulkan and Android, A runs through wgpu as it stands [I]. C there
needs its own swapchain, pre-rotation and a lost surface [I; design/026
leaves presentation out [R]].

### 3. What the interface must say (answered, D-175)

| Matter | Today [R] | Options | Pick |
|---|---|---|---|
| Which items stayed the same | not said | a flag an item; names; a kept list with edits | names; the list is still sent whole |
| Damage | rectangles | as is; a bit a tile | as is |
| A frame in flight (issued, not finished) | no notion | a timeline value; a call that waits | nothing yet: under A every form has finished when `render` returns |
| A failed GPU | Vello panics | panic; an error; the engine redoes it | `FrameError::Lost` from a new `Engine::draw`: the loop does not advance, the crate recovers (design/030) and makes its rasters again from the paths it was put; the caller draws in full |
| A refusal | `SceneError` from `run_scene`; `run_frame` has none | as is; skip the item | `draw` returns it; the harness calls `draw` and shows the error; callers ask `support()` while building. New reasons: an unknown path, more instances than Spinext takes |
| Images fixed or changeable | all changeable | a field now; later | later (D-161) |
| A renderer lacks an item | the scene is refused | refuse; skip; placeholder | refuse; one `Support` struct, as on `spinext-paint-core` |

`run_frame` and `run_scene` stay as they are.

### 4. Identity (answered, D-175)

A new crate without graphics, `crates/paths`: `Path` (lines, quadratics,
cubics), `FillRule`, `PathId`, and `Paths`, which issues names and never
issues one twice. The caller owns a `Paths`; an edit is a new name
(design/012). The engine passes each new path to its renderer
(`put_path(id, path, rule)`) and each release (`drop_path`), as images
go today. A path item is (name, transform, colour). Vello keeps the
curves and draws them every frame.

| Who names | Whole-pixel pan | Zoom, fractional pan | Typing, a path a glyph |
|---|---|---|---|
| (a) An owner above (answered) | every raster found: Tiger 0.82 ms, Paris 4.4 [M, `gpu-transform-g7.md`] | every raster new: 2.7 and 66.7 ms [M, same, first preparation] | 0.49 to 0.52 ms [M, `sort-passes.md`] |
| (b) Each engine, as images | the same; two renderers need a translation, and a portable scene graph cannot hold a name from a crate with wgpu | | |
| (c) The renderer, by hashing geometry | (a) and a hash of every point a frame [N] | | |

- The crate keys a raster by (name, the transform's 2 × 2 part, the
  fraction of its offset) in `spinext-retain`'s layer; the rule is the
  path's. A dropped path's rasters are released.
- **A fill without a name** (today's rectangle and circle) is keyed by
  its own numbers, less whole pixels of position. At a new fraction it
  is a new raster. The demo's five shapes move by fractions [R,
  `demo.rs`], so they are made each frame; s2 saves the demo little [I].
- Kept flattened paths (the second preparation: zoom 1.9 and 48 ms
  [M]) are not built by these steps.
- Text is above the interface. A path a (glyph, size, x phase) is the
  default; time does not separate it from a path a line while typing
  [M], segments do: none against 1,167 a keystroke [M,
  `s2-measurements.md`].

### 5. Choice, and two side by side (answered, D-175)

`SHAPELAND_RENDERER=vello|spinext-simd|spinext-metal` at start.
Comparison: a second engine draws the same scene, same names, off
screen in full every n-th frame; both are read back.

- Spinext against `cpu`: byte for byte.
- Against Vello: the one existing test counts pixels over 4 levels of
  255 apart and allows 500 of 30,000 [R]. How the two differ at edges
  is [N]. s3 records a histogram; the owner sets the limits.

### 6. Shapes past the limits (answered, D-175)

| Option | Cost |
|---|---|
| Refuse the scene | the old picture stands: one large shape freezes a zoom that Vello draws |
| Skip the shape | a wrong picture, silently |
| Cut it to the surface (answered) | `clip.rs` (700 lines and its tests) moves, text unchanged, to `spinext-retain`; `spinext-timing` re-exports it under the old name, so no import changes |

### 7. Steps

| Step | What | Must pass |
|---|---|---|
| s1 | `PixelRenderer`; the engine's upload and constructor; `Engine::draw`; the new crate, generic over `spinext_core::Renderer`, every shape rasterized each frame; the variable | a damaged frame equals a full one; an RGBA and a BGRA engine agree after `Pixels::to_rgba`; a resize draws in full; a stub that fails once gives `Lost`, then a full frame; `SHAPELAND_CHECK_BLITS=1` holds |
| s2 | `crates/paths`; path items on Vello and Spinext; the layer; the clipper | s1's pictures, bytes; a whole-pixel move makes no raster (counted); a dropped path frees its rasters; a shape of 2^30 pixels equals its hand-cut twin |
| s3 | comparison mode; the histogram; the copies timed | Spinext equals `cpu`; a report with the histogram and the copies' times |

**s1 on the screen:** the harness's bouncing shapes, in their right
colours, drawn by `simd` and by `metal`.

Per-tile (design/034), coverage chunks (design/037) and rule I (edges
moved by at most 7 levels on 0.2% of golden pixels [M, design/034])
change nothing in `spinext_core::Renderer`, `Frame` or the layer [R].
The crate uses only those and compares Spinext with itself or `cpu`;
only the limits against Vello feel the rule.

### 8. The step after: `metal` puts its own picture in the window

Decided as next (D-172); its design is its own. A type around engine,
frame loop and surface (tests pass their own loop, and `present` needs
a surface [R]); `metal` writes its one target and a pass draws it on
the window (P1 of design/009). It needs `metal`'s buffer and device
outside its testing hooks; a loss then shows in `present` as well as
in `frame`; counters, the blit check and a skipped present need a
meaning. D-37 items 3 and 4 are decided there.

**An option that design must treat: drawing straight into the
window's image**, with no buffer of our own, for scenes where most of
the picture changes each frame (games).

- What the image held is unknown on macOS (design/002, "Image
  strategy" [R]), so such a frame draws everything.
- The layer must allow writes (`framebufferOnly` NO; design/009's
  read-back check sets it [R]), and the kernel writes a texture in the
  window's format, BGRA8 [R, `present.rs`], where it writes a buffer
  today [I].
- It saves the whole-surface pass. Nobody has measured a copy into a
  drawable [N]; a private texture took 12 µs [M, `image-probe.md`].
- Switching from frame to frame [I]: the renderer keeps, for its own
  buffer, the damage since it was last written. A direct frame sets
  that to everything; the next buffered frame draws in full, then
  frames are small again. A rule picks the way by the share of the
  surface damaged; which share is for that design to measure.
- Android's images have a known age [I]; there a frame could draw the
  damage since that image was shown, straight into it.

## Portability notes

`crates/paths` and `PixelRenderer`'s contract belong to the portable
subset (Flatland's ids are the client's, D-53). The new crate, wgpu
and Vello are prototype-only.

## Testing plan

New files, and `spinext_tests.rs` line 59: one arm for a path item.

## Alternatives considered

In each section's table.

## Open questions introduced

- Image names from the same owner as path names.
- Whether the present pass is shared with `spinext-timing`.

## What approval covers

The picks; s1 to s3, each on its must-pass, after `spinext-paint-core`
is merged (it carries the wildcard in `image_tests.rs`). Existing test
lines that change: `crates/render/src/spinext_tests.rs` line 59; the
tests inside `clip.rs` move with it, unchanged. No other: not
`spinext/SPEC.md`, `spinext/COUNTERS.md`, `spinext/spec-check/`,
`spinext-testkit`, any golden or fixture, any file under a Spinext
crate's `tests/`, `crates/render/tests/gpu.rs`, `tests/images.rs`,
`tests/gradients.rs`, `src/image_tests.rs`, nor the tests of
`crates/frameloop` and `crates/damage`. A step that needs another
stops and names the line. Not covered: section 8; the limits against
Vello; Vulkan.

## Not known

- The upload's time, the present pass's, and the copy back on a frame
  that makes nothing.
- How Vello's edges differ from Spinext's, in levels.
- Any figure on Vulkan, Android or a tile-based GPU.
