# S4: `metal`'s performance against design/007's and design/008's goals

## Data and conditions

Main data: `spinext/reports/data/s4f-reference/` (the "s4f run").

- `reference-timing.tsv`: the full timing run at commit `e0f0867`
  (`examples/reference_timing.rs`). Apple M1 Max, 64 GiB, macOS 26.6.2;
  release build; Metal validation off; 1280 × 800; `metal` at tile size
  T16. The run took 361 s after a 90 s pause; load average 1.46 at its
  start and 1.18 at its end; no other program of ours ran. The measuring
  thread ran at `QOS_CLASS_USER_INTERACTIVE` (checked in every child
  process). Every `metal` figure is of a frame whose pixels equal
  `cpu`'s (checked before timing, for each frame kind, with the copy back
  and in place); every reference figure is of a frame within the
  reference checks' bounds (mean difference per channel at most 1, at
  most 2% of pixels with a channel more than 16 apart).
- `stages.tsv`: the stage timing program (`examples/stage_timing.rs`) at
  the same commit, run after the timing run on the same machine and
  settings; load average 1.18 at its start and 1.28 at its end. 31 runs
  per block after a warm-up; median, minimum and maximum. It holds the
  per-stage GPU time, the composite decomposition and the paced parts of
  `render()`, all on the Glyph scenes only. Its batches' emitted and
  sorted pieces and pool equal `run_batch`'s before and after timing;
  its renders' pixels equal `cpu`'s.
- `stages-repeat.tsv`: a second run of the stage timing program alone,
  about seven minutes after the first (file headers 14:59:12Z and
  15:05:56Z), same machine and settings; load average 1.32 at its start
  and 1.66 at its end. Its header names commit `e0f0867` "with
  uncommitted changes to tracked files". It is used to compare the stage
  figures between runs ("The measurement of small frames").

Earlier data, used where marked:

- "p13 run": `spinext/reports/data/p13-reference/`: the timing run at
  commit `a620013` and the stage timing at `b9fcdb3` (renderer code as
  at `a620013`), same machine and settings. It is the run before the
  review's fix steps (below).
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
  from its third run unless marked otherwise. It was not repeated
  afterwards.
- Builders' figures: CPU and GPU times measured by the builders of the
  emit and bounds walk changes below in their own short runs; marked as
  such.

Between the p13 run and the s4f run, ten fix steps from the S4 review
changed the renderer (commits `5fd0f12` to `cdc6236`). Those that can
move time:

- `112d2bf`: queued fills written straight into the staging buffers
  with no allocation per fill; the piece key buffers grown by doubling;
  chunked fills encoded before the chains; pool headers sized by slots.
- `31281f4`, `dc7e2ec`: the flush split into planning, table writing and
  encoding; the raster table indexed by raster id; bit fields bound as
  constants.
- `54c7fcc`: one block scan source shared by place and rasterize;
  kernel constants from one table.
- `77726db`, `11cde5a`, `9a2564d`: kernel parameter structs generated
  from one table; `batch_header` storing each fill's entry range, read
  by `batch_row_words`; `place_count` returning once a candidate has a
  key.

No timing run was made between these steps, so the comparison of the
two runs ("What the fix steps changed in time") shows their sum.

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
  path; `metal` carries the copy back (0.07 to 0.11 ms b2b on a full-new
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
  `gpu_render`, the render command buffer of a full or full-new frame,
  which also carries the flush's rasterize chain (one command buffer per
  frame). The stage timing's full-redraw command buffer without markers,
  which holds the same chain and render, is 1.28 ms on Glyph, against
  `gpu_render` 1.28 ms for full and 1.31 ms for full-new.
- Each timing-run figure is the upper median (the 32nd of 62) of 62
  runs in two halves of 31, the configuration's blocks run in opposite
  orders in the two halves; the count being even, it is the upper of
  the two middle values. "halves a/b" follows a figure whose two half
  medians (true medians, 31 runs each) are more than 15% apart. A ratio
  is `metal` over the reference. Stage timing figures are true medians
  of 31 runs.
- Rasterize terms (design/008): an **item** is a piece of a segment that
  one GPU thread walks (at most 16 tile crossings); a **piece** is the
  part of a segment inside one tile; **count** counts each item's
  pieces, **scan** sums the counts into offsets, **emit** writes the
  pieces, **sort** orders them, **reduce** turns them into per-tile
  coverage **entries** (its dispatches include `batch_header` and
  `batch_row_words`, which write each fill's raster header and row
  words). Render terms: **place** puts each instance's raster tiles on
  the surface as **keys** (a count pass, `place_count`, a scan, and a
  write pass), **sort** orders the keys by tile, **segment** finds each
  tile's key range, **composite** blends each tile's keys into pixels.

## Goals

### design/007 goal 1: full redraw in at most the reference's time

The target on the Glyph scene is 3 ms back to back; a first version
within 2 to 3 times the reference was accepted as a start.

Full redraw (full-new), wall, ms: `metal` with the copy back / in place /
reference; ratio with the copy back, in place:

| Scene | b2b | b2b ratio | met | 16.7 ms | 16.7 ms ratio | met |
|---|---|---|---|---|---|---|
| glyph | 2.46 / 2.36 / 4.61 (`vello_hybrid`) | 0.53, 0.51 | yes; also the 3 ms target | 6.40 / 6.38 / 7.29 (`vello_hybrid`) | 0.88, 0.87 | yes |
| line | 5.62 / 5.51 / 4.56 (`vello_hybrid`) | 1.23, 1.21 | no, 1.21× | 9.91 / 10.46 / 7.17 (`vello_hybrid`) | 1.38, 1.46 | no, 1.46× |
| paragraph | 5.86 / 5.75 / 4.59 (`vello_hybrid`) | 1.28, 1.25 | no, 1.25× | 10.49 / 10.32 / 7.26 (`vello_hybrid`) | 1.44, 1.42 | no, 1.42× |
| glyph-rounded | 2.49 / 2.40 / 6.55 (`vello_hybrid`) | 0.38, 0.37 | yes | 6.92 / 6.53 / 8.67 (`vello_hybrid`) | 0.80, 0.75 | yes |
| line-rounded | 5.68 / 5.58 / 5.62 (Vello) | 1.01, 0.99 | in place yes (0.99); with the copy back no (1.01×) | 10.50 / 10.06 / 7.10 (halves 7.91/6.11) (Vello) | 1.48, 1.42 | no, 1.42× |
| paragraph-rounded | 5.87 / 5.81 / 5.59 (halves 5.62/4.08) (Vello) | 1.05, 1.04 | no, 1.04× | 10.11 / 10.17 / 7.80 (Vello) | 1.30, 1.30 | no, 1.30× |

