# The demo on the retention layer (rl4): A/B against the commit before

Design: [design/015](../../design/015-spinext-retention-layer.md)
(approved, D-64; D-69), "What to measure"; method as
[design/009](../../design/009-spinext-timing-harness.md),
"Measurement method". Figures are **[M]** (measured here) or **[I]**
(inferred). Nothing was tuned after the runs.

## What was compared

- **A** `ad3043c` (the commit before rl3: the demo's own map, index
  and stale filter, fills prepared by the one-shot `prepare`), **B**
  `be753d1` (rl3: `spinext_retain::Layer`, misses prepared through
  the layer's reused `Preparer`). Both are after design/011's rs1.
- `compare --runs 16 --blocks bench`: the twenty bench blocks (Tiger
  and Paris at 1280×800 and 2048×2048; move, zoom, rotate, fracpan,
  and for Paris deep-move and deep-zoom), each without markers and
  sampled; 2026-12-18 15:13 to 16:04 PST, one 90 s pause at the start
  (load 4.13). Tables: [data/rl4](data/rl4/).
- A second run of `bench:paris-2048x2048` alone (16:04 to 16:28 PST,
  no pause), for the rows the first established slower and the two
  blocks its drift guard withheld (D-66):
  [data/rl4-paris2048-rerun](data/rl4-paris2048-rerun/).
- Judged (design/015): back-to-back `frame_wall`, `frame_cpu` and
  `prepare_wall` of the blocks without markers. GPU rows are reported,
  not judged.

## Result

**Zoom, rotate and fracpan frames are faster by 2 to 15% in
`frame_wall`, from 7 to 18% less `prepare_wall`; move frames do not
move; one block, Paris 2048×2048 deep-zoom, is about 2% slower in
`frame_cpu` and `prepare_wall`, in both runs.** [M]

First run, 540 rows: 80 established (77 faster, 3 slower), 181 not
established, 29 drift, 10 near zero, 240 probe. Medians of run
medians, µs, blocks without markers:

| Block | `frame_wall` A → B (ratio) | `prepare_wall` A → B (ratio) |
|---|---|---|
| tiger-1280x800 zoom | 2847.8 → 2738.5 (0.962) | 1030.0 → 929.3 (0.902) |
| tiger-1280x800 rotate | 2821.7 → 2734.5 (0.969) | 1030.0 → 928.2 (0.901) |
| tiger-1280x800 fracpan | 2779.7 → 2715.4 (0.977) | 996.7 → 895.4 (0.898) |
| tiger-2048x2048 zoom | 5754.2 → 5649.7 (0.982, not established) | 1433.5 → 1333.3 (0.930) |
| tiger-2048x2048 rotate | 5667.8 → 5582.5 (0.985, not established) | 1430.9 → 1327.7 (0.928) |
| tiger-2048x2048 fracpan | 5686.8 → 5583.0 (0.982, not established) | 1396.7 → 1294.9 (0.927) |
| paris-1280x800 zoom | 82958.8 → 71623.2 (0.863) | 62715.7 → 52432.7 (0.836) |
| paris-1280x800 rotate | 84344.1 → 72067.2 (0.854) | 64017.5 → 52665.2 (0.823) |
| paris-1280x800 fracpan | 83125.3 → 72363.2 (0.871) | 62654.5 → 52563.0 (0.839) |
| paris-2048x2048 zoom (second run) | 93941.7 → 83205.9 (0.886) | 64836.1 → 54116.2 (0.835) |
| paris-2048x2048 rotate | 94840.5 → 83968.4 (0.885) | 65615.8 → 54912.1 (0.837) |
| paris-2048x2048 fracpan (second run) | 93284.9 → 83489.5 (0.895) | 64279.0 → 54632.1 (0.850) |
| paris-1280x800 deep-zoom | 17517.2 → 17406.7 (0.994, not established) | 13009.5 → 12980.3 (0.998, not established) |
| paris-2048x2048 deep-zoom | 18335.0 → 18400.1 (1.004, not established) | 12916.6 → 13101.6 (1.014, not established) |
| paris-2048x2048 deep-zoom (second run) | 18075.8 → 18290.1 (1.012, not established) | 12725.9 → 13016.6 (1.023, established) |

The eight move and deep-move blocks: every `frame_wall` and
`frame_cpu` ratio between 0.987 and 1.001, none established; Paris
1280×800 move's `prepare_wall` 82.0 → 79.8 µs (0.973, established).

## The rows established slower

- First run: `gpu_cb_plain` of tiger-1280x800 fracpan without markers
  (1.033; a GPU row, not judged), and `frame_cpu` (1.021) and
  `prepare_wall` (1.021) of paris-2048x2048 deep-zoom, sampled. The
  same block without markers: 1.016 and 1.014, not established.
- Second run of paris-2048x2048: deep-zoom without markers,
  `frame_cpu` 12947.3 → 13230.7 (1.022) and `prepare_wall` 12725.9 →
  13016.6 (1.023), established; sampled, `prepare_wall` 1.021
  established. `frame_wall` 1.012 and 1.014, not established. So the
  verdict repeats (D-66), on a judged row: design/015's criterion
  ("no such row is established slower") is not met for this one
  block, by about 0.29 ms of 12.7 ms.
- The block's GPU rows did not move in either run (second run:
  `gpu_cb_plain` 4174.3 → 4190.6, 1.004; sampled `gpu_cb` 0.996,
  `place` 0.999, `composite` 0.994; none established), and
  `frame_cpu`'s increase (0.28 ms) is `prepare_wall`'s (0.29 ms): the
  slowdown is CPU only, in preparation. [M]
- Kept by the owner's decision (D-75), the diagnosis to come with
  the next timing run on these blocks.
- Not explained. Deep-zoom fills are mostly clipped, prepared by the
  clipper, which the migration did not change and which does not use
  the `Preparer`; the same kind at 1280×800 shows 0.998. Whether the
  cause is the layer's path for clipped fills or the placement of
  unchanged code in the new binary is not known. [I]

## What the result is and is not

- The gain is the reused `Preparer`'s (design/011: 1.5× on Line and
  Paragraph, 2.3× on Glyph for `prepare` alone), reached by the demo
  through the layer; design/015 expected no gain from the layer
  itself, and none is shown apart from it. [I]
- A Paris zoom frame at 1280×800 is 71.6 ms of which 52.4 ms is
  preparation and 57.6 ms CPU; `frame_wall` less `frame_cpu` is about
  14 ms in which the CPU does not compute. [M] How much of that is a
  wait for the GPU that design/014's tl4 and tl5 would remove is not
  measured here. [I]
- Paris 2048×2048 zoom and fracpan without markers were withheld by
  the drift guard in the first run (ratios 0.887 and 0.892) and
  established in the second.

Committed tables hold the count of GPU clients and whether the
harness was frontmost, and no process name (D-41; checked: 0
occurrences of 134 names in the 10 exported files).
