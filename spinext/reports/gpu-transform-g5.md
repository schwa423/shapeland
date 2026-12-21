# design/017 step g5: `metal` frames through `FlatRenderer`, judged

Side branch `spinext-017` (design/017 is a Draft; nothing here is on
`spinext`). Tables: `spinext/reports/data/g5-flat-gpu/`; ratios by
`pair_ratio.py` there (`python3 -I pair_ratio.py RUN_DIR`, which needs
the run's samples files, not committed). Binary `5750002` as both sides
of `compare --name g5-flat-gpu --runs 8 --blocks flat-frame-gpu`: 16
runs, 2026-12-20 02:34:50 to 03:08:51 PST, one 90 s pause at the start,
nothing else of ours running. At 8 runs a side the harness gives no A/A
verdict; it flags the slow share of two rows as differing between the
sides (`frame-flat-metal` and `frame-prepare-metal` on Paris 1280 × 800,
p 0.013 each), which the per-run pairing below does not depend on.

Three kinds of frame on `metal` in place at T16, the same fills and the
same alternating views or scales: `prepare` (the first preparation each
frame), flat (`place` and `transform_flat` on the CPU, design/016), and
gpuflat (`place_figures`, `validate_placed`, `rasterize_placed_all`:
paths uploaded once, transformed on the GPU, design/017). gpuflat's
pixels equal `simd`'s byte for byte from the same flattened paths at
both views or scales (checked before timing). `bound_overflows` is 0 in
all 112 blocks; no fill fell back to the CPU.

`frame_wall`, µs, medians of 16 per-run medians; ratios are medians of
16 per-run ratios with a 95% bootstrap interval [M]:

| scene | prepare | flat | gpuflat | gpuflat over prepare | gpuflat over flat |
|---|---|---|---|---|---|
| Glyph | 1,862 | 1,770 | 1,652 | 0.886 [0.880, 0.892] | 0.933 [0.922, 0.937] |
| Line | 3,476 | 3,385 | 2,153 | 0.621 [0.617, 0.629] | 0.636 [0.630, 0.647] |
| Paragraph | 3,625 | 3,506 | 2,216 | 0.611 [0.606, 0.615] | 0.633 [0.626, 0.636] |
| Tiger 1280 × 800 | 2,583 | 2,708 | 1,892 | 0.735 [0.727, 0.736] | 0.699 [0.694, 0.704] |
| Tiger 2048² | 5,570 | 5,465 | 4,266 | 0.765 [0.753, 0.773] | 0.773 [0.767, 0.782] |
| Paris 1280 × 800 | 45,262 | 38,376 | 31,709 | 0.699 [0.698, 0.703] | 0.827 [0.824, 0.829] |
| Paris 2048² | 59,306 | 53,437 | 44,156 | 0.745 [0.744, 0.745] | 0.826 [0.824, 0.828] |

Where it comes from, gpuflat against `prepare`, µs:

| scene | `prepare_wall` | `rasterize_wall` | `frame_cpu` | `gpu_cb_plain` | GPU ratio |
|---|---|---|---|---|---|
| Glyph | 183 to 21 | 135 to 41 | 465 to 212 | 1,134 to 1,173 | 1.034 |
| Line | 689 to 7 | 734 to 9 | 1,567 to 93 | 1,622 to 1,795 | 1.110 |
| Paragraph | 713 to 6 | 776 to 8 | 1,634 to 90 | 1,691 to 1,855 | 1.095 |
| Tiger 1280 × 800 | 361 to 10 | 462 to 15 | 939 to 108 | 1,355 to 1,526 | 1.117 |
| Tiger 2048² | 521 to 10 | 743 to 20 | 1,483 to 181 | 3,805 to 3,805 | 0.996 |
| Paris 1280 × 800 | 13,602 to 2,690 | 13,072 to 7,245 | 32,963 to 19,076 | 11,489 to 11,692 | 1.018 |
| Paris 2048² | 14,087 to 2,693 | 15,486 to 7,269 | 36,088 to 19,234 | 22,387 to 24,253 | 1.083 |

- **Every scene is faster through the GPU path than through either CPU
  preparation**: 23 to 39% against `prepare` except Glyph (11%), and
  Tiger, which the CPU-side second preparation slowed by 5% at 1280 ×
  800 (1.046 [1.043, 1.054] here), gains 27%.
- **The CPU's work for the scenes with few fills nearly vanishes**:
  Tiger's frame takes 0.11 ms of CPU against 0.94 ms; Line 0.09 against
  1.57.
- **The GPU pays 0 to 12% more**: the stage and the finer segments.
  Tiger 1280 × 800 +0.17 ms, Paris 2048² +1.87 ms, Tiger 2048² nothing.
- **Paris keeps 19 ms of CPU a frame.** Placing 50,620 fills costs 2.7
  ms (53 ns a fill) and queueing them 7.2 ms (143 ns a fill); the
  render takes 7.7 ms, 2.8 ms more than with `prepare`'s fills (4.9 ms;
  1.569 [1.566, 1.573]: the flush now writes the flat tables), and the
  release 1.4 ms, unchanged. The queueing and the flush's table writing
  are the next things to look at: neither walks segments any more, so
  their cost is per fill.
- Flush log, one frame a view: Glyph, Line, Paragraph and Tiger 1 flat
  chain and 25 dispatches; Paris 3 chains and 73 dispatches at 1280 ×
  800, 5 and 121 at 2048² (the loose bound P, D-85 item 4).
- These frames are the harness's, not the demo's: no culling pass and
  no retention layer. The demo's frames are measured at g7.
- Process names: 83 names in the run's local files (5 entries that are
  the harness's own commit hash set aside), 6 exported files, 0
  occurrences; no samples file exported.