("no, N×" gives the in-place ratio.) Back to back the goal is met on
Glyph and Glyph rounded (with the 3 ms target: 2.46 ms with the copy
back, 2.36 ms in place), met in place on Line rounded (0.99) and missed
there with the copy back (1.01), and missed on Line, Paragraph and
Paragraph rounded: 1.04 to 1.25 times in place, 1.05 to 1.28 times with
the copy back. Paragraph rounded's reference differs between its halves
back to back (Vello 5.62 and 4.08 ms); against the second half the
ratios are 1.42 in place and 1.44 with the copy back. At 16.7 ms the
goal is met on Glyph and Glyph rounded (0.87 and 0.75 in place) and
missed on the other four: 1.30 to 1.46 times in place, 1.30 to 1.48
times with the copy back. Line rounded's reference at 16.7 ms differs
between its halves (Vello 7.91 and 6.11 ms); against each half the
in-place ratio is 1.27 and 1.65, with the copy back 1.33 and 1.72. At
16.7 ms the in-place frame took longer than the frame with the copy
back on Line and Paragraph rounded (by 0.55 and 0.06 ms). The largest
ratio, 1.72 (Line rounded, 16.7 ms, with the copy back, against the
second half's reference), is within the 2 to 3 times accepted for a
first version. The cause of the miss is in "Where a full redraw's time
goes".

Second case, full redraw with paths retained (full), `metal` with the
copy back, wall, ms (ratio against the same reference):

| Scene | b2b | 16.7 ms |
|---|---|---|
| glyph | 1.96 (0.42) | 5.81 (0.80) |
| line | 2.85 (0.62) | 7.26 (1.01) |
| paragraph | 2.89 (0.63) | 7.97 (1.10) |
| glyph-rounded | 2.00 (0.31) | 6.04 (0.70) |
| line-rounded | 2.88 (0.51) | 7.28 (1.03) |
| paragraph-rounded | 2.91 (0.52) | 7.32 (0.94) |

With paths retained, `metal`'s full redraw is below the reference back
to back on all six scenes (0.31 to 0.63), and at 16.7 ms on Glyph, Glyph
rounded and Paragraph rounded; at 16.7 ms it is 1.01 to 1.10 times the
reference on Line, Paragraph and Line rounded. The difference between
the two cases is the frame's prepare.

### design/007 goal 2: retained frames faster than the reference's frame

Whole-surface damage, against the reference's full frame (a reference
retains nothing, so its full frame is its retained frame); ratios in
place, with the copy back:

| Scene | b2b: in place / with copy back / reference | ratios | 16.7 ms: in place / with copy back / reference | ratios |
|---|---|---|---|---|
| glyph | 1.07 / 1.16 / 4.61 ms (`vello_hybrid`) | 0.23, 0.25 | 3.40 / 3.78 / 7.29 ms (`vello_hybrid`) | 0.47, 0.52 |
| line | 0.98 / 1.07 / 4.56 ms (`vello_hybrid`) | 0.21, 0.24 | 2.98 / 3.34 / 7.17 ms (`vello_hybrid`) | 0.41, 0.47 |
| paragraph | 0.98 / 1.07 / 4.59 ms (`vello_hybrid`) | 0.21, 0.23 | 2.86 / 3.27 / 7.26 ms (`vello_hybrid`) | 0.39, 0.45 |
| glyph-rounded | 1.12 / 1.21 / 6.55 ms (`vello_hybrid`) | 0.17, 0.18 | 3.32 / 3.56 / 8.67 ms (`vello_hybrid`) | 0.38, 0.41 |
| line-rounded | 1.02 / 1.11 / 5.62 ms (Vello) | 0.18, 0.20 | 3.04 / 3.26 / 7.10 (halves 7.91/6.11) ms (Vello) | 0.43, 0.46 |
| paragraph-rounded | 1.02 / 1.11 / 5.59 (halves 5.62/4.08) ms (Vello) | 0.18, 0.20 | 3.07 / 3.23 / 7.80 ms (Vello) | 0.39, 0.41 |

Met on every scene at both cadences, in place and with the copy back.
The largest ratio is 0.52 (Glyph, with the copy back, 16.7 ms).

640 × 400 damage, against `vello_hybrid` culled to the region; target 1
ms back to back:

| Scene | b2b: in place / with copy back / reference | ratios | 16.7 ms: in place / with copy back / reference | ratios |
|---|---|---|---|---|
| glyph | 0.71 / 0.80 / 3.42 ms | 0.21, 0.23 | 2.47 / 3.00 / 5.28 (halves 5.17/5.95) ms | 0.47, 0.57 |
| line | 0.70 / 0.80 / 3.70 ms | 0.19, 0.22 | 2.28 / 2.79 / 6.53 ms | 0.35, 0.43 |
| paragraph | 0.71 / 0.80 / 3.66 ms | 0.19, 0.22 | 2.28 / 2.78 / 6.43 ms | 0.36, 0.43 |
| glyph-rounded | 0.75 / 0.83 / 3.40 ms | 0.22, 0.25 | 2.57 / 3.10 / 7.38 ms | 0.35, 0.42 |
| line-rounded | 0.73 / 0.83 / 3.83 ms | 0.19, 0.22 | 2.38 / 2.84 / 8.24 ms | 0.29, 0.34 |
| paragraph-rounded | 0.71 / 0.83 / 3.90 (halves 5.41/3.82) ms | 0.18, 0.21 | 2.37 / 2.83 / 7.80 ms | 0.30, 0.36 |

Faster than the reference at both cadences on every scene; the largest
ratio is 0.57 (Glyph, with the copy back, 16.7 ms). Against the lower
half of the two references whose halves differ, the ratios are at most
0.22 (Paragraph rounded, b2b, 3.82 ms) and 0.58 (Glyph, 16.7 ms, 5.17
ms). The 1 ms target is met back to back on every scene, in place (0.70
to 0.75 ms) and with the copy back (0.80 to 0.83 ms). At 16.7 ms every
window frame is above 1 ms (2.28 to 2.57 ms in place, 2.78 to 3.10 ms
with the copy back).

### design/007 goal 3: structure

Checked by tests, not by timing: `dispatches_do_not_follow_the_fill_count`,
`second_flush_creates_no_buffer`, `glyph_scene_flushes_as_one_chain` and
the frame-log checks assert the dispatch count, one command buffer per
frame and no buffer created in the steady state, independent of the
fill count.

