# S4: `metal`'s performance against design/007's and design/008's goals

## Data and conditions

Main data: `spinext/reports/data/p11-reference/reference-timing.tsv`, the
full timing run at commit `2f65556` with step p11's timing program
(renderer code as at `fc1809a`, with test hooks that the timing does not
call). Apple M1 Max, 64 GiB, macOS 26.6.2; release build; Metal
validation off; 1280 × 800; `metal` at tile size T16. The run took 359 s
after a 90 s pause; load average 1.26 at its start and 1.49 at its end;
no other program of ours ran. The measuring thread ran at
`QOS_CLASS_USER_INTERACTIVE` (checked in every child process). Every
`metal` figure is of a frame whose pixels equal `cpu`'s (checked before
timing, for each frame kind, with the copy back and in place); every
reference figure is of a frame within the reference checks' bounds (mean
difference per channel at most 1, at most 2% of pixels with a channel
more than 16 apart).

Earlier data: `spinext/reports/data/p8-reference/`, the full run at
commit `385c334` (before step p9's changes to `queue_fill` and
`copy_damaged`), same machine and settings, load average 1.62 at its
start and 1.36 at its end, with `stages.tsv` (per-stage GPU time, the
composite decomposition, the paced parts of `render()`) and two short
runs of the QoS check. Figures taken from it are marked "p8 run"; no
kernel and no GPU command changed after it.

Paced CPU data: `spinext/reports/data/p10-paced-cpu/`, three runs of
`examples/paced_cpu.rs` at `6d2af19` (renderer code as at `fc1809a`; the
example and two test hooks added), same machine and settings, load
average 1.40 to 2.53 at the runs' starts and ends. Figures from it are
marked "p10 run" and are from its third run unless marked otherwise.

Terms:

- **Full redraw** (design/007): a frame in which every fill is new: all
  are rasterized and the whole surface is rendered. Timed as the frame
  **full-new**. `metal`'s timed region holds `spinext_core::prepare` of
  every fill (flattening its curves into segments), `rasterize_all` (then
  the flush that runs the rasterize chain on the GPU, in the render's
  command buffer), `to_frame`, and a whole-surface render to GPU
  completion. A reference's timed region holds the recording of the
  scene (which flattens every path) and the render to GPU completion; a
  reference retains nothing, so this one frame is its full redraw and
  its retained frame.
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
  path; `metal` carries the copy back (0.11 to 0.19 ms b2b on a full-new
  frame, as `metal` less `metal_in_place`).
- **References**: `vello_hybrid` (CPU strip generation, GPU fine
  rasterization) and the compute Vello, same scene, same revision. The
  reference at a cadence is the faster of the two at that cadence. For
  the window, the reference is `vello_hybrid` rendering the region with
  the scene culled to it by the caller ("culled").
- Both sides are timed from the caller's call to GPU completion, on the
  same thread, at the same pacing.
- **Cadences**: "b2b", back to back after a warm-up; "16.7 ms" or
  "paced", one frame every 16.7 ms after 30 paced frames.
- **Measures**: wall, call start to GPU completion; CPU, the calling
  thread's CPU time; prepare, the CPU time of a full-new frame's
  `prepare` calls alone; GPU, the command buffers' GPU start to end
  (`metal` with the copy back only; the in-place path records none);
  `gpu_render`, a full redraw's render command buffer, which holds the
  flush's rasterize chain and the render.
- Each figure is the median of 62 runs in two halves of 31, the
  configuration's blocks run in opposite orders in the two halves.
  "halves a/b" follows a figure whose two half medians are more than 15%
  apart. A ratio is `metal` over the reference.
- Rasterize terms (design/008): a **segment** is one line of a fill's
  outline; an **item** is a piece of a segment that one GPU thread walks
  (at most 16 tile crossings); a **piece** is the part of a segment inside
  one tile; **emit** writes the pieces, **sort** orders them, **reduce**
  turns them into per-tile coverage entries. Render terms: **place**
  puts each instance's raster tiles on the surface as keys, **sort**
  orders the keys by tile, **segment** finds each tile's key range,
  **composite** blends each tile's keys into pixels.

## Goals

### design/007 goal 1: full redraw in at most the reference's time

The target on the Glyph scene is 3 ms back to back; a first version
within 2 to 3 times the reference was accepted as a start.

Full redraw (full-new), wall, ms: `metal` with the copy back / in place /
reference; ratio with the copy back, in place:

