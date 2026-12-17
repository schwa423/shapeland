# S4: `metal`'s performance against design/007's and design/008's goals

## Data and conditions

Main data: `spinext/reports/data/p13-reference/`.

- `reference-timing.tsv`: the full timing run at commit `a620013`
  (`examples/reference_timing.rs`). Apple M1 Max, 64 GiB, macOS 26.6.2;
  release build; Metal validation off; 1280 × 800; `metal` at tile size
  T16. The run took 359 s after a 90 s pause; load average 1.35 at its
  start and 1.65 at its end; no other program of ours ran. The measuring
  thread ran at `QOS_CLASS_USER_INTERACTIVE` (checked in every child
  process). Every `metal` figure is of a frame whose pixels equal
  `cpu`'s (checked before timing, for each frame kind, with the copy back
  and in place); every reference figure is of a frame within the
  reference checks' bounds (mean difference per channel at most 1, at
  most 2% of pixels with a channel more than 16 apart).
- `stages.tsv`: the stage timing program (`examples/stage_timing.rs`) at
  commit `b9fcdb3`, whose renderer code is `a620013`'s, run after the
  timing run on the same machine and settings; load average 1.65 at its
  start and 1.40 at its end. 31 runs per block after a warm-up; median,
  minimum and maximum. It holds the per-stage GPU time, the composite
  decomposition and the paced parts of `render()`, all on the Glyph
  scenes only. Its batches' emitted and sorted pieces and pool equal
  `run_batch`'s before and after timing; its renders' pixels equal
  `cpu`'s.

Earlier data, used where marked:

- "p8 run": `spinext/reports/data/p8-reference/`, at commit `385c334`,
  same machine and settings: the timing run and the stage timing before
  the copy back and piece walk fixes and before the emit and bounds walk
  changes below. It holds the cause of the copy back's paced cost and
  the emit kernel variants.
- "p11 run": `spinext/reports/data/p11-reference/`, the timing run with
  renderer code as at `fc1809a`: after the copy back and piece walk
  fixes, before the emit and bounds walk changes.
- "p10 run": `spinext/reports/data/p10-paced-cpu/`, three runs of
  `examples/paced_cpu.rs` at `6d2af19` (renderer code as at `fc1809a`),
  the diagnosis of the paced full redraw's CPU time. Figures from it are
  from its third run unless marked otherwise. It was not repeated at
  `a620013`.
- Builders' figures: CPU and GPU times measured by the builders of the
  two changes below in their own short runs; marked as such.

Terms:

- **Fill**: one path with its paint, as the client gives it. **Prepare**
  (`spinext_core::prepare`) flattens a fill's curves into line
  **segments** on the CPU. A **raster** is a fill's per-tile coverage on
  the GPU, made by the **rasterize chain** (the GPU stages below) when
  the queued fills are **flushed**; `rasterize_all` queues fills
  (`queue_fill`, on the CPU) for one flush.