From reading the code, not checked by a test (no test counts
allocations): `queue_fill` does no per-piece walk on the CPU; it walks
each fill's segments twice (see "Two walks in place of four when a
fill is queued"). It converts the fill's segments straight onto the
queue's segment list and writes
its cell runs onto the queue's cell-run list; both lists are kept by
the renderer and swapped with the last flush's, so `queue_fill`
allocates nothing per fill once they have grown to the queue's size.
What it still grows is amortized: the id table by one entry per fill
(ids are never reused), and the pool's slot tables and the bounds
table when no released slot is free. `flush_queue()` writes the fills,
cell runs and fill-of words straight into the staging buffers. What it
allocates per flush is the plan's lists (the chained fills, the chain
layouts, and the chunked fills when there are any), the list of flushed
header slots built in `encode_and_commit()`, and a command buffer, the
flush's own, made even when the chains go into a render's command
buffer; with chunked fills and chains and no render's command
buffer the chains take a second, and each chunked fill after the
first commits its own (more than one if its merged partial sums reach
the merge's capacity).

### design/007 goal 4 and design/008 goals 1 and 2

Checked by tests and by the timing programs' own checks, not by timing:
`metal`'s pixels equal `cpu`'s for every timed frame of the s4f run;
the stage-timed chain's emitted pieces, sorted pieces and pool equal
`run_batch`'s before and after timing for the three batches below, in
both stage timing runs. design/008 goal 1 is at most 16 pieces per
thread for any segment; goal 2 is pieces and everything after them bit
for bit unchanged.

### design/008 goal 3: the Glyph batch's rasterize about 0.5 ms of GPU

The goal has two parts: the Glyph batch's rasterize chain takes about
0.5 ms of GPU time, and no single segment, whatever its length, adds
more than a few tens of microseconds.

First part: 0.53 ms (532 µs), the sum of the stages each committed and
waited separately (b2b, warm, `stages.tsv`), 6% above 0.5 ms (532 µs in
`stages-repeat.tsv`); Glyph rounded 0.52 ms (524 µs; 534.5 µs in
the repeat). In the full redraw's render command buffer the flush is about
0.50 ms on Glyph (the sampled place interval of the full redraw, 650
µs, less the retained frame's place, 153 µs) or 0.54 ms (the full
redraw's command buffer less the retained frame's, both without
markers: 1280 against 736 µs).

Second part: not measured. A batch of three worst-case segments (a
full-height vertical edge, a full-surface diagonal, a full-width
near-horizontal line, each closed by its reverse: 6 segments, 840 items,
8002 pieces) takes 306 µs for the chain (338 µs in the repeat), of which
emit 58 µs. What one such segment adds to a batch the size of Glyph's
was not measured.

## design/007's Goals table

Glyph, wall, b2b / 16.7 ms:

| Frame | `vello_hybrid` | compute Vello | `metal` | Target, b2b |
|---|---|---|---|---|
| full redraw (full-new) | 4.61 / 7.29 ms | 7.76 (halves 7.51/8.92) / 8.81 (halves 7.76/9.34) ms | 2.36 / 6.38 ms in place; 2.46 / 6.40 ms with the copy back | 3 ms |
| full redraw, paths retained (full) | as above: it retains nothing | as above | 1.96 / 5.81 ms with the copy back | |
| retained, whole surface | 4.61 / 7.29 ms: it retains nothing | 7.76 / 8.81 ms | 1.07 / 3.40 ms in place; 1.16 / 3.78 ms with the copy back | below 3 ms |
| retained, 640 × 400 damage | 3.42 / 5.28 (halves 5.17/5.95) ms culled; 4.59 / 7.23 ms not | not measured | 0.71 / 2.47 ms in place; 0.80 / 3.00 ms with the copy back | 1 ms |

All six scenes (ms; "ip" in place; full-new with the copy back carries
its CPU, prepare and `gpu_render` in brackets, full its CPU and
`gpu_render`):

| Scene, cadence | vh full | vh window culled | Vello full | metal full-new, copy back / ip (CPU, prepare, gpu_render) | metal full, paths retained (CPU, gpu_render) | retained whole ip / copy back | window ip / copy back |
|---|---|---|---|---|---|---|---|
| glyph b2b | 4.61 | 3.42 | 7.76 (halves 7.51/8.92) | 2.46 / 2.36 (0.88, 0.46, 1.31) | 1.96 (0.41, 1.28) | 1.07 / 1.16 | 0.71 / 0.80 |
| line b2b | 4.56 | 3.70 | 5.83 | 5.62 / 5.51 (3.32, 2.39, 1.69) | 2.85 (0.91, 1.67) | 0.98 / 1.07 | 0.70 / 0.80 |
| paragraph b2b | 4.59 | 3.66 | 5.88 | 5.86 / 5.75 (3.49, 2.52, 1.73) | 2.89 (0.95, 1.66) | 0.98 / 1.07 | 0.71 / 0.80 |
| glyph-rounded b2b | 6.55 | 3.40 | 8.69 (halves 8.70/7.17) | 2.49 / 2.40 (0.88, 0.46, 1.33) | 2.00 (0.42, 1.31) | 1.12 / 1.21 | 0.75 / 0.83 |
| line-rounded b2b | 6.56 | 3.83 | 5.62 | 5.68 / 5.58 (3.32, 2.39, 1.72) | 2.88 (0.91, 1.70) | 1.02 / 1.11 | 0.73 / 0.83 |
| paragraph-rounded b2b | 6.56 | 3.90 (halves 5.41/3.82) | 5.59 (halves 5.62/4.08) | 5.87 / 5.81 (3.51, 2.53, 1.78) | 2.91 (0.95, 1.69) | 1.02 / 1.11 | 0.71 / 0.83 |
| glyph 16.7 ms | 7.29 | 5.28 (halves 5.17/5.95) | 8.81 (halves 7.76/9.34) | 6.40 / 6.38 (2.67, 1.45, 2.69 (halves 2.41/2.92)) | 5.81 (2.45, 2.41) | 3.40 / 3.78 | 2.47 / 3.00 |
| line 16.7 ms | 7.17 | 6.53 | 7.57 | 9.91 / 10.46 (5.72, 4.19, 3.20) | 7.26 (2.70 (halves 2.28/2.71), 3.25 (halves 3.06/3.60)) | 2.98 / 3.34 | 2.28 / 2.79 |
| paragraph 16.7 ms | 7.26 | 6.43 | 7.53 | 10.49 / 10.32 (5.79, 4.17, 3.89) | 7.97 (2.88 (halves 3.83/2.84), 3.31) | 2.86 / 3.27 | 2.28 / 2.78 |
| glyph-rounded 16.7 ms | 8.67 | 7.38 | 9.17 | 6.92 / 6.53 (3.42, 1.71, 2.67) | 6.04 (2.59, 2.68) | 3.32 / 3.56 | 2.57 / 3.10 |
| line-rounded 16.7 ms | 8.60 | 8.24 | 7.10 (halves 7.91/6.11) | 10.50 / 10.06 (6.14, 4.45, 3.47) | 7.28 (2.77, 3.21) | 3.04 / 3.26 | 2.38 / 2.84 |
| paragraph-rounded 16.7 ms | 8.75 | 7.80 | 7.80 | 10.11 / 10.17 (5.83, 4.21, 3.33) | 7.32 (2.82, 3.34) | 3.07 / 3.23 | 2.37 / 2.83 |

GPU per frame by throughput (b2b, batched): `vello_hybrid` 0.32 ms
(halves 0.22/0.32 on Line and Paragraph) (rounded scenes 0.77 to 0.87
ms), compute Vello 1.24 to 1.94 ms; `metal`'s retained whole-surface
render command buffer 0.69 to 0.78 ms b2b.

## Where a full redraw's time goes

The full-new frame's parts, `metal` with the copy back, ms (upper
medians; "rest of CPU", "wall less CPU" and "wall less prepare" are
differences of medians, not measured frames):

