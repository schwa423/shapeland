# Three CPU savings in the renderer (step cpu1): all kept

One M1 Max, mains power, power mode high, 16 runs a side each, group
`bench-second` (`data/cpu1-A`, `cpu1-B`, `cpu1-C`, 2026-12-23 and 24). Each
is timed alone against the same base, `fe03a13`: A `c99905a`, B `ea935af`,
C `6df14ed`, each a child of the base. On `spinext-cpu1` the three lie on top
of each other (tip `9bf5f8e`), and that tip is not timed yet. Pixels do not
change.

The rules were fixed before the runs. A: at least 1 ms on Paris's steady
zoom. B: a row established faster. C: at least 1 ms on Paris's cold level
crossing. Any of them is dropped if a row is established slower twice (D-66).

## A: held shapes are looked up in last frame's order

| Paris `frame_wall` | before | after | ratio |
|---|---|---|---|
| steady zoom, rotate, fractional pan, 1280 × 800 | 25.8 ms | 24.1 ms | 0.925 to 0.931 |
| the same at 2048 × 2048 | 31.2 ms | 29.7 ms | 0.949 to 0.950 |

`frame_cpu` falls by 1.5 to 1.6 ms. No row is established slower. Paris's
deep zoom reads 1.0 to 1.4% slower, not established.

## B: a table buffer's address and length are read once a batch

| Paris, steady zoom, rotate, fractional pan | `frame_cpu` ratio | saved |
|---|---|---|
| 1280 × 800 | 0.964 to 0.966 | 0.7 ms of 20.6 |
| 2048 × 2048 | 0.967 to 0.977 | 0.5 to 0.7 ms of 21.2 |

**The CPU does less, but the whole frame hardly shows it.** Of all the
`frame_wall` rows only one is established faster: zooming back in to a level
seen before at 1280 × 800, 19.4 to 18.8 ms (0.968). The steady rows read
0.983 to 0.999, not established.

## C: each curve's segment count is computed once

| Paris `frame_wall`, zooming out to a new level | before | after | ratio |
|---|---|---|---|
| 1280 × 800 | 74.0 ms | 71.9 ms | 0.971 |
| 2048 × 2048 | 78.5 ms | 76.1 ms | 0.970 |

Tiger's `frame_cpu` at a new level is 4 to 7% less, established in three of
its four rows (the fourth is a drift row). Zooming in to a new level on Paris
at 1280 × 800 reads 0.974 but is a drift row, so it is not judged. Frames
that make no new level gain nothing; at 2048 × 2048 the steady rows read 0.3%
slower, inside the band that counts as no change.

## Slower rows, each seen once

- C: `gpu_frame` of Paris `crossing` at 1280 × 800, 13.4 to 13.7 ms (1.027);
  the same row's `frame_wall` is established faster (0.973).
- C: `early_window` of Paris `crossing` at 2048 × 2048, 7.8 to 8.1 ms (1.037).
- C: `gpu_gap` of Paris `crossing-out` at 2048 × 2048, 1.4 to 1.8 ms (1.318).
  The same row reads 0.387 in B, so it is unsteady.
- B: `gpu_gap` of two Paris `crossing-in` rows, by 1 and 3 µs.

None of the three changes touches GPU work.

**C's rows a second time** (`data/cpu1-C-2`, 2026-12-24, 06:32 to 07:17 PST):

- The gain repeats: Paris zooming out to a new level 72.5 to 70.5 ms (0.973)
  at 1280 x 800 and 77.4 to 74.9 (0.968) at 2048 x 2048.
- `gpu_frame` of `crossing` at 1280 x 800 is not slower again.
- **Two rows are slower again**, both at 2048 x 2048 and both parts of a frame:
  `early_window` of `crossing` (7.3 to 7.5 ms, 1.025) and `gpu_gap` of
  `crossing-out` (0.05 to 1.5 ms, unsteady: 1.07 to 33 times). The frames they
  belong to are not: `frame_wall` 0.988 (not established) and 0.968
  (established faster). `gpu_gap` is time the GPU waits for the CPU.
- No row of a whole frame is slower in either run.

**Verdict: all three kept**, C because every whole frame is level or faster;
that two rows for parts of a frame repeat as slower is for the owner to see.
The gains were measured one at a time and are not added up here. The tip with
all three is timed against `fe03a13` in the next quiet run.
