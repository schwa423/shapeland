# Per-tile zoom with trimmed boxes, judged (design/023, step pt0t)

Run 2026-12-23, 10:22:21 to 11:00:30 PST, Apple M1 Max, mains power, high
power mode, thermal state nominal in every run. One binary of
`spinext-pt0` at `9fd62f2`, which holds the 32-bit composite (n3) for
every side; 16 runs a side in alternation; the path is a side by flag.
Tables: `data/pt0t-present/`, `data/pt0t-today-trim/`.

**Result: under rule I both speed lines of design/023 are met.** Paris
2048 `bench-second` is 0.965 of the present renderer, its whole interval
below 1.00, and the worst of the twelve zoom rows is 0.995 [0.982,
1.020], under 1.03. No whole-frame row is slower.

| Frame | Present, ms | Per-tile, ms | Per-tile over present | Its GPU time | Rule I over today's rule (both per-tile) |
|---|---|---|---|---|---|
| tiger-1280x800/bench-zoom | 2.39 | 2.09 | 0.871 [0.864, 0.875] d | 0.765 | 0.932 [0.925, 0.938] |
| tiger-1280x800/bench-second-zoom | 1.53 | 1.24 | 0.809 [0.806, 0.816] d | 0.773 | 0.876 [0.872, 0.881] |
| tiger-1280x800/crossing-back-in | 2.38 | 1.89 | 0.792 [0.788, 0.796] d | 0.771 | 0.840 [0.835, 0.844] |
| tiger-2048x2048/bench-zoom | 4.57 | 4.15 | 0.907 [0.898, 0.917] | 0.881 | 0.940 [0.934, 0.952] |
| tiger-2048x2048/bench-second-zoom | 3.09 | 2.78 | 0.900 [0.889, 0.905] d | 0.893 | 0.897 [0.886, 0.906] d |
| tiger-2048x2048/crossing-back-in | 5.32 | 4.82 | 0.905 [0.899, 0.910] d | 0.900 | 0.895 [0.891, 0.898] d |
| paris-1280x800/bench-zoom | 56.40 | 53.63 | 0.951 [0.947, 0.957] d | 0.984 | 1.023 [1.018, 1.030] d |
| paris-1280x800/bench-second-zoom | 25.88 | 25.74 | 0.995 [0.982, 1.020] d | 1.030 | 0.949 [0.937, 0.966] d |
| paris-1280x800/crossing-back-in | 18.97 | 17.34 | 0.914 [0.902, 0.925] d | 0.902 | 0.974 [0.967, 0.986] d |
| paris-2048x2048/bench-zoom | 64.34 | 59.51 | 0.925 [0.920, 0.934] d | 0.923 | 1.038 [1.033, 1.042] d |
| paris-2048x2048/bench-second-zoom | 31.05 | 29.98 | 0.965 [0.962, 0.968] d | 0.970 | 0.868 [0.867, 0.868] d |
| paris-2048x2048/crossing-back-in | 23.42 | 18.79 | 0.802 [0.798, 0.804] d | 0.726 | 0.886 [0.882, 0.889] d |

`frame_wall`, medians, rule I with boxes trimmed to the guard; "Its GPU
time" is `gpu_frame`'s ratio; "d" marks a row the tool flagged for
machine drift. Most rows carry it, so small differences are not to be
leaned on. The two large losses of the untrimmed run of 03:17 are gone:
Paris 2048 `crossing-back-in` 1.365 to 0.802, Tiger's 1.287 to 0.905.

## What is not settled

- **The line that ends the rule is met on one row.** design/023 ends rule
  I if, over today's rule in the per-tile path, "a row is above 1.02"
  with its whole interval. Paris 2048 `bench` reads 1.038 [1.033, 1.042].
  Paris 1280 `bench` reads 1.023 [1.018, 1.030], not wholly above. In the
  run of 03:17 the two read 1.021 and 1.022, neither wholly above. The
  row is flagged for drift, so it is no established verdict, and by D-66
  such a verdict has to repeat before it decides. **It is repeated before
  the rule is asked for.** Rule I's own GPU stages are shorter on this
  frame, so where the time goes is not explained. Against the present
  renderer the same frame is still 7% faster.
- The rows the rule was asked to gain on hold: 0.868, 0.974 and 0.886,
  where one below 0.95 was enough.
- **Today's rule in the per-tile path**, across the two runs: slower than
  the present renderer on Paris `bench-second` (about 1.05 and 1.11),
  level on two Tiger 2048 rows, faster on the other eight. So without the
  new rule the path is not a win everywhere.
- **CPU time** rises on Paris `bench-second`: 1.027 and 1.013 (0.3 to
  0.5 ms); it falls on the other ten rows.
- **GPU time** on Paris 1280 `bench-second` is 1.030.
- **Memory: prediction 6 is still false, on two rows of twelve** (three
  before trimming). It allows per-tile's buffers 1.25 of the present
  pool's capacity at the peak. Counts, not timings:

  | Row | Present pool, MB | Per-tile, trimmed, MB | Ratio | In use, MB |
  |---|---|---|---|---|
  | Paris 1280 `bench` | 146.8 | 203.5 | 1.39 | 56.0 |
  | Tiger 2048 `crossing-back-in` | 68.3 | 187.3 | 2.74 | 14.3 |
  | Paris 1280 `crossing-back-in` (was 1.65) | 281.0 | 222.7 | 0.79 | 39.1 |
  | Paris 2048 `crossing-back-in` | 555.7 | 496.9 | 0.89 | 68.8 |

  The other eight read 0.51 to 1.14. What is over is room kept in
  reserve, not coverage: the buffers double when they grow, and each
  chain reserves a loose upper bound of blocks. By calculation from the
  logged requests, growing by 1.25 instead of 2 gives 1.02 on Paris 1280
  `bench` and 1.71 on Tiger 2048's crossing, so that row also needs a
  tighter bound per chain. Neither is built. While a buffer is replaced
  both copies exist: up to 983 MB on Paris 2048's crossing, 1.77 of the
  pool's capacity.
- **Pans** were judged before the faster drawing stage and without
  trimming; a long pan that remakes the guard was never timed.