| Scene, cadence | wall | prepare (CPU) | share of wall | share of CPU | rest of CPU (`rasterize_all`, `to_frame`, `render()`) | `gpu_render` (flush chain and render) | wall less CPU | wall less prepare |
|---|---|---|---|---|---|---|---|---|
| glyph b2b | 2.46 | 0.46 | 19% | 52% | 0.42 | 1.31 | 1.58 | 2.00 |
| line b2b | 5.62 | 2.39 | 42% | 72% | 0.93 | 1.69 | 2.31 | 3.24 |
| paragraph b2b | 5.86 | 2.52 | 43% | 72% | 0.98 | 1.73 | 2.36 | 3.34 |
| glyph-rounded b2b | 2.49 | 0.46 | 18% | 52% | 0.43 | 1.33 | 1.60 | 2.03 |
| line-rounded b2b | 5.68 | 2.39 | 42% | 72% | 0.93 | 1.72 | 2.36 | 3.29 |
| paragraph-rounded b2b | 5.87 | 2.53 | 43% | 72% | 0.98 | 1.78 | 2.37 | 3.35 |
| glyph 16.7 ms | 6.40 | 1.45 | 23% | 54% | 1.22 | 2.69 (halves 2.41/2.92) | 3.74 | 4.95 |
| line 16.7 ms | 9.91 | 4.19 | 42% | 73% | 1.54 | 3.20 | 4.19 | 5.72 |
| paragraph 16.7 ms | 10.49 | 4.17 | 40% | 72% | 1.62 | 3.89 | 4.70 | 6.32 |
| glyph-rounded 16.7 ms | 6.92 | 1.71 | 25% | 50% | 1.71 | 2.67 | 3.49 | 5.21 |
| line-rounded 16.7 ms | 10.50 | 4.45 | 42% | 72% | 1.70 | 3.47 | 4.36 | 6.06 |
| paragraph-rounded 16.7 ms | 10.11 | 4.21 | 42% | 72% | 1.62 | 3.33 | 4.28 | 5.90 |

On Line and Paragraph, back to back, with the copy back: of a 5.62 and
5.86 ms frame, prepare (flattening on the CPU) is 2.39 and 2.52 ms, the
rest of the CPU 0.93 and 0.98 ms, and the render command buffer's GPU
time 1.69 and 1.73 ms; the thread is off the CPU for 2.31 and 2.36 ms
(wall less CPU), which holds the GPU time and the command buffer's start
and completion. Prepare is 72% of the frame's CPU time on both (74% of
the in-place frame's on both) and 42% and 43% of its wall. At 16.7 ms
prepare is 4.19 and 4.17 ms, 73% and 72% of the CPU time. On the rounded
forms the figures are within 0.1 ms of these back to back. On Glyph
prepare and the rest of the CPU are 0.46 and 0.42 ms b2b (the rest was
0.65 ms on the p13 run; see "What the fix steps changed in time").

The frame less its prepare time, in place, back to back, is 3.13 ms on
Line and 3.24 ms on Paragraph, against references of 4.56 and 4.59 ms
(0.69 and 0.71 times); on the rounded forms 3.20 and 3.29 ms against
5.62 and 5.59 ms. The full frame (paths retained, prepared before the
timing) is the measured form of this: 2.85 and 2.89 ms with the copy
back.

