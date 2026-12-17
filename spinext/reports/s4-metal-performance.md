# S4: `metal`'s performance against design/007's and design/008's goals (step p8, e3)

Data: `spinext/reports/data/p8-reference/`: `reference-timing.tsv` and
`samples.tsv` (the full run), `stages.tsv` (per-stage GPU time, the
composite decomposition, the paced parts of `render()`), `qos-interactive/`
and `qos-default/` (the two short runs of the QoS check). All on an Apple
M1 Max (64 GiB, macOS 26.6.2), commit `385c334` with this step's
uncommitted changes (timing program and test hooks only), release build,
Metal validation off, 1280 × 800, tile size T16. The full run took 314 s
after a 90 s pause; load average 1.62 at its start, 1.36 at its end; no
other program of ours ran. Every `metal` figure is of a frame whose pixels
equal `cpu`'s (checked before timing); every reference figure is of a frame
within the reference checks' bounds.

Programs: `examples/reference_timing.rs` (changed: `--qos
interactive|default`, default `interactive`, recorded in the header;
`--samples` writes every timed run), `examples/stage_timing.rs` (new,
diagnostic), and additions to `src/batch_hooks.rs`: `batch_stages`,
`time_batch_stages`, `batch_stages_output`, `BatchStages::keep_pieces`,
`time_compaction` (types `BatchStages`, `BatchStageTimes`). No kernel,
model or renderer path changed. QoS is set with
`pthread_set_qos_class_self_np` declared in the example; no crate was
added.

Conventions: medians of 62 runs (two halves of 31 in opposite block
orders) for `reference-timing.tsv`, of 31 for `stages.tsv`. "b2b": back to
back after a warm-up; "16.7ms": one frame per 16.7 ms. A figure marked
"halves a/b" had half medians more than 15% apart. QoS of the measuring
thread: `QOS_CLASS_USER_INTERACTIVE` throughout. `metal` is `render()`
with the copy of the target back to a `Target`; `metal_in_place` is
`render_in_place` and its wait, no copy. The references have no read-back.
`metal`'s full redraw is `rasterize_all` plus `render()`; its wall
therefore includes the copy back, which the references' do not.

## Goals

The reference at a cadence is the faster of `vello_hybrid` and the compute
Vello at that cadence for the same frame.

### design/007 goal 1: full redraw at most the reference's time

| Scene | b2b: `metal` / reference | met | 16.7 ms: `metal` / reference | met |
|---|---|---|---|---|
| glyph | 2.87 / 4.60 ms | yes; also the 3 ms target | 8.26 (halves 7.03/8.77) / 7.21 ms | no, 1.15× |
| line | 5.18 / 4.58 ms | no, 1.13× | 10.53 / 7.25 ms | no, 1.45× |
| paragraph | 5.36 / 4.59 ms | no, 1.17× | 10.22 / 6.35 (halves 7.18/6.18) ms | no, 1.61× |
| glyph-rounded | 2.89 / 6.49 ms | yes | 8.11 (halves 7.72/8.92) / 8.51 ms | yes |
| line-rounded | 5.23 / 5.60 ms | yes | 10.87 / 6.28 ms | no, 1.73× |
| paragraph-rounded | 5.41 / 5.64 (halves 5.66/4.24) ms | yes | 10.93 / 7.50 ms | no, 1.46× |

Every scene is within the 2 to 3 times accepted for a first version (the
largest ratio is 1.73).

### design/007 goal 2: retained frames faster than the reference's frame

Whole-surface damage, against the reference's full frame:

