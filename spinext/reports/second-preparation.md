# The second preparation: measurements (design/016)

**Result so far (step p3-4's units, CPU only): with a path's
flattening kept, a transform change (`place` then `transform_flat`)
takes 0.24 of `prepare`'s time on Glyph and 0.33 on Line and
Paragraph. Flattening once costs 1.35 to 2.26 times one `prepare`.
The second preparation hands the rasterizer 1.33 to 1.39 times as
many segments in these blocks; what that costs a frame is not yet
measured.**

Terms: *prepare* is the first preparation (R19): flatten at the
transform in use and transform, every time the transform changes.
*flatten* (R19b) flattens a path once at a level s, a power of two
at least the transform's norm; *place* then checks a transform
against the stored path and `transform_flat` writes the prepared
fill with one fixed-point multiply per point. A *run median* is the
median of a block's 241 timed frames in one run.

## What was run

- Binary `cb1fbf0` (step p3-4), as both sides of `compare
  target/timing-bin/cb1fbf0 target/timing-bin/cb1fbf0 --name p35-flat
  --runs 16 --blocks flat`: 32 runs of the nine blocks, and an A/A
  check at once. 2026-12-18 22:09:10 to 22:16:23 PST, one 90 s pause
  at the start (load average 2.57); no agent and no other command of
  ours ran. Apple M1 Max, macOS 26.6.2, release build, 1280 × 800
  scenes.
- Blocks, each of Glyph (385 fills), Line (122) and Paragraph (107),
  back to back, one thread:
  - `flatten:` every fill flattened at its level;
  - `place:` paths flattened at setup; each frame `place` and
    `transform_flat` for every fill, the whole frame alternating
    between scale 1.0 and scale 1.1;
  - `prepare-alt:` the same alternating frames through `prepare`.
- Every fill of the three scenes has the identity transform (its
  translation is in the path's coordinates), so the transforms are
  1.0·I and 1.1·I, t = (0, 0), and the level, the smallest power of
  two at least ‖1.1·I‖_F = 1.556, is 2 for every fill.
- No fill was refused and none failed at either scale, so no frame
  of `place:` fell back to `prepare`.
- Tables: `spinext/reports/data/p35-flat/` (`runs.tsv`,
  `summary.tsv` of each side, `compare.tsv`); the ratios below come
  from the run medians in the samples files (not in git, D-46) by
  `spinext/reports/data/p35-flat/ratio.py`.

## Time (`prepare_wall`, µs; medians of the 32 run medians)

| scene | `prepare-alt` | `place` | place over prepare-alt, per-run median [95% bootstrap interval] | min to max over runs | `flatten` | flatten over prepare-alt |
|---|---|---|---|---|---|---|
| Glyph | 168.96 | 40.96 | 0.2418 [0.2411, 0.2427] | 0.235 to 0.250 | 228.65 | 1.35 |
| Line | 637.73 | 207.46 | 0.3255 [0.3253, 0.3258] | 0.324 to 0.335 | 1,411.15 | 2.21 |
| Paragraph | 662.94 | 219.71 | 0.3315 [0.3313, 0.3317] | 0.328 to 0.343 | 1,498.67 | 2.26 |

`prepare_cpu` gives the same ratios to three digits (0.2427, 0.3258,
0.3317): the blocks do not wait.

## Segments

| scene | stored at level 2 (= `place`'s output at both scales) | `prepare` at 1.0 | at 1.1 | stored over `prepare` at 1.0 | at 1.1 |
|---|---|---|---|---|---|
| Glyph | 16,154 | 11,693 | 12,151 | 1.38 | 1.33 |
| Line | 102,113 | 73,709 | 75,657 | 1.39 | 1.35 |
| Paragraph | 108,317 | 78,165 | 80,131 | 1.39 | 1.35 |

Per output segment on Line: `place` 2.03 ns (207.46 µs over
102,113), `prepare` 8.54 ns (637.73 µs over the two scales' mean,
74,683), `flatten` 13.8 ns per stored segment.

## Reading

- **The transform change.** design/016 expected "several times
  faster"; measured 3.0 to 4.1 times. Per segment the gain is 4.2
  times on Line; the larger segment count takes part of it back.
- **When keeping the flattening pays.** One `flatten` and n
  transform changes cost less than n `prepare`s from n = 2 on Glyph
  (228.65 + 40.96 n against 168.96 n) and from n = 4 on Line and
  Paragraph (1,411 + 207 n against 638 n). A fill drawn at one
  transform only is cheaper by `prepare`.
- **`flatten` costs more than `prepare` per segment** (13.8 against
  8.5 ns on Line) though it does not transform. Why is not measured;
  it computes the box, the origin and the stored integers and checks
  each stored point, and nothing in it has been tuned.
- **The segment count.** Level 2 serves scales of the identity
  above 0.707 and up to 1.414; at scales 1.0 and 1.1, inside that
  range, the stored count is 1.33 to 1.39 times R19's. Nearer the
  bottom of a level's range the factor is larger and nearer the top
  smaller (not measured). `cpu`'s and `simd`'s
  rasterize cost grows with segments, and so does what `metal`
  uploads. A frame-level row with R19b fills is owed (design/016,
  "What to measure") and is not yet built.

## The A/A check

The same binary on both sides: 72 rows compared, 54 of them probes;
of the 18 others 0 established faster, 0 established slower, 18 not
established, none withheld for drift. Interval hi over lo of the 18
rows: median 1.0043, all under 1.05.

## Process names

104 names in the run's local files. One of them occurs 66 times in
the exported tables: it is the harness binary's own file name, the
commit's short hash, and every occurrence is the commit hash in the
`build` and `commit` columns and one comment line. No other name
occurs; no samples file was exported. The harness's own process was
listed among the GPU clients at the end of 4 of the 64 observations,
so those counts are one too high (a harness binary named by its
commit is not recognized as the harness; not fixed).

## Not measured

- A frame with R19b fills on `cpu`, `simd` or `metal` (the cost of
  the extra segments downstream); mixed frames; p3-3 builds the
  conformance side first.
- Transforms other than two scales of the identity; refusals in the
  timed region (none arose).
- `flatten` at other levels; why `flatten` costs 13.8 ns a segment.
- More than one thread.