**Outcome for S4 (D-31).** Goal 1 is missed on Line, Paragraph and
Paragraph rounded at both cadences, and on Line rounded at 16.7 ms and
with the copy back b2b (met there in place b2b, at 0.99 times the
reference); it is met on Glyph and Glyph rounded at both cadences. The
cause is flattening: `prepare` in the frame. design/007 names flattening
on the GPU a non-goal (design/003's non-goals stand). Flattening, path
creation, is taken up in a design of its own after S4 (OQ-31).

## What the fix steps changed in time (p13 run against s4f run)

Each figure below is from the p13 run, then the s4f run, then (stage
timing only) the s4f repeat. A change is named as one only where it
exceeds the spread the three runs show for the same row.

### GPU: the rasterize chain, each stage in its own command buffer (µs)

| Stage | glyph | glyph-rounded | worst-case batch |
|---|---|---|---|
| init | 4.5 / 4.9 / 4.8 | 4.5 / 4.5 / 4.8 | 4.2 / 3.7 / 4.2 |
| count | 23.6 / 24.0 / 23.8 | 23.5 / 23.2 / 23.5 | 21.4 / 21.2 / 21.4 |
| scan | 17.4 / 18.2 / 17.6 | 18.0 / 17.0 / 18.3 | 17.6 / 17.8 / 17.6 |
| emit | 74.1 / 74.7 / 74.6 | 74.6 / 74.0 / 74.1 | 58.6 / 58.2 / 58.7 |
| sort | 259.7 / 259.2 / 263.4 | 263.2 / 259.1 / 265.8 | 176.6 / 151.6 / 175.3 |
| reduce | 151.9 / 152.8 / 147.5 | 156.9 / 146.1 / 147.1 | 65.8 / 53.6 / 59.5 |
| sum | 531.2 / 532.2 / 531.6 | 542.3 / 523.6 / 534.5 | 343.9 / 306.0 / 337.7 |

The Glyph chain did not move: its sum is 531.2, 532.2 and 531.6 µs;
each stage of the s4f run is within 1 µs of the p13 run's, and in the
repeat sort is 3.7 µs above it and reduce 4.4 µs below.

- **The shared scan** (`54c7fcc`). Before, rasterize and place each had
  their own block scan source; after, both use one. The scan stage is
  17.4 µs before and 18.2 and 17.6 µs after on Glyph, 18.0 before and
  17.0 and 18.3 after on Glyph rounded, 17.6 before and 17.8 and 17.6
  after on the worst-case batch: no change beyond the runs' spread.
- **`batch_header` storing each fill's entry range for
  `batch_row_words`** (`11cde5a`), in reduce. Reduce is 151.9 → 152.8 /
  147.5 µs on Glyph, 156.9 → 146.1 / 147.1 µs on Glyph rounded and 65.8
  → 53.6 / 59.5 µs on the worst-case batch. It is lower in both s4f runs
  on Glyph rounded and the worst-case batch, and not on Glyph; on the
  worst-case batch the sort, which holds neither change, moved by more
  in the first run (176.6 → 151.6 µs) and not in the repeat (175.3).
  The change is within the spread between runs and is not separable.

### GPU: the render, stage-boundary sampled (µs)

| Stage | glyph full redraw | glyph retained whole | glyph-rounded full redraw | glyph-rounded retained whole |
|---|---|---|---|---|
| flush and place (full) / place (retained) | 671.9 / 649.9 / 653.5 | 156.6 / 152.5 / 153.2 | 696.5 / 677.4 / 678.6 | 193.9 / 191.0 / 190.1 |
| sort | 282.4 / 268.9 / 267.4 | 266.2 / 264.8 / 265.5 | 273.1 / 271.3 / 274.5 | 270.2 / 270.8 / 268.3 |
| segment | 36.7 / 40.7 / 40.5 | 38.7 / 36.8 / 37.0 | 37.5 / 42.2 / 42.5 | 40.3 / 39.1 / 40.5 |
| composite | 450.3 / 443.2 / 439.1 | 424.9 / 419.5 / 404.6 | 467.1 / 454.7 / 457.0 | 407.6 / 418.9 / 418.1 |
| command buffer, no markers | 1322.3 / 1280.5 / 1288.3 | 731.8 / 736.0 / 750.8 | 1356.3 / 1319.3 / 1330.4 | 784.8 / 788.3 / 784.6 |

- **`place_count` returning once a candidate has a key** (`9a2564d`), in
  place. The retained frame's place is 156.6 → 152.5 / 153.2 µs on Glyph
  and 193.9 → 191.0 / 190.1 µs on Glyph rounded; the p13 run's own
  minimum to maximum is 150.4 to 179.5 and 187.0 to 204.5 µs. Not
  separable.
- **The flush inside the render command buffer.** The full redraw's
  command buffer without markers fell by 34 to 42 µs on Glyph (1322.3 →
  1280.5 / 1288.3) and by 26 to 37 µs on Glyph rounded, while the
  retained frame's did not fall (731.8 → 736.0 / 750.8 on Glyph). By
  difference (full redraw less retained, without markers) the flush's
  part is 590.5 µs on the p13 run and 544.5 and 537.5 µs on the s4f
  runs, while the same chain committed stage by stage did not move
  (above). The fixes that change how the flush is planned, written and
  encoded (`112d2bf`, `31281f4`, `dc7e2ec`) and the kernel changes
  (`54c7fcc`, `77726db`, `11cde5a`) could each explain it; the data do
  not separate them.
- In the timing runs the full frame's `gpu_render` b2b is 1.32 → 1.28 ms
  on Glyph, 1.72 → 1.67 ms on Line and 1.69 → 1.66 ms on Paragraph (1.35
  → 1.31, 1.76 → 1.70 and 1.74 → 1.69 ms on the rounded forms); the
  retained whole-surface render command buffer is 0.76 → 0.73 ms on
  Glyph and 0.73 → 0.70 ms on Line.

### CPU, back to back (ms, upper medians, p13 run → s4f run)

| Scene | full-new CPU | prepare | full-new CPU less prepare | full CPU | full less retained whole (`rasterize_all`, `to_frame`, flush) | retained whole CPU, with copy back | retained whole CPU, in place |
|---|---|---|---|---|---|---|---|
| glyph | 1.10 → 0.88 | 0.45 → 0.46 | 0.65 → 0.42 | 0.63 → 0.41 | 0.30 → 0.24 | 0.33 → 0.17 | 0.22 → 0.08 |
| line | 3.40 → 3.32 | 2.36 → 2.39 | 1.04 → 0.93 | 1.01 → 0.91 | 0.84 → 0.78 | 0.18 → 0.13 | 0.07 → 0.04 |
| paragraph | 3.58 → 3.49 | 2.50 → 2.52 | 1.09 → 0.98 | 1.09 → 0.95 | 0.91 → 0.82 | 0.18 → 0.13 | 0.07 → 0.04 |
| glyph-rounded | 1.09 → 0.88 | 0.45 → 0.46 | 0.64 → 0.43 | 0.62 → 0.42 | 0.30 → 0.24 | 0.33 → 0.18 | 0.21 → 0.08 |
| line-rounded | 3.40 → 3.32 | 2.36 → 2.39 | 1.04 → 0.93 | 1.02 → 0.91 | 0.84 → 0.78 | 0.18 → 0.13 | 0.07 → 0.04 |
| paragraph-rounded | 3.58 → 3.51 | 2.50 → 2.53 | 1.08 → 0.98 | 1.06 → 0.95 | 0.89 → 0.82 | 0.18 → 0.13 | 0.07 → 0.04 |

("full less retained whole" is a difference of medians, both with the
copy back: the full frame's CPU without the render's own.)

- **Prepare** did not move (+0.01 to +0.03 ms; `spinext_core::prepare`
  is not among the files the fix steps changed).
- **The render's CPU** (the retained whole-surface frame, which has no
  flush) fell by 0.13 to 0.14 ms in place on Glyph and Glyph rounded
  (2223 instances each) and by 0.03 ms on the other four (about 200
  instances each). Paced, in the stage timing's parts of `render()`
  (Glyph, retained whole surface, CPU median): `render()` with the copy
  back 1.94 → 1.03 ms (1.08 in the repeat), `render_in_place` and its
  wait 1.38 → 0.59 ms (0.64). The fix steps' changes in the render's
  CPU path include the raster table indexed by raster id and the bit
  fields bound as constants (both `dc7e2ec`) and the damage argument's
  validation in `render_in_place` (`5fd0f12`); the data do not separate
  them.
- **Queue, `to_frame` and flush** (full less retained whole) fell by
  0.06 ms on Glyph and Line and 0.09 ms on Paragraph. The fix steps'
  changes in this path include `112d2bf` (fills written straight into
  staging, no allocation per fill; piece keys grown by doubling),
  `31281f4` (the flush split into planning, writing and encoding) and
  `dc7e2ec` (the raster table indexed by raster id); the data do not
  separate them, and no data file has queue and flush apart.
- **Full-new CPU** fell by 0.22 and 0.21 ms on the Glyph scenes and by
  0.07 to 0.09 ms on the others: about the sum of the two lines above.
