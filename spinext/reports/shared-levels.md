# Sharing straight-edged paths across detail levels (design/027, step s3)

`db264a9` against `cab3b83`, 16 runs a side, blocks `shared-levels` and
`bench-second`, 2026-12-23, ended 18:55:00 PST; mains power, power mode 2.
Tables: `data/sl3-bench`.

| Paris 1280 × 800, `frame_wall`, ms | Before | Sharing | Saved | Predicted saving | Verdict |
|---|---|---|---|---|---|
| `out-seen`: zoom out, shapes seen before | 73.1 | 43.3 | 29.7 | 24 to 31 | drift |
| `in-cold`: zoom in, new shapes | 42.2 | 32.6 | 9.6 | 11 to 17 | established |
| `out-cold`: zoom out, new shapes | 73.7 | 60.2 | 13.5 | 11 to 14 | drift |

- **No row is established slower on `frame_wall` or `frame_cpu`**, on Tiger,
  on Paris's steady zoom or in any `bench-second` block (sharing is off there).
- **`in-cold` saves less than predicted** but passes its limit of 5 ms.
  Its CPU time falls by 15.4 ms while its GPU time rises by 1.8 ms.
  The rise of the GPU's time is the first run's: in the repeat it is 0.7 ms
  (13.84 to 14.54, 1.050) and not established.
- **Two rows are not judged.** The GPU probe beside them moved between the
  builds (design/009's guard, D-45). Their intervals are narrow (0.588 to
  0.600 and 0.809 to 0.824), far from the limits. The group `shared-levels` is
  timed again in the next quiet run; the first row decides the design.

## The repeat (`sl3-bench-2`, 2026-12-23, 21:51 to 22:10 PST)

| Paris 1280 × 800, `frame_wall`, ms | Before | Sharing | Ratio | Verdict | First run |
|---|---|---|---|---|---|
| `out-seen` | 76.1 | 44.0 | 0.578 | **drift** | 0.593, drift |
| `out-cold` | 75.7 | 61.8 | 0.817 | established | 0.817, drift |
| `in-cold` | 44.4 | 33.7 | 0.759 | established | 0.773, established |
| `zoom` | 26.5 | 25.6 | 0.965 | established | 0.976, not established |

- No `frame_wall` or `frame_cpu` row is established slower; Tiger's rows do
  not change.
- `out-seen` reads drift again. The probes that trip the rule in the repeat
  are the GPU wall probe before the block (0.860, as in the first run) and the
  GPU probe after it (0.836); in the first run the GPU probe before it moved
  most (434 to 259 µs). The CPU probe does not move (within 2%), and nine
  tenths of this frame is CPU time: `frame_cpu` 70.2 to 39.5 ms, 0.562, 0.565
  the first time. By the design's rule the row is still timed again
  (`sl3-bench-3`). `research/spinext-drift-guard.md` studies such cases.

## The third run (`sl3-bench-3`, 2026-12-24, 03:20 to 03:38 PST)

The four Paris rows at 1280 x 800 once more, the same builds, 16 runs a side.

| Row, `frame_wall` | ms before | after | ratio | verdict | all three runs |
|---|---|---|---|---|---|
| `out-seen` | 73.5 | 43.5 | 0.591 | **drift** | 0.593 drift, 0.578 drift, 0.591 drift |
| `out-cold` | 74.3 | 60.9 | 0.819 | drift | 0.817 drift, 0.817 established, 0.819 drift |
| `in-cold` | 42.4 | 31.4 | 0.739 | drift | 0.773 established, 0.759 established, 0.739 drift |
| `zoom` | 25.9 | 25.6 | 0.989 | not established | 0.976 not established, 0.965 established, 0.989 not established |

- **`out-seen` has never been judged.** The three ratios lie within 0.015 of
  each other. Before that row the GPU probe reads 0.43 to 0.51 ms without
  sharing and 0.26 to 0.43 with it, in all three runs: the build with sharing
  seems to leave the GPU at another clock level, and the rule of design/009
  then discards the row. The probes that trip it are the GPU's and the wall
  time's before the block; the CPU probe's intervals include no change.
- No past verdict is changed by the rule proposed in
  `research/spinext-drift-guard.md`. Whether the straight-edged paths are
  accepted with this row unjudged is Josh's decision.
- The GPU time of `in-cold` is 1.019 (12.1 to 12.4 ms) here, against 1.148
  and 1.050: the first run's rise does not come back, so the clock probe
  (`spinext/steps/clk.md`) is not run.

## Memory

Counts are items of `runs.tsv`, the same in all 16 runs of a side. They are
of each block's check frames (`_A`, `_B`, `_A2`) and of one rehearsal of the
timed frame (`_T`); the timed frames themselves have no count.

