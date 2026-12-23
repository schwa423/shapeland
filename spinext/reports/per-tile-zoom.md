# Per-tile zoom, judged (design/023, step pt0b)

Run 2026-12-23, 03:17:09 to 03:56:13 PST, Apple M1 Max, AC power, high
power mode. One binary of `spinext-pt0` at `157bef5`, which holds the
32-bit composite (n3) for every side; 16 runs a side in alternation; the
path is a side by flag. Tables: `data/pt0b-present/`, `data/pt0b-today/`.

**Result: the design's stop lines are met. The work waits for the owner.**

| Frame | Present, ms | Per-tile, rule I, ms | Rule I over present | Rule I over today's rule (both per-tile) |
|---|---|---|---|---|
| tiger-1280x800/bench-zoom | 2.37 | 2.08 | 0.879 [0.872, 0.884] | 0.933 [0.922, 0.939] |
| tiger-1280x800/bench-second-zoom | 1.51 | 1.24 | 0.821 [0.802, 0.848] d | 0.868 [0.860, 0.889] |
| tiger-1280x800/crossing-back-in | 2.35 | 2.19 | 0.929 [0.921, 0.941] d | 0.825 [0.823, 0.830] |
| tiger-2048x2048/bench-zoom | 4.53 | 4.14 | 0.913 [0.902, 0.920] | 0.944 [0.934, 0.951] d |
| tiger-2048x2048/bench-second-zoom | 3.06 | 2.78 | 0.908 [0.897, 0.913] d | 0.901 [0.889, 0.906] d |
| tiger-2048x2048/crossing-back-in | 5.31 | 6.83 | 1.287 [1.279, 1.294] d | 0.869 [0.864, 0.872] d |
| paris-1280x800/bench-zoom | 56.81 | 53.15 | 0.936 [0.929, 0.948] d | 1.022 [1.017, 1.028] d |
| paris-1280x800/bench-second-zoom | 25.24 | 25.61 | 1.015 [0.965, 1.027] d | 0.944 [0.927, 0.956] d |
| paris-1280x800/crossing-back-in | 19.21 | 20.48 | 1.066 [1.033, 1.076] | 0.939 [0.933, 0.943] d |
| paris-2048x2048/bench-zoom | 64.64 | 58.80 | 0.910 [0.902, 0.915] d | 1.021 [1.015, 1.028] d |
| paris-2048x2048/bench-second-zoom | 30.95 | 30.93 | 0.999 [0.997, 1.003] | 0.864 [0.861, 0.865] d |
| paris-2048x2048/crossing-back-in | 23.42 | 31.97 | 1.365 [1.360, 1.369] d | 0.903 [0.902, 0.904] d |

`frame_wall`, medians; "d" marks a row the tool flagged for machine drift.
Pixels: under today's rule per-tile equals the present pipeline; under
rule I it equals the CPU's frame under rule I.

## Against the design

- **Stop: met twice.** `bench-second` Paris at 2048 x 2048 is not below
  1.00 (0.999), and three rows are above 1.03: `crossing-back-in` on Paris
  at both sizes and on Tiger at 2048 x 2048.
- **The rule does not end:** over today's rule it is below 0.95 on all
  three rows named, and no row's whole interval is above 1.02 (Paris
  `bench` reads 1.021 and 1.022, unexplained: its GPU stages are shorter).
- **Prediction 2 false:** `bench-second` Paris 2048 was to be about 0.84;
  it is 0.999. Its staged gain is real (rule I's GPU to pixels was 0.79 of
  today's rule's in the smoke run) but goes to make up what the path
  itself loses: against the present pipeline the frame's GPU time is 5%
  more.
- **Prediction 6 false** (counts): kept bytes at the peak are 1.42 of the
  pool's on Paris 1280 `bench`, 1.65 on its crossing, 3.02 on Tiger's
  crossing at 2048. So the rule is not to be requested as things stand.
- `frame_cpu` has no established rise over the present pipeline.

## Where the losses come from

- **Slots for every tile of a raster's box.** On Paris 2048
  `crossing-back-in` the stage that writes records takes 15.5 ms under
  every rule. The boxes hold 11.7 million slots; 339,316 get bytes, 2.9%.
  On `bench-second` the stage takes 4.7 ms. That the cost follows the
  slots is an inference from these figures, not yet a measurement.
- **More chains** on that frame, 9 against 5, because a chain ends at 2^20
  slots; five of them fall into the closing command buffer (13.8 ms
  against 2.8).
- Elsewhere the path is level or ahead: Tiger's zooms 8 to 18% faster,
  Paris's `bench` 6 to 9%.

## What it means for the choice

- With today's rule the per-tile path loses to the present pipeline on
  Paris 2048 `bench-second` (35.8 against 31.0 ms, across the two runs).
  With rule I it ties. Its case on this GPU now rests on pans (0.84 and
  0.85 before n3, about 11% estimated after it) and on what a better slot
  stage would give; on other GPUs, on needing no 32-wide sort.
- A build with one function not inlined gave varying pixels; no fault was
  found by reading (`spinext/steps/pt0k.md`). Unsettled.