- At 16.7 ms the full frame's CPU is 3.45 → 2.45 ms on Glyph, 3.53 →
  2.70 ms on Line and 4.20 → 2.88 ms on Paragraph; the full-new frame's
  is 3.11 → 2.67, 5.65 → 5.72 and 6.42 → 5.79 ms. Paced CPU figures move
  with the clock and the core the frame starts on ("The paced full
  redraw's CPU time"), so these are not attributed to a fix.

The references did not move: `vello_hybrid`'s full frame b2b is within
1% of the p13 run on every scene.

### The measurement of small frames

The composite rows of the stage timing (retained renders whose damage
is one class of tiles; see "What composite's time is made of") disagree
between `stages.tsv` and `stages-repeat.tsv` on some of the frames with
few damaged tiles, and on different rows in each run. The p13 run shows
neither. Sampled GPU time, µs, median (minimum to maximum of 31 runs):

| Row | measure | p13 run | s4f run | s4f repeat |
|---|---|---|---|---|
| Glyph, one tile | command buffer | 303.4 (280.5 to 360.0) | 265.8 (248.8 to 365.5) | 440.4 (350.0 to 513.6) |
| | composite | 39.2 (34.0 to 43.6) | 35.9 (30.9 to 58.7) | 68.2 (41.1 to 77.0) |
| Glyph, two corner tiles | command buffer | 361.5 (346.9 to 380.9) | 830.5 (734.4 to 1304.1) | 362.2 (351.6 to 463.5) |
| | composite | 44.2 (33.8 to 50.3) | 105.1 (87.1 to 115.4) | 44.4 (34.9 to 50.1) |
| Glyph rounded, two corner tiles | command buffer | 362.4 (344.4 to 379.2) | 517.9 (395.0 to 613.5) | 666.2 (506.0 to 834.4) |
| | composite | 42.5 (34.7 to 49.0) | 70.9 (48.6 to 81.4) | 91.6 (57.7 to 106.8) |
| Glyph rounded, no key (290 tiles) | command buffer | 362.7 (348.5 to 378.6) | 378.5 (342.9 to 497.2) | 904.6 (824.2 to 949.8) |
| | composite | 98.3 (91.5 to 101.9) | 100.9 (91.4 to 103.8) | 259.3 (244.5 to 267.2) |

In the s4f run the Glyph two-corner-tiles frame is 2.3 times its p13
and repeat value; in the repeat the Glyph one-tile frame is 1.7 times
its s4f value and the Glyph rounded no-key frame 2.4 times (composite
2.6 times); the Glyph rounded two-corner-tiles frame is above the p13
run in both. In each slow frame every sampled stage is slower (for the
Glyph rounded no-key frame in the repeat: place 239.0 against 72.6 µs,
sort 324.7 against 156.7, segment 39.9 against 26.3, composite 259.3
against 100.9). The other rows (Glyph rounded one tile; the other tile
classes, including Glyph's no-key class; the whole-surface and full-redraw frames) have
command buffer and composite times within 6% across the three runs. On
the worst-case rasterize batch (6 segments) the sort and reduce also
differ between the s4f runs, with ranges that do not overlap (sort
150.9 to 152.2 µs in the first, 161.1 to 179.6 µs in the repeat). No
cause is established. Conclusions below that rest on these rows are
drawn only where all three runs agree.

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

Before (p8 run) and after (s4f run, `stages.tsv`), each stage in its own
command buffer, b2b, µs:

| Batch | emit before → after | count before → after | chain sum before → after |
|---|---|---|---|
| glyph | 187.8 → 74.7 | 23.8 → 24.0 | 643.7 → 532.2 |
| glyph-rounded | 181.5 → 74.0 | 23.6 → 23.2 | 639.9 → 523.6 |
| worst-case batch | 94.7 → 58.2 | 21.3 → 21.2 | 378.6 → 306.0 |

(The worst-case batch's chain sum is 337.7 µs in the repeat; its sort
and reduce differ between the runs, above.) The builder's figures (stage
medians, emit / count, µs, before → after): Glyph batch 188.1 / 23.8 →
74.5 / 23.8; Glyph rounded 181.4 / 23.6 → 74.9 / 23.4; the worst-case
batch 94.8 / 21.4 → 59.2 / 22.0. A 10-step 64-bit loop in place of the
32-bit division measured 83.6 µs on Glyph. The stepping form design/008
names (an incremental remainder along the item, no division per cut)
was not built.

In the timing runs, the full frame's `gpu_render` b2b went from 1.43 to
1.32 ms on Glyph, 1.91 to 1.72 ms on Line and 2.02 to 1.69 ms on
Paragraph between the p11 run and the p13 run (the emit change and the
bounds walk change lie between them); it is 1.28, 1.67 and 1.66 ms on
the s4f run. Emit is 50.7 µs above count on Glyph on the s4f run (count
is the same walk without the cuts and the store).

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

In the timing runs, the full frame's CPU and wall b2b (p11 run → p13
run, the runs on either side of this change; then the s4f run, after
the fix steps), ms:

| Scene | CPU p11 → p13 → s4f | wall p11 → p13 → s4f |
|---|---|---|
| glyph | 0.71 → 0.63 → 0.41 | 2.42 → 2.22 → 1.96 |
| line | 1.36 → 1.01 → 0.91 | 3.56 → 3.01 → 2.85 |
| paragraph | 1.42 → 1.09 → 0.95 | 3.71 → 3.07 → 2.89 |
| glyph-rounded | 0.72 → 0.62 → 0.42 | 2.40 → 2.24 → 2.00 |
| line-rounded | 1.36 → 1.02 → 0.91 | 3.63 → 3.05 → 2.88 |
| paragraph-rounded | 1.42 → 1.06 → 0.95 | 3.77 → 3.10 → 2.91 |

Between the p11 and p13 runs the wall also holds the emit change's GPU
time. The CPU fell by 341 µs on Line and 83 µs on Glyph between those
two runs, against the builder's 237 and 62 µs fall in the queue's wall;
the difference was not explained (different runs, and the builder's
parts repeat the work outside the frame).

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
median (min, max), ms; p8 run and the s4f run's `stages.tsv` (31 paced
frames after 30; the copy loops are isolated, timed apart from the
frame):

| Part, 16.7 ms | p8 run | s4f run |
|---|---|---|
| `render()` with copy back | 3.59 (0.81, 6.98) | 1.03 (0.63, 1.18) |
| `render_in_place` and wait | 1.18 (0.34, 1.63) | 0.59 (0.22, 0.79) |
| the whole target copied in one piece (4 MB) | 0.25 (0.12, 0.47) | 0.42 (0.15, 0.45) |
| the 4 MB copy in 64-byte rows per tile, no GPU work at all | 5.50 (0.61, 7.16) | 5.43 (0.66, 7.21) |

Every part had 0 voluntary context switches in every frame of both
runs, and 0 minor page faults except one frame's in-place wait on the
p8 run (1). The 64-byte loop still has its two modes when isolated.

Fix. `copy_damaged` makes, per pixel row, one copy for each run of
adjacent damaged tiles, and one copy for a run of pixel rows when the
damaged tiles span the surface's width. The same bytes are copied, and
nothing outside the damaged tiles is written.