- **Full redraw** (design/007): a frame in which every fill is new: all
  are prepared and rasterized and the whole surface is rendered. Timed
  as the frame **full-new**. `metal`'s timed region holds `prepare` of
  every fill, `rasterize_all` (then the flush, which runs the rasterize
  chain on the GPU in the render's command buffer), `to_frame`, and a
  whole-surface render to GPU completion. A reference's timed region
  holds the recording of the scene (which flattens every path) and the
  render to GPU completion; a reference retains nothing, so this one
  frame is its full redraw and its retained frame.
- **Full redraw, paths retained**: the frame **full**: as full-new for
  `metal`, but from fills prepared once before the timing (paths
  retained, rasters not). The references have no such frame; theirs is
  the same as above. It is a second case beside the like-for-like one,
  not design/007's frame.
- **Retained frame**: a render only, reusing the rasters already on the
  GPU; damage is either the whole surface or a 640 × 400 rectangle
  ("window").
- **`metal`**: `render()`, which renders and then copies the damaged
  tiles of the GPU target back into the caller's `Target` ("with the copy
  back"). **`metal_in_place`**: `render_in_place` and its wait, which
  leaves the pixels in the renderer's GPU buffer ("in place"). The
  references have no read-back, so `metal_in_place` is the like-for-like
  path; `metal` carries the copy back (0.09 to 0.15 ms b2b on a full-new
  frame, as `metal` less `metal_in_place`).
- **References**: `vello_hybrid` (CPU strip generation, GPU fine
  rasterization) and the compute Vello, same scene, same revision. The
  reference at a cadence is the faster of the two at that cadence. For
  the window, the reference is `vello_hybrid` rendering the region with
  the scene culled to it by the caller ("culled").
- Both sides are timed from the caller's call to GPU completion, on the
  same thread, at the same pacing.
- **Scenes**: the multi-app scenes Glyph, Line and Paragraph (windows of
  synthetic glyphs, lines or paragraphs), each with square and rounded
  windows ("rounded"); 1280 × 800.
- **Cadences**: "b2b", back to back after a warm-up; "16.7 ms" or
  "paced", one frame every 16.7 ms after 30 paced frames.
- **Measures**: wall, call start to GPU completion; CPU, the calling
  thread's CPU time; prepare, the CPU time of a full-new frame's
  `prepare` calls alone; GPU, the command buffers' GPU start to end
  (`metal` with the copy back only; the in-place path records none);
  `gpu_render`, a full redraw's render command buffer. The timing
  program's column note says rasterize is not included in `gpu_render`;
  the flush's rasterize chain runs in that command buffer before the
  render (the stage timing's full-redraw command buffer, which holds it,
  is 1.32 ms on Glyph without markers, against `gpu_render` 1.32 ms for
  full and 1.33 ms for full-new), so `gpu_render` holds the chain and
  the render.
- Each timing-run figure is the upper median (the 32nd of 62) of 62
  runs in two halves of 31, the configuration's blocks run in opposite
  orders in the two halves; the count being even, it is the upper of
  the two middle values. "halves a/b" follows a figure whose two half
  medians (true medians, 31 runs each) are more than 15% apart. A ratio
  is `metal` over the reference.
- Rasterize terms (design/008): an **item** is a piece of a segment that
  one GPU thread walks (at most 16 tile crossings); a **piece** is the
  part of a segment inside one tile; **count** counts each item's
  pieces, **scan** sums the counts into offsets, **emit** writes the
  pieces, **sort** orders them, **reduce** turns them into per-tile
  coverage **entries**. Render terms: **place** puts each instance's
  raster tiles on the surface as **keys**, **sort** orders the keys by
  tile, **segment** finds each tile's key range, **composite** blends
  each tile's keys into pixels.

## Goals

### design/007 goal 1: full redraw in at most the reference's time

The target on the Glyph scene is 3 ms back to back; a first version
within 2 to 3 times the reference was accepted as a start.

Full redraw (full-new), wall, ms: `metal` with the copy back / in place /
reference; ratio with the copy back, in place:

| Scene | b2b | b2b ratio | met | 16.7 ms | 16.7 ms ratio | met |
|---|---|---|---|---|---|---|
| glyph | 2.71 / 2.61 / 4.61 (`vello_hybrid`) | 0.59, 0.57 | yes; also the 3 ms target | 6.81 / 6.41 / 7.28 (`vello_hybrid`) | 0.94, 0.88 | yes |
| line | 5.79 / 5.64 / 4.57 (`vello_hybrid`) | 1.27, 1.24 | no, 1.24× | 9.91 / 10.05 / 6.27 (Vello) | 1.58, 1.60 | no, 1.60× |
| paragraph | 5.95 / 5.83 / 4.63 (`vello_hybrid`) | 1.28, 1.26 | no, 1.26× | 10.89 / 10.36 / 7.06 (halves 7.54/6.29) (Vello) | 1.54, 1.47 | no, 1.47× |
| glyph-rounded | 2.72 / 2.59 / 6.53 (`vello_hybrid`) | 0.42, 0.40 | yes | 6.93 / 6.77 / 8.69 (Vello) | 0.80, 0.78 | yes |
| line-rounded | 5.82 / 5.67 / 5.58 (Vello) | 1.04, 1.02 | no, 1.02× | 10.39 / 10.27 / 7.48 (Vello) | 1.39, 1.37 | no, 1.37× |
| paragraph-rounded | 6.04 / 5.88 / 5.72 (Vello) | 1.06, 1.03 | no, 1.03× | 10.61 / 10.91 / 7.35 (Vello) | 1.44, 1.48 | no, 1.48× |

("no, N×" gives the in-place ratio.) Back to back the goal is met on
Glyph and Glyph rounded (with the 3 ms target: 2.71 ms with the copy
back, 2.61 ms in place) and not met on Line, Paragraph and their rounded
forms: 1.02 to 1.26 times in place, 1.04 to 1.28 times with the copy
back. At 16.7 ms it is met on Glyph and Glyph rounded (0.88 and 0.78 in
place) and not met on the other four: 1.37 to 1.60 times in place, 1.39
to 1.58 times with the copy back. Paragraph's reference at 16.7 ms
differs between its halves (Vello 7.54 and 6.29 ms); against each half
the in-place ratio is 1.37 and 1.65, with the copy back 1.45 and 1.73.
At 16.7 ms the in-place frame took longer than the frame with the copy
back on Line and Paragraph rounded (by 0.14 and 0.30 ms). The largest
ratio, 1.73 (Paragraph, 16.7 ms, with the copy back, against the second
half's reference), is within the 2 to 3 times accepted for a first
version. The cause of the miss is in "Where a full redraw's time goes".

Second case, full redraw with paths retained (full), `metal` with the
copy back, wall, ms (ratio against the same reference):

| Scene | b2b | 16.7 ms |
|---|---|---|
| glyph | 2.22 (0.48) | 6.76 (0.93) |
| line | 3.01 (0.66) | 8.17 (1.30) |
| paragraph | 3.07 (0.66) | 8.45 (1.20) |
| glyph-rounded | 2.24 (0.34) | 7.09 (0.81) |
| line-rounded | 3.05 (0.55) | 7.27 (0.97) |
| paragraph-rounded | 3.10 (0.54) | 7.90 (1.07) |

With paths retained, `metal`'s full redraw is below the reference back
to back on all six scenes, and at 16.7 ms on Glyph, Glyph rounded and
Line rounded; at 16.7 ms it is 1.07 to 1.30 times the reference on
Line, Paragraph and Paragraph rounded. The difference between the two
cases is the frame's prepare.

### design/007 goal 2: retained frames faster than the reference's frame

Whole-surface damage, against the reference's full frame (a reference
retains nothing, so its full frame is its retained frame); ratios in
place, with the copy back:

| Scene | b2b: in place / with copy back / reference | ratios | 16.7 ms: in place / with copy back / reference | ratios |
|---|---|---|---|---|
| glyph | 1.23 / 1.35 / 4.61 ms (`vello_hybrid`) | 0.27, 0.29 | 3.83 / 4.29 / 7.28 ms (`vello_hybrid`) | 0.53, 0.59 |
| line | 1.04 / 1.15 / 4.57 ms (`vello_hybrid`) | 0.23, 0.25 | 3.13 / 3.69 / 6.27 ms (Vello) | 0.50, 0.59 |
| paragraph | 1.00 / 1.12 / 4.63 ms (`vello_hybrid`) | 0.22, 0.24 | 3.09 / 3.56 / 7.06 (halves 7.54/6.29) ms (Vello) | 0.44, 0.50 |
| glyph-rounded | 1.25 / 1.36 / 6.53 ms (`vello_hybrid`) | 0.19, 0.21 | 4.10 / 4.51 / 8.69 ms (Vello) | 0.47, 0.52 |
| line-rounded | 1.06 / 1.17 / 5.58 ms (Vello) | 0.19, 0.21 | 3.20 / 3.70 / 7.48 ms (Vello) | 0.43, 0.50 |
| paragraph-rounded | 1.06 / 1.17 / 5.72 ms (Vello) | 0.18, 0.20 | 3.09 / 3.89 / 7.35 ms (Vello) | 0.42, 0.53 |

Met on every scene at both cadences, in place and with the copy back.
The largest ratio is 0.59 (Glyph and Line, with the copy back, 16.7 ms).

640 × 400 damage, against `vello_hybrid` culled to the region; target 1
ms back to back:

| Scene | b2b: in place / with copy back / reference | ratios | 16.7 ms: in place / with copy back / reference | ratios |
|---|---|---|---|---|
| glyph | 0.85 / 0.95 / 3.42 ms | 0.25, 0.28 | 3.26 / 3.68 / 5.23 ms | 0.62, 0.70 |
| line | 0.73 / 0.83 / 3.56 ms | 0.21, 0.23 | 2.43 / 2.90 / 6.32 (halves 7.13/6.09) ms | 0.38, 0.46 |
| paragraph | 0.70 / 0.80 / 3.65 ms | 0.19, 0.22 | 2.55 / 2.80 / 6.31 ms | 0.40, 0.44 |
| glyph-rounded | 0.88 / 0.95 / 3.39 ms | 0.26, 0.28 | 3.17 / 3.61 / 7.08 ms | 0.45, 0.51 |
| line-rounded | 0.76 / 0.86 / 5.30 (halves 3.98/5.31) ms | 0.14, 0.16 | 2.50 / 3.00 / 7.58 ms | 0.33, 0.40 |
| paragraph-rounded | 0.75 / 0.85 / 3.93 ms | 0.19, 0.22 | 2.52 / 2.97 / 7.81 ms | 0.32, 0.38 |

Faster than the reference at both cadences on every scene; the largest
ratio is 0.70 (Glyph, with the copy back, 16.7 ms). Against the lower
half of the two references whose halves differ, the ratios are at most
0.21 (Line rounded, b2b, 3.98 ms) and 0.48 (Line, 16.7 ms, 6.09 ms). The
1 ms target is met back to back on every scene, in place (0.70 to 0.88
ms) and with the copy back (0.80 to 0.95 ms). At 16.7 ms every window
frame is above 1 ms (2.43 to 3.26 ms in place, 2.80 to 3.68 ms with the
copy back).

### design/007 goal 3: structure

Checked by tests, not by timing: `dispatches_do_not_follow_the_fill_count`,
`second_flush_creates_no_buffer`, `glyph_scene_flushes_as_one_chain` and
the frame-log checks assert one command buffer per frame and no buffer
created in the steady state, independent of the fill count. `queue_fill`
does no per-piece walk on the CPU; it walks each fill's segments twice
(see "Two walks in place of four when a fill is queued"). It converts
the fill's segments straight onto the queue's segment list and writes
its cell runs onto the queue's cell-run list; both lists are kept by
the renderer and swapped with the last flush's, so `queue_fill`
allocates nothing per fill once they have grown to the queue's size.
What it still grows is amortized: the id table by one entry per fill
(ids are never reused), and the pool's slot tables and the bounds
table when no released slot is free. `flush_queue()` writes the fills,
cell runs and fill-of words straight into the staging buffers. What it
allocates per flush is the plan's lists (the chained fills, the chain
layouts, and the chunked fills when there are any) and a command
buffer, the flush's own, made even when the chains go into a render's
command buffer; with chunked fills and chains and no render's command
buffer the chains take a second, and each chunked fill after the
first commits its own (more than one if its merged partial sums reach
the merge's capacity).

### design/007 goal 4 and design/008 goals 1 and 2

Checked by tests and by the timing programs' own checks, not by timing:
`metal`'s pixels equal `cpu`'s for every timed frame of this run; the
stage-timed chain's emitted pieces, sorted pieces and pool equal
`run_batch`'s before and after timing for the three batches below.
design/008 goal 1 is at most 16 pieces per thread for any segment;
goal 2 is pieces and everything after them bit for bit unchanged.

### design/008 goal 3: the Glyph batch's rasterize about 0.5 ms of GPU

The goal has two parts: the Glyph batch's rasterize chain takes about
0.5 ms of GPU time, and no single segment, whatever its length, adds
more than a few tens of microseconds.

First part: 0.53 ms (531 µs), the sum of the stages each committed and
waited separately (b2b, warm, `stages.tsv`), 6% above 0.5 ms; Glyph
rounded 0.54 ms. In the full redraw's render command buffer the flush is
about 0.52 ms on Glyph (the sampled place interval of the full redraw,
672 µs, less the retained frame's place, 157 µs) or 0.59 ms (the full
redraw's command buffer less the retained frame's, both without
markers: 1322 against 732 µs).

Second part: not measured. A batch of three worst-case segments (a
full-height vertical edge, a full-surface diagonal, a full-width
near-horizontal line, each closed by its reverse: 6 segments, 840 items,
8002 pieces) takes 344 µs for the chain, of which emit 59 µs. What one
such segment adds to a batch the size of Glyph's was not measured.

## design/007's Goals table

Glyph, wall, b2b / 16.7 ms:

| Frame | `vello_hybrid` | compute Vello | `metal` | Target, b2b |
|---|---|---|---|---|
| full redraw (full-new) | 4.61 / 7.28 ms | 7.33 (halves 7.30/9.17) / 8.68 ms | 2.61 / 6.41 ms in place; 2.71 / 6.81 ms with the copy back | 3 ms |
| full redraw, paths retained (full) | as above: it retains nothing | as above | 2.22 / 6.76 ms with the copy back | |
| retained, whole surface | 4.61 / 7.28 ms: it retains nothing | 7.33 / 8.68 ms | 1.23 / 3.83 ms in place; 1.35 / 4.29 ms with the copy back | below 3 ms |
| retained, 640 × 400 damage | 3.42 / 5.23 ms culled; 4.59 / 7.33 ms not | not measured | 0.85 / 3.26 ms in place; 0.95 / 3.68 ms with the copy back | 1 ms |

All six scenes (ms; "ip" in place; full-new with the copy back carries
its CPU, prepare and `gpu_render` in brackets, full its CPU and
`gpu_render`):

| Scene, cadence | vh full | vh window culled | Vello full | metal full-new, copy back / ip (CPU, prepare, gpu_render) | metal full, paths retained (CPU, gpu_render) | retained whole ip / copy back | window ip / copy back |
|---|---|---|---|---|---|---|---|
| glyph b2b | 4.61 | 3.42 | 7.33 (halves 7.30/9.17) | 2.71 / 2.61 (1.10, 0.45, 1.33) | 2.22 (0.63, 1.32) | 1.23 / 1.35 | 0.85 / 0.95 |
| line b2b | 4.57 | 3.56 | 5.98 | 5.79 / 5.64 (3.40, 2.36, 1.75) | 3.01 (1.01, 1.72) | 1.04 / 1.15 | 0.73 / 0.83 |
| paragraph b2b | 4.63 | 3.65 | 6.03 | 5.95 / 5.83 (3.58, 2.50, 1.74) | 3.07 (1.09, 1.69) | 1.00 / 1.12 | 0.70 / 0.80 |
| glyph-rounded b2b | 6.53 | 3.39 | 8.67 (halves 7.19/9.19) | 2.72 / 2.59 (1.09, 0.45, 1.37) | 2.24 (0.62, 1.35) | 1.25 / 1.36 | 0.88 / 0.95 |
| line-rounded b2b | 6.54 | 5.30 (halves 3.98/5.31) | 5.58 | 5.82 / 5.67 (3.40, 2.36, 1.78) | 3.05 (1.02, 1.76) | 1.06 / 1.17 | 0.76 / 0.86 |
| paragraph-rounded b2b | 6.57 | 3.93 | 5.72 | 6.04 / 5.88 (3.58, 2.50, 1.81) | 3.10 (1.06, 1.74) | 1.06 / 1.17 | 0.75 / 0.85 |
| glyph 16.7 ms | 7.28 | 5.23 | 8.68 | 6.81 / 6.41 (3.11 (halves 3.40/2.70), 1.38 (halves 1.46/1.15), 2.79) | 6.76 (3.45, 2.76) | 3.83 / 4.29 | 3.26 / 3.68 |
| line 16.7 ms | 7.14 | 6.32 (halves 7.13/6.09) | 6.27 | 9.91 / 10.05 (5.65 (halves 5.09/5.98), 3.91 (halves 3.52/4.24), 3.51) | 8.17 (3.53 (halves 3.85/3.09), 3.34) | 3.13 / 3.69 | 2.43 / 2.90 |
| paragraph 16.7 ms | 7.28 | 6.31 | 7.06 (halves 7.54/6.29) | 10.89 / 10.36 (6.42, 4.59, 3.49) | 8.45 (4.20, 3.45) | 3.09 / 3.56 | 2.55 / 2.80 |
| glyph-rounded 16.7 ms | 9.05 | 7.08 | 8.69 | 6.93 / 6.77 (3.20, 1.39, 3.03) | 7.09 (3.49, 2.70) | 4.10 / 4.51 | 3.17 / 3.61 |
| line-rounded 16.7 ms | 8.60 | 7.58 | 7.48 | 10.39 / 10.27 (6.19, 4.39, 3.43) | 7.27 (2.99 (halves 3.05/2.52), 3.37) | 3.20 / 3.70 | 2.50 / 3.00 |
| paragraph-rounded 16.7 ms | 8.67 | 7.81 | 7.35 | 10.61 / 10.91 (5.96, 4.15, 3.48) | 7.90 (3.13 (halves 3.70/2.67), 3.53 (halves 3.38/3.93)) | 3.09 / 3.89 | 2.52 / 2.97 |

GPU per frame by throughput (b2b, batched): `vello_hybrid` 0.22 to 0.32
ms (rounded scenes 0.77 to 0.87 ms), compute Vello 1.23 to 1.95 ms;
`metal`'s retained whole-surface render command buffer 0.72 to 0.78 ms
b2b.

## Where a full redraw's time goes

The full-new frame's parts, `metal` with the copy back, ms (medians;
"rest of CPU", "wall less CPU" and "wall less prepare" are differences
of medians, not measured frames):