| `flat_bytes_held`, MB, 1280 × 800 | Before | Sharing | Predicted |
|---|---|---|---|
| Paris zoomed in, after the view zoomed out (`_B` of the three crossings, `in-cold`'s `_T`) | 6.01 | **8.98** (8,980,340) | 8.98 |
| Paris zoomed out (`_A`, `_A2`, `_T` of `out-cold` and `out-seen`; all of `zoom`) | 10.63 | 10.63 | none |
| Tiger zoomed in, zoomed out | 1.02, 0.56 | the same | none |

- **The prediction holds, and the cap never retired a flat**:
  `flats_cap_retired_*` is 0 in every counted frame. The most held in the
  group, 10.63 MB, is under the 16 MB cap, so the timed frames, which draw the
  same views in the same order, cannot have reached it either (inferred).
- **Flats made** (`paths_uploaded_T`), before and with sharing: `in-cold`
  20,592 and 5,836, `out-cold` 50,620 and 35,864, `out-seen` 50,620 and
  14,744, as predicted. Paris shares 35,876 flats (`flats_shared_*`), Tiger 0.
- **No row**: the bytes of shared flats alone, and sharing with two levels kept
  (predicted 13.69 MB). Without sharing, two levels hold 16.65 MB, as predicted
  (`bench-second`, `crossing-back-in` and `-out`).

## Why `in-cold` gained 9.6 ms

| Paris `in-cold`, ms (`compare.tsv`) | Before | Sharing | Change |
|---|---|---|---|
| `prepare_wall`: the build and the release | 37.60 | 22.17 | -15.44 |
| `early_bubble`: frame start to the first GPU commit | 27.76 | 16.42 | -11.35 |
| `early_window`: from there to the render call's return | 9.16 | 5.12 | -4.04 |
| `gpu_flush`: the GPU's early work | 10.48 | 11.92 | +1.44 |
| `gpu_cb_plain`: the GPU's render | 1.63 | 1.97 | +0.34 |
| `gpu_gap`: GPU idle between the two | 0.05 | 0.05 | 0 |

- **Measured.** The CPU work saved, 15.4 ms, is inside the predicted 11 to 17.
  `frame_wall` less `early_bubble` less `gpu_frame` (the two GPU rows' sum) is
  2.3 ms on both sides.
- **Inferred.** After its first commit this frame lasts as long as the GPU
  does, so only the 11.35 ms saved before that commit counts, less the 1.79 ms
  the GPU gained: 9.56. The 4.0 ms saved later passes while the GPU is busy.
  The prediction took CPU time for frame time. In `out-cold` the GPU waits for
  the CPU (`gpu_gap` 5.4 and 5.1 ms; not judged, drift), and there nearly the
  whole CPU saving shows.
- **The GPU's rise** is studied in
  [spinext-shared-levels-gpu.md](../../research/spinext-shared-levels-gpu.md):
  the same work at a lower clock level, which follows when the frame's first
  commit falls, not where shared data lies. Why is not decided.
- **Not shown.** How the 15.4 ms splits between
  flattening, checking, uploading and inserting. Whether the arena compacted:
  design/027 asks for `arena_log`, and no file has it. `early_cpu`, which
  would include a compaction, is 0.80 and 0.83 ms, so none is seen to be saved.

## The automatic form (design/032), first judged run

2026-12-24, 05:22 to 06:32 PST; `1f747ae` (the form as built, sharing asked
for by the caller) against `0f95c5f` (the layer finds straight shapes itself);
16 runs a side, `reports/data/sl4-a3`. `frame_wall`, Paris 1280 x 800:

| Row | As built, ms | Automatic, ms | Ratio [interval] | Verdict |
|---|---|---|---|---|
| `out-cold` | 59.52 | 60.71 | 1.020 [1.013, 1.024] | established slower |
| `out-seen` | 42.80 | 43.14 | 1.008 [1.005, 1.010] | not established |
| `in-cold` | 31.14 | 30.96 | 0.994 [0.953, 1.000] | not established |
| `zoom` | 25.35 | 25.72 | 1.015 [0.990, 1.043] | not established |

- **One row is slower, by 1.2 ms, all of it CPU work before the render**
  (`prepare_wall` 53.33 to 54.50). design/032 accepts no slower row, and D-66
  asks for a second run before a row counts: **not accepted yet, to be
  repeated**.
- The other rows of `shared-levels` and every judged row of `bench-second` are
  not slower. Four `bench-second` rows read drift and are timed again with the
  repeat: Paris 1280 `rotate` and `crossing-back-out`, Paris 2048 `fracpan` and
  `crossing-in`.
- `out-cold` flattens the most shapes at once of the four (35,860 paths).