Before (p8 run) and after (s4f run), retained whole surface: the copy
back's cost as `metal` less `metal_in_place`, and `metal`'s CPU time:

| Scene | 16.7 ms: copy back wall, before → after | 16.7 ms: `metal` CPU median (min, max), before → after | b2b: copy back wall, before → after |
|---|---|---|---|
| glyph | 3.95 → 0.38 ms | 5.35 (halves 4.89/5.81) (0.91, 8.10) → 1.01 (0.74, 1.23) ms | 0.28 → 0.09 ms |
| line | 4.30 → 0.37 ms | 4.54 (halves 3.89/4.68) (0.53, 6.38) → 0.73 (0.26, 0.92) ms | 0.30 → 0.09 ms |
| paragraph | 4.49 → 0.41 ms | 4.69 (0.96, 5.93) → 0.70 (0.25, 0.87) ms | 0.31 → 0.09 ms |
| glyph-rounded | 2.90 → 0.24 ms | 4.33 (halves 4.65/3.74) (0.84, 6.90) → 1.02 (0.28, 1.33) ms | 0.25 → 0.09 ms |
| line-rounded | 4.09 → 0.22 ms | 4.85 (0.55, 7.48) → 0.76 (0.26, 0.97) ms | 0.28 → 0.10 ms |
| paragraph-rounded | 4.10 → 0.16 ms | 4.77 (0.66, 7.53) → 0.69 (0.17, 0.92) ms | 0.29 → 0.09 ms |

