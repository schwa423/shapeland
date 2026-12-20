# 013 — Spinext demo: an interactive viewer, and Tiger and Paris-30k as scenes
Status: Approved (2026-12-17, D-60), with the picks on Q7 and Q8
Answers: OQ-39. Uses the scenes D-57 fetched, the window of
[design/009](009-spinext-timing-harness.md) ("The window") and the frame
kinds and pieces of [design/012](012-spinext-retention.md) (D-58).

## Summary

**A `demo` subcommand of the timing harness's binary shows five scenes
(three multi-app, Tiger, Paris-30k) in the harness's window, with pan,
zoom and rotation about the cursor from mouse, trackpad and keys, a
shear, and a window-title readout of each frame's kind; it switches
between `metal`, `simd` and `cpu`. The loader is the corpus's
(`usvg` 0.51.0 parses, `kurbo` 0.13.1 strokes once at load) plus an
anchoring step and a home view. Nothing is downloaded. Paris-30k fits
every renderer capacity at 1280 × 800 and 2048 × 2048. Deep zoom works
by clipping, in the demo on the CPU, each fill too large for R17 to a
guard rectangle around the view, on its prepared integer vertices, so
that every pixel in the view keeps the value the unclipped fill would
give. Zoom is then limited by f64 precision, at a clamp of 2^32 px per
scene unit (about 5.7·10^9 times Paris's home view) [I].**

It is design/012's showcase: a whole-pixel pan is a *move* frame,
while a zoom, rotation or fractional pan is a *transform change* that
today prepares every fill again (about 20 ms of CPU on Paris [I]).
Scripted view sequences become harness blocks in a later step, held
while benchmarking is forbidden. The owner decided Q1 to Q6; Q7 and Q8
remain open.

## Terms

SPEC's: a *fill* (R10) is a path, a fill rule and a 2×2 transform M,
with no translation; *preparation* (R17 to R22) turns it into integer
segments; a *raster* (R11) is a rasterized fill the renderer keeps; an
*instance* (R12) places a raster at a whole-pixel offset with colour,
opacity, clip rectangle and group; *T* is the tile size. A *key* is a
(tile, instance) record the GPU places and sorts (design/006); a
*candidate* is a tile an instance's box covers, one place thread each
(`model/packed.rs` `candidates`). design/009's *block*, *b2b* and seams
*H1* (a render's GPU times) and *H2* (an in-place render's target
buffer). design/012's frame kinds: *move* (whole-pixel offsets change),
*transform change* (a 2×2 part or fractional translation changes, so
fills are prepared again), *typing step* (a few fills new), *full
redraw* (every fill new).

New here:

- **View**: x ↦ L·x + t from scene units to pixels, L a 2×2 matrix.
- **Anchor** a_i: the centre of fill i's control-point box; the loader
  stores each path relative to it.
- **Placement** of instance i: c_i = L·a_i + t, offset d_i = c_i
  rounded to whole pixels, *phase* f_i = c_i − d_i.
- **Home view**: the view fitting a scene's *home rectangle* to the
  window, centred. **Bench scenes**: Tiger and Paris-30k (D-57).
- **Guard rectangle** G: the surface grown by half its width and height
  on each side, with whole-pixel edges, fixed in device space when it is
  made.
- **Oversized fill**: one whose control points, transformed by L
  relative to its anchor, reach more than 2^14 px from it (half R17's
  2^15). A **clipped fill** is an oversized fill's prepared form after
  the clipping below.

Figures carry [M] (measured or counted, with the place) or [I]
(inferred, with its basis). Counts of the files
(`target/bench-scenes/tiger/Ghostscript_Tiger.svg`,
`.../paris/paris-30k.svg`) come from reading them as text.

## Context

Two pieces exist. design/009's window:
`winit` 0.30, a `CAMetalLayer` (`BGRA8Unorm`, 1280 × 800 physical
pixels, not resizable), a `CAMetalDisplayLink` at 120 Hz on a render
thread that owns the renderer, and the present P1 (a render pass
reading the renderer's target buffer); its `link` and `present` modules
are public; it reads no input. The corpus loader
(`spinext-testkit/src/corpus.rs`): `usvg` parses, each stroke becomes a
filled outline by `kurbo::stroke` at 0.01 px (`STROKE_TOLERANCE_PX`),
unsupported features are refused by name; `scene.rs` `from_corpus`
makes a `SceneDesc` of one identity-transform fill and one instance at
(0, 0) per outline, every nested `usvg` group a frame group.

## Goals / Non-goals

Goals: a viewer of the five scenes drawn by Spinext's renderers; a
loader for the bench scenes; every interaction a named frame kind; no
change to a renderer, `spinext-core`, the harness's workloads or the
SPEC. Non-goals: a general SVG viewer; committing either file or
anything derived from it; resizable windows (the size is fixed when
the window opens: `--size WxH`, each from 256 to 2048 physical pixels,
1280 × 800 by default; D-61); benchmark figures from the demo itself.

**3D and projective transforms are a non-goal.** A projective map
divides by a per-point w; a fill takes only a 2×2 M (R10), and R19's
count assumes one scale per curve where perspective varies it along the
path. design/012's levels bound ‖M‖_F and its exact transform is linear
integer arithmetic, so neither covers it. Covering it would take a
projective step in preparation (mapping and division before R20's
rounding, specified exactly or by a bound), flattening against the
largest local scale on each curve, R17 checked after the division with
paths clipped at w > 0, and levels per range of local scale: a SPEC
change of its own.

## Design

### Where it lives

**Conclusion: a `demo` subcommand of `spinext-timing`, in a module
`src/demo/`, reusing the window's `link` and `present`, the crate's
checksum, the bundle `spinext/scripts/make-app.sh` makes, and the
crate's dependencies; it runs no workload, records no machine state and
writes no file.**

The options are Q1's. What it must not disturb:

- **Measurements.** The demo calls no block and changes no workload,
  seam or row; its module is reached only from `demo`.
- **The privacy rule (D-41).** No monitor thread, no frontmost
  application or process name read, nothing written to disk; the
  process is named only `spinext-timing`.

It starts from a shell (`spinext-timing demo --scene tiger`) or through
the bundle (`open -n target/timing-app/SpinextTiming.app --args demo
...`), as `app` does; whether it takes key focus without the bundle is
not known (design/009: macOS 14's cooperative activation).

Dependencies: all already `spinext-timing`'s on macOS except
`spinext-simd`, a workspace crate whose one outside dependency,
`rayon`, is in `Cargo.lock`; `usvg` and `kurbo` are `spinext-testkit`'s
already. **No download.** The `resvg` tree under `spinext/corpus/`
(gitignored, fetched by `fetch-corpus.sh`, holding `usvg` 0.51.0's
source) is test data; the workspace must not depend on it, since a
clone without the corpus would not build.

### The view and the input

**Conclusion: the view is a pure value updated by a pure function of
input events, compiled on every host and tested without a window;
zoom and rotation keep the scene point under the cursor fixed.**

With c the cursor: a pan by δ sets t ← t + δ; a zoom by z about c sets
L ← z·L, t ← z·(t − c) + c; a rotation by θ about c sets L ← R_θ·L,
t ← R_θ·(t − c) + c; a shear by s sets L ← L·[[1, s], [0, 1]], t moved
to keep the point at the window centre fixed. So L = z·R_θ·H_s always,
with z clamped (Limits: 2^32 px per unit) and |s| ≤ 1: L stays
invertible.

`winit` 0.30.13, from its source in the registry (`src/event.rs`;
`platform_impl/macos/view.rs`): on macOS it reports `PinchGesture`
(magnification, f64), `RotationGesture` (degrees, f32),
`DoubleTapGesture` (smart magnify), `MouseWheel` with `PixelDelta` for
precise (trackpad) deltas and `LineDelta` otherwise, `CursorMoved`,
buttons and keys; gesture handlers update the cursor first.
`PanGesture` is iOS only.

| Input | Effect |
|---|---|
| left drag; two-finger scroll (`PixelDelta`) | pan |
| mouse wheel (`LineDelta`) | zoom about the cursor, 1.1 per line |
| pinch | zoom about the cursor by (1 + delta) |
| two-finger rotate | rotate about the cursor |
| two-finger double tap; `0` | reset to the home view |
| arrows (shift: ×50) | pan by 1 px |
| `=` / `-` | zoom about the window centre by 1.25 |
| `[` / `]` (shift: ×10) | rotate by 0.5° about the window centre |
| `,` / `.` | shear by ∓0.05 |
| `space` | spin: rotate 1° per displayed frame until pressed again |
| `f` | fractional pans on or off (Q2) |
| `1` to `5` | scene: Glyph, Line, Paragraph, Tiger, Paris |
| `c`, `s`, `m` | renderer: `cpu`, `simd`, `metal` |
| `t` | tile size 16, 8, 4 |
| `escape` | quit |

**Snapping (Q2).** By default pan deltas are rounded to whole pixels,
the remainder carried to the next event, so a pan keeps every phase: a
move frame. With fractional pans on, every phase changes: a transform
change. Zoom and rotation set t freely; later pans add whole pixels.

**Threads.** As design/009's window; the main thread forwards input
over a channel. At each display update the render thread applies the
events and renders only if something changed; otherwise the link is
paused (`DisplayLink::set_paused`).

### From a view to a frame

**Conclusion: each fill is prepared with the view's L as its 2×2 part
and its path relative to its anchor, shifted by L⁻¹·f_i; each instance
is placed at offset d_i. A move changes only the d_i; anything else
changes L or some f_i and prepares those fills again.**

R10 asks the caller to fold a fractional translation into the path.
For a point p of path P_i (relative to a_i), L·(p + a_i) + t = L·(p +
L⁻¹·f_i) + d_i: the demo prepares (P_i shifted by L⁻¹·f_i, rule, M = L)
and places it at d_i; f64 rounding moves points by far less than a
subpixel [I]. Anchoring makes R17 a bound on each fill's own size: the
fill is valid while ‖L‖₂·h_i ≤ 2^15 px, h_i its half-diagonal, wherever
it is on the surface.

A raster is kept per (fill, L, f_i), compared bit for bit: under the
identity view every phase is 0 and shared fills share rasters as today;
otherwise a fill drawn by several instances (Glyph's glyphs) gets one
raster per distinct phase. A replaced raster is released after the new
frame is issued.

**Culling.** A fill whose transformed control-point box misses G is not
prepared and has no instance; a pan that brings it inside prepares it
(a typing step in kind). At Tiger's home view every fill is kept.

**Clips.** Bench-scene instances clip to the whole surface. Multi-app
instances clip to window rectangles (`multiapp.rs`, `win.rect()`,
`win.content()`), which R12 requires axis-aligned; a rotated rectangle
is not one. Hence Q3: multi-app scenes take pans and zoom (rectangles
mapped and rounded to the nearest pixel, exact under whole-pixel pans
[I]) but not rotation or shear. Their group clips are rasters and
transform like fills.

### Clipping oversized fills

**Conclusion: only oversized fills are clipped, each against G, after
R18 to R20 have given its integer vertices and before rasterizing. The
clipper keeps every segment that enters G's interior unchanged and
replaces each run of segments outside G by its projection onto G's
border, which leaves the winding number unchanged at every point inside
G; Spinext's accumulated values (R31) are exact integrals of winding, so
every pixel at least one pixel inside G, the whole view included, gets
the unclipped fill's bytes. It is the demo's code, in `spinext-timing`,
not `spinext-core`'s and not the SPEC's.**

Which fills (Q7): only oversized ones (pick), not every fill crossing
G. An unclipped fill is prepared as specified, its raster survives
every whole-pixel pan, and other renderers give the same bytes; a
clipped fill must be clipped again whenever the view leaves G, and
costs CPU work each time. Only the fills R17 would refuse need it: at
13, 40, 133 and 1,327 times Paris's home view, 8, 17, 99 and 4,477 of
its fills are oversized (61,019 to 369,977 points among them), and of
those only the ones meeting G are clipped, a number that shrinks as G
covers less of the map [I, half-diagonals from the file].

Where: in the demo's per-frame preparation (`demo/clip.rs`), on the
render thread, in place of `spinext_core::prepare` for oversized fills.
It builds a `PreparedFill` itself (the type's fields are public,
`spinext-core/src/prepared.rs`) and checks it with
`validate_prepared_fill`.

The algorithm, per oversized fill:

1. **Vertices.** R18 to R20 as the SPEC states them, in the demo's own
   copy of the formulas (f64, the same order of operations, `f64::sqrt`
   being correctly rounded), on the anchored, phase-shifted path with
   M = L, giving vertices in subpixels as i64 with no range check; then
   32·(d_i − O) is added, O being G's centre in whole pixels. A curve
   whose transformed control box misses G grown by one subpixel is not
   evaluated: its chord stands for it, since chain and chord lie in the
   curve's hull outside G and so wind alike around every point of G.
   The copy is tested bit for bit against `prepare` on fills R17
   accepts.
2. **Keep.** A segment that meets G's open interior is kept exactly.
3. **Project.** Each maximal run of other segments, from A to B, is
   replaced by A → π(A), then π along the run, then π(B) → B, where π
   clamps each coordinate to G. For a segment outside G, π of it is a
   polyline along G's border through the corners whose extended edge
   lines the segment crosses; those crossings clamp to corners exactly,
   so all of it stays in integers. A subpath with no kept segment
   becomes its projection, a loop on the border (so a polygon enclosing
   the view becomes G's border, wound as it was).
4. **Range.** A kept segment with an end farther than 2^20 subpixels
   from O (R7's vertex limit) is shortened along itself to that box,
   its new end rounded (Q8).

Why it is exact. For a point q outside G's interior, the segment from q
to π(q) meets no interior point, so the straight-line homotopy from a
run to its projection, with the connectors to A and B, never crosses the
interior: the winding number at every interior point is unchanged, for
NonZero and EvenOdd alike. By R31, V/2048 is the integral over a pixel
of the winding number of the polygon the pieces form, the pieces of a
kept segment are the same integers, and the pieces of removed and added
segments stay in pixel squares they touch (R25), so on or outside G's
border. Hence V, and with it the coverage (R32, R33), is unchanged at
every pixel at least one pixel inside G. The view lies half a surface
inside G. Step 4 is the exception: moving an end by at most half a
subpixel at about 2^15 px from O moves the segment by at most about
1/64 · 2560 / 30,000 ≈ 0.001 px within G [I], which can flip a cut's
rounding (R24) and change a few pixels by up to 4 coverage levels of
255 (none when the shortened end is a lattice point); the title
counts such segments. It needs a single flattened segment some
30,000 px long that crosses the view.

**With anchoring and culling.** The unclipped fills keep their anchors
and phases; a clipped fill's raster sits at offset O and its phase is
already in its vertices. Culling and clipping share G: a fill missing G
is dropped, an oversized fill meeting G is clipped, every other fill is
prepared whole. A whole-pixel pan leaves the phases unchanged, so a
clipped fill's polygon only moves with O: pans stay move frames until
the view's edge comes within one pixel of G's, when G is made again
around the view and the clipped fills (only) are clipped again.

**Margin.** Half the surface per side (G is 2560 × 1600 px at 1280 × 800):
a half-surface pan in any direction before re-clipping, and every
coordinate within about 2^11 px of O, far inside R7's 2^15.

**Cost on Paris** [I]: R18 to R20 and the projection are O(points) for
each clipped fill, about 20 ns a point (11.65 ns per segment for
`prepare` on Line, plus the walk and the comparisons); at 13 to 40
times home, where the large polygons all meet G, 61,019 to 71,500
points: about 1.2 to 1.5 ms per transform change or re-clip. Deeper in,
fewer fills meet G, but a curve crossing the view is evaluated whole
(R19's n), about 1,100 points for a curve of 1 unit at 10^5 px per unit
[I, n = ⌈√(12·m)⌉].

**What then limits zoom.** The clamp of 2^32 px per scene unit
(‖L‖₂), below:

- f64 in the view: c_i = L·a_i + t and R18's products are near Z·5,300 px
  for scene coordinates up to about 5,300 units [M, the file's extents],
  so their rounding reaches half a subpixel at about Z = 2^46 / 5,300 ≈
  1.3·10^10 px per unit [I]; the clamp is three times below.
- R19's count per curve crossing the view: n ≈ √(12·Z·m_u), m_u the
  curve's second difference in units, so about 2.3·10^5 points for a
  1-unit curve at the clamp: CPU time, not a limit of the SPEC; R21's
  2^20 bounds only the kept segments, which lie in G.
- The file itself: `usvg` stores points as f32 (`tiny-skia-path`), so
  Paris's vertices lie on a grid of 6.1·10⁻⁵ to 4.9·10⁻⁴ units (f32's
  spacing for coordinates from 512 to 8,192); from about 10^4 px per unit that
  grid is visible as the shape itself, faithfully drawn [I].
- Tiger's strokes: an outline is accurate to its stroking tolerance, so
  outlines are remade when zoom enters a new level, levels a factor of
  16 apart, each at 0.01 px at its top; `kurbo` documents that it is not
  tuned for extremely fine tolerances (`src/stroke.rs`), so how deep
  that holds is not known.

This clipping belongs to the demo. A general renderer would clip to the
view during preparation, and design/012's transform stage would need the
same for deep zoom; neither is designed here.

### What each interaction does today, and what design/012 changes

**Conclusion: a whole-pixel pan costs only a retained render; anything
else is, until design/012's pieces 3 and 4, a full redraw of the fills
in view, about 20 ms of CPU on Paris [I].**

| Interaction | Frame kind | What `metal` does today (code) | Cost |
|---|---|---|---|
| whole-pixel pan, arrows | move | new offsets; whole-surface damage; validate, frame tables, place items from each raster's recorded bound (`RasterBound`), encode; GPU place, sort, segment, composite | retained whole-surface frames: 0.98 to 1.12 ms wall on six scenes [M, design/012's table, from s4-metal-performance goal 2]; for Paris not known (204,058 candidates at T16, below) |
| fractional pan, zoom, rotation, shear, spin | transform change | every fill in view prepared (`spinext_core::prepare`), queued by `rasterize_all` (a walk per fill for box, piece bound, items), old rasters released, flush chain, render | multi-app full redraws 2.46, 5.62, 5.86 ms [M, design/012's table]; Tiger about 0.65 ms and Paris about 20 ms of prepare and walks [I: about 32,600 and 1.02 million segments (Limits) at 11.65 ns each for `prepare` (Line: 858.7 µs, `spinext/reports/sq1.md` line 18, for 73,709 segments, `flattener-profile.md` line 24) and 8.2 ns for walks (Line: 606 µs, design/012)] |
| pan bringing fills into view (Paris zoomed) | move plus a few new fills | as a typing step | 533 to 1,102 µs wall for one new fill on the multi-app scenes [M, design/012's table] |
| scene or renderer switch | full redraw | all of the above for every fill | |

What design/012's pieces change, in its order: (1) the timeline:
`release()` never waits for a flush (design/014); (2) the raster-only retention layer replaces the demo's
per-(fill, L, f_i) bookkeeping; (3) the second preparation flattens
each path once per level and transforms exactly per (M, t), and the
demo's inputs are already R19b's (M = L, t's fraction f_i, the box
centre as origin), rotation needing no new level and zoom a new one
per factor of 2 in one direction (levels are powers of two, each kept
until the scale falls to a quarter of it, D-85); (4) the transform stage makes a transform change O(fills)
on the CPU plus one GPU dispatch, so spin on Paris goes from about 20
ms of CPU [I] to a move frame plus a dispatch. The key index would not
help: a pan changes every instance's keys (design/012, topic 3).

### Renderers and presentation

**Conclusion: one renderer at a time; a switch drops the old one with
its rasters and makes every raster again.** `metal` renders in place
(`render_in_place`, `InPlace::wait()`) and P1 reads its buffer through
seam H2 (`testing::in_place_buffer`), as the paced blocks do. `cpu` and
`simd` render into a `Target`, copied into a shared `MTLBuffer` of the
demo's before the same present (design/009 planned this path; it is not
built). All three draw the same bytes (R46).

### The readout

**Conclusion (Q6): the window title, at most four times a second:**
scene, renderer, T, the last frame's kind, fills prepared, CPU time to
`wait()` returning, GPU time from seam H1 (`take_render_times`), zoom
as a multiple of home, rotation, the last error. The figures are
informal; benchmarks are the harness's (D-44).

### The scene loader

**Conclusion: the corpus loader as it is, with the stroke tolerance as
a parameter and an anchoring step after `from_corpus`; nothing else is
needed by the two files.**

#### What the two files use

| | Tiger | Paris-30k |
|---|---|---|
| Size of file | 62,946 bytes (D-57) | 14,005,761 bytes (D-57) |
| Elements | `svg`, one `g`, 138 `path` [M] | `svg`, two `g`, 50,620 `path` [M] |
| Root size | a `viewBox` of 200 × 200 units, no width or height [M] | none: no `viewBox`, `width` or `height` [M] |
| Path commands | `M m c s S l L v a Z`; 239 subpaths; 9 arc commands, 10 arcs [M] | `m h v l c s Z`; 103,508 subpaths; about 708,651 line and 146,725 cubic segments; 1,248,131 points [M] |
| Fills | 130 paths filled, 39 colours [M] | all 50,620 filled, 58 distinct `fill` values; 19,836 set their own, the rest inherit from a `g` or SVG's default black [M] |
| Strokes | 52 paths stroked (44 also filled, 8 stroke only), 4 colours, five widths from 0.015 to 0.392 user units [M] | none [M] |
| Joins, caps, dashes | none stated, so SVG's miter (limit 4) and butt; no dashes [M] | |
| Transforms | none [M] | a `matrix` on the outer `g` (a y flip) and on 932 paths [M] |
| Opacity | none [M] | `fill-opacity` on 30,726 paths (six values, 0.9 on 30,341); `opacity` on 2,437 (four values) [M] |
| Fill rule | not set: nonzero [M] | not set: nonzero [M] |
| Not present | gradients, patterns, `clipPath`, masks, filters, `use`, `style`, text, images [M, by `grep` of both files] | as Tiger |

In `usvg` (`src/parser/converter.rs`), an element with an opacity or a
transform becomes its own group (`convert_group`'s `required`), and a
root with no size takes the content box's right and bottom edges
(`resolve_svg_size`, `calculate_svg_bbox`); Paris's control points
span x −2,514 to 5,269, y −2,533 to 3,232 after the flip [M], so that
size is not the map's. Hence Tiger is 182 fills (130 fills, 52 stroke
outlines) and no groups; Paris 50,620 fills in about 2,605 groups (2,604
paths with an opacity or transform, plus the outer `g`), at most 2 deep
[I].

#### Parser, stroker and mapping

- **Parser: `usvg` 0.51.0** (pick): in the lock, already
  `spinext-testkit`'s, and tested by the corpus. Our own parser for this
  subset (relative and smooth commands, arcs, inherited attributes,
  `matrix`) would need the same tests; `roxmltree` alone (in the lock)
  leaves all of it to us.
- **Stroker: `kurbo::stroke`** (decided, Q5), as the corpus loader
  calls it: f64, cubic output, SVG's joins, caps and miter limit. Its
  output grows at least as tolerance^(−1/4) (`kurbo` 0.13.1
  `src/stroke.rs`), so a level 16 times deeper has about twice the
  outline curves [I]. Outlines are in scene units, made per zoom level
  (above).
- **Mapping:** `corpus::load_svg_str_with` gains a stroke tolerance
  (existing callers pass `STROKE_TOLERANCE_PX`, so corpus results do
  not change); `from_corpus` as it is; then each path is moved by −a_i.
  Colours are premultiplied (R4, R5); `fill-opacity` and stroke opacity
  become the instance's opacity, `opacity` the group's (R13). SVG
  composites sRGB-encoded values by default, as SPEC does (R5), so the
  models match; bytes differ from other renderers by coverage and
  rounding [I].
- **Home rectangle:** Tiger's `viewBox`; Paris's, 0 to
  1,100 by 0 to 1,062 scene units after the flip, which holds 49,508 of
  the 50,620 paths' boxes [M] (a few large polygons reach far beyond the
  map). At 1280 × 800 the home scales are 4.0 and 0.753 px per unit; at
  2048 × 2048, 10.24 and 1.862 [I, arithmetic].

**Against published figures** (research/gpu-2d-state-of-the-art.md
section 2; research/mindbrix-rasterizer.md section 4), which time a
frame built from the scene with each renderer's own stroke handling:
Spinext's comparable frame is the transform change, not the move frame
(retention's advantage, with no published counterpart); Spinext
strokes once at load, so a published Tiger frame carries stroke work
Spinext's does not [I]; Rasterizer counts 301 draws for its tiger
against this file's 182 fills, so it may be another file [I], and
whether its Paris is this one is not known. Published sizes are
2088 × 1600 (Vello, Tiger, M1 Max, 1.69 ms GPU), 1600 × 1600 (Vello,
Paris, M1 Max, about 5.6 ms) and 2048 × 2048 (M4 Air); the later step
times those sizes offscreen.

### Limits

**Conclusion: Paris-30k fits every renderer capacity at its home view
at 1280 × 800 and 2048 × 2048; only at 2048 × 2048 with T ≤ 8 are its
candidates above one pass's 2^21 keys, which the renderer handles by
drawing in bands. R17 per fill is met by clipping oversized fills,
so zoom is bounded only by the clamp.** All [I], from the control-point boxes of the files at the home
view (each box grown by a pixel, as `pixel_box` in `corpus.rs`) and the
constants in the code:

| Quantity | Capacity (source) | Paris 1280 × 800 | Paris 2048² | Tiger 1280 × 800 | Tiger 2048² |
|---|---|---|---|---|---|
| keys per pass | 2^21 = 2,097,152 (`MAX_KEY_CAPACITY`, `spinext-core/src/layout.rs`) | candidates at T16, T8, T4: 204,058; 544,832; 1,786,778 | 667,268; 2,256,429; 8,350,041 | 21,644 at T16 | 129,894 at T16; 2,009,104 at T4 |
| widest tile row | a band is a row, split by columns above capacity (`candidate_bands`) | 4,531 at T16 | 19,903 at T4 | | |
| segments per fill | 2^20 (R7, R21) | longest path 7,233 lines [M] | same | 2,728 | 4,316 |
| segments per frame | pieces per chain 2^21 (`PIECE_CAPACITY`, `raster.rs`); chains are cut there, a larger fill is chunked | about 1.02 million | about 1.15 million | about 32,600 before outlines | about 51,500 before outlines |
| instances | 2^20 (R7) | 50,620 | | 182 | |
| groups, depth | 2^16, 32 (R7) | about 2,605, 2 | | 0 | |
| transformed control point | 2^15 px from the raster's origin (R17) | largest half-diagonal 3,230 units: unclipped up to 10.1 px per unit (13.5 times home); clipped beyond | 5.4 times home, then clipped | 105 units: unclipped up to 312 px per unit (78 times home) | 30.6 times home, then clipped |

Tiger's candidates are for its 138 path boxes; the 52 outlines add
boxes about as large, so at 2048 × 2048 and T4 Tiger too is drawn in
bands. Segment counts are R19's on the files' control points, without
R20's dropped zero-length segments or the closing segments.

**At a limit.** Zoom stops at the clamp. An error that still occurs
(`rasterize_all` refuses the batch, keeping none of it; `render` leaves
the target unchanged, R7) goes to the title; the previous frame stays
and `0` recovers. Internal-error panics are not caught (the `Renderer`
trait's rule). No renderer limit needs raising for these scenes.

### Scenes and files outside git

**Conclusion: a scene table in `spinext-timing`, shared with the later
blocks: the multi-app scenes as the stage blocks build them
(`workloads/stages.rs` `multiapp`, synthetic glyphs, no corpus needed),
and the bench scenes by path, checked by SHA-256.** A bench entry holds
its path under `target/bench-scenes/`, D-57's size, SHA-256 and URL,
and its home rectangle. The demo checksums the file
(`checksum::checksum_file`) and refuses a mismatch; a missing or
different file gives one message naming the path, the expected SHA-256
and URL, and that fetching needs the owner's approval, and the demo
starts on a multi-app scene. Paris is parsed on the render thread, the
title saying so.

## Steps

Each step lands after its Must pass; none needs benchmarking.

| Step | Builds | Must pass |
|---|---|---|
| dm1 | `demo` subcommand; `demo/view.rs` (view, input, clamp, placement, frame kinds; every host); the loader's tolerance and anchoring; the scene table with Tiger; window input, `metal` only; the title | view and loader tests; the corpus suite unchanged; a snippet scene through the frame builder, `metal` equal to `cpu` (GPU, under the lock); by hand: Tiger, pan, pinch, rotate, keys, reset |
| dm2 | `cpu`, `simd` and the buffer copy; multi-app scenes (pan, zoom); switching; fractional pans; spin; shear; tile size | the snippet test for `simd`; a zoomed multi-app frame equal to `cpu` on all three; by hand: each key |
| dm3 | Paris: the guard rectangle, culling, `demo/clip.rs` (the R18 to R20 copy, keep, project, range), re-clipping when the view nears G's edge, the counter in the title, the error and missing-file paths | the clipper's tests (Testing plan); culling tests on synthetic boxes; an invalid fill gives an error, not a panic; missing and altered temporary files give the message; by hand: Paris and Tiger zoomed to 10^6 px per unit and panned, spin |
| dm4 (held) | harness blocks of scripted view sequences on Tiger and Paris at 1280 × 800 and the published sizes, offscreen: `b2b` move, zoom, rotate, fractional-pan frames; `frame_wall`, `frame_cpu`, `gpu_cb`, prepare's share | as design/009's blocks; its own brief once benchmarking is allowed |

## Portability notes

Prototype-only tooling; nothing enters `spinext-core`'s portable part.
The view module is pure logic but the demo's (Shapeland's scene graph
will own transforms); the loader stays in the test kit. No renderer
changes, so Forma stays a drop-in. The phase folding is what a client
of design/012's retention layer would pass as R19b's (M, t).

## Testing plan

- **Loader, on SVG snippets written for the tests** (never the two
  files): a filled rectangle; fill and stroke on one path (two fills in
  paint order); a straight stroke of width w and length l with butt
  caps (outline area l·w within tolerance); each join and cap;
  `fill-opacity` and `opacity`; a `matrix` on a path and a y flip on a
  group; an arc against its ellipse; anchoring (each path's box centred
  on the origin); a gradient refused with `Unsupported`.
- **Frames equal to `cpu`:** a snippet scene of fills, strokes and an
  opacity group under the identity, a zoom of 1.7, a rotation of 30°, a
  shear of 0.3 and a fractional translation, drawn by `metal` and
  `simd`, byte for byte; a multi-app scene under a zoom likewise.
- **View logic, without a window:** zoom and rotation keep the point
  under the cursor fixed (to 10⁻⁹ px); a whole-pixel pan is classified
  a move and changes only offsets; fractional pans, zooms and rotations
  are transform changes; snapping's carried remainders sum to the
  input; placement reproduces L·p + t to 10⁻⁹ px; reset gives home; the
  clamp holds over seeded random event sequences; equal events give
  equal views; G is made again exactly when the view nears its edge.
- **Clipper, on small hand-written paths** under views R17 accepts, so
  the unclipped fill exists: its R18 to R20 copy equals `prepare`'s
  segments bit for bit; the frame of the clipped fill (with G set
  around a small view, as if the fill were oversized) equals the frame
  of the unclipped fill on every pixel of the view, through `cpu`, for
  NonZero and EvenOdd: polygons and cubics crossing each of G's four
  edges, a path crossing a corner region diagonally, a path winding
  twice, a subpath wholly outside, a path enclosing the view entirely,
  self-intersecting and oppositely wound subpaths, a curve replaced by
  its chord; G's own corners and edges against the projection (every
  added vertex on the border). A long kept segment shortened by step 4
  differs by at most 4 coverage levels on the pixels it crosses. A
  seeded generator (`spinext-testkit`'s `generate::fill`) runs the same
  equality on 10^4 fills and views.
- **Files:** absent and altered temporary files give the message.
- **By hand only:** window, focus, gestures, the look. The owner walks
  a list per step: each input, the title's fields, Tiger and Paris
  against a browser's rendering by eye, a minute of spin without error.

## Alternatives considered

- **Identity fills, points transformed by the demo:** the same
  arithmetic, but it hides the view from preparation and no longer
  mirrors R19b's (M, t).
- **No anchors:** R17 would bound zoom by distance from the scene's
  origin, not by fill size.
- **Each instance rounded to whole pixels, no phase:** abutting Paris
  polygons would shift by different subpixel amounts and open seams.
- **A zoom clamp at R17** instead of clipping: Paris would stop at
  about 13.5 times home.
- **Leaving oversized fills out:** holes where the largest polygons
  are, the map's background among them.
- **Clipping curves before flattening** (chopping them at G's edges):
  the kept pieces would flatten differently from the whole curves, so
  pixels in the view would not equal the unclipped fill's.
- **One outline per stroke at load:** its error grows with zoom.
- **Shapeland's harness** (`crates/harness`): Spinext is not yet
  behind its renderer abstraction.

## Questions for the owner

**Decided by the owner:** Q1, the `spinext-timing demo` subcommand;
Q2, pans snapped to whole pixels with a key for fractional pans; Q3,
multi-app scenes panned and zoomed, not rotated; Q4, deep zoom by
clipping oversized fills on the CPU, not a clamp at R17; Q5,
`kurbo::stroke`; Q6, the readout in the window title.

**Q7. Which fills are clipped.** (a) Only oversized fills (pick: every
other fill is prepared as specified and keeps its raster across pans;
the CPU work is confined to the few fills R17 refuses); (b) every fill
crossing G (less flattening of off-screen parts of mid-sized fills, but
many more per-view rasters, each re-clipped when the view leaves G).

**Q8. Kept segments longer than the vertex range.** (a) Shorten them
along themselves to R7's range around O, with one rounding, counted in
the title (pick: off by at most 4 coverage levels on a few pixels, and
only for a single segment some 30,000 px long crossing the view); (b)
split them at an exact lattice point of their line where one lies close
enough, else (a); (c) refuse the frame.

## What approval covers

Approval adopts the design with the decided questions and the picks on
Q7 and Q8, and authorizes steps dm1 to dm3: the `demo` subcommand and
module in `spinext-timing`, its clipper (`demo/clip.rs`, with its own
copy of R18 to R20, used for oversized fills only), `spinext-simd` as
its dependency, the loader's stroke tolerance and anchoring in
`spinext-testkit`, and the scene table. Until then no implementation
begins. It authorizes no change to a renderer, `spinext-core`, the
SPEC, the harness's workloads, rows or seams, or `COUNTERS.md`, and no
download; the two files stay out of git. dm4 waits for the hold on
benchmarking to lift and needs its own go-ahead.

## Not known

- Key focus from a shell without the bundle.
- Paris's parse and prepare times, its move frame at 204,058
  candidates, `cpu`'s and `simd`'s frames on it, the GPU pool's size
  with 50,620 rasters.
- `kurbo`'s outline counts for Tiger per zoom level, and how fine a
  tolerance it handles well.
- How many oversized fills meet G at a given deep view of Paris, and so
  the clipper's cost there; how often step 4 shortens a segment.
- How many Glyph instances lose raster sharing off the identity view.
- Whether published Rasterizer and Paris figures used these files.