| Scene | b2b | b2b ratio | met | 16.7 ms | 16.7 ms ratio | met |
|---|---|---|---|---|---|---|
| glyph | 2.90 / 2.78 / 4.61 (`vello_hybrid`) | 0.63, 0.60 | yes; also the 3 ms target | 7.35 / 7.38 / 7.27 (`vello_hybrid`) | 1.01, 1.01 | no, 1.01× |
| line | 6.35 / 6.24 / 4.56 (`vello_hybrid`) | 1.39, 1.37 | no, 1.37× | 10.91 / 10.69 / 7.20 (`vello_hybrid`) | 1.52, 1.48 | no, 1.48× |
| paragraph | 6.60 / 6.49 / 4.65 (`vello_hybrid`) | 1.42, 1.40 | no, 1.40× | 11.08 / 11.19 / 7.25 (`vello_hybrid`) | 1.53, 1.54 | no, 1.54× |
| glyph-rounded | 2.89 / 2.77 / 6.55 (`vello_hybrid`) | 0.44, 0.42 | yes | 8.05 / 8.04 / 8.67 (`vello_hybrid`) | 0.93, 0.93 | yes |
| line-rounded | 6.46 / 6.27 / 5.35 (Vello) | 1.21, 1.17 | no, 1.17× | 10.79 / 11.29 / 8.30 (Vello) | 1.30, 1.36 | no, 1.36× |
| paragraph-rounded | 6.67 / 6.51 / 5.69 (Vello) | 1.17, 1.14 | no, 1.14× | 11.36 / 10.95 / 7.74 (halves 6.26/7.93) (Vello) | 1.47, 1.42 | no, 1.42× |

("no, N×" gives the in-place ratio.) Back to back the goal is met on
Glyph and Glyph rounded (with the 3 ms target, 2.90 ms with the copy
back and 2.78 ms in place) and not met on Line, Paragraph and their
rounded forms: 1.14 to 1.40 times in place, 1.17 to 1.42 times with the
copy back. At 16.7 ms it is met on Glyph rounded only; Glyph is 1.01
times, the other four 1.36 to 1.54 times in place and 1.30 to 1.53 times
with the copy back. The largest ratio, 1.54, is within the 2 to 3 times
accepted for a first version.

Second case, full redraw with paths retained (full), `metal` with the
copy back, wall, ms (ratio):

| Scene | b2b | 16.7 ms |
|---|---|---|
| glyph | 2.42 (0.52) | 6.91 (0.95) |
| line | 3.56 (0.78) | 9.03 (1.25) |
| paragraph | 3.71 (0.80) | 8.41 (1.16) |
| glyph-rounded | 2.40 (0.37) | 7.19 (0.83) |
| line-rounded | 3.63 (0.68) | 9.54 (1.15) |
| paragraph-rounded | 3.77 (0.66) | 9.70 (1.25) |

With paths retained, `metal`'s full redraw is below the reference back
to back on all six scenes and at 16.7 ms on Glyph and Glyph rounded; it
is 1.15 to 1.25 times the reference at 16.7 ms on the other four. The
difference between the two cases is the frame's `prepare` (see "What
remains largest").

### design/007 goal 2: retained frames faster than the reference's frame

Whole-surface damage, against the reference's full frame (a reference
retains nothing, so its full frame is its retained frame):

| Scene | b2b: in place / with copy back / reference | 16.7 ms: in place / with copy back / reference |
|---|---|---|
| glyph | 1.22 / 1.33 / 4.61 ms | 3.88 / 4.48 / 7.27 ms |
| line | 1.04 / 1.15 / 4.56 ms | 3.15 / 3.82 / 7.20 ms |
| paragraph | 1.01 / 1.12 / 4.65 ms | 3.05 / 3.70 / 7.25 ms |
| glyph-rounded | 1.24 / 1.35 / 6.55 ms | 4.07 (halves 3.69/4.38) / 4.63 / 8.67 ms |
| line-rounded | 1.06 / 1.17 / 5.35 ms | 3.25 / 3.79 / 8.30 ms |
| paragraph-rounded | 1.05 / 1.16 / 5.69 ms | 3.28 / 3.78 / 7.74 (halves 6.26/7.93) ms |

Met on every scene at both cadences, in place and with the copy back.
The largest ratio is 0.62 (Glyph, with the copy back, 16.7 ms).

640 × 400 damage, against `vello_hybrid` culled to the region; target 1
ms back to back:

| Scene | b2b: in place / with copy back / reference | 16.7 ms: in place / with copy back / reference |
|---|---|---|
| glyph | 0.85 / 0.94 / 3.42 ms | 3.24 / 3.82 / 5.84 ms |
| line | 0.74 / 0.83 / 3.68 ms | 2.44 / 3.14 / 6.61 ms |
| paragraph | 0.72 / 0.83 / 3.64 ms | 2.44 / 3.01 / 6.34 ms |
| glyph-rounded | 0.87 / 0.95 / 3.41 ms | 3.12 / 3.39 / 7.36 ms |
| line-rounded | 0.76 / 0.86 / 3.81 ms | 2.54 / 3.18 / 8.08 ms |
| paragraph-rounded | 0.73 / 0.84 / 5.34 (halves 3.92/5.42) ms | 2.46 / 2.94 / 7.99 ms |

Faster than the reference at both cadences on every scene; the largest
ratio is 0.65 (Glyph, with the copy back, 16.7 ms). The 1 ms target is
met back to back on every scene, in place and with the copy back (0.95
ms the largest median). At 16.7 ms every window frame is above 1 ms
(2.44 to 3.24 ms in place).

### design/007 goal 3: structure

Checked by tests, not by timing: `dispatches_do_not_follow_the_fill_count`,
`second_flush_creates_no_buffer`, `glyph_scene_flushes_as_one_chain` and
the frame-log checks of earlier steps assert one command buffer per frame
and no buffer created in the steady state, independent of the fill
count. Since step p9, `queue_fill` does no per-piece or per-item walk on
the CPU; the test hook's `largest_walk` is computed from the last
flush's segments and items only when a test asks for it.

### design/007 goal 4 and design/008 goals 1 and 2

Checked by tests and by the timing programs' own checks, not by timing:
`metal`'s pixels equal `cpu`'s for every timed frame of this run; on the
p8 run, the stage-timed chain's emitted pieces, sorted pieces and pool
equaled `run_batch`'s before and after timing for the three batches
below.

### design/008 goal 3: the Glyph batch's rasterize about 0.5 ms of GPU

Not met, on the p8 run (GPU unchanged since): 0.64 ms, the sum of the
stages each committed and waited separately (b2b, warm), of which emit
0.188 ms against design/008's estimate of about 0.065 ms. In the full
redraw's render command buffer the flush is about 0.65 ms (the place
interval, 806 µs, less the retained frame's place, 155 µs). A batch of
three worst-case segments (a full-height vertical edge, a full-surface
diagonal, a full-width near-horizontal line, each closed by its reverse:
6 segments, 840 items, 8002 pieces): emit 95 µs, the chain 379 µs. What
one such segment adds to a batch the size of Glyph's was not measured.

## design/007's Goals table

Glyph, wall, b2b / 16.7 ms:

| Frame | `vello_hybrid` | compute Vello | `metal` | Target, b2b |
|---|---|---|---|---|
| full redraw (full-new) | 4.61 / 7.27 ms | 7.28 / 9.07 ms | 2.78 / 7.38 ms in place; 2.90 / 7.35 ms with the copy back | 3 ms |
| full redraw, paths retained (full) | as above: it retains nothing | as above | 2.42 / 6.91 ms with the copy back | |
| retained, whole surface | 4.61 / 7.27 ms: it retains nothing | 7.28 / 9.07 ms | 1.22 / 3.88 ms in place; 1.33 / 4.48 ms with the copy back | below 3 ms |
| retained, 640 × 400 damage | 3.42 / 5.84 ms culled; 4.60 / 7.23 ms not | not measured | 0.85 / 3.24 ms in place; 0.94 / 3.82 ms with the copy back | 1 ms |

All six scenes (ms; "ip" in place; full-new with the copy back carries
its CPU, prepare and `gpu_render` in brackets, full its CPU and
`gpu_render`):