| Scene, cadence | wall | prepare (CPU) | share of wall | share of CPU | rest of CPU (`rasterize_all`, `to_frame`, `render()`) | `gpu_render` (flush chain and render) | wall less CPU | wall less prepare |
|---|---|---|---|---|---|---|---|---|
| glyph b2b | 2.71 | 0.45 | 17% | 41% | 0.65 | 1.33 | 1.61 | 2.26 |
| line b2b | 5.79 | 2.36 | 41% | 69% | 1.04 | 1.75 | 2.39 | 3.43 |
| paragraph b2b | 5.95 | 2.50 | 42% | 70% | 1.09 | 1.74 | 2.37 | 3.45 |
| glyph-rounded b2b | 2.72 | 0.45 | 17% | 41% | 0.64 | 1.37 | 1.63 | 2.27 |
| line-rounded b2b | 5.82 | 2.36 | 41% | 69% | 1.04 | 1.78 | 2.42 | 3.45 |
| paragraph-rounded b2b | 6.04 | 2.50 | 41% | 70% | 1.08 | 1.81 | 2.45 | 3.54 |
| glyph 16.7 ms | 6.81 | 1.38 (halves 1.46/1.15) | 20% | 44% | 1.73 | 2.79 | 3.70 | 5.43 |
| line 16.7 ms | 9.91 | 3.91 (halves 3.52/4.24) | 39% | 69% | 1.74 | 3.51 | 4.26 | 6.00 |
| paragraph 16.7 ms | 10.89 | 4.59 | 42% | 71% | 1.83 | 3.49 | 4.47 | 6.30 |
| glyph-rounded 16.7 ms | 6.93 | 1.39 | 20% | 43% | 1.81 | 3.03 | 3.72 | 5.53 |
| line-rounded 16.7 ms | 10.39 | 4.39 | 42% | 71% | 1.80 | 3.43 | 4.20 | 6.00 |
| paragraph-rounded 16.7 ms | 10.61 | 4.15 | 39% | 70% | 1.81 | 3.48 | 4.65 | 6.46 |

