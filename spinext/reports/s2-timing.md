# S2 timing: `cpu`, cost following the damage

A baseline for S2 and S3, not a target. `cpu` remains a scalar,
single-threaded reference.

Produced by `cargo run --release -p spinext-cpu --example timing`
(`spinext/crates/spinext-cpu/examples/timing.rs`) on 2026-12-12.

**Changed since `s1-timing.md`:** `cpu` now sizes its per-frame buffers
and passes to the bounding box of D_T, visits only the raster rows that
land in it, and builds each raster's rows once at rasterize time instead
of per instance per frame, so renders no longer build rows. Whole-surface
renders measure 36.8 to 39.6 ms here against 38.2 to 39.2 ms in S1; the
comparison is inconclusive, because the two tables come from separate
sessions and a second run of this one moved whole-frame times by up to
7 %, more than the differences. Rasterize costs 0.6 to 2 ms more on the
multi-app scenes, inferred to be the row building that moved there. On
the corpus scenes it rose 33 to 43 %, more than building rows for 2 to 7
instances obviously explains; that rise is not analysed. Each retained
raster now holds its rows beside its raster value, the same entries
twice, so retained raster memory grows (not measured). Partial damage
now costs in proportion to the area of D_T's bounding box plus a cost
per instance, since every instance is visited once per frame: about
11 ms for a quarter of the surface and 60 to 210 µs for 32 × 32, where
every render took the whole-frame time before. Both timed damages are
single rectangles, so their bounding box is their area; damage in
separated places also pays for the pixels between them.

**Machine:** Apple M1 Max (10 cores; `cpu` uses one), 64 GB, macOS
26.6.2 (25G83), rustc 1.97.0, release profile.

**Method.** As in `s1-timing.md`: each time is the median of 9 runs;
preparation is done once and not timed; "rasterize" is every fill of the
scene on a fresh renderer; renders reuse one set of rasters and a fresh
(0, 0, 0, 0) target allocated outside the timed region. The multi-app
scenes are the generator's defaults (1280 × 800, three windows, density
1, synthetic glyphs, seed 1). The partial damages are one rectangle each,
not aligned to any tile: "window" is 640 × 400 at (427, 267), a quarter of
the surface; "32×32" is 32 × 32 at (643, 405). Both grow at every tile
size, so coarser tiles write more pixels.

## Whole frames

| scene | surface | instances | prepared segments | rasterize | render T4 | render T8 | render T16 |
|---|---|---|---|---|---|---|---|
| multiapp Glyph | 1280×800 | 2223 | 11693 | 5.18 ms | 36.85 ms | 36.78 ms | 36.85 ms |
| multiapp Line | 1280×800 | 209 | 73709 | 18.31 ms | 39.52 ms | 39.51 ms | 39.63 ms |
| multiapp Paragraph | 1280×800 | 194 | 78165 | 20.07 ms | 39.60 ms | 39.63 ms | 39.57 ms |
| painting/fill/icc-color.svg | 200×200 | 2 | 28 | 72.3 µs | 311.5 µs | 307.0 µs | 311.4 µs |
| painting/fill-opacity/nested.svg | 200×200 | 3 | 52 | 111.9 µs | 542.8 µs | 542.7 µs | 542.7 µs |
| painting/stroke-dasharray/even-count.svg | 200×200 | 2 | 115 | 131.9 µs | 175.2 µs | 173.2 µs | 173.2 µs |
| painting/opacity/group-opacity.svg | 200×200 | 4 | 204 | 138.5 µs | 403.2 µs | 402.8 µs | 402.8 µs |
| painting/stroke/control-points-clamping-1.svg | 200×200 | 7 | 473 | 208.3 µs | 376.2 µs | 375.9 µs | 364.8 µs |

## Partial damage, multi-app scenes

| scene | damage | damage rectangle | render T4 | render T8 | render T16 |
|---|---|---|---|---|---|
| multiapp Glyph | whole surface | 1280×800 | 36.85 ms | 36.78 ms | 36.85 ms |
| multiapp Glyph | window | 640×400 at (427, 267) | 10.65 ms | 10.77 ms | 11.17 ms |
| multiapp Glyph | 32×32 | 32×32 at (643, 405) | 178.3 µs | 178.9 µs | 206.4 µs |
| multiapp Line | whole surface | 1280×800 | 39.52 ms | 39.51 ms | 39.63 ms |
| multiapp Line | window | 640×400 at (427, 267) | 11.31 ms | 11.49 ms | 11.92 ms |
| multiapp Line | 32×32 | 32×32 at (643, 405) | 66.8 µs | 75.5 µs | 104.5 µs |
| multiapp Paragraph | whole surface | 1280×800 | 39.60 ms | 39.63 ms | 39.57 ms |
| multiapp Paragraph | window | 640×400 at (427, 267) | 11.31 ms | 11.49 ms | 11.93 ms |
| multiapp Paragraph | 32×32 | 32×32 at (643, 405) | 60.5 µs | 74.5 µs | 104.5 µs |

Observations, without analysis:

- A quarter of the surface renders in a little under a third of the
  whole-frame time.
- At 32 × 32 the Glyph scene, with ten times the instances, costs about
  three times the other two; every instance is still visited once per
  frame, whatever the damage.
- Coarser tiles cost slightly more at partial damage, as D_T grows.
- A second run of the same binary moved whole-frame times by up to 7 %
  (36.8 to 37.4 ms for Line and Paragraph in one run, 39.5 in the other).