| Scene | b2b: in place / with copy back / reference | 16.7 ms: in place / with copy back / reference |
|---|---|---|
| glyph | 1.21 / 1.49 / 4.60 ms | 4.00 / 7.94 / 7.21 ms |
| line | 1.00 / 1.29 / 4.58 ms | 3.22 / 7.52 / 7.25 ms |
| paragraph | 0.98 / 1.29 / 4.59 ms | 2.99 / 7.49 / 6.35 ms |
| glyph-rounded | 1.25 / 1.50 / 6.49 ms | 3.92 / 6.81 / 8.51 ms |
| line-rounded | 1.06 / 1.34 / 5.60 ms | 3.31 / 7.41 / 6.28 ms |
| paragraph-rounded | 1.04 / 1.33 / 5.64 ms | 3.29 / 7.39 / 7.50 ms |

Met in place at both cadences for every scene. With the copy back, met
back to back; at 16.7 ms not met on glyph, line, paragraph and
line-rounded (the copy back's CPU time, below).

640 × 400 damage, target 1 ms back to back; the reference is
`vello_hybrid` with its caller culling to the region:

| Scene | b2b: in place / with copy back / reference | 16.7 ms: in place / with copy back / reference |
|---|---|---|
| glyph | 0.85 / 0.93 / 3.43 ms | 3.16 / 4.80 / 6.03 ms |
| line | 0.70 / 0.81 / 3.70 ms | 2.44 / 4.09 / 6.36 (halves 7.97/6.10) ms |
| paragraph | 0.71 / 0.81 / 3.66 ms | 2.42 / 3.58 (halves 3.80/3.23) / 6.37 ms |
| glyph-rounded | 0.88 / 0.95 / 3.37 ms | 3.19 / 4.66 / 7.47 ms |
| line-rounded | 0.76 / 0.85 / 3.90 ms | 2.39 / 4.08 / 8.27 ms |
| paragraph-rounded | 0.74 / 0.84 / 3.97 (halves 3.83/5.28) ms | 2.46 / 3.98 / 8.00 ms |

The 1 ms target is met back to back on every scene, in place and with the
copy back. Faster than the reference at both cadences on every scene. At
16.7 ms every retained frame is above 1 ms (2.4 to 3.2 ms in place).

### design/007 goal 3: structure

Not measured by timing. The frame and flush logs' checks
(`dispatches_do_not_follow_the_fill_count`,
`second_flush_creates_no_buffer`, `glyph_scene_flushes_as_one_chain` and
the frame-log checks of earlier steps) are unchanged at this commit;
`cargo test -p spinext-metal --release` passes without Metal (272 passed);
the GPU cases were not run in this step.

### design/007 goal 4 and design/008 goals 1 and 2

Not re-checked here beyond the timing programs' own checks: `metal`'s
pixels equal `cpu`'s for every timed frame; the stage-timed chain's
emitted pieces, sorted pieces and pool equal `run_batch`'s before and
after timing for the three batches below.

### design/008 goal 3: the Glyph batch's rasterize about 0.5 ms of GPU

Not met: 0.64 ms (sum of the stages committed and waited separately, b2b
warm), of which emit 0.188 ms against design/008's estimate of about
0.065 ms. In the full redraw's render command buffer the flush is about
0.65 ms (the place interval, 806 µs, less the retained frame's place,
155 µs). The batch of three worst-case segments (a full-height vertical
edge, a full-surface diagonal, a full-width near-horizontal line, each
closed by its reverse: 6 segments, 840 items, 8002 pieces): emit 95 µs,
the chain 379 µs. What one such segment adds to a batch the size of
Glyph's was not measured.

The e2 builder's figures (flush 1.71 ms, emit 0.74 ms) came from the
GPU time of the flush's own command buffer in a loop of `rasterize_all`,
`flush`, `release`, `flush`; this step did not reproduce that method, and
the difference from 0.64 ms is not explained.

## The design/007 table with this run's numbers

Glyph, wall, b2b / 16.7 ms; `vello_hybrid` throughput GPU in brackets.

| Frame | `vello_hybrid` | compute Vello | `metal` at p8 | Target, b2b |
|---|---|---|---|---|
| full redraw | 4.60 / 7.21 ms | 8.98 / 8.63 ms | 2.87 / 8.26 ms | 3 ms |
| retained, whole surface | 4.60 / 7.21 ms: it retains nothing | 8.98 / 8.63 ms | 1.21 / 4.00 ms in place; 1.49 / 7.94 ms with the copy back | below 3 ms |
| retained, 640 × 400 damage | 3.43 / 6.03 ms culled; 4.60 / 7.32 ms not | not measured | 0.85 / 3.16 ms in place; 0.93 / 4.80 ms with the copy back | 1 ms |

All six scenes (ms; `metal` full is with the copy back; "ip" in place):

| Scene, cadence | vh full | vh window culled | Vello full | metal full (cpu, gpu_render) | retained whole ip / copy back | window ip / copy back |
|---|---|---|---|---|---|---|
| glyph b2b | 4.60 | 3.43 | 8.98 | 2.87 (1.14, 1.45) | 1.21 / 1.49 | 0.85 / 0.93 |
| line b2b | 4.58 | 3.70 | 5.66 | 5.18 (2.61, 1.94) | 1.00 / 1.29 | 0.70 / 0.81 |
| paragraph b2b | 4.59 | 3.66 | 6.03 | 5.36 (2.72, 2.03) | 0.98 / 1.29 | 0.71 / 0.81 |
| glyph-rounded b2b | 6.49 | 3.37 | 8.79 (halves 8.83/7.50) | 2.89 (1.14, 1.48) | 1.25 / 1.50 | 0.88 / 0.95 |
| line-rounded b2b | 6.45 | 3.90 | 5.60 | 5.23 (2.60, 2.01) | 1.06 / 1.34 | 0.76 / 0.85 |
| paragraph-rounded b2b | 6.49 | 3.97 (halves 3.83/5.28) | 5.64 (halves 5.66/4.24) | 5.41 (2.73, 2.06) | 1.04 / 1.33 | 0.74 / 0.84 |
| glyph 16.7 ms | 7.21 | 6.03 | 8.63 | 8.26 (4.50, 2.83) | 4.00 / 7.94 | 3.16 / 4.80 |
| line 16.7 ms | 7.25 | 6.36 (halves 7.97/6.10) | 7.43 | 10.53 (5.66, 4.36) | 3.22 / 7.52 | 2.44 / 4.09 |
| paragraph 16.7 ms | 7.24 | 6.37 | 6.35 (halves 7.18/6.18) | 10.22 (5.71, 3.88) | 2.99 / 7.49 | 2.42 / 3.58 |
| glyph-rounded 16.7 ms | 8.63 | 7.47 | 8.51 | 8.11 (4.56, 3.12) | 3.92 / 6.81 | 3.19 / 4.66 |
| line-rounded 16.7 ms | 8.54 | 8.27 | 6.28 | 10.87 (5.99, 3.83) | 3.31 / 7.41 | 2.39 / 4.08 |
| paragraph-rounded 16.7 ms | 8.73 | 8.00 | 7.50 | 10.93 (5.75, 4.23) | 3.29 / 7.39 | 2.46 / 3.98 |

GPU by throughput (b2b): `vello_hybrid` 0.32 ms (rounded 0.77 to
0.87), compute Vello 1.14 to 2.01 ms; `metal` retained whole-surface
render command buffer 0.71 to 0.79 ms. Half medians of the 16.7 ms full
redraw on Glyph: cpu 3.52 / 5.32 ms, gpu_render in the TSV.

## The measuring thread and the two modes of paced CPU time

Both short runs (`--only glyph/metal --pause 30 --samples`, load average
3.80 and 2.63 at their starts) report `QOS_CLASS_USER_INTERACTIVE` from
`qos_class_self` in the child: with `--qos default` the child already
starts at that class, so the two settings ran the measuring thread at the
same class. The paced CPU time of `render()` with the copy back on the
retained whole-surface frame keeps its spread in both: about 0.9 to 1.5
ms in some runs and 3 to 8 ms in others (every run in `samples.tsv`); the
full run shows the same (0.9 to 8.1 ms). `render_in_place` and its wait
stay at 0.3 to 1.6 ms CPU.

The parts of `render()` on the paced path (`stages.tsv`, `paced` rows;
61 paced frames after 30):

| Part, 16.7 ms | CPU median (min, max) |
|---|---|
| `render()` with copy back | 3.59 ms (0.81, 6.98) |
| `render_in_place` and wait | 1.18 ms (0.34, 1.63) |
| the whole target copied in one piece (`InPlace::pixels`, 4 MB) | 0.25 ms (0.12, 0.47) |
| a 4 MB copy in 64-byte rows per tile, as `copy_damaged` does, no GPU work at all | 5.50 ms (0.61, 7.16) |

No page fault occurred in any part (`getrusage` minor faults 0); voluntary
context switches 0. The 6 ms mode is the copy of the damaged tiles into
the caller's `Target`, 64 000 copies of 64 bytes, on the paced path: the
same loop with no GPU work has the same two modes, and the same bytes
copied contiguously take 0.12 to 0.47 ms. The fix is in the renderer
(`copy_damaged`), not in the timing program, so nothing was changed.
Which core or clock state the slow mode runs in was not measured.

## Per-stage GPU time (b2b, warm, Glyph; plain and rounded)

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

Glyph: 385 fills, 11 693 segments, 12 009 items, 41 609 pieces, 26 887
entries. Glyph rounded: 386, 11 733, 12 183, 42 837, 28 083.

What emit's time is made of (throwaway kernel variants in a detached
checkout of `385c334` with this step's hooks and example, under
`/private/tmp/.../scratchpad/p8-diag`, removed after; the tree's kernels
are unchanged). Emit's GPU time, b2b, 31 runs:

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