On Line and Paragraph, back to back, with the copy back: of a 5.79 and
5.95 ms frame, prepare (flattening on the CPU) is 2.36 and 2.50 ms, the
rest of the CPU 1.04 and 1.09 ms, and the render command buffer's GPU
time 1.75 and 1.74 ms; the thread is off the CPU for 2.39 and 2.37 ms
(wall less CPU), which holds the GPU time and the command buffer's start
and completion. Prepare is 69% and 70% of the frame's CPU time (72% of
the in-place frame's on both) and 41% and 42% of its wall. At 16.7 ms
prepare is 3.91 and 4.59 ms, 69% and 71% of the CPU time. On the rounded
forms the figures are within 0.1 ms of these back to back. On Glyph the
rest of the CPU is larger than prepare (0.65 against 0.45 ms b2b).

The frame less its prepare time, in place, back to back, is 3.28 ms on
Line and 3.34 ms on Paragraph, against references of 4.57 and 4.63 ms
(0.72 times each); on the rounded forms 3.32 and 3.39 ms against 5.58
and 5.72 ms. The full frame (paths retained, prepared before the timing)
is the measured form of this: 3.01 and 3.07 ms with the copy back.

**Outcome for S4 (D-31).** Goal 1 is missed on Line, Paragraph and their
rounded forms, at both cadences. The cause is flattening: `prepare` in
the frame. design/007 names flattening on the GPU a non-goal (design/003's
non-goals stand). Flattening, path creation, is taken up in a design of
its own after S4 (OQ-31).

## Emit without a 64-bit division per piece

What it was. Emit walks each item tile crossing by tile crossing and
computes every cut point (where the segment crosses a tile's row or
column line) with `rhu`, a rounded division of the full numerator by the
segment's extent: one emulated 64-bit division per cut. On the p8 run, a
kernel variant with a 32-bit float division in its place took emit from
188 to 83 µs on the Glyph batch, so the division was about 105 µs of
emit's 188 µs.

What it is. Each cut is computed from the item's start state, its
**anchor**: the major line at which the item starts, with the quotient
and remainder of the segment's position there (from `item_start`, one
64-bit division per item). Within an item the cut's division has a
quotient of at most a few hundred and a numerator below 2³¹ for
coordinates in R7's range, so it is a 32-bit division. The pieces are bit
for bit those of the full division (checked by the item tests and by the
stage timing's equality with `run_batch`).

Before (p8 run) and after (`stages.tsv`), each stage in its own command
buffer, b2b, µs:

| Batch | emit before → after | count before → after | chain sum before → after |
|---|---|---|---|
| glyph | 187.8 → 74.1 | 23.8 → 23.6 | 643.7 → 531.2 |
| glyph-rounded | 181.5 → 74.6 | 23.6 → 23.5 | 639.9 → 542.3 |
| worst-case batch | 94.7 → 58.6 | 21.3 → 21.4 | 378.6 → 343.9 |

The builder's figures (stage medians, emit / count, µs, before → after):
Glyph batch 188.1 / 23.8 → 74.5 / 23.8; Glyph rounded 181.4 / 23.6 →
74.9 / 23.4; the worst-case batch 94.8 / 21.4 → 59.2 / 22.0. A 10-step
64-bit loop in place of the 32-bit division measured 83.6 µs on Glyph.
The stepping form design/008 names (an incremental remainder along the
item, no division per cut) was not built.

In the timing runs, the full frame's `gpu_render` b2b went from 1.43 to
1.32 ms on Glyph, 1.91 to 1.72 ms on Line and 2.02 to 1.69 ms on
Paragraph (p11 run to this run). Emit is now 50.5 µs above count on
Glyph (count is the same walk without the cuts and the store).

## Two walks in place of four when a fill is queued

What it was. `queue_fill` walked a fill's segments three times for its
bounds (`raster::fill_box`; `RasterBound::of_segments`, which walked
twice and allocated two vectors per fill; `raster::fill_bound`) and once
more for the item table: four walks and two allocations per fill.

What it is. The fill's box comes from one walk (`raster::walk_box`); its
piece bound, its `RasterBound` (including `open`, which needs the box
first) and its cell runs come from a second (`raster::walk_open_and_items`),
with scratch kept by the renderer. The segments are converted straight
onto the queue's segment list and the cell runs written onto its
cell-run list, both kept and swapped with the last flush's, so the
steady state allocates nothing per fill beyond the amortized growth of
the renderer's id, slot and bounds tables (see "design/007 goal 3:
structure" for what a flush allocates). Every value equals the
reference functions' (checked by unit tests against
`RasterBound::of_segments`, `raster::fill_box`, `raster::fill_bound`
and `push_segment_items`).

