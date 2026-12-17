# S4: `metal`'s performance against design/007's and design/008's goals

## Data and conditions

Main data: `spinext/reports/data/p9-reference/reference-timing.tsv`, the
full timing run at commit `fc1809a` (step p9's changes included). Apple
M1 Max, 64 GiB, macOS 26.6.2; release build; Metal validation off;
1280 × 800; `metal` at tile size T16. The run took 315 s after a 90 s
pause; load average 4.08 at its start and 1.52 at its end; no other
program of ours ran. The measuring thread ran at
`QOS_CLASS_USER_INTERACTIVE` (checked in every child process). Every
`metal` figure is of a frame whose pixels equal `cpu`'s (checked before
timing); every reference figure is of a frame within the reference
checks' bounds (mean difference per channel at most 1, at most 2% of
pixels with a channel more than 16 apart).

Earlier data: `spinext/reports/data/p8-reference/`, the full run at
commit `385c334` (before step p9), same machine and settings, load
average 1.62 at its start and 1.36 at its end, with `stages.tsv` (per-stage
GPU time, the composite decomposition, the paced parts of `render()`)
and two short runs of the QoS check. Figures taken from it are marked
"p8 run" where they appear; they were not remeasured at `fc1809a`.
Step p9 changed only CPU code (`queue_fill`, `copy_damaged`); no kernel
and no GPU command changed.

Terms:

- **Full redraw**: every fill rasterized (`rasterize_all`, then the flush
  that runs the rasterize chain on the GPU), then a whole-surface render.
- **Retained frame**: a render only, reusing the rasters already on the
  GPU; damage is either the whole surface or a 640 × 400 rectangle
  ("window").
- **`metal`**: `render()`, which renders and then copies the damaged
  tiles of the GPU target back into the caller's `Target` ("with the copy
  back"). **`metal_in_place`**: `render_in_place` and its wait, which
  leaves the pixels in the renderer's GPU buffer ("in place"). `metal`'s
  full redraw includes the copy back; the references have no read-back.
- **References**: `vello_hybrid` (CPU strip generation, GPU fine
  rasterization) and the compute Vello, same scene, same revision. The
  reference at a cadence is the faster of the two at that cadence. For
  the window, the reference is `vello_hybrid` rendering the region with
  the scene culled to it by the caller ("culled").
- **Cadences**: "b2b", back to back after a warm-up; "16.7 ms" or
  "paced", one frame every 16.7 ms after 30 paced frames.
- **Measures**: wall, call start to GPU completion; CPU, the calling
  thread's CPU time; GPU, the command buffers' GPU start to end;
  `gpu_render`, the full redraw's render command buffer alone.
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

| Scene | b2b: `metal` / reference | met | 16.7 ms: `metal` / reference | met |
|---|---|---|---|---|
| glyph | 2.40 / 4.60 ms (`vello_hybrid`) | yes; also the 3 ms target | 7.30 / 7.51 ms (`vello_hybrid`) | yes |
| line | 3.56 / 4.55 ms (`vello_hybrid`) | yes | 8.76 / 7.39 ms (`vello_hybrid`) | no, 1.19× |
| paragraph | 3.67 / 4.71 ms (`vello_hybrid`) | yes | 10.42 / 7.34 ms (`vello_hybrid`) | no, 1.42× |
| glyph-rounded | 2.40 / 6.51 ms (`vello_hybrid`) | yes | 7.06 / 8.61 ms (`vello_hybrid`) | yes |
| line-rounded | 3.60 / 5.59 ms (Vello) | yes | 9.34 / 8.25 ms (Vello) | no, 1.13× |
| paragraph-rounded | 3.74 / 5.68 ms (Vello) | yes | 9.21 (halves 8.66/10.06) / 6.40 ms (Vello) | no, 1.44× |

Met back to back on all six scenes. At 16.7 ms met on Glyph and Glyph
rounded, not met on the other four; the largest ratio is 1.44, within
the 2 to 3 times accepted for a first version.

### design/007 goal 2: retained frames faster than the reference's frame

Whole-surface damage, against the reference's full frame (a reference
retains nothing, so its full frame is its retained frame):

| Scene | b2b: in place / with copy back / reference | 16.7 ms: in place / with copy back / reference |
|---|---|---|
| glyph | 1.25 / 1.34 / 4.60 ms | 3.86 / 4.60 / 7.51 ms |
| line | 1.01 / 1.12 / 4.55 ms | 3.10 / 3.84 / 7.39 ms |
| paragraph | 0.98 / 1.12 / 4.71 ms | 3.07 / 3.77 / 7.34 ms |
| glyph-rounded | 1.25 / 1.37 / 6.51 ms | 4.00 / 4.58 / 8.61 ms |
| line-rounded | 1.06 / 1.17 / 5.59 ms | 3.25 / 3.73 (halves 3.40/3.98) / 8.25 ms |
| paragraph-rounded | 1.05 / 1.16 / 5.68 ms | 3.32 / 3.73 / 6.40 ms |

