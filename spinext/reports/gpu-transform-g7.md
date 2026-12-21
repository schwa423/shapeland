# design/017 step g7: the demo's frames under the second preparation, judged

Side branch `spinext-017` (design/017 is a Draft; nothing here is on
`spinext`). Tables: `spinext/reports/data/g7-bench-second/`; ratios by
`pair_ratio.py` there (`python3 -I pair_ratio.py RUN_DIR`, which needs
the run's samples files, not committed; their SHA-256 are in
`compare.tsv`). Binary `0ddd1fb` as both sides of `compare --name
g7-bench-second --runs 8 --blocks bench,bench-second`: 16 runs,
2026-12-20 05:16:58 to 05:56:07 PST, one 90 s pause at the start,
nothing else of ours running. At 8 runs a side the harness gives no A/A
verdict (780 rows compared: 396 not enough runs, 384 probe rows, none
established either way, none withheld for drift); it flags the slow
share of one row as differing between the sides (`cb_outside_span` of
the sampled `bench` Paris 1280 × 800 move block, p 0.020), a block the
pairing below does not read.

`bench` is the demo's frame as it was (the first preparation, R19 from
the path each frame); `bench-second` is the same stage made with
`Preparation::Second`: the same scene, views, culling guard and layer,
with a fill that is not clipped drawn from its flattened path kept by
the layer and transformed on the GPU (design/017). Before timing, each
`bench-second` block draws views A, B, A on `metal` and on its
reference renderer under `Second` and requires equal bytes. Every block
is `metal` in place, T16, back to back, warm; only the blocks without
markers are compared.

## Frames

`frame_wall`, µs, medians of 16 per-run medians; ratios are medians of
16 per-run ratios with a 95% bootstrap interval [M]:

| unit | kind | first | second | second over first |
|---|---|---|---|---|
| Tiger 1280 × 800 | zoom | 2,689 | 1,865 | 0.693 [0.690, 0.696] |
| Tiger 1280 × 800 | rotate | 2,691 | 1,868 | 0.693 [0.691, 0.696] |
| Tiger 1280 × 800 | fracpan | 2,625 | 1,850 | 0.704 [0.698, 0.712] |
| Tiger 1280 × 800 | move | 822 | 824 | 1.000 [0.997, 1.007] |
| Tiger 2048² | zoom | 5,118 | 3,884 | 0.758 [0.753, 0.764] |
| Tiger 2048² | rotate | 5,122 | 3,863 | 0.755 [0.751, 0.760] |
| Tiger 2048² | fracpan | 5,053 | 3,836 | 0.762 [0.756, 0.763] |
| Tiger 2048² | move | 1,998 | 2,086 | 1.046 [1.038, 1.059] |
| Paris 1280 × 800 | zoom | 66,742 | 48,320 | 0.724 [0.721, 0.728] |
| Paris 1280 × 800 | rotate | 66,766 | 48,832 | 0.733 [0.730, 0.736] |
| Paris 1280 × 800 | fracpan | 66,622 | 47,540 | 0.714 [0.712, 0.717] |
| Paris 1280 × 800 | deep-zoom | 11,634 | 10,420 | 0.895 [0.882, 0.901] |
| Paris 1280 × 800 | move | 4,364 | 4,376 | 1.000 [1.000, 1.003] |
| Paris 1280 × 800 | deep-move | 986 | 984 | 0.998 [0.996, 1.000] |
| Paris 2048² | zoom | 82,235 | 60,749 | 0.741 [0.736, 0.748] |
| Paris 2048² | rotate | 82,654 | 61,250 | 0.743 [0.740, 0.748] |
| Paris 2048² | fracpan | 81,129 | 59,848 | 0.738 [0.731, 0.741] |
| Paris 2048² | deep-zoom | 13,250 | 12,301 | 0.924 [0.907, 0.935] |
| Paris 2048² | move | 8,150 | 8,125 | 0.996 [0.995, 0.998] |
| Paris 2048² | deep-move | 2,535 | 2,580 | 1.022 [1.004, 1.036] |

