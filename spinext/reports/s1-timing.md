# S1 timing: `cpu`, whole frames

A baseline for S2 and S3, not a target. `cpu` was not optimized for it.

Produced by `cargo run --release -p spinext-cpu --example timing`
(`spinext/crates/spinext-cpu/examples/timing.rs`) on 2026-12-12, and
rerun the same day after the round 1 review fixes.

**Changed since the first table:** composites now visit, in each raster
row, only the columns from its first to its last entry (P3 makes V 0
outside them, and R41 allows skipping them), instead of the whole clip
width; the rendered bytes are unchanged.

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
| multiapp Glyph | 1280×800 | 2223 | 11693 | 4.56 ms | 39.17 ms | 39.09 ms | 39.11 ms |
| multiapp Line | 1280×800 | 209 | 73709 | 16.50 ms | 38.31 ms | 38.27 ms | 38.23 ms |
| multiapp Paragraph | 1280×800 | 194 | 78165 | 18.05 ms | 38.25 ms | 38.23 ms | 38.30 ms |
| painting/fill/icc-color.svg | 200×200 | 2 | 28 | 51.7 µs | 336.5 µs | 336.5 µs | 336.8 µs |
| painting/fill-opacity/nested.svg | 200×200 | 3 | 52 | 78.0 µs | 577.8 µs | 581.2 µs | 580.1 µs |
| painting/stroke-dasharray/even-count.svg | 200×200 | 2 | 115 | 97.9 µs | 208.3 µs | 207.4 µs | 207.2 µs |
| painting/opacity/group-opacity.svg | 200×200 | 4 | 204 | 104.2 µs | 434.0 µs | 433.9 µs | 433.6 µs |
| painting/stroke/control-points-clamping-1.svg | 200×200 | 7 | 473 | 155.1 µs | 439.0 µs | 424.2 µs | 441.0 µs |

The first table, before that change: multiapp Glyph, Line and Paragraph
rendered in 70.1 to 70.5, 51.3 to 51.5 and 51.3 to 51.7 ms; the corpus
scenes in 334 to 335, 577 to 597, 237 to 240, 486 to 489 and 664 to
683 µs.

Observations, without analysis:

- Render time dominates rasterize time in every scene, and tile size
  makes no measurable difference to `cpu`'s whole-frame render.
- Before the change, render time on the multi-app scenes followed
  instance count more than segment count (Glyph, with the most
  instances and the fewest segments, rendered slowest). After it, the
  three render in about the same time.
- `cpu`'s per-frame cost and memory are proportional to the surface
  size times the number of groups opened, whatever the damage: it
  keeps a whole-surface buffer for the background and for each open
  group, and makes a whole-surface pass per group closed. Bounding them
  is left to S2.
- The small corpus scenes cost a few hundred microseconds each to
  render at 200 × 200.
