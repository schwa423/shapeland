# Notes: cross-frame reuse of unchanged subgraphs (OQ-23)
Status: Working notes, not a design · Date: 2026-12-12 (revised same day)
Feeds: OQ-23, the M3 scene-graph design, M5 measurement · Related: OQ-7,
OQ-15, OQ-18, OQ-20, [renderer-damage-findings.md](renderer-damage-findings.md),
[spinel-like-renderer.md](spinel-like-renderer.md)

The goal behind OQ-23: a Flatland-shaped scene stitches vector subgraphs
from several components into one global scene, and most of those
subgraphs are unchanged from one frame to the next. Which work can be
reused rather than redone, at what level, and is it worth building?

This note covers the savings model, how to measure it before building
anything, and the snapping policy that decides when reuse is exact. What
a renderer built for reuse would look like is in
[spinel-like-renderer.md](spinel-like-renderer.md).

*Revision note:* the first version of this file claimed that Spinel's
raster format allowed byte-exact re-placement at 1/32-pixel offsets, and
that whole-pixel snapping therefore bought nothing. Both claims were
wrong (see section 3) and have been removed.

## 1. What raster reuse would save

A Spinel-style frame has two kinds of work:

- **Per-path geometry work:** flatten curves into lines, then rasterize
  the lines into per-tile coverage records. Retaining this result (a
  "raster") across frames is what raster reuse saves.
- **Per-frame composition work:** place rasters into the frame, sort the
  placed tile keys, then accumulate coverage and shade each tile.

So, roughly: saving ≈ (share of frame time spent on geometry) × (fraction
of geometry reusable this frame). The second factor shrinks because:

- Reuse is exact only for whole-pixel translations (section 3); other
  translations, scaling and rotation need re-rasterization.
- Damage culling (OQ-7, now required; see the survey's 2026-12-12 update)
  already avoids recording subgraphs outside the damage. Reuse then adds
  savings only for unchanged geometry that *does* touch the damage (e.g.
  a complex static background under a moving cursor), plus large-damage
  cases such as scrolling and window drags.
- Retained rasters cost GPU memory.

How composition work scales depends on the design. In Spinel as shipped
it scales with the whole scene on every frame where anything changes
(reset, place everything, sort everything). A composition built only
over the damaged tiles makes it scale with the damage instead, and
per-subgraph persistent key indices would remove per-key work for
unchanged subgraphs even inside the damage; see
[spinel-like-renderer.md](spinel-like-renderer.md) sections 3 and 4.

Existing evidence that raster reuse pays somewhere: both Vello
sparse-strips renderers already cache rasterized glyphs in an atlas, and
text is the most common repeated geometry.

## 2. Estimating the savings before building anything

1. **Stage split on the M1.** Upstream's `vello_bench` benchmarks
   flattening, strip generation (sparse strips' equivalent of
   rasterization), tiling, sorting and fine rasterization separately; run
   it on scenes shaped like our workload. GPU timestamps on `vello_gpu`'s
   passes (wgpu-profiler or an Xcode Metal capture) give the GPU side.
   This is the OQ-20 instrumentation already planned for M5.
2. **Workload characterization.** Log each subgraph each frame as
   unchanged, translated by whole device pixels (and whether by a
   multiple of the tile size), translated by a fraction of a pixel,
   otherwise transformed, or content-changed. Also tag where each
   translation happens: at a view boundary (a window moving) or inside a
   session (content scrolling). Weight by geometry size; replay over
   typical interactions (scrolling, dragging a window, small animations,
   typing).
   *Our own scene graph is not representative yet.* This needs plausible
   content: several UI apps, or a system UI plus a launcher plus apps,
   composited into one image, the way a real Fuchsia session would be.
   Designing that content is a task in itself and belongs with the M3/M4
   demo work. The same content doubles as a source of test scenes
   ([spinel-like-renderer.md](spinel-like-renderer.md) section 6).
3. **Ablation for a direct upper bound.** In a fork of `vello_gpu`, keep
   each path's strips from the previous frame and replay them when the
   path is unchanged (or moved by an amount the strips tolerate: sparse
   strips are rows a few pixels tall, so vertical moves that aren't a
   multiple of the row height can't reuse them directly). Time real
   frames with and without; the M1 byte-exact oracle checks the replay
   changed no pixels. Days of work, not weeks.
4. **Baselines.** Forma must remain a drop-in behind our `Renderer`
   trait anyway; a Forma backend gives a measured CPU baseline on our
   own scenes, and `vello_cpu` a second one.
5. **The eventual renderer measures itself** with per-stage GPU
   timestamps, and its CPU reference can count keys, segments and tile
   reads per stage long before any GPU work.

Steps 1 to 3 should land within roughly a factor of two of the eventual
renderer's savings: its stage proportions will differ from `vello_gpu`'s
(Spinel-style rasterization runs fully on the GPU and is cheaper relative
to sorting), but the workload fractions from step 2 carry over. **If step
3 shows small savings on realistic workloads, don't build a Spinel-like
renderer.** That decision gate is the main reason to run it first.

## 3. Snapping policy: when is re-placement exact?

Spinel-style rasterization slices every line at pixel boundaries and
rounds the slice points to the subpixel grid (1/32 px). Two consequences
([spinel-like-renderer.md](spinel-like-renderer.md) section 2 has the
evidence and a worked counterexample):

- **A whole-pixel translation only moves each stored segment to a
  different pixel,** possibly in a different tile. Nothing is re-sliced,
  so re-placing a retained raster can equal rasterizing the translated
  path, byte for byte.
- **A fractional translation moves the slice points.** Re-slicing
  already-rounded pieces gives different results from slicing the
  original line, so a retained raster cannot be re-placed exactly at a
  fractional offset.

So the policy that keeps reuse exact is: **snap each subgraph's
translation to whole device pixels, and re-rasterize for anything else.**
Notes:

- Snapping happens in device space, at composition time. Flatland's
  `SetTranslation` takes an integer `fuchsia.math.Vec` but `SetScale`
  takes a float `VecF` (checked in `flatland.fidl`), so integer
  translations in the API don't give integer device positions: a child
  moved 3 units under a parent scaled 1.5 lands at 4.5 device pixels. A
  fractional device-pixel ratio has the same effect at the root.
- Whole-pixel snapping keeps text and hairlines crisp, which is why many
  systems snap layers to device pixels. Its cost is judder in slow
  motion: something moving 0.3 px per frame jumps a pixel every third
  frame.
- Middle options, undecided: cache a few subpixel phases per raster
  (raster key = path, linear transform, phase); decide per subgraph
  (snap text-heavy static content, re-rasterize smoothly animating
  content); or retain the flattened, unsliced polyline so fractional
  moves skip flattening but still re-slice.
- Moving by a whole number of tiles is cheaper still (only key
  coordinates change), but applies to few offsets (1 scroll position in
  16 with 16 px tiles).
- A change of scale or rotation always re-rasterizes; snapping concerns
  only the translation part of a subgraph's device transform.