Before and after, the builder's CPU time per flush by part (the
`paced_cpu` program's `parts` variant, back to back, µs; Line 73,709
segments, Glyph 11,693), measured before the segments were converted
straight onto the queue's list (the segments row then held a vector
allocated per fill by `segments_of` and its copy onto the queue):

| Part | Line before → after | Glyph before → after |
|---|---|---|
| segments (copying the fills' segments) | 54 to 62 → 106 (noisy, maximum 207) | 20 → 20 |
| bounds | 545 → 150 | 115 → 25 |
| items (now including the `open` walk) | 250 → 441 | 46 → 87 |
| queue, wall | 1048 → 811 | 232 → 170 |

In the timing runs, the full frame's CPU b2b (p11 run → this run, ms):

| Scene | CPU before → after | wall before → after |
|---|---|---|
| glyph | 0.71 → 0.63 | 2.42 → 2.22 |
| line | 1.36 → 1.01 | 3.56 → 3.01 |
| paragraph | 1.42 → 1.09 | 3.71 → 3.07 |
| glyph-rounded | 0.72 → 0.62 | 2.40 → 2.24 |
| line-rounded | 1.36 → 1.02 | 3.63 → 3.05 |
| paragraph-rounded | 1.42 → 1.06 | 3.77 → 3.10 |

The wall also holds the emit change's GPU time. The CPU fell by 341 µs
on Line and 83 µs on Glyph between the two runs, against the builder's
237 and 62 µs fall in the queue's wall; the difference was not
explained (different runs, and the builder's parts repeat the work
outside the frame).

## The paced copy back: cause and fix

Cause (p8 run). `copy_damaged` copied the damaged tiles into the
caller's `Target` one tile row of pixels at a time: 64 bytes per copy at
T16, 64,000 copies for the whole surface. On the paced path that loop
had two modes, a fast one and one about ten times slower. It took no
page fault and no voluntary context switch. The same loop with no GPU work
had the same two modes; the same bytes copied contiguously did not.
Setting the measuring thread's QoS class did not change it (both
settings ran at `QOS_CLASS_USER_INTERACTIVE`).

Parts of `render()` at 16.7 ms, Glyph, retained whole surface, CPU
median (min, max), ms; p8 run and `stages.tsv` (31 paced frames after
30; the copy loops are isolated, timed apart from the frame):

| Part, 16.7 ms | p8 run | this run |
|---|---|---|
| `render()` with copy back | 3.59 (0.81, 6.98) | 1.94 (1.43, 2.16) |
| `render_in_place` and wait | 1.18 (0.34, 1.63) | 1.38 (1.29, 1.49) |
| the whole target copied in one piece (4 MB) | 0.25 (0.12, 0.47) | 0.51 (0.29, 0.55) |
| the 4 MB copy in 64-byte rows per tile, no GPU work at all | 5.50 (0.61, 7.16) | 5.04 (0.72, 7.17) |

Every part had 0 voluntary context switches in every frame of both
runs, and 0 minor page faults except one frame's in-place wait on the
p8 run (1). The 64-byte loop still has its two modes when isolated.

Fix. `copy_damaged` makes, per pixel row, one copy for each run of
adjacent damaged tiles, and one copy for a run of pixel rows when the
damaged tiles span the surface's width. The same bytes are copied, and
nothing outside the damaged tiles is written.

Before (p8 run) and after (this run), retained whole surface: the copy
back's cost as `metal` less `metal_in_place`, and `metal`'s CPU time:

| Scene | 16.7 ms: copy back wall, before → after | 16.7 ms: `metal` CPU median (min, max), before → after | b2b: copy back wall, before → after |
|---|---|---|---|
| glyph | 3.95 → 0.47 ms | 5.35 (halves 4.89/5.81) (0.91, 8.10) → 1.85 (0.47, 2.19) ms | 0.28 → 0.12 ms |
| line | 4.30 → 0.56 ms | 4.54 (halves 3.89/4.68) (0.53, 6.38) → 1.07 (0.51, 1.30) ms | 0.30 → 0.11 ms |
| paragraph | 4.49 → 0.47 ms | 4.69 (0.96, 5.93) → 1.02 (0.55, 1.19) ms | 0.31 → 0.12 ms |
| glyph-rounded | 2.90 → 0.41 ms | 4.33 (halves 4.65/3.74) (0.84, 6.90) → 1.87 (0.63, 2.10) ms | 0.25 → 0.12 ms |
| line-rounded | 4.09 → 0.50 ms | 4.85 (0.55, 7.48) → 1.05 (0.32, 1.29) ms | 0.28 → 0.11 ms |
| paragraph-rounded | 4.10 → 0.79 ms | 4.77 (0.66, 7.53) → 1.07 (0.33, 1.26) ms | 0.29 → 0.11 ms |

The retained whole-surface frame with the copy back is 4.29 ms on Glyph
at 16.7 ms (7.94 ms on the p8 run), and at most 0.59 times the reference
on every scene (up to 1.18 times on the p8 run, Paragraph and Line
rounded).

## The CPU piece walk at queue time: cause and fix

Cause (found after the p8 run). To fill the test log's `largest_walk`,
`queue_fill` called `count_item_pieces` for every item of every queued
fill: the per-piece walk that design/008 moved to the GPU, done again on
the CPU in the production path. Design/008 gives the CPU only the item
table (8 bytes per item, no walk).

Fix. A flush keeps its segment and item lists (swapped, so the steady
state allocates nothing), and `largest_walk` is computed from them only
when a test hook asks, over every chain of the last flush.

Before (p8 run) and after (p11 run, which has this fix and not the
bounds walk change), full redraw with paths retained (full), b2b, ms:

| Scene | CPU before → after | wall before → after |
|---|---|---|
| glyph | 1.14 → 0.71 | 2.87 → 2.42 |
| line | 2.61 → 1.36 | 5.18 → 3.56 |
| paragraph | 2.72 → 1.42 | 5.36 → 3.71 |
| glyph-rounded | 1.14 → 0.72 | 2.89 → 2.40 |
| line-rounded | 2.60 → 1.36 | 5.23 → 3.63 |
| paragraph-rounded | 2.73 → 1.42 | 5.41 → 3.77 |