Each zoom figure lies inside design/017's expectation from g5's frames
(Paris 1280 × 800 46.3 to 49.6 ms, 2048² 57.9 to 61.2 ms, Tiger about
2.0 ms). Deep zoom gains 1.2 ms on Paris 1280 × 800, under half the 2.7
ms expected. Moves are unchanged, with two exceptions at 2048²: Tiger's
move is 4.6% slower and Paris's deep move 2.2% slower, cause not known
(a move's shift makes no layer call under either preparation).

## Where the time is (zoom)

µs, medians as above [M]:

| unit (zoom) | `frame_cpu` first | second | ratio | `prepare_wall` first | second | `gpu_cb_plain` first | second | ratio |
|---|---|---|---|---|---|---|---|---|
| Tiger 1280 × 800 | 972 | 126 | 0.129 | 870 | 56 | 1,448 | 1,470 | 1.016 [1.014, 1.018] |
| Tiger 2048² | 1,467 | 178 | 0.121 | 1,289 | 54 | 3,366 | 3,425 | 1.015 [1.009, 1.028] |
| Paris 1280 × 800 | 49,423 | 35,472 | 0.719 | 42,545 | 25,888 | 16,365 | 11,890 | 0.727 [0.717, 0.742] |
| Paris 2048² | 52,523 | 35,725 | 0.681 | 45,427 | 25,968 | 28,604 | 24,133 | 0.845 [0.832, 0.851] |

- Tiger's CPU work nearly goes (972 to 126 µs); its GPU time rises 1.5%
  (22 and 59 µs), the cost of the level's finer segments (69,751 placed
  at level 8 on 1280 × 800).
- Paris keeps 35.5 ms of CPU a frame, 25.9 ms of it in `prepare_wall`:
  511 ns a fill over 50,620 fills, where g5's frame without culling or
  layer spent 53 ns a fill placing and 143 ns queueing. The difference
  is the demo's own loop (the cull, the key, the layer's requests). This
  is the largest term left and the next thing to profile.
- Paris's `gpu_cb_plain` falls (16.4 to 11.9 ms at 1280 × 800) where
  g5's rose 2%; the cause is not established here.

## The level crossing

The crossing block alternates the home view A and the view B at 4 ×
home's scale, so every frame changes the level (Tiger 8 and 32, 16 and
64; Paris 2 and 8, 4 and 16; `level_A`, `level_B`, `level_A2` in
`runs.tsv`) and flattens again every path in view: all 182 or 50,620
at A; at B the fills not culled, 161 and 144 of Tiger's, 20,592 and
13,402 of Paris's. The two frames of the cycle cost differently, so
the block's own median is one of the two (the cheaper, in this run) and
is not used; `crossing_split.py` in the tables' directory takes each
run's samples by parity. `frame_wall`, µs, medians of 16 per-run
medians, and the median per-run ratio to that run's first-preparation
zoom frame [M]:

| unit | cheaper frame | dearer frame | cheaper over first zoom | dearer over first zoom |
|---|---|---|---|---|
| Tiger 1280 × 800 | 3,388 | 5,999 | 1.263 | 2.226 |
| Tiger 2048² | 5,769 | 11,693 | 1.125 | 2.275 |
| Paris 1280 × 800 | 74,399 | 97,907 | 1.117 | 1.468 |
| Paris 2048² | 70,384 | 113,018 | 0.856 | 1.369 |

On Paris the dearer frame is the one back to A, which flattens all
50,620 paths [I, from the fill counts; `second-loop-profile.md` finds
the same split]. A frame that crosses a level therefore costs 1.4 to
2.3 times the first preparation's zoom frame at worst. The views differ
from the zoom block's, so these bound a bad frame and are not a
like-for-like ratio. A real zoom crosses once each time the norm
doubles on the way in and once each time it falls by four on the way
out, not every frame.

## Items

Equal in all 16 runs for every `bench-second` block: `bound_overflows`
0, `fills_refused` 0. On the steady blocks every path is uploaded at
the first frame and none after (`paths_uploaded_A` 182 or 50,620, `_B`
and `_A2` 0); flat bytes held 559,484 (Tiger 1280 × 800), 770,228
(Tiger 2048²), 10,630,992 (Paris 1280 × 800), 11,990,616 (Paris 2048²).
On the crossing each frame releases the previous level's flats
(`flats_released_B` 182 or 50,620). Paris 2048²'s crossing clips 3
fills at B, prepared by R19.

## Privacy

Names check on the five exported files (`runs.tsv` and `summary.tsv` of
both sides, `compare.tsv`; no samples file is exported): 75 names
read from the run's `names.local.tsv` files (2 entries that are the
harness's own commit hash set aside), 0 occurrences.