| Scene, cadence | vh full | vh window culled | Vello full | metal full-new, copy back / ip (CPU, prepare, gpu_render) | metal full, paths retained (CPU, gpu_render) | retained whole ip / copy back | window ip / copy back |
|---|---|---|---|---|---|---|---|
| glyph b2b | 4.61 | 3.42 | 7.28 | 2.90 / 2.78 (1.17, 0.45, 1.46) | 2.42 (0.71, 1.43) | 1.22 / 1.33 | 0.85 / 0.94 |
| line b2b | 4.56 | 3.68 | 5.90 | 6.35 / 6.24 (3.75, 2.37, 1.98) | 3.56 (1.36, 1.91) | 1.04 / 1.15 | 0.74 / 0.83 |
| paragraph b2b | 4.65 | 3.64 | 5.93 | 6.60 / 6.49 (3.95, 2.51, 2.02) | 3.71 (1.42, 2.02) | 1.01 / 1.12 | 0.72 / 0.83 |
| glyph-rounded b2b | 6.55 | 3.41 | 8.78 | 2.89 / 2.77 (1.20, 0.46, 1.39) | 2.40 (0.72, 1.41) | 1.24 / 1.35 | 0.87 / 0.95 |
| line-rounded b2b | 6.47 | 3.81 | 5.35 | 6.46 / 6.27 (3.76, 2.38, 2.02) | 3.63 (1.36, 2.00) | 1.06 / 1.17 | 0.76 / 0.86 |
| paragraph-rounded b2b | 6.56 | 5.34 (halves 3.92/5.42) | 5.69 | 6.67 / 6.51 (3.95, 2.51, 2.08) | 3.77 (1.42, 2.07) | 1.05 / 1.16 | 0.73 / 0.84 |
| glyph 16.7 ms | 7.27 | 5.84 | 9.07 | 7.35 / 7.38 (3.50, 1.40, 3.01) | 6.91 (3.43 (halves 3.69/2.47), 2.89 (halves 2.74/3.18)) | 3.88 / 4.48 | 3.24 / 3.82 |
| line 16.7 ms | 7.20 | 6.61 | 7.22 | 10.91 / 10.69 (6.16, 3.91, 4.17) | 9.03 (4.07, 3.88) | 3.15 / 3.82 | 2.44 / 3.14 |
| paragraph 16.7 ms | 7.25 | 6.34 | 7.75 | 11.08 / 11.19 (6.38, 4.12, 3.75) | 8.41 (3.79 (halves 4.27/3.31), 3.75) | 3.05 / 3.70 | 2.44 / 3.01 |
| glyph-rounded 16.7 ms | 8.67 | 7.36 | 9.13 | 8.05 / 8.04 (4.15 (halves 4.57/3.49), 1.81 (halves 2.10/1.40), 3.03) | 7.19 (3.38 (halves 3.60/2.83), 3.18) | 4.07 (halves 3.69/4.38) / 4.63 | 3.12 / 3.39 |
| line-rounded 16.7 ms | 8.64 | 8.08 | 8.30 | 10.79 / 11.29 (6.10, 3.90, 4.05) | 9.54 (4.79, 4.26 (halves 4.48/3.77)) | 3.25 / 3.79 | 2.54 / 3.18 |
| paragraph-rounded 16.7 ms | 8.68 | 7.99 | 7.74 (halves 6.26/7.93) | 11.36 / 10.95 (6.25, 4.08, 4.22) | 9.70 (4.23, 4.34) | 3.28 / 3.78 | 2.46 / 2.94 |

GPU per frame by throughput (b2b, batched): `vello_hybrid` 0.32 ms
(rounded scenes 0.77 to 0.87 ms), compute Vello 1.23 to 1.95 ms;
`metal`'s retained whole-surface render command buffer 0.70 to 0.75 ms.

## The paced copy back: cause and fix

Cause (p8 run). `copy_damaged` copied the damaged tiles into the
caller's `Target` one tile row of pixels at a time: 64 bytes per copy at
T16, 64,000 copies for the whole surface. On the paced path that loop
had two modes. Parts of `render()` at 16.7 ms (`stages.tsv`, 61 paced
frames after 30), CPU median (min, max):

| Part, 16.7 ms, p8 run | CPU |
|---|---|
| `render()` with copy back | 3.59 ms (0.81, 6.98) |
| `render_in_place` and wait | 1.18 ms (0.34, 1.63) |
| the whole target copied in one piece (4 MB) | 0.25 ms (0.12, 0.47) |
| the 4 MB copy in 64-byte rows per tile, no GPU work at all | 5.50 ms (0.61, 7.16) |

No page fault and no voluntary context switch occurred in any part. The
same loop with no GPU work had the same two modes; the same bytes copied
contiguously did not. Setting the measuring thread's QoS class did not
change it (both settings ran at `QOS_CLASS_USER_INTERACTIVE`).

Fix (step p9). `copy_damaged` now makes, per pixel row, one copy for each
run of adjacent damaged tiles, and one copy for a run of pixel rows when
the damaged tiles span the surface's width. The same bytes are copied,
and nothing outside the damaged tiles is written.

Before (p8 run) and after (this run), retained whole surface: the copy
back's cost as `metal` less `metal_in_place`, and `metal`'s CPU time:

