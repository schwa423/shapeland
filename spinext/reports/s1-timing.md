# S1 timing: `cpu`, whole frames

A baseline for S2 and S3, not a target. `cpu` was not optimized for it.

Produced by `cargo run --release -p spinext-cpu --example timing`
(`spinext/crates/spinext-cpu/examples/timing.rs`) on 2026-12-12.

**Machine:** Apple M1 Max (10 cores; `cpu` uses one), 64 GB, macOS
26.6.2 (25G83), rustc 1.97.0, release profile.

**Method.** Each time is the median of 9 runs. Preparation is done once
and not timed. "Rasterize" is every fill of the scene rasterized on a
fresh renderer. "Render" is the whole frame (damage over the whole
surface) onto a fresh (0, 0, 0, 0) target allocated outside the timed
region, with the rasters made once beforehand. The multi-app scenes are
the generator's defaults (1280 × 800, three windows, density 1,
synthetic glyphs, seed 1) at each text granularity. The corpus entries
were picked for increasing prepared-segment counts; the largest entry
in the manifest has 473 segments, so the corpus has no large scenes.

| scene | surface | instances | prepared segments | rasterize | render T4 | render T8 | render T16 |
|---|---|---|---|---|---|---|---|
| multiapp Glyph | 1280×800 | 2223 | 11693 | 3.49 ms | 70.50 ms | 70.51 ms | 70.11 ms |
| multiapp Line | 1280×800 | 209 | 73709 | 17.20 ms | 51.47 ms | 51.34 ms | 51.40 ms |
| multiapp Paragraph | 1280×800 | 194 | 78165 | 18.79 ms | 51.67 ms | 51.52 ms | 51.31 ms |
| painting/fill/icc-color.svg | 200×200 | 2 | 28 | 46.9 µs | 334.5 µs | 334.0 µs | 334.7 µs |
| painting/fill-opacity/nested.svg | 200×200 | 3 | 52 | 76.2 µs | 596.7 µs | 576.8 µs | 577.7 µs |
| painting/stroke-dasharray/even-count.svg | 200×200 | 2 | 115 | 94.2 µs | 238.7 µs | 240.0 µs | 237.4 µs |
| painting/opacity/group-opacity.svg | 200×200 | 4 | 204 | 96.2 µs | 485.9 µs | 489.3 µs | 486.7 µs |
| painting/stroke/control-points-clamping-1.svg | 200×200 | 7 | 473 | 156.8 µs | 683.0 µs | 667.0 µs | 663.5 µs |

Observations, without analysis:

- Render time dominates rasterize time in every scene, and tile size
  makes no measurable difference to `cpu`'s whole-frame render.
- On the multi-app scenes, render time follows instance count more than
  segment count: Glyph has the most instances (2223) and the fewest
  segments, and renders slowest.
- The small corpus scenes cost a few hundred microseconds each to
  render at 200 × 200.
