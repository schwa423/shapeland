# Per-tile pans with trimmed boxes, judged (design/023)

2026-12-23, 12:53 to 13:04 PST. `98828de-c1`, 16 runs a side, sides
alternated: today's renderer (with the 32-bit composite walk) against the
per-tile path with trimmed boxes under rule I. M1 Max, 140 W adapter, high
power mode. Data: `data/pt0t-pan`. "Drift": the tool saw the machine change
between the halves of the run; read such a row as less sure.

## Ordinary pans: faster everywhere

| Frame | Today, ms | Per-tile, ms | Ratio | |
|---|---|---|---|---|
| Tiger 1280 x 800 | 0.789 | 0.636 | 0.805 [0.795, 0.819] | established |
| Tiger 2048 x 2048 | 2.049 | 1.873 | 0.914 [0.901, 0.932] | established |
| Paris 1280 x 800 | 4.108 | 3.627 | 0.883 [0.880, 0.888] | drift |
| Paris 2048 x 2048 | 7.628 | 6.756 | 0.886 [0.882, 0.890] | established |

Whole frame (`frame_wall`). Prediction 1 of design/023 holds: Paris is
inside its ranges, Tiger is at or below them.

## Pans that make the guard rectangle again: mostly slower

The guard rectangle is the margin around the screen that shapes are cut to.
A long pan leaves it now and then, and that one frame makes it again. The
`remake` rows time only such frames, so they are the worst case and not a
pan's usual cost. All rows are flagged drift.

| Frame | Shapes prepared by the CPU | Shapes placed by the GPU |
|---|---|---|
| Tiger 1280 x 800 | 0.806 to 0.907, 1.125 | 0.811 to 0.862, 1.062 |
| Tiger 2048 x 2048 | 1.984 to 2.243, 1.131 | 1.994 to 2.177, 1.092 |
| Paris 1280 x 800 | 16.100 to 19.943, 1.239 | 15.074 to 15.211, 1.009 |
| Paris 2048 x 2048 | 19.545 to 20.896, 1.069 | 18.490 to 17.267, 0.934 |

- On Paris the rise with CPU preparation is preparation: 2.6 ms more at
  both sizes, for the shapes cut to the old rectangle.
- The 36 ms of GPU time that a smoke run showed for Paris 1280 `remake`
  did not come back: it reads 3.86 ms.
- Such a frame is slow on both paths: Paris takes 15 to 20 ms instead of 4
  to 8, since the harness walks every shape.
- Two Tiger rows are above 1.10, design/023's stop figure for a Tiger pan
  row. It was set for ordinary pans, but the work already waits for the
  owner, and he is told.

The proposed fix (`research/spinext-per-tile-open-points.md`, section 3):
cut only shapes larger than the rectangle, so that nearly none are made
again. Not built.