| Scene | 16.7 ms: copy back wall, before → after | 16.7 ms: `metal` CPU median (min, max), before → after | b2b: copy back wall, before → after |
|---|---|---|---|
| glyph | 3.95 → 0.60 ms | 5.35 (halves 4.89/5.81) (0.91, 8.10) → 1.92 (0.74, 2.22) ms | 0.28 → 0.11 ms |
| line | 4.30 → 0.67 ms | 4.54 (halves 3.89/4.68) (0.53, 6.38) → 1.07 (0.37, 1.31) ms | 0.30 → 0.11 ms |
| paragraph | 4.49 → 0.64 ms | 4.69 (0.96, 5.93) → 1.09 (0.36, 1.26) ms | 0.31 → 0.12 ms |
| glyph-rounded | 2.90 → 0.56 ms | 4.33 (halves 4.65/3.74) (0.84, 6.90) → 1.85 (0.57, 2.11) ms | 0.25 → 0.11 ms |
| line-rounded | 4.09 → 0.54 ms | 4.85 (0.55, 7.48) → 1.11 (0.43, 1.25) ms | 0.28 → 0.11 ms |
| paragraph-rounded | 4.10 → 0.50 ms | 4.77 (0.66, 7.53) → 1.06 (0.37, 1.30) ms | 0.29 → 0.11 ms |

The retained whole-surface frame with the copy back went from 7.94 to
4.48 ms on Glyph at 16.7 ms, and from 1.18 times the reference (Paragraph
and Line rounded, the largest) to at most 0.62 times on every scene.

## The CPU piece walk at queue time: cause and fix

Cause (found after the p8 run). To fill the test log's `largest_walk`,
`queue_fill` called `count_item_pieces` for every item of every queued
fill: the per-piece walk that design/008 moved to the GPU, done again on
the CPU in the production path. Design/008 gives the CPU only the item
table (8 bytes per item, no walk).

Fix (step p9). A flush keeps its segment and item lists (swapped, so the
steady state allocates nothing), and `largest_walk` is computed from
them only when a test hook asks, over every chain of the last flush.

Before (p8 run) and after (this run), full redraw with paths retained
(full), b2b, ms:

| Scene | CPU before → after | wall before → after |
|---|---|---|
| glyph | 1.14 → 0.71 | 2.87 → 2.42 |
| line | 2.61 → 1.36 | 5.18 → 3.56 |
| paragraph | 2.72 → 1.42 | 5.36 → 3.71 |
| glyph-rounded | 1.14 → 0.72 | 2.89 → 2.40 |
| line-rounded | 2.60 → 1.36 | 5.23 → 3.63 |
| paragraph-rounded | 2.73 → 1.42 | 5.41 → 3.77 |

At 16.7 ms its wall went from 8.26 to 6.91 ms on Glyph, from 10.53 to
9.03 ms on Line and from 10.22 to 8.41 ms on Paragraph.

## CPU time per flush by part (Glyph and Line)

Timed by step p9's builder inside its short timing run (Glyph and Line
only, at `fc1809a`'s code), not in this run; µs per flush, Glyph / Line:

| Part | Glyph | Line |
|---|---|---|
| segments (copying the fills' segments) | 14 | 28 |
| bound (three separate walks of a fill's segments: `fill_box`, `RasterBound::of_segments`, `fill_bound`) | 122 | 568 |
| items (building the item table, `push_segment_items`) | 62 | 335 |
| queue | 19 | 24 |
| staging (writing the GPU's input buffers) | 37 | 81 |
| sum | 254 | 1036 |

Glyph has 11,693 segments, Line 73,709 (6.30 times as many). Per segment
the bound costs 10.4 ns on Glyph and 7.7 ns on Line, the item table 5.3
and 4.5 ns. The bound and the item table are 72% of Glyph's sum and 87%
of Line's. Against this run's full redraw CPU time with paths
retained, back to back (0.71 and 1.36 ms), the parts sum to 0.25 and
1.04 ms (different runs).

## The paced full redraw's CPU time (p10 run)

Measured with `examples/paced_cpu.rs`: the full redraw with paths
retained as the timing program makes it (every raster released and a new `Target` made before
the pace's sleep, then `rasterize_all`, `to_frame` and `render()`), at
both cadences with its warm-up and lead-in rules, 31 timed frames per
block, Glyph, Line and Paragraph. Each part is timed by wall, thread
CPU time, minor page faults and context switches. Before and after the
frame a fixed loop (20,000 dependent multiply-adds) is timed by thread
CPU time and the CPU the thread is on is read (CPUs 0 and 1 are the M1
Max's efficiency cores, 2 to 9 its performance cores).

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
spread of the timing program's: 3.43, 4.07, 3.79 ms on this run (Glyph,
Line, Paragraph), 3.38, 3.74, 5.14 ms on the full run at `fc1809a`
(`spinext/reports/data/p9-reference/`). The other two p10 runs gave 2.28 to
3.46 ms on Glyph, 3.89 to 4.12 ms on Line, 4.69 to 4.91 ms on Paragraph
(run 1 as the sum of the parts' medians).
Every part slows, by 1.5 (Line's copy back) to 8.0 times (Glyph's
flush). At 16.7 ms `rasterize_all` is the largest part on Line and
Paragraph (75% of each sum), `render()` on Glyph (52%).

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

- **Less CPU in the frame's first milliseconds**: the bound walks and
  the item table are 1.9 to 2.1 ms of the paced queue on Line and
  Paragraph (0.75 ms on Glyph); one walk for the three bounds, and the
  item table built with the segments, reduce the work done at the
  lowest clock.
- **A deadline the scheduler sees**: a work interval
  (`os_workgroup_interval_start` and `_finish` with the frame's
  deadline) is macOS's interface for telling its scheduler and clock
  control about a periodic deadline. Whether it keeps this thread on the
  performance cores at a higher clock was not tried.
- **Queueing earlier**: fills queued when the scene changes, before the
  frame's deadline, move `rasterize_all`'s CPU out of the frame.
- The GPU's own paced time (2.94 against 1.44 ms on Glyph) is the larger
  part of the paced wall and is a GPU clock effect of the same kind; it
  is outside this section's question.

## What remains largest, and what would lower it (not built)

- **Prepare in the full redraw.** The full-new frame's parts, `metal`
  with the copy back, ms (medians; "rest of CPU", "wall less CPU" and
  "wall less prepare" are differences of medians):

  | Scene, cadence | wall | prepare (CPU) | share of wall | share of CPU | rest of CPU (`rasterize_all`, `to_frame`, `render()`) | `gpu_render` (flush chain and render) | wall less CPU | wall less prepare |
  |---|---|---|---|---|---|---|---|---|
  | glyph b2b | 2.90 | 0.45 | 15% | 38% | 0.72 | 1.46 | 1.73 | 2.45 |
  | line b2b | 6.35 | 2.37 | 37% | 63% | 1.38 | 1.98 | 2.60 | 3.98 |
  | paragraph b2b | 6.60 | 2.51 | 38% | 63% | 1.45 | 2.02 | 2.65 | 4.10 |
  | glyph-rounded b2b | 2.89 | 0.46 | 16% | 38% | 0.74 | 1.39 | 1.69 | 2.43 |
  | line-rounded b2b | 6.46 | 2.38 | 37% | 63% | 1.38 | 2.02 | 2.70 | 4.08 |
  | paragraph-rounded b2b | 6.67 | 2.51 | 38% | 63% | 1.44 | 2.08 | 2.72 | 4.16 |
  | glyph 16.7 ms | 7.35 | 1.40 | 19% | 40% | 2.10 | 3.01 | 3.85 | 5.95 |
  | line 16.7 ms | 10.91 | 3.91 | 36% | 63% | 2.26 | 4.17 | 4.75 | 7.00 |
  | paragraph 16.7 ms | 11.08 | 4.12 | 37% | 65% | 2.26 | 3.75 | 4.70 | 6.96 |
  | glyph-rounded 16.7 ms | 8.05 | 1.81 (halves 2.10/1.40) | 22% | 44% | 2.34 | 3.03 | 3.90 | 6.25 |
  | line-rounded 16.7 ms | 10.79 | 3.90 | 36% | 64% | 2.20 | 4.05 | 4.69 | 6.89 |
  | paragraph-rounded 16.7 ms | 11.36 | 4.08 | 36% | 65% | 2.17 | 4.22 | 5.11 | 7.28 |

  Prepare is 15% (Glyph) to 38% (Paragraph) of the full-new frame's wall
  back to back and 19% to 37% at 16.7 ms; 38% to 63% of its CPU time
  back to back. It is the largest CPU part on Line, Paragraph and their
  rounded forms (2.37 to 2.51 ms b2b, against 1.38 to 1.45 ms for the
  rest of the CPU); on Glyph the rest of the CPU is larger (0.72 against
  0.45 ms). On the four scenes that miss goal 1 back to back, the frame
  less its prepare time is 3.98 to 4.16 ms against references of 4.56 to
  5.69 ms. The rest of the CPU, by part (p10 run, Glyph / Line /
  Paragraph, b2b → 16.7 ms, µs): `queue_fill`'s segments 21 → 128 / 61
  → 149 / 88 → 205, bounds (three walks) 115 → 541 / 544 → 1355 / 578
  → 1442, items 46 → 210 / 244 → 593 / 258 → 644; `render()`'s flush 62
  → 498 / 101 → 297 / 104 → 325, issue 232 → 870 / 66 → 182 / 64 → 203,
  copy back 125 → 264 / 130 → 199 / 132 → 231. On the GPU, `gpu_render`
  holds the rasterize chain and the render: on Glyph (p8 run, b2b) the
  chain is about 0.65 ms and the retained render 0.76 ms of its 1.45 ms;
  the split was not measured on Line and Paragraph. What would lower
  it: preparing only the fills whose paths changed (a client that keeps
  its paths retains them: the frame full above); not tried.
- **Paced full redraw CPU.** At 16.7 ms the full-new frame's CPU time is
  3.50 to 6.38 ms, 1.6 to 3.5 times its back-to-back value on the same
  scene; with paths retained (full) it is 3.38 to 4.79 ms, 2.7 to 4.8
  times. The in-place retained frame shows the same pattern (6.4 to 8.0
  times). Explained in "The paced full redraw's CPU time": the same
  work at a low clock, and in a third to three quarters of frames on an
  efficiency core; what would lower it is listed there.
- **Full redraw GPU** (Glyph b2b, 1.46 ms in the full-new frame's render
  command buffer;
  stage figures from the p8 run): the two sorts (flush 256 µs, render 266
  µs, 4 passes each at about 32 µs fixed per pass, dependent), composite
  400 µs, emit 188 µs, reduce 157 µs, place 155 µs.
  - Emit: computing each piece's end point without the per-piece 64-bit
    division (`rhu`), by an incremental remainder along the item as
    design/008 names, which keeps the integers exact. A float division
    in its place took emit from 188 to 83 µs on the p8 run (the
    diagnosis below), so the division is about 105 µs of the 188.
  - The two sorts: fewer passes from narrower keys.
  - Composite: its fixed part (about 40 µs) and the tiles with no key or
    one solid key (about 175 µs of separate time on Glyph), which could
    be written by a cheaper path than a composite thread group per tile.
- **The three bound walks** (122 µs Glyph, 568 µs Line per flush): one
  walk of a fill's segments could produce `fill_box`, the raster bound
  and the fill bound together.
- **The item table** (62 µs Glyph, 335 µs Line per flush) is the second
  largest CPU part; it was not restructured.

## Per-stage GPU time (p8 run; b2b, warm, Glyph; plain and rounded)

### Rasterize (the flush's chain), each stage in its own command buffer

| Stage | glyph | glyph-rounded | worst-case batch |
|---|---|---|---|
| init | 4.5 µs | 4.6 µs | 4.2 µs |
| count | 23.8 µs | 23.6 µs | 21.3 µs |
| scan | 18.2 µs | 17.8 µs | 18.3 µs |
| emit | 187.8 µs | 181.5 µs | 94.7 µs |
| sort (4 passes) | 256.0 µs | 255.2 µs | 174.5 µs |
| reduce (14 dispatches) | 156.6 µs | 156.7 µs | 65.5 µs |
| sum | 643.7 µs | 639.9 µs | 378.6 µs |
| compaction (after every raster released) | 5.2 µs | | |

Glyph: 385 fills, 11,693 segments, 12,009 items, 41,609 pieces, 26,887
entries. Glyph rounded: 386, 11,733, 12,183, 42,837, 28,083.

What emit's time is made of (p8 run; kernel variants built in a separate
checkout and discarded; the tree's kernels are unchanged). Emit's GPU
time, b2b, 31 runs:

| Variant of `rasterize.metal` | glyph | worst-case batch |
|---|---|---|
| as committed | 188 µs | 95 µs |
| no store of the pieces (folded into one conditional store per thread) | 180 µs | 90 µs |
| `rhu` (one 64-bit division per piece) by a 32-bit float division | 83 µs | 58 µs |
| both | 80 µs | 56 µs |
| `item_start`'s division (one per thread) by a float division | 184 µs | 93 µs |

The per-piece 64-bit division in `rhu` is about 105 µs of the Glyph
batch's 188 µs; the store about 8 µs; the start state's division about 4
µs. Count, the same walk without `rhu` and the store, is 24 µs. The rest
(about 55 µs above count with a float division) is `pack_piece` and the
rest of the walk; it was not split further. The worst-case batch (840
threads of at most 16 steps) takes 95 µs, which is the time of one
thread's walk.

### Render, stage-boundary sampled (p8 run)

Timestamp counters at one-thread marker passes before place and after
place, sort, segment and composite (1 tick = 1 ns; ticks over the command
buffer's time 0.997 to 1.000). The markers serialize the stages: the
sampled command buffer is 874 µs against 763 µs without them (retained
Glyph), 1599 against 1454 µs (full redraw).

| Stage | glyph full redraw | glyph retained whole | glyph-rounded full redraw | glyph-rounded retained whole |
|---|---|---|---|---|
| flush and place (full) / place (retained) | 805.7 µs | 155.0 µs | 827.9 µs | 194.3 µs |
| sort (4 passes) | 281.7 µs | 265.6 µs | 280.6 µs | 268.3 µs |
| segment | 38.1 µs | 34.8 µs | 39.9 µs | 39.1 µs |
| composite | 449.3 µs | 400.0 µs | 446.1 µs | 408.8 µs |
| command buffer, sampled | 1599.2 µs | 874.3 µs | 1618.3 µs | 931.6 µs |
| command buffer, no markers | 1454.3 µs | 762.6 µs | 1485.0 µs | 786.8 µs |

The flush's chain runs in the render's command buffer before place, and
marker 0 is not ordered after it, so the full redraw's first interval
holds both: flush about 650 µs (Glyph) and 634 µs (rounded) by
difference. Retained Glyph: 18,278 candidates, 16,971 keys placed, 4786
marked solid, 7491 skipped.

## What composite's time is made of (p8 run; retained whole surface)

Tiles classed by their key range after the opaque skip, from the staged
model (`place_solid`, `sort_packed`, `segment_solid`), then composite's
sampled time in a retained render whose damage is that class's tiles
alone (one rectangle per tile; pixels equal `cpu`'s):

| Glyph | tiles | keys | composite |
|---|---|---|---|
| whole surface | 4000 | 9480 | 400.0 µs |
| one tile | 1 | | 39.0 µs |
| two tiles at opposite corners (box the whole surface) | 2 | | 41.0 µs |
| no key | 290 | 0 | 99.1 µs |
| one solid key only | 1010 | 1010 | 154.8 µs |
| 1 to 4 keys | 2346 | 6399 | 274.2 µs |
| more than 4 keys | 354 | 2071 | 124.0 µs |

| Glyph rounded | tiles | keys | composite |
|---|---|---|---|
| whole surface | 4000 | 13,340 | 408.8 µs |
| one tile | 1 | | 45.0 µs |
| two corner tiles | 2 | | 41.5 µs |
| no key | 290 | 0 | 96.9 µs |
| one solid key only | 0 | 0 | |
| 1 to 4 keys | 2613 | 7017 | 301.1 µs |
| more than 4 keys | 1097 | 6323 | 199.6 µs |

About 40 µs of composite does not depend on the damaged tiles or the box
(one tile 39 µs, two corner tiles 41 µs). Above it, on Glyph: no-key tiles
59 µs (0.20 µs per tile), solid-only 115 µs (0.11), 1 to 4 keys 234 µs
(0.10), more than 4 keys 84 µs (0.24). The classes' excesses sum to 492
µs against the whole surface's 360 µs above the fixed part: run together,
the classes' tiles overlap on the GPU. The tiles with one to four keys
are the largest share on both scenes.

## Not measured or not explained

- The e2 builder's figures (flush 1.71 ms, emit 0.74 ms), from the GPU
  time of the flush's own command buffer in a loop of `rasterize_all`,
  `flush`, `release`, `flush`, were not reproduced; the difference from
  the 0.64 ms stage sum is not explained.
- The compute Vello's wall time: it exceeds its CPU and GPU time
  together, and the rest is not explained. Its b2b full frame on Glyph
  was 8.98 ms on the p8 run and 7.28 ms on this one.
- Per-stage GPU times of Line and Paragraph; per-stage times at 16.7 ms.
- GPU time of the in-place path (`metal_in_place`): its probe records
  no pass times in the timing program, so its rows have wall and CPU
  only.
- The split of `gpu_render` between the rasterize chain and the render
  on Line and Paragraph.
- The flush's GPU time in its own command buffer in the normal path
  (only by difference inside the full redraw's render command buffer).
- What one worst-case segment adds to a batch the size of Glyph's.
- design/007 goal 3 by timing or counters in a timed run; it is checked
  by tests.
- The in-place retained frame's paced CPU time (6.4 to 8.0 times b2b):
  not measured by part; the full redraw's cause (low clock, efficiency
  cores) is expected to apply but was not checked for it.
- At 16.7 ms, the 0.64 to 1.30 ms between `render()`'s time off the CPU
  and its command buffer's GPU time: the command buffer's start after
  commit and the thread's wake-up were not separated.
- Why the scheduler puts `metal`'s paced thread on the efficiency cores
  and not `vello_hybrid`'s, beyond the correlation with CPU work per
  frame.
- The CPU parts per flush were timed only on Glyph and Line, and in a
  different run from this one.