The retained whole-surface frame with the copy back is 3.78 ms on Glyph
at 16.7 ms (7.94 ms on the p8 run), and at most 0.52 times the reference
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
before the emit and bounds walk changes and the review's fix steps, so
`queue_fill`'s bounds below are three walks. It was not repeated
afterwards.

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
4.91 ms on Paragraph (run 1 as the sum of the parts' medians). On the
p13 run, after the bounds walk change, the full frame's CPU at 16.7 ms
is 3.45, 3.53 and 4.20 ms; on the s4f run, after the fix steps, 2.45,
2.70 and 2.88 ms. Every part slows, by 1.5 (Line's copy back) to 8.0
times (Glyph's flush). At 16.7 ms `rasterize_all` is the largest part on
Line and Paragraph (75% of each sum), `render()` on Glyph (52%).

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
  the segment copy are the largest parts of the queue in the builder's
  figures (b2b: 441 and 106 µs on Line, after the bounds walk change
  took the bounds from 545 to 150 µs), measured before the segments
  were converted straight onto the queue's list.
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

- **Flattening in the full redraw.** Prepare is 2.39 to 2.53 ms of the
  full-new frame's 3.32 to 3.51 ms of CPU back to back on Line,
  Paragraph and their rounded forms (72%), and 4.17 to 4.45 ms at 16.7
  ms ("Where a full redraw's time goes"). Preparing only the fills whose
  paths changed (a client that keeps its paths retains them: the frame
  full) removes it from frames whose paths did not change; flattening
  itself is the subject of the design after S4 (OQ-31).
- **Paced full redraw CPU.** At 16.7 ms the full-new frame's CPU time is
  2.67 to 6.14 ms, 1.7 to 3.9 times its back-to-back value on the same
  scene; with paths retained (full) it is 2.45 to 2.88 ms, 3.0 to 6.2
  times. The in-place retained frame shows the same pattern (7.6 to 8.9
  times). Explained in "The paced full redraw's CPU time" (p10 run): the
  same work at a low clock, and in a third to three quarters of frames
  on an efficiency core; what would lower it is listed there.
- **Full redraw GPU** (Glyph b2b, 1.31 ms in the full-new frame's render
  command buffer; stage figures from the s4f run's `stages.tsv`): the
  two sorts (flush 259 µs, render 265 µs in the retained frame, 4
  passes each, dependent), composite 419 µs, reduce 153 µs, place 153
  µs, emit 75 µs.
  - The two sorts: fewer passes from narrower keys.
  - Composite: the tiles with no key or one solid key (on Glyph, 100
    and 165 µs of composite when each class is rendered alone), which
    could be written by a cheaper path than a composite thread group per
    tile.
- **The segment copy.** `queue_fill` converts a fill's segments
  straight onto the queue's kept segment list, allocating no vector per
  fill, and `flush_queue()` copies them once, into the staging buffers.
  The figures (up to 106 µs on Line and 20 µs on Glyph per flush, b2b,
  builder's figures) were measured before this, when `segments_of`
  allocated a vector per fill and the segments were copied twice. A
  flush still allocates the plan's lists and its command buffer
  ("design/007 goal 3: structure").
- **The item table** (441 µs on Line, 87 µs on Glyph per flush, b2b,
  builder's figures, including the `open` walk, measured before the
  segments were converted straight onto the queue's list) is the largest
  part of the queue on Line in those figures; it was not restructured.
- **The start state's 64-bit division.** `item_start` still makes one
  emulated 64-bit division per item. On the p8 run's kernel a float
  division in its place took emit from 188 to 184 µs on Glyph (about 4
  µs); it was not timed on the current kernel.

## Per-stage GPU time (s4f run, `stages.tsv`; b2b, warm, Glyph; plain and rounded)

### Rasterize (the flush's chain), each stage in its own command buffer

| Stage | glyph | glyph-rounded | worst-case batch |
|---|---|---|---|
| init | 4.9 µs | 4.5 µs | 3.7 µs |
| count | 24.0 µs | 23.2 µs | 21.2 µs |
| scan | 18.2 µs | 17.0 µs | 17.8 µs |
| emit | 74.7 µs | 74.0 µs | 58.2 µs |
| sort (4 passes) | 259.2 µs | 259.1 µs | 151.6 µs |
| reduce (14 dispatches) | 152.8 µs | 146.1 µs | 53.6 µs |
| sum | 532.2 µs | 523.6 µs | 306.0 µs |
| compaction (after every raster released) | 5.3 µs | | |

Glyph: 385 fills, 11,693 segments, 12,009 items, 41,609 pieces, 26,887
entries. Glyph rounded: 386, 11,733, 12,183, 42,837, 28,083. Worst-case
batch: 3 fills, 6 segments, 840 items, 8002 pieces. The sort is 49% of
the Glyph chain's sum, emit 14%. The worst-case batch's sort and reduce
differ between the two s4f runs ("The measurement of small frames").

### Render, stage-boundary sampled

Timestamp counters at one-thread marker passes before place and after
place, sort, segment and composite (1 tick = 1 ns; ticks over the command
buffer's time 0.996 to 1.000). The markers serialize the stages: the
sampled command buffer is 889 µs against 736 µs without them (retained
Glyph), 1430 against 1280 µs (full redraw).

| Stage | glyph full redraw | glyph retained whole | glyph-rounded full redraw | glyph-rounded retained whole |
|---|---|---|---|---|
| flush and place (full) / place (retained) | 649.9 µs | 152.5 µs | 677.4 µs | 191.0 µs |
| sort (4 passes) | 268.9 µs | 264.8 µs | 271.3 µs | 270.8 µs |
| segment | 40.7 µs | 36.8 µs | 42.2 µs | 39.1 µs |
| composite | 443.2 µs | 419.5 µs | 454.7 µs | 418.9 µs |
| command buffer, sampled | 1429.6 µs | 888.6 µs | 1470.1 µs | 937.9 µs |
| command buffer, no markers | 1280.5 µs | 736.0 µs | 1319.3 µs | 788.3 µs |

The flush's chain runs in the render's command buffer before place, and
marker 0 is not ordered after it, so the full redraw's first interval
holds both: flush about 497 µs (Glyph) and 486 µs (rounded) by
difference. Retained Glyph: 18,278 candidates, 16,971 keys placed, 4786
marked solid, 7491 skipped. Retained Glyph rounded: 22,348 candidates,
21,039 keys placed, 4780 marked solid, 7699 skipped.

## What composite's time is made of (s4f run, `stages.tsv`; retained whole surface)

Tiles classed by their key range after the opaque skip, from the staged
model (`place_solid`, `sort_packed`, `segment_solid`), then composite's
sampled time in a retained render whose damage is that class's tiles
alone (one rectangle per tile; pixels equal `cpu`'s). Rows marked * are
those whose time differs between runs ("The measurement of small
frames"); the figure given is the s4f run's.

| Glyph | tiles | keys | composite |
|---|---|---|---|
| whole surface | 4000 | 9480 | 419.5 µs |
| one tile * | 1 | | 35.9 µs |
| two tiles at opposite corners (box the whole surface) * | 2 | | 105.1 µs |
| no key | 290 | 0 | 100.0 µs |
| one solid key only | 1010 | 1010 | 164.6 µs |
| 1 to 4 keys | 2346 | 6399 | 287.9 µs |
| more than 4 keys | 354 | 2071 | 126.3 µs |

| Glyph rounded | tiles | keys | composite |
|---|---|---|---|
| whole surface | 4000 | 13,340 | 418.9 µs |
| one tile | 1 | | 45.6 µs |
| two corner tiles * | 2 | | 70.9 µs |
| no key * | 290 | 0 | 100.9 µs |
| one solid key only | 0 | 0 | |
| 1 to 4 keys | 2613 | 7017 | 309.1 µs |
| more than 4 keys | 1097 | 6323 | 197.4 µs |

The classes' composite times, each rendered alone, sum to more than the
whole surface's in all three runs: on Glyph 678.8 µs against 419.5 µs
(s4f run; 675.4 against 424.9 on the p13 run, 663.7 against 404.6 in
the repeat), on Glyph rounded 607.4 against 418.9 µs (594.3 against
407.6; 769.0 against 418.1): run together, the classes' tiles overlap
on the GPU. The tiles with one to four keys are the largest share on
both scenes in all three runs. What part of composite is fixed (not
depending on the damaged tiles or their box) is not stated: the one-tile
and two-corner-tiles frames it would rest on differ between runs (one
tile on Glyph: 39.2, 35.9 and 68.2 µs; two corner tiles: 44.2, 105.1
and 44.4 µs), and so do the per-tile costs above the one-tile time.

## Not explained

- The e2 builder's figures (flush 1.71 ms, emit 0.74 ms), from the GPU
  time of the flush's own command buffer in a loop of `rasterize_all`,
  `flush`, `release`, `flush`, were not reproduced; the difference from
  the stage sum (0.64 ms at the time, 0.53 ms on the s4f run) is not
  explained.
- The compute Vello's wall time: it exceeds its CPU and GPU time
  together, and the rest is not explained. Its b2b full frame on Glyph
  is 7.76 ms on the s4f run with halves of 7.51 and 8.92 ms (7.33 ms on
  the p13 run, 8.98 ms on the p8 run).
- The small frames' stage times that differ between the s4f run and its
  repeat by up to 2.6 times, on different rows in each run, and the
  worst-case batch's sort and reduce ("The measurement of small
  frames"): no cause is established.
- The flush's part of the full redraw's command buffer fell by 46 to 53
  µs (by difference) while the chain committed stage by stage did not
  move; which fix step lowered it is not separated.
- The full frame's CPU fell by more between the p11 run and the p13 run
  (341 µs on Line) than the builder's queue figures (237 µs).
- At 16.7 ms the full-new frame in place took longer than with the copy
  back on Line (by 0.55 ms) and Paragraph rounded (by 0.06 ms): the
  paced frames' spread is larger than the copy back there.
- The whole target copied in one piece, paced, isolated: 0.42 ms on the
  s4f run against 0.25 ms on the p8 run, for the same 4 MB.
- Why the scheduler puts `metal`'s paced thread on the efficiency cores
  and not `vello_hybrid`'s, beyond the correlation with CPU work per
  frame.

## Not measured

- design/008 goal 3's second part: what one worst-case segment adds to a
  batch the size of Glyph's.
- The CPU time of queue and flush by part after the fix steps: the
  builders' per-part figures predate the segments' straight conversion
  onto the queue's list and the fix steps, and the timing run gives only
  the frame's CPU (queue, `to_frame` and flush together, by difference
  of medians).
- The effect of each fix step alone: no timing run was made between the
  steps, so `batch_header`'s entry ranges, `place_count`'s early return,
  the shared scan and the CPU changes are seen only together.
- The cause of the small frames' differences between runs: a program
  that repeats those blocks within one run and across runs, and records
  each frame's stage times, would be needed.
- Per-stage GPU times of Line and Paragraph; per-stage times at 16.7 ms.
- The split of `gpu_render` between the rasterize chain and the render
  on Line and Paragraph; the emit change's effect on their chains
  (their `gpu_render` fell by 0.19 and 0.33 ms between the p11 run and
  the p13 run, against 0.11 ms on Glyph).
- GPU time of the in-place path (`metal_in_place`): its probe records
  no pass times in the timing program, so its rows have wall and CPU
  only.
- The flush's GPU time in its own command buffer in the normal path
  (only by difference inside the full redraw's render command buffer).
- design/007 goal 3 by timing or counters in a timed run; it is checked
  by tests.
- The start state's 64-bit division on the current kernel.
- The paced CPU diagnosis (p10 run) after the bounds walk change and the
  fix steps.
- The in-place retained frame's paced CPU time (7.6 to 8.9 times b2b):
  not measured by part; the full redraw's cause (low clock, efficiency
  cores) is expected to apply but was not checked for it.
- At 16.7 ms, the 0.64 to 1.30 ms (p10 run) between `render()`'s time
  off the CPU and its command buffer's GPU time: the command buffer's
  start after commit and the thread's wake-up were not separated.