At 16.7 ms its wall went from 8.26 (halves 7.03/8.77) to 6.91 ms on
Glyph, from 10.53 to 9.03 ms on Line and from 10.22 to 8.41 ms on
Paragraph.

## The paced full redraw's CPU time (p10 run)

This section is from the p10 run, with renderer code as at `fc1809a`:
before the emit and bounds walk changes, so `queue_fill`'s bounds below
are three walks. It was not repeated at `a620013`.

Measured with `examples/paced_cpu.rs`: the full redraw with paths
retained as the timing program makes it (every raster released and a new
`Target` made before the pace's sleep, then `rasterize_all`, `to_frame`
and `render()`), at both cadences with its warm-up and lead-in rules, 31
timed frames per block, Glyph, Line and Paragraph. Each part is timed by
wall, thread CPU time, minor page faults and context switches. Before
and after the frame a fixed loop (20,000 dependent multiply-adds) is
timed by thread CPU time and the CPU the thread is on is read (CPUs 0
and 1 are the M1 Max's efficiency cores, 2 to 9 its performance cores).

### CPU time by part

The timing program's `cpu` for the frame full is `rasterize_all` +
`to_frame` + `render()`; full-new adds `prepare` before them.
`render()`'s parts come from a variant (`split`) that flushes in a
command buffer of its own, then calls `render_in_place`, waits, and
copies the target into a new `Vec`; its sum is within 0.02 ms of the
normal frame's b2b, and -0.89 to +0.22 ms from it at 16.7 ms (on Line
and Paragraph fewer of its frames started on an efficiency core; see
below). `queue_fill`'s parts come from a test hook
(`MetalRenderer::time_queue_parts`) that repeats its work, queueing
nothing, at the frame's start before `rasterize_all`. µs, median (min,
max) over 31 frames, b2b → 16.7 ms:

| Part | Glyph | Line | Paragraph |
|---|---|---|---|
| releases (not in the timed region) | 71 → 213 (106, 423) | 24 → 76 (44, 86) | 21 → 64 (45, 151) |
| `rasterize_all` (`queue_fill` per fill) | 233 → 1350 (400, 1537) | 1037 → 3288 (1982, 5773) | 1099 → 3839 (2339, 6280) |
| `to_frame` | 65 → 313 (112, 340) | 5 → 18 (10, 35) | 4 → 18 (9, 34) |
| `render()` | 408 → 1739 (672, 2660) | 288 → 856 (548, 1487) | 293 → 1062 (558, 1855) |
| sum per frame (the timing program's `cpu`) | 706 → 3364 (1184, 4522) | 1331 → 4411 (2540, 7253) | 1395 → 5100 (2906, 8095) |
| `render()`'s parts (`split`): flush (chains, staging writes, encode, commit) | 62 → 498 | 101 → 297 | 104 → 325 |
| issue (tables, buffer writes, encode, commit) | 232 → 870 | 66 → 182 | 64 → 203 |
| wait, CPU | 3 → 22 | 3 → 9 | 3 → 10 |
| copy back (whole target) | 125 → 264 | 130 → 199 | 132 → 231 |
| `queue_fill`'s parts, wall, done once more at the frame's start (`parts`): segments | 21 → 128 | 61 → 149 | 88 → 205 |
| bounds (three walks) | 115 → 541 | 544 → 1355 | 578 → 1442 |
| items | 46 → 210 | 244 → 593 | 258 → 644 |

The per-frame sums at 16.7 ms (3.36, 4.41, 5.10 ms) are within the
spread of the timing program's at the same code: 3.43, 4.07, 3.79 ms on
the p11 run (Glyph, Line, Paragraph), 3.38, 3.74, 5.14 ms on the full
run at `fc1809a` (`spinext/reports/data/p9-reference/`). The other two
p10 runs gave 2.28 to 3.46 ms on Glyph, 3.89 to 4.12 ms on Line, 4.69 to
4.91 ms on Paragraph (run 1 as the sum of the parts' medians). On this
run, after the bounds walk change, the full frame's CPU at 16.7 ms is
3.45, 3.53 and 4.20 ms. Every part slows, by 1.5 (Line's copy back) to
8.0 times (Glyph's flush). At 16.7 ms `rasterize_all` is the largest
part on Line and Paragraph (75% of each sum), `render()` on Glyph (52%).

Wall of the wait: `render()` spends 3.58 ms (Glyph) to 5.10 ms
(Paragraph) off the CPU at 16.7 ms (its wall less its CPU), against the
render command buffer's GPU time of 2.94 to 3.80 ms (1.44 to 2.01 ms b2b):
the GPU's own time also doubles when paced. The remaining 0.64 to 1.30
ms (0.26 to 0.28 ms b2b) is the command buffer's start after commit plus
the thread's wake-up; the two were not separated. Polling for completion
in place of the blocking wait (`poll`) changed the paced wait by -0.37
to +0.71 ms and lengthened the b2b wait (1.47 to 3.57 ms on Glyph), so
polling disturbs what it measures and does not separate them either.

### What distinguishes the slow frames

- **No memory is first touched.** Every part of every `metal` frame had
  0 minor page faults at both cadences, in all three runs. The
  renderer's lists and staging buffers are kept between frames. Bytes
  allocated per frame were not counted.
- **The clock is low when a paced frame starts.** The fixed loop takes
  18.8 µs b2b on every scene and renderer. At 16.7 ms it takes 58 to 68
  µs at the frame's start (3.1 to 3.6 times) and 47 to 57 µs at its end
  for `metal`. The loop runs no memory access, so this is the core's
  clock (or a slower core), not the frame's code.
- **`metal`'s paced frames often run on the efficiency cores.** At 16.7
  ms the thread was on CPU 0 or 1 at the frame's start in 11 to 24 of 31
  frames (the normal frame, all three runs, all three scenes), never
  b2b. Frames that started there took 1.3 to 1.8 times those that
  started on a performance core: Glyph 3.75 against 2.06 ms (21 and 10
  frames), Line 4.99 against 3.89 ms (17, 14), Paragraph 5.54 against
  3.96 ms (22, 9). The thread's QoS class is user-interactive
  throughout. Frames on a performance core are still 2.8 to 2.9 times
  their b2b time (Glyph 2.06 against 0.71 ms; Paragraph 3.96 against
  1.40 ms).
- **More CPU per frame keeps it on the performance cores.** In the
  variants that add CPU work to the frame (`parts`, `prepare`, `poll`),
  no Line or Paragraph frame started on an efficiency core in any run,
  and their `rasterize_all` took 1.62 to 2.77 ms against 3.29 to 3.84 ms.
  `vello_hybrid`'s frame (5.7 to 6.1 ms of CPU paced) started on a
  performance core in every frame of every paced block.

### `vello_hybrid` per unit of work

`vello_hybrid`'s frame at 16.7 ms (same program, same rules): the fixed
loop takes 60 to 65 µs at the frame's start (3.2 to 3.5 times b2b) and
31 to 35 µs at its end (1.6 to 1.8 times); its `record` (flattening and
strips, the bulk of its CPU) takes 5.14 to 5.60 ms against 2.80 to 2.84
ms b2b (1.83 to 2.00 times). Its CPU sees the same low clock at the
frame's start; its 5 ms of work runs long enough for the clock to rise,
to 0.54 to 0.61 of b2b's speed by the end. `metal`'s 0.7 to 1.4 ms of
work runs in the slow start, then blocks 3 to 5 ms on the GPU, and often
runs on an efficiency core: per unit of work it slows 2.8 to 2.9 times
on a performance core and 3.7 to 5.3 times on an efficiency core,
against `vello_hybrid`'s 1.8 to 2.0 times. At the same point of the
frame both see the same slowdown (the fixed loop at the frame's start).

### The two experiments

- **1 ms busy loop before the frame (`spin`)**: the CPU part does not
  return to its b2b time. The normal frame's sum went from 3.36, 4.41,
  5.10 ms to 2.57, 3.25, 3.43 ms (b2b 0.71, 1.33, 1.40 ms). After the
  spin the fixed loop takes 47 to 58 µs for `metal` and 31 µs for
  `vello_hybrid` (1.7 times b2b): 1 ms of load raises the performance
  core's clock part of the way. It made fewer `metal` frames start on
  an efficiency core on Line and Paragraph (5 and 6 of 31 against 17 and
  22) but not on Glyph (16 against 21), and frames that started there
  stayed slow (Glyph 3.09 ms, Paragraph 5.94 ms).
- **Inputs and target pre-touched (`pretouch`)**: every prepared segment
  read and the target written just before the frame. No consistent
  change: sums 2.48, 3.32, 4.74 ms, within the spread of the normal
  frame's run to run (Glyph 2.28 to 3.46 ms); the same split by core
  (Glyph 3.49 ms on an efficiency core, 1.76 ms on a performance core).
  The renderer's own lists and staging buffers cannot be reached from
  outside it and were not pre-touched; they are kept between frames and
  took no page faults.

### Cause

Measured: no page faults; a fixed arithmetic loop 3.1 to 3.6 times
slower at the paced frame's start, on every renderer; `metal`'s paced
frames on efficiency cores in a third to three quarters of frames and
then 1.3 to 1.8 times slower again; a 1 ms spin before the frame
removes part of the slowdown and does not return the frame to its b2b
time.

Inferred: the paced full redraw's CPU time is the same work as b2b run
at a low clock: the core's frequency falls while the thread sleeps or
waits each period and rises only over milliseconds of load,
and macOS's scheduler places a thread that is busy about 1 ms per
16.7 ms on the efficiency cores even at user-interactive QoS. Cold
caches and first-touched memory are ruled out as a main part (no
faults; pre-touching changes nothing measurable). Why the scheduler
picks the efficiency cores for `metal`'s thread was not measured beyond
the correlation with CPU work per frame.

### What would lower it (not built)

- **Less CPU in the frame's first milliseconds**: the item table and
  the segment copy are now the largest parts of the queue (builder's
  figures, b2b: 441 and 106 µs on Line, after the bounds walk change
  took the bounds from 545 to 150 µs).
- **A deadline the scheduler sees**: a work interval
  (`os_workgroup_interval_start` and `_finish` with the frame's
  deadline) is macOS's interface for telling its scheduler and clock
  control about a periodic deadline. Whether it keeps this thread on the
  performance cores at a higher clock was not tried.
- **Queueing earlier**: fills queued when the scene changes, before the
  frame's deadline, move `rasterize_all`'s CPU out of the frame.
- The GPU's own paced time (2.94 against 1.44 ms on Glyph, p10 run) is
  the larger part of the paced wall and is a GPU clock effect of the
  same kind; it is outside this section's question.

## What remains largest, and what would lower it (not built)

- **Flattening in the full redraw.** Prepare is 2.36 to 2.50 ms of the
  full-new frame's 3.40 to 3.58 ms of CPU back to back on Line,
  Paragraph and their rounded forms (69% to 70%), and 3.91 to 4.59 ms at
  16.7 ms ("Where a full redraw's time goes"). Preparing only the fills
  whose paths changed (a client that keeps its paths retains them: the
  frame full) removes it from frames whose paths did not change;
  flattening itself is the subject of the design after S4 (OQ-31).
- **Paced full redraw CPU.** At 16.7 ms the full-new frame's CPU time is
  3.11 to 6.42 ms, 1.7 to 2.9 times its back-to-back value on the same
  scene; with paths retained (full) it is 2.99 to 4.20 ms, 2.9 to 5.6
  times. The in-place retained frame shows the same pattern (6.1 to 7.8
  times). Explained in "The paced full redraw's CPU time" (p10 run): the
  same work at a low clock, and in a third to three quarters of frames
  on an efficiency core; what would lower it is listed there.
- **Full redraw GPU** (Glyph b2b, 1.33 ms in the full-new frame's render
  command buffer; stage figures from `stages.tsv`): the two sorts (flush
  260 µs, render 266 µs in the retained frame, 4 passes each at about 32
  µs fixed per pass, dependent), composite 425 µs, reduce 152 µs, place
  157 µs, emit 74 µs.
  - The two sorts: fewer passes from narrower keys.
  - Composite: its fixed part (39 µs with one tile damaged) and the
    tiles with no key or one solid key (about 180 µs of separate time on
    Glyph), which could be written by a cheaper path than a composite
    thread group per tile.
- **The segment copy.** `queue_fill` converts a fill's segments
  straight onto the queue's kept segment list, allocating no vector per
  fill, and `flush_queue()` copies them once, into the staging buffers.
  The figures (up to 106 µs on Line and 20 µs on Glyph per flush, b2b,
  builder's figures) were measured before this, when `segments_of`
  allocated a vector per fill and the segments were copied twice. A
  flush still allocates the plan's lists and its command buffer
  ("design/007 goal 3: structure").
- **The item table** (441 µs on Line, 87 µs on Glyph per flush, b2b,
  builder's figures, including the `open` walk) is the largest part of
  the queue on Line; it was not restructured.
- **The start state's 64-bit division.** `item_start` still makes one
  emulated 64-bit division per item. On the p8 run's kernel a float
  division in its place took emit from 188 to 184 µs on Glyph (about 4
  µs); it was not timed on the current kernel.

## Per-stage GPU time (`stages.tsv`; b2b, warm, Glyph; plain and rounded)

### Rasterize (the flush's chain), each stage in its own command buffer

| Stage | glyph | glyph-rounded | worst-case batch |
|---|---|---|---|
| init | 4.5 µs | 4.5 µs | 4.2 µs |
| count | 23.6 µs | 23.5 µs | 21.4 µs |
| scan | 17.4 µs | 18.0 µs | 17.6 µs |
| emit | 74.1 µs | 74.6 µs | 58.6 µs |
| sort (4 passes) | 259.7 µs | 263.3 µs | 176.6 µs |
| reduce (14 dispatches) | 151.9 µs | 156.9 µs | 65.8 µs |
| sum | 531.2 µs | 542.3 µs | 343.9 µs |
| compaction (after every raster released) | 5.7 µs | | |

Glyph: 385 fills, 11,693 segments, 12,009 items, 41,609 pieces, 26,887
entries. Glyph rounded: 386, 11,733, 12,183, 42,837, 28,083. Worst-case
batch: 3 fills, 6 segments, 840 items, 8002 pieces. The sort is 49% of
the Glyph chain's sum, emit 14%.

### Render, stage-boundary sampled

Timestamp counters at one-thread marker passes before place and after
place, sort, segment and composite (1 tick = 1 ns; ticks over the command
buffer's time 0.996 to 1.000). The markers serialize the stages: the
sampled command buffer is 905 µs against 732 µs without them (retained
Glyph), 1466 against 1322 µs (full redraw).

| Stage | glyph full redraw | glyph retained whole | glyph-rounded full redraw | glyph-rounded retained whole |
|---|---|---|---|---|
| flush and place (full) / place (retained) | 671.9 µs | 156.6 µs | 696.5 µs | 193.9 µs |
| sort (4 passes) | 282.4 µs | 266.3 µs | 273.1 µs | 270.2 µs |
| segment | 36.7 µs | 38.7 µs | 37.5 µs | 40.3 µs |
| composite | 450.3 µs | 424.9 µs | 467.1 µs | 407.6 µs |
| command buffer, sampled | 1466.3 µs | 905.0 µs | 1499.3 µs | 930.0 µs |
| command buffer, no markers | 1322.3 µs | 731.8 µs | 1356.3 µs | 784.8 µs |

The flush's chain runs in the render's command buffer before place, and
marker 0 is not ordered after it, so the full redraw's first interval
holds both: flush about 515 µs (Glyph) and 503 µs (rounded) by
difference. Retained Glyph: 18,278 candidates, 16,971 keys placed, 4786
marked solid, 7491 skipped. Retained Glyph rounded: 22,348 candidates,
21,039 keys placed, 4780 marked solid, 7699 skipped.

## What composite's time is made of (`stages.tsv`; retained whole surface)

Tiles classed by their key range after the opaque skip, from the staged
model (`place_solid`, `sort_packed`, `segment_solid`), then composite's
sampled time in a retained render whose damage is that class's tiles
alone (one rectangle per tile; pixels equal `cpu`'s):

| Glyph | tiles | keys | composite |
|---|---|---|---|
| whole surface | 4000 | 9480 | 424.9 µs |
| one tile | 1 | | 39.2 µs |
| two tiles at opposite corners (box the whole surface) | 2 | | 44.2 µs |
| no key | 290 | 0 | 98.3 µs |
| one solid key only | 1010 | 1010 | 160.1 µs |
| 1 to 4 keys | 2346 | 6399 | 293.4 µs |
| more than 4 keys | 354 | 2071 | 123.7 µs |

| Glyph rounded | tiles | keys | composite |
|---|---|---|---|
| whole surface | 4000 | 13,340 | 407.6 µs |
| one tile | 1 | | 45.8 µs |
| two corner tiles | 2 | | 42.5 µs |
| no key | 290 | 0 | 98.3 µs |
| one solid key only | 0 | 0 | |
| 1 to 4 keys | 2613 | 7017 | 297.5 µs |
| more than 4 keys | 1097 | 6323 | 198.5 µs |

About 40 µs of composite does not depend on the damaged tiles or the box
(Glyph: one tile 39 µs, two corner tiles 44 µs; rounded: 46 and 43 µs).
Above the one-tile time, on Glyph: no-key tiles 59 µs (0.20 µs per
tile), solid-only 121 µs (0.12), 1 to 4 keys 254 µs (0.11), more than 4
keys 85 µs (0.24). The classes' excesses sum to 519 µs against the whole
surface's 386 µs above the one-tile time: run together, the classes'
tiles overlap on the GPU. On Glyph rounded the excesses are 53, 252 and
153 µs (sum 457 µs against 362 µs). The tiles with one to four keys are
the largest share on both scenes.

## Not measured or not explained

- design/008 goal 3's second part: what one worst-case segment adds to a
  batch the size of Glyph's.
- The e2 builder's figures (flush 1.71 ms, emit 0.74 ms), from the GPU
  time of the flush's own command buffer in a loop of `rasterize_all`,
  `flush`, `release`, `flush`, were not reproduced; the difference from
  the stage sum (0.64 ms at the time, 0.53 ms now) is not explained.
- The compute Vello's wall time: it exceeds its CPU and GPU time
  together, and the rest is not explained. Its b2b full frame on Glyph
  is 7.33 ms on this run with halves of 7.30 and 9.17 ms (8.98 ms on the
  p8 run).
- Per-stage GPU times of Line and Paragraph; per-stage times at 16.7 ms.
- The split of `gpu_render` between the rasterize chain and the render
  on Line and Paragraph; the emit change's effect on their chains
  (their `gpu_render` fell by 0.19 and 0.33 ms between the p11 run and
  this one, against 0.11 ms on Glyph).
- GPU time of the in-place path (`metal_in_place`): its probe records
  no pass times in the timing program, so its rows have wall and CPU
  only.
- The flush's GPU time in its own command buffer in the normal path
  (only by difference inside the full redraw's render command buffer).
- design/007 goal 3 by timing or counters in a timed run; it is checked
  by tests.
- The start state's 64-bit division on the current kernel.
- The CPU parts per flush were timed only on Glyph and Line, by the
  builders, in runs other than this one. The full frame's CPU fell by
  more between the p11 run and this one (341 µs on Line) than the
  builder's queue figures (237 µs).
- The paced CPU diagnosis (p10 run) was made before the bounds walk
  change and was not repeated.
- The in-place retained frame's paced CPU time (6.1 to 7.8 times b2b):
  not measured by part; the full redraw's cause (low clock, efficiency
  cores) is expected to apply but was not checked for it.
- At 16.7 ms, the 0.64 to 1.30 ms (p10 run) between `render()`'s time
  off the CPU and its command buffer's GPU time: the command buffer's
  start after commit and the thread's wake-up were not separated.
- Why the scheduler puts `metal`'s paced thread on the efficiency cores
  and not `vello_hybrid`'s, beyond the correlation with CPU work per
  frame.
- At 16.7 ms the full-new frame in place took longer than with the copy
  back on Line (by 0.14 ms) and Paragraph rounded (by 0.30 ms): the
  paced frames' spread is larger than the copy back there.
- The whole target copied in one piece, paced, isolated: 0.51 ms on this
  run against 0.25 ms on the p8 run, for the same 4 MB.