### Render, stage-boundary sampled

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
difference. Retained Glyph: 18 278 candidates, 16 971 keys placed, 4786
marked solid, 7491 skipped.

## What composite's time is made of (retained whole surface)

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
| whole surface | 4000 | 13 340 | 408.8 µs |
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
are the largest share on both scenes. No kernel was changed.

## What remains largest, and what would lower it (not built)

- Paced frames with the copy back: the CPU copy of the damaged tiles in
  64-byte rows (up to about 7 ms at 16.7 ms). Copying whole rows of the
  damage box when its tiles span the row, or one copy per damage
  rectangle row, or leaving the pixels in the renderer's buffer
  (`render_in_place`) would lower it.
- Full redraw GPU, Glyph b2b (1.45 ms in the render command buffer): the
  two sorts (flush 256 µs, render 266 µs, 4 passes each at about 32 µs
  fixed per pass and dependent), composite 400 µs, emit 188 µs, reduce
  157 µs, place 155 µs. Emit: computing each piece's end point without a
  64-bit division (the cut's coordinate by an incremental remainder
  along the item, which keeps the integers exact) would remove most of
  about 105 µs. Sort: fewer passes from narrower keys.
- Retained whole-surface GPU (0.76 ms Glyph): composite 400 µs, sort 266
  µs, place 155 µs. Composite: its fixed 40 µs and the per-tile cost of
  tiles with no key or one solid key (about 175 µs of separate time
  together on Glyph), which could be written by a cheaper path than a
  composite thread group per tile.
- Line and Paragraph full redraws (5.2 to 5.4 ms b2b, CPU 2.6 to 2.7
  ms, render GPU 1.9 to 2.1 ms) were not decomposed per stage in this
  step.

## Not measured

- Per-stage times at 16.7 ms; per-stage times of Line and Paragraph.
- The flush's GPU time in its own command buffer in the normal path (only
  by difference inside the full redraw's render command buffer).
- What one worst-case segment adds to a batch the size of Glyph's.
- design/007 goal 3 by counters in this run, and the GPU stage checks
  (Metal tests not run in this step).
- Which core or clock state produces the slow mode of the paced copy.
- The cause of the difference between the e2 builder's flush figures and
  this step's.
