# Tile sizes 16, 8 and 4 on `metal`, on the demo's scenes (OQ-41, step u1)

Tables: `spinext/reports/data/u1-tiles/`; ratios by `pair_ratio.py`
there (`python3 -I pair_ratio.py RUN_DIR tiles`, from the samples
files). Binary `9d9c32f` as both sides of `compare --name u1-tiles
--runs 6 --blocks bench-tiles`: 12 runs, 2026-12-19 13:32:43 to
13:43:54 PST, on a machine the owner had freed, nothing else of
ours running. At 6 runs a side the harness gives no verdict of its
own ("not enough runs"); the ratios below are medians of the 12
per-run ratios with a bootstrap 95% interval [M]. Blocks are the
demo's bench blocks without markers, `metal` in place, back to
back, warm; only the renderer's tile size differs; each block's
frames were checked against the reference's bytes before timing,
and a test reads each block's tile size back from the renderer's
key log.

`frame_wall` at T16 in µs, then T8 over T16 and T4 over T16:

| scene, kind | T16 | T8 / T16 | T4 / T16 | candidate keys T16 / T8 / T4 | key passes |
|---|---|---|---|---|---|
| Tiger 1280 × 800 move | 829 | 1.109 | 1.575 | 23 k / 87 k / 337 k | 1 / 1 / 1 |
| Tiger 1280 × 800 zoom | 2,691 | 1.067 | 1.195 | | |
| Tiger 2048² move | 2,108 | 1.253 | 5.467 | 140 k / 547 k / 2.16 M | 1 / 1 / 2 |
| Tiger 2048² zoom | 5,619 | 1.104 | 2.617 | | |
| Paris 1280 × 800 move | 4,425 | **0.851** | 1.116 | 184 k / 491 k / 1.62 M | 1 / 1 / 1 |
| Paris 1280 × 800 zoom | 63,912 | 1.001 | 1.008 | | |
| Paris 1280 × 800 deep-zoom | 11,320 | 1.024 | 1.095 | | |
| Paris 2048² move | 8,180 | 1.432 | 3.353 | 637 k / 2.16 M / 8.02 M | 1 / 2 / 4 |
| Paris 2048² zoom | 77,023 | 1.043 | 1.251 | | |
| Paris 2048² deep-zoom | 12,967 | 1.084 | 1.881 | | |

(Intervals are within ±0.02 of each ratio except Tiger 1280 × 800
zoom T8, [1.041, 1.085]; Paris 1280 × 800 zoom T8 [0.991, 1.010]
and T4 [1.000, 1.015].)

- **16 is the fastest size on 9 of the 10 block kinds, and never
  worse than 2.4% behind.** 4 is slower everywhere, by 1% to 5.5
  times.
- **One exception: a whole-pixel move of Paris at 1280 × 800 is
  15% shorter at 8** (4.42 to 3.77 ms): the GPU's time falls from
  2.89 to 2.12 ms (0.735) while the CPU's rises from 1.23 to 1.35
  ms. At 2048² the same frame needs two key passes at 8 and is 43%
  longer.
- **A second key pass costs the most.** Candidate keys grow about
  3.5 to 4 times per halving of the tile; past 2^21 a pass the
  frame runs 2 or 4 passes (Tiger 2048² at 4; Paris 2048² at 8 and
  4), and those are the 2.6 to 5.5 times rows.
- **CPU time rises with smaller tiles even on move frames**, which
  prepare nothing: Tiger 1280 × 800 move 41 to 92 to 294 µs; Tiger
  2048² move 94 µs to 301 µs to 7.7 ms; Paris 2048² move 1.3 to 4.8
  to 16.2 ms. Which part of the frame's CPU work grows with the
  candidate count (place items, frame tables, the passes' encoding
  or a wait counted as CPU) is not measured.
- **On zoom frames the tile size hardly matters at 1280 × 800**
  (Paris 1.001 and 1.008): they are bound by the CPU's build, which
  does not depend on it.

Not measured: small-damage frames (every block redraws the whole
surface); the text scenes; `cpu` and `simd` at these sizes on these
scenes; why Paris 1280 × 800 move is faster at 8 (fewer cells a
tile to composite against more keys to sort is a guess [I]).

Process names: 68 names in the run's local files, 6 exported
files, 0 occurrences; no samples file exported.