Met on every scene at both cadences, in place and with the copy back.
The largest ratio is 0.61 (Glyph, with the copy back, 16.7 ms).

640 × 400 damage, against `vello_hybrid` culled to the region; target 1
ms back to back:

| Scene | b2b: in place / with copy back / reference | 16.7 ms: in place / with copy back / reference |
|---|---|---|
| glyph | 0.85 / 0.95 / 3.42 ms | 3.18 (halves 2.87/3.31) / 3.82 / 5.95 ms |
| line | 0.73 / 0.83 / 3.72 ms | 2.41 / 3.13 / 6.42 ms |
| paragraph | 0.70 / 0.80 / 3.65 ms | 2.59 / 3.09 / 6.33 ms |
| glyph-rounded | 0.88 / 0.96 / 5.02 (halves 3.39/5.29) ms | 3.24 / 3.75 / 7.37 ms |
| line-rounded | 0.76 / 0.86 / 3.84 ms | 2.46 / 3.19 / 7.66 ms |
| paragraph-rounded | 0.75 / 0.85 / 3.92 ms | 2.42 / 3.05 / 8.32 ms |

Faster than the reference at both cadences on every scene; the largest
ratio is 0.64 (Glyph, with the copy back, 16.7 ms). The 1 ms target is
met back to back on every scene, in place and with the copy back (0.96
ms the largest median). At 16.7 ms every window frame is above 1 ms
(2.41 to 3.24 ms in place).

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

## design/007's Goals table, at `fc1809a`

Glyph, wall, b2b / 16.7 ms:

| Frame | `vello_hybrid` | compute Vello | `metal` | Target, b2b |
|---|---|---|---|---|
| full redraw | 4.60 / 7.51 ms | 7.32 / 8.91 ms | 2.40 / 7.30 ms | 3 ms |
| retained, whole surface | 4.60 / 7.51 ms: it retains nothing | 7.32 / 8.91 ms | 1.25 / 3.86 ms in place; 1.34 / 4.60 ms with the copy back | below 3 ms |
| retained, 640 × 400 damage | 3.42 / 5.95 ms culled; 4.59 / 7.50 ms not | not measured | 0.85 / 3.18 ms in place; 0.95 / 3.82 ms with the copy back | 1 ms |

All six scenes (ms; `metal` full is with the copy back, its CPU and
`gpu_render` in brackets; "ip" in place):

| Scene, cadence | vh full | vh window culled | Vello full | metal full (cpu, gpu_render) | retained whole ip / copy back | window ip / copy back |
|---|---|---|---|---|---|---|
| glyph b2b | 4.60 | 3.42 | 7.32 | 2.40 (0.71, 1.43) | 1.25 / 1.34 | 0.85 / 0.95 |
| line b2b | 4.55 | 3.72 | 5.71 | 3.56 (1.33, 1.95) | 1.01 / 1.12 | 0.73 / 0.83 |
| paragraph b2b | 4.71 | 3.65 | 5.74 | 3.67 (1.44, 1.95) | 0.98 / 1.12 | 0.70 / 0.80 |
| glyph-rounded b2b | 6.51 | 5.02 (halves 3.39/5.29) | 8.72 | 2.40 (0.71, 1.43) | 1.25 / 1.37 | 0.88 / 0.96 |
| line-rounded b2b | 6.52 | 3.84 | 5.59 | 3.60 (1.33, 2.00) | 1.06 / 1.17 | 0.76 / 0.86 |
| paragraph-rounded b2b | 6.47 | 3.92 | 5.68 | 3.74 (1.40, 2.07) | 1.05 / 1.16 | 0.75 / 0.85 |
| glyph 16.7 ms | 7.51 | 5.95 | 8.91 | 7.30 (3.38, 3.39) | 3.86 / 4.60 | 3.18 (halves 2.87/3.31) / 3.82 |
| line 16.7 ms | 7.39 | 6.42 | 8.35 | 8.76 (3.74, 3.92) | 3.10 / 3.84 | 2.41 / 3.13 |
| paragraph 16.7 ms | 7.34 | 6.33 | 8.11 | 10.42 (5.14, 4.13) | 3.07 / 3.77 | 2.59 / 3.09 |
| glyph-rounded 16.7 ms | 8.61 | 7.37 | 9.16 | 7.06 (3.58 (halves 3.72/2.57), 3.00) | 4.00 / 4.58 | 3.24 / 3.75 |
| line-rounded 16.7 ms | 8.65 | 7.66 | 8.25 | 9.34 (4.69, 3.94) | 3.25 / 3.73 (halves 3.40/3.98) | 2.46 / 3.19 |
| paragraph-rounded 16.7 ms | 8.63 | 8.32 | 6.40 | 9.21 (halves 8.66/10.06) (4.12 (halves 3.40/4.69), 4.28 (halves 3.74/4.51)) | 3.32 / 3.73 | 2.42 / 3.05 |

GPU per frame by throughput (b2b, batched): `vello_hybrid` 0.32 ms
(rounded scenes 0.77 to 0.87 ms), compute Vello 1.22 to 1.95 ms;
`metal`'s retained whole-surface render command buffer 0.68 to 0.78 ms.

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
| glyph | 3.95 → 0.75 ms | 5.35 (halves 4.89/5.81) (0.91, 8.10) → 1.94 (0.62, 2.10) ms | 0.28 → 0.09 ms |
| line | 4.30 → 0.74 ms | 4.54 (halves 3.89/4.68) (0.53, 6.38) → 1.12 (0.40, 1.30) ms | 0.30 → 0.11 ms |
| paragraph | 4.49 → 0.70 ms | 4.69 (0.96, 5.93) → 1.17 (0.33, 1.28) ms | 0.31 → 0.14 ms |
| glyph-rounded | 2.90 → 0.57 ms | 4.33 (halves 4.65/3.74) (0.84, 6.90) → 1.87 (0.65, 2.14) ms | 0.25 → 0.12 ms |
| line-rounded | 4.09 → 0.48 ms | 4.85 (0.55, 7.48) → 1.10 (0.37, 1.34) ms | 0.28 → 0.11 ms |
| paragraph-rounded | 4.10 → 0.41 ms | 4.77 (0.66, 7.53) → 1.12 (0.35, 1.40) ms | 0.29 → 0.11 ms |

The retained whole-surface frame with the copy back went from 7.94 to
4.60 ms on Glyph at 16.7 ms, and from 1.18 times the reference (Paragraph
and Line rounded, the largest) to at most 0.61 times on every scene.

## The CPU piece walk at queue time: cause and fix

Cause (found after the p8 run). To fill the test log's `largest_walk`,
`queue_fill` called `count_item_pieces` for every item of every queued
fill: the per-piece walk that design/008 moved to the GPU, done again on
the CPU in the production path. Design/008 gives the CPU only the item
table (8 bytes per item, no walk).

Fix (step p9). A flush keeps its segment and item lists (swapped, so the
steady state allocates nothing), and `largest_walk` is computed from
them only when a test hook asks, over every chain of the last flush.

Before (p8 run) and after (this run), full redraw, b2b, ms:

| Scene | CPU before → after | wall before → after |
|---|---|---|
| glyph | 1.14 → 0.71 | 2.87 → 2.40 |
| line | 2.61 → 1.33 | 5.18 → 3.56 |
| paragraph | 2.72 → 1.44 | 5.36 → 3.67 |
| glyph-rounded | 1.14 → 0.71 | 2.89 → 2.40 |
| line-rounded | 2.60 → 1.33 | 5.23 → 3.60 |
| paragraph-rounded | 2.73 → 1.40 | 5.41 → 3.74 |

At 16.7 ms the full redraw's wall went from 8.26 to 7.30 ms on Glyph and
from 10.53 to 8.76 ms on Line; Paragraph's went from 10.22 to 10.42 ms.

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
of Line's. Against this run's full redraw CPU time back to back (0.71
and 1.33 ms) the parts sum to 0.25 and 1.04 ms (different runs).

## What remains largest, and what would lower it (not built)

- **Paced full redraw CPU.** At 16.7 ms the full redraw's CPU time is
  3.38 to 5.14 ms, 2.8 to 5.0 times its back-to-back value on the same
  scene (Glyph 3.38 against 0.71 ms; Paragraph 5.14 against 1.44 ms).
  The in-place retained frame shows the same pattern (6.3 to 9.1 times).
  On the four scenes that miss goal 1 at 16.7 ms it is 3.74 to 5.14 ms
  of 8.76 to 10.42 ms wall.
  Not explained: which core or clock state the paced frames run in was
  not measured.
- **Full redraw GPU** (Glyph b2b, 1.43 ms in the render command buffer;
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
  was 8.98 ms on the p8 run and 7.32 ms on this one.
- Per-stage GPU times of Line and Paragraph; per-stage times at 16.7 ms.
- The flush's GPU time in its own command buffer in the normal path
  (only by difference inside the full redraw's render command buffer).
- What one worst-case segment adds to a batch the size of Glyph's.
- design/007 goal 3 by timing or counters in a timed run; it is checked
  by tests.
- Why paced frames take several times their back-to-back CPU time
  (full redraw and in-place retained frame), and which core or clock
  state they run in.
- The CPU parts per flush were timed only on Glyph and Line, and in a
  different run from this one.
