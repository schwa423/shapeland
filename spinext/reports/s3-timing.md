# S3 timing: `simd` against `cpu`, `vello_cpu`, resvg and Forma

How fast `simd` is, measured so that the figures can be used when the
Metal renderer is designed. `cpu` is the single-threaded scalar
reference; `simd` is the multithreaded renderer whose per-pixel row
kernels come in a scalar form and a vector form (NEON on this machine),
chosen per renderer. Both produce the same bytes, and the program
asserted that on every scene, setting, tile size and damage before
timing it.

Produced by `cargo run --release -p spinext-simd --example simd-timing -- FILE`
(`spinext/crates/spinext-simd/examples/timing.rs`) on 2026-12-14 (UTC),
five times. A *run* here is one execution of that program, writing one
data file: `spinext/reports/s3-data/timing-run1.tsv` to
`timing-run5.tsv`, each beginning with comment lines naming the commit,
date, machine, load and columns. Runs 1 to 3 timed `simd` before step
s3-5 changed how it composites partly clipped groups (see "Partly
clipped groups"); runs 4 and 5 timed it after, as it is now. A sixth
run, `timing-run6.tsv`, made after the review's fixes to `simd`, added
Forma; only the section "Forma" uses it.

**Which run each figure is from.** The render rows of the three
rounded-window scenes (and the `simd` whole-frame figures for them,
which include such a render) are from `timing-run4.tsv`, the code as it
is now, and are marked "run 4"; for these, "spread" is
(largest − smallest) / smallest of the medians of runs 4 and 5 for the
same row. Every other figure is from `timing-run1.tsv`, and "spread" is
the same measure over runs 1 to 3. Those other rows did not change with
s3-5: the change touches only the compositing done while a group with a
per-pixel factor is open, which prepare, rasterize and the baselines do
not run, and the table in "Runs 1 to 3 and runs 4 and 5" puts run 1
and run 4 side by side for every render row of the scenes without
window clips; they agree within 4 %, except one row whose spread over
runs 1 to 3 was already 10 %.

**Machine:** Apple M1 Max, 10 cores (8 performance, 2 efficiency), 64 GiB,
macOS 26.6.2 (25G83). `available_parallelism` reports 10.
**Build:** rustc 1.100.1, the workspace's release profile (no LTO or
other overrides). The code timed in runs 1 to 3 is that of commit
3a61e9d (whose `spinext-simd/src/` equals 9303996's); in runs 4 and 5,
that of commit 35b45d4. The data files' `commit:` headers record the
commits the runs were made on, with the then uncommitted changes:
639ec0e for runs 1 to 3 and 9ab5273 for runs 4 and 5.
**Load:** the machine was not idle; other processes kept the 1-minute
load average between 2.0 and 3.3. Each run was started only when it was
under 3: run 1 started at 2.65 and ended at 3.31, run 2 started at 2.66
and ended at 2.36, run 3 started at 2.36 and ended at 2.36, run 4
started at 2.81 and ended at 2.01, run 5 started at 2.01 and ended at
3.17. About two to three cores' worth of other work was therefore
competing, which matters most for the 8-thread figures.

## Terms and method

- **Scene:** a frame description: fills (path, fill rule, transform),
  instances (a fill placed at a whole-pixel offset with a colour,
  opacity, clip rectangle and group), groups (opacity and optional path
  clip) and a background colour. The multi-app scenes are the test kit's
  desktop generator at its defaults (1280 × 800, three windows, synthetic
  glyphs, seed 1) with text as one fill per glyph ("Glyph", 2223
  instances), per line ("Line", 209) or per paragraph ("Paragraph", 194).
  "Rounded" variants give each window's group a clip, a rounded
  rectangle of radius 12 pixels. The corpus scenes are five resvg test
  files of 200 × 200, converted to scenes by the test kit (strokes
  expanded to fills).
- **Rules:** R-numbers (R40, R41, R48) are rules of `spinext/SPEC.md`.
- **Prepare:** transforming and flattening every fill into line
  segments (`spinext_core::prepare`), shared by every Spinext renderer.
  Timed once per scene; not part of "rasterize".
- **Rasterize:** every prepared fill of the scene turned into a retained
  raster, on a renderer that holds no rasters, created before the timed
  region.
- **Render:** compositing the frame from rasters made beforehand onto a
  (0, 0, 0, 0) target allocated before the timed region. The target is
  freshly allocated per repetition, so its memory pages may first be
  touched inside the timed region, as in S2
  (`spinext/reports/s2-timing.md`).
- **Tile size** (T4, T8, T16): the side, in pixels, of the tiles damage
  is grown to; rendering writes exactly the damaged tiles.
- **Damage:** the rectangles the render must update. "Whole" is the
  surface. "Window" is 640 × 400 at (427, 267), a quarter of the surface;
  "32x32" is 32 × 32 at (643, 405). Neither is tile-aligned, so both grow
  at each tile size.
- **Threads:** for `simd`, the size of its own worker pool; with 1 all
  work runs on the calling thread, with more the calling thread waits.
  For `vello_cpu`, 1 means its single-threaded mode and n > 1 means n
  worker threads besides the calling thread, which also works (so 8 is
  nine threads).
- **Frame:** a baseline's whole frame from a scene already parsed
  (resvg) or already translated into its drawing calls (`vello_cpu`).
  Neither keeps anything between frames, so a frame includes their path
  processing.
- Each time is the median of 31 timed repetitions after 3 untimed ones
  (the data files' `runs` column); the rows also keep the minimum and
  maximum.

Terms for how `simd` composites groups (`spinext-simd/src/compose.rs`):

- **Group factor** (f_g): per pixel, the group's clip coverage times
  its opacity, divided by 255 (R48); for a group without a clip, its
  opacity.
- **Passed through** and **isolated:** a group is passed through at a
  pixel where f_g is 255 (R48); its contents are composited directly
  onto what is beneath. It is isolated where f_g is below 255; there its
  contents are composited into a buffer of their own, which is scaled by
  f_g and composited onto what is beneath when the group closes (R40).
- **Region:** a stretch of consecutive damaged tiles in one tile row;
  `simd` composites a region at a time. With whole-surface damage a
  region spans the surface's width.
- **Level:** the buffer, of the region's size, that `simd` keeps for an
  open group that is isolated at some pixel of the region. Its factor is
  *uniform* if f_g is the same at every pixel of the region, and
  *per-pixel* otherwise. The root's level holds the background.
- **Base:** the innermost open level whose factor is uniform, or the
  root's.
- **Receiving level:** at a pixel, the level that what is composited
  there goes onto: the innermost open level above the base whose group
  is isolated at that pixel, or the base where there is none.
- **Pixel run:** consecutive pixels of one row of a region that have
  the same receiving level.

## How much faster `simd` is than `cpu` at 1 thread

Whole-surface render, T16 (median; run 1, rounded rows run 4). Ratios
are `cpu` / `simd`.

| scene | `cpu` | `simd` scalar | ratio | `simd` vector | ratio |
|---|---|---|---|---|---|
| multiapp Glyph | 19.44 ms | 12.63 ms | 1.5 | 2.68 ms | 7.2 |
| multiapp Line | 19.95 ms | 12.40 ms | 1.6 | 2.24 ms | 8.9 |
| multiapp Paragraph | 20.37 ms | 12.18 ms | 1.7 | 2.23 ms | 9.1 |
| multiapp Glyph rounded (run 4) | 24.48 ms | 15.05 ms | 1.6 | 4.86 ms | 5.0 |
| multiapp Line rounded (run 4) | 24.98 ms | 14.33 ms | 1.7 | 4.35 ms | 5.7 |
| multiapp Paragraph rounded (run 4) | 24.96 ms | 14.34 ms | 1.7 | 4.34 ms | 5.8 |
| painting/fill/icc-color.svg | 288 µs | 139 µs | 2.1 | 51 µs | 5.6 |
| painting/opacity/group-opacity.svg | 394 µs | 141 µs | 2.8 | 68 µs | 5.8 |
| painting/stroke/control-points-clamping-1.svg | 200 µs | 133 µs | 1.5 | 99 µs | 2.0 |

Spread: at most 4 % for every entry from run 1, and under 1 % for the
three rounded rows (largest: Line rounded scalar, 14.33 against 14.42
ms in run 5). T8 and T4 differ from T16 by under 6 % for `simd` at 1
thread on the multi-app scenes (Glyph vector: 2.71 ms at T8, 2.83 ms at
T4); `cpu` is the same at all three. Rasterize, 1 thread:

| scene | prepared segments | `cpu` | `simd` scalar | `simd` vector |
|---|---|---|---|---|
| multiapp Glyph | 11693 | 3.59 ms | 947 µs | 988 µs |
| multiapp Line | 73709 | 17.47 ms | 2.52 ms | 2.58 ms |
| multiapp Paragraph | 78165 | 19.34 ms | 2.75 ms | 2.81 ms |

`cpu`'s rasterize takes 3.6 to 7.0 times as long as `simd`'s (run 1,
the three scenes above). `simd`'s vector kernels make rasterize 2 to 4 %
slower than its scalar kernels (Glyph, 988 against 947 µs, spread under
1 % for both); on Line the gap (2.4 %) is within that row's 5 % spread.
The only vector kernel rasterize uses is the coverage kernel; why its
blocked form is slower here is not analysed.

## How it scales to 2, 4 and 8 threads

Render, whole surface, T16; speedup is the 1-thread time over the
n-thread time of the same kernels.

| scene | kernels | 1 | 2 | 4 | 8 | speedup at 8 |
|---|---|---|---|---|---|---|
| multiapp Glyph | scalar | 12.63 ms | 6.97 ms | 3.68 ms | 2.10 ms | 6.0 |
| multiapp Glyph | vector | 2.68 ms | 1.50 ms | 922 µs | 639 µs | 4.2 |
| multiapp Line | scalar | 12.40 ms | 6.87 ms | 3.44 ms | 1.92 ms | 6.5 |
| multiapp Line | vector | 2.24 ms | 1.22 ms | 690 µs | 459 µs | 4.9 |
| multiapp Glyph rounded (run 4) | vector | 4.86 ms | 2.62 ms | 1.53 ms | 959 µs | 5.1 |
| multiapp Line rounded (run 4) | vector | 4.35 ms | 2.30 ms | 1.27 ms | 765 µs | 5.7 |
| multiapp Paragraph rounded (run 4) | vector | 4.34 ms | 2.29 ms | 1.26 ms | 791 µs | 5.5 |

Spread: at most 3 % for the rows from run 1, except Line vector at 8
threads (7 %); at most 3.6 % for the rounded rows (Paragraph rounded at
8 threads: 791 against 764 µs in run 5). Paragraph behaves as Line
(vector 456 µs at 8 threads).

Rasterize does not scale (vector kernels):

| scene | 1 | 2 | 4 | 8 |
|---|---|---|---|---|
| multiapp Glyph | 988 µs | 991 µs | 1.02 ms | 1.03 ms |
| multiapp Line | 2.58 ms | 2.48 ms | 2.51 ms | 2.53 ms |
| multiapp Paragraph | 2.81 ms | 2.69 ms | 2.93 ms | 3.17 ms |

(Spread at most 5 %.) This follows from how `simd` rasterizes: fills are
rasterized one after another on the calling thread, and a single fill
is split across the pool only when it has at least 4096 segments
(`spinext-simd/src/raster.rs`). Glyph and Line fills are far smaller;
some Paragraph fills cross the threshold, which helps at 2 threads and
costs at 4 and 8. At 8 threads rasterize is therefore most of a frame
that must also rasterize: 1.03 of 1.67 ms for Glyph, 2.53 of 2.99 ms for
Line (rasterize plus T16 render).

On the corpus scenes (200 × 200, 2 to 7 instances) threads do not pay:
vector render at T16 takes 50 to 99 µs at 1 thread and 65 to 87 µs at
8. These multithreaded corpus rows are the least stable in the data, with
spreads up to 90 % between runs (for example stroke-dasharray at 4
threads: 32 µs in run 1, 61 µs in another); read them only as "no
faster than 1 thread".

### Where the time goes at 8 threads

Not measured directly; the program times whole renders only. What the
data and the code allow:

- Before the parallel part, the calling thread checks the frame
  (`validate_render()`, called from `render()` in
  `spinext-simd/src/lib.rs`), which looks up each instance's raster in
  the renderer's map of rasters; it then builds per-frame tables over
  every instance (each instance's raster, looked up a second time, its
  box, each group's chain) and lists each instance in the bin of every
  damaged tile row it meets (`spinext-simd/src/compose.rs`). A render
  with 32 × 32 damage still does the per-instance part of this work for
  all instances, so its 1-thread time bounds it from above for small
  damage: 118 µs for Glyph (2223 instances) and 20 µs for Line (209),
  vector, T16. If whole-damage renders pay at least that much on the
  calling thread, it is at least 18 % of Glyph's 639 µs at 8 threads
  and 4 % of Line's 459 µs, which is consistent with Glyph scaling less
  (4.2) than Line (4.9). Binning over 50 tile rows costs more than over
  the 2 or 3 rows of a 32 × 32 damage, so this is a lower estimate for
  whole damage.
- That alone does not explain the vector speedup of 4.2 for Glyph: a
  serial part that limits 8 threads to 4.2 would be about 13 % of the
  1-thread time (about 350 µs). Other candidates, not separated here:
  uneven work between tile rows (rows crossing windows cost more than
  rows of background), the two to three cores' worth of other load on
  the machine, threads placed on the two efficiency cores, and memory
  traffic (the 4 MB target is written every frame). The scalar kernels,
  doing about five times the parallel work, scale better (6.0 to 6.5),
  as a fixed serial cost would predict.
- Waking the pool costs something: at T4 with 32 × 32 damage Glyph takes
  246 µs at 8 threads against 126 µs at 1 (8-thread spread 29 %).

### Partly clipped groups

With rounded windows the vector kernels gain 3.1× over the scalar ones
(Glyph, whole, T16, 1 thread, run 4: 15.05 to 4.86 ms), against 4.7×
without clips (run 1: 12.63 to 2.68 ms). With whole damage they take
4.86 ms for Glyph rounded at 1 thread against 2.68 ms for Glyph, and
959 µs at 8 threads against 639 µs.

How `simd` composites a group with a clip (`compose.rs`, `open_group()`,
`composite_instance()`, `close_group()`): when the group opens in a
region, its factor is computed for every pixel of the region with the
`group_factor_row` kernel. If the factor is 255 at every pixel the group
is passed through and gets no level; if it is 0 at every pixel the group
and its contents are skipped; otherwise it gets a level. A region spans
the surface's width with whole damage, so it always includes pixels
both inside a window (factor 255) and outside it (0), and each clipped
window gets a level with a per-pixel factor.

While levels with a per-pixel factor are open above the base, `simd`
records, for each row of the region, the pixel runs. A pixel run is
marked to be skipped where any of those groups has factor 0, since
whatever is composited there is scaled by 0 when that group closes
(R40). The pixel runs are built when an instance first needs them after
a group opens or closes. Each instance's row span is then composited
pixel run by pixel run with the `blend_row` kernel (with no such level
open, onto the base in one call), in the kernels' scalar or vector form
as the renderer was given. When a group closes,
its level is composited onto the levels below in one of two ways. If
the level below it is the base, the whole level buffer (the region's
width times its height) goes through one call of `close_row` (or
`close_row_uniform` for a uniform factor), including the pixels where
the factor is 0 or 255. Otherwise it is closed pixel run by pixel run
with `close_row` or `close_row_uniform`. No per-pixel loop remains. The
bytes equal `cpu`'s: the tests compare them, and the timing program
asserts it before timing. Runs 1 to 3 predate this way of compositing
(see "Runs 1 to 3 and runs 4 and 5").

What remains of the gap between rounded and plain windows is not
measured separately. Per region (one tile row with whole damage), each
clipped window still gets a buffer of the region's size filled with
(0, 0, 0, 0), a factor row computed over the region's width, the pixel
runs built over that width, and a close over the whole buffer; plain
windows, opaque and unclipped, get no level at all (R41).

## What partial damage costs

Render, multi-app scenes (vector kernels; run 1, rounded rows run 4;
spread at most 4 % unless noted).

| scene | damage | tile | `cpu` | `simd` 1 thread | `simd` 8 threads |
|---|---|---|---|---|---|
| multiapp Glyph | whole | T16 | 19.44 ms | 2.68 ms | 639 µs |
| multiapp Glyph | window | T16 | 6.62 ms | 1.08 ms | 407 µs |
| multiapp Glyph | 32x32 | T16 | 170 µs | 118 µs | 127 µs (6 %) |
| multiapp Glyph | 32x32 | T4 | 149 µs | 126 µs | 246 µs (29 %) |
| multiapp Line | whole | T16 | 19.95 ms | 2.24 ms | 459 µs (7 %) |
| multiapp Line | window | T16 | 6.89 ms | 845 µs | 226 µs (10 %) |
| multiapp Line | 32x32 | T16 | 61 µs | 20 µs | 29 µs (5 %) |
| multiapp Glyph rounded (run 4) | window | T16 | 8.34 ms | 1.81 ms | 530 µs |
| multiapp Line rounded (run 4) | window | T16 | 8.40 ms | 1.54 ms | 370 µs |

- For plain windows, a quarter of the surface costs 38 to 40 % of the
  whole frame at 1 thread and 49 to 64 % at 8, where the fixed
  per-frame cost is a larger share. For rounded windows (run 4) it costs
  35 to 37 % at 1 thread and 48 to 55 % at 8 (whole-damage rows in
  "How it scales to 2, 4 and 8 threads").
- At 32 × 32 the cost is mostly per instance: Glyph, with ten times
  Line's instances, costs six times as much (118 against 20 µs). More
  threads do not help small damage; at T4 they cost twice as much.
- Paragraph's partial-damage rows match Line's within 3 % at 1 thread;
  at 8 threads the small-damage rows differ by up to 42 % (32x32 at T8:
  54 against 77 µs), within the noise of those rows.

## Whole frames against `vello_cpu` and resvg

`vello_cpu` and resvg keep nothing between frames, so the comparable
`simd` figure is rasterize plus whole-surface render (T16), given in the
data files' `rasterize_plus_render_us` column; the `prepare` column adds
the flattening that both baselines also do inside their frame. `simd`'s
render alone, from retained rasters, is what a frame costs when no fill
changed shape, a case the baselines cannot use.

| scene | prepare | `simd` 1 thread | `simd` 8 threads | `vello_cpu` 1 | `vello_cpu` 2 | `vello_cpu` 4 | `vello_cpu` 8 | resvg |
|---|---|---|---|---|---|---|---|---|
| multiapp Glyph | 447 µs | 3.67 ms | 1.67 ms | 3.28 ms | 1.77 ms | 1.03 ms | 1.43 ms | |
| multiapp Line | 2.36 ms | 4.82 ms | 2.99 ms | 3.22 ms | 1.79 ms | 1.00 ms | 733 µs | |
| multiapp Paragraph | 2.50 ms | 5.04 ms | 3.62 ms | 3.26 ms | 1.81 ms | 1.01 ms | 854 µs | |
| multiapp Glyph rounded | 450 µs | 5.90 ms | 2.04 ms | 3.67 ms | 1.94 ms | 1.14 ms | 1.56 ms | |
| multiapp Line rounded | 2.37 ms | 6.86 ms | 3.33 ms | 3.60 ms | 1.98 ms | 1.10 ms | 828 µs | |
| multiapp Paragraph rounded | 2.50 ms | 7.21 ms | 3.99 ms | 3.64 ms | 1.99 ms | 1.11 ms | 912 µs | |
| painting/fill/icc-color.svg | 0.6 µs | 77 µs | 94 µs | 19 µs | 32 µs | 55 µs | 144 µs | 50 µs |
| painting/fill-opacity/nested.svg | 1.0 µs | 109 µs | 117 µs | 27 µs | 38 µs | 70 µs | 135 µs | 122 µs |
| painting/opacity/group-opacity.svg | 4.4 µs | 117 µs | 130 µs | 34 µs | 43 µs | 69 µs | 144 µs | 253 µs |
| painting/stroke/control-points-clamping-1.svg | 11.8 µs | 159 µs | 153 µs | 32 µs | 46 µs | 73 µs | 150 µs | 119 µs |

`simd` columns: vector kernels, rasterize + render T16; for the three
rounded rows they are from run 4, and the `prepare` and `vello_cpu`
columns of those rows from run 1, which s3-5 did not affect. Spreads of
the underlying rows: at most 5 % for the multi-app rows and for every
1-thread entry (except corpus prepare times near 1 µs, 10 % from
rounding to 0.1 µs); the corpus entries at 2 or more threads spread up
to 42 %.

What is and is not comparable:

- **Work included.** `vello_cpu`'s frame flattens and processes every
  instance's path every frame, including each of Glyph's 2223 glyph
  instances, although they share fills; `simd` prepares and rasterizes
  each fill once per frame here, and the `prepare` column is not inside
  the `simd` columns. resvg's frame also strokes the stroked SVG
  entries, which the test kit expanded into fills before timing for
  `simd`.
- **Output.** None of the three computes the same bytes. Against `cpu`'s
  frame, the run 1 file records for `vello_cpu` a mean absolute
  difference of 0.32 per channel on the multi-app scenes (0.84 % of
  pixels with a channel more than 16 apart, largest 81) and at most 0.08
  on the corpus scenes; for resvg at most 0.20, with up to 0.69 % of
  pixels more than 16 apart. These are anti-aliasing and rounding
  differences, not missing content (see "The `vello_cpu` translation").
- **Threads.** `vello_cpu` at n > 1 uses n workers plus the calling
  thread; `simd` at n uses n. resvg is single-threaded.
- **Background load** affects the multithreaded columns most;
  `vello_cpu` at 8 workers is slower than at 4 on Glyph (1.43 against
  1.03 ms) in all five runs, and faster on Line and Paragraph.

Observations, without analysis: at 1 thread `vello_cpu` makes a whole
multi-app frame in 3.2 to 3.7 ms, against 3.7 to 5.0 ms for `simd`
without preparation (5.9 to 7.2 ms rounded, run 4) and 23 to 44 ms for
`cpu` (`rasterize_plus_render_us` of `cpu`'s whole-surface T16 render:
23.0 ms for Glyph in run 1, 44.2 ms for Paragraph rounded in run 4). At
their best thread counts `vello_cpu` (733 µs to 1.14 ms) is faster than
`simd` (1.67 to 3.62 ms; 2.04 to 3.99 ms rounded, run 4); `simd`'s
rasterize does not scale (table at "Rasterize does not scale"). `simd`'s
render from retained rasters at 8 threads (456 to 639 µs; 765 to 959 µs
rounded, run 4, in "How it scales to 2, 4 and 8 threads") is below
`vello_cpu`'s best frame on every multi-app scene. On Line rounded the
margin is narrow: `vello_cpu`'s best frame there (828 µs, at 8 workers)
takes 1.08 times as long as `simd`'s render (765 µs), and 1.06 times
against run 4's own `vello_cpu` row for that scene (810 µs). On the
small corpus scenes `vello_cpu` at 1 thread is the fastest of all (19 to
34 µs); resvg is between it and `simd`.

## The `vello_cpu` translation

`vello_cpu` from the Vello revision the workspace pins for
`vello_common`, without its text and PNG features, with its
`multithreading` feature, at its detected SIMD level, `OptimizeSpeed`
mode. Each frame is given to it from the scene through its own API:

- the background: a rectangle over the surface in the background colour
  (skipped when transparent);
- each instance: its fill's path, in path units, with a transform equal
  to the fill's transform followed by the instance's offset, its fill
  rule, and its colour with its opacity multiplied in, converted from
  premultiplied bytes to straight sRGB values in 0..1 (an instance whose
  colour or opacity is 0 is skipped);
- an instance's clip rectangle, as a pushed rectangle clip, only when it
  cuts into the instance's bounds (the test kit's conservative fill
  bounds moved by the offset);
- each group with opacity below 255 or a clip: a layer opened before its
  first instance and closed after its last, in the order R40 opens and
  closes groups, with the group's opacity and, for a clip, the clip
  fill's path, transform plus clip offset, and fill rule. Groups with
  opacity 255 and no clip open no layer.

Nothing in the timed scenes was left out: all eleven scenes translate.
Not translated, because the scenes have none: nothing. Differences in
meaning that remain: `vello_cpu` computes coverage and blending with its
own arithmetic (u8 pipeline), and a straight colour converted back from
premultiplied bytes can differ by rounding. The Glyph rounded frame was
written to PNG and compared by eye with `cpu`'s: same windows, text,
rounded corners and icons, no missing or misplaced content; the
difference figures above cover every scene.

## Forma

Forma is Fuchsia's CPU renderer (with its core, surpass), timed from a
copy of the Fuchsia tree's sources in `third_party/fuchsia/`. All
figures in this section are from `timing-run6.tsv`, one run, made on a
busier machine than the others (1-minute load average 5.8 at the start
and 4.9 at the end). The rows that run 6 shares with run 4 are within
8 % of it (0.96 to 1.08 times, the 404 rows above 300 µs), and a second
run, not kept, gave Forma's multi-app rows within 2 % of these.

Whole frame, median. Forma and `vello_cpu` by thread count (`vello_cpu`
best: its fastest of 1, 2, 4 and 8); `simd`: vector kernels, rasterize
plus whole-surface render at T16, without prepare.

| scene | Forma 1 | Forma 2 | Forma 4 | Forma 8 | `vello_cpu` 1 | `vello_cpu` best | `simd` 1 | `simd` 8 |
|---|---|---|---|---|---|---|---|---|
| multiapp Glyph | 13.92 ms | 7.50 ms | 4.18 ms | 2.71 ms | 3.29 ms | 1.04 ms | 3.75 ms | 1.75 ms |
| multiapp Line | 12.39 ms | 6.65 ms | 3.76 ms | 2.39 ms | 3.28 ms | 739 µs | 4.81 ms | 3.13 ms |
| multiapp Paragraph | 12.67 ms | 6.82 ms | 3.81 ms | 2.52 ms | 3.28 ms | 851 µs | 5.17 ms | 3.69 ms |
| multiapp Glyph rounded | 15.96 ms | 8.70 ms | 4.85 ms | 3.06 ms | 3.68 ms | 1.15 ms | 5.97 ms | 2.12 ms |
| multiapp Line rounded | 13.55 ms | 7.34 ms | 4.08 ms | 2.67 ms | 3.63 ms | 820 µs | 7.01 ms | 3.48 ms |
| multiapp Paragraph rounded | 13.81 ms | 7.49 ms | 4.16 ms | 2.79 ms | 3.67 ms | 906 µs | 7.35 ms | 4.08 ms |
| painting/fill/icc-color.svg | 128 µs | 87 µs | 70 µs | 147 µs | 19 µs | 19 µs | 79 µs | 101 µs |
| painting/fill-opacity/nested.svg | 149 µs | 124 µs | 91 µs | 152 µs | 27 µs | 27 µs | 111 µs | 120 µs |
| painting/stroke-dasharray/even-count.svg | 136 µs | 115 µs | 95 µs | 152 µs | 22 µs | 22 µs | 90 µs | 111 µs |
| painting/opacity/group-opacity.svg | 162 µs | 130 µs | 106 µs | 151 µs | 34 µs | 34 µs | 120 µs | 130 µs |
| painting/stroke/control-points-clamping-1.svg | 215 µs | 161 µs | 139 µs | 187 µs | 32 µs | 32 µs | 163 µs | 154 µs |

Observations, without analysis. On the multi-app scenes at 1 thread
Forma's frame takes 3.7 to 4.3 times as long as `vello_cpu`'s and 1.9
to 3.7 times as long as `simd`'s rasterize plus render. Forma scales
further than either: 4.9 to 5.2 times faster at 8 threads than at 1. At
8 threads it is faster than `simd`'s rasterize plus render on Line and
Paragraph, with and without rounded windows (2.39 against 3.13 ms on
Line), and slower on Glyph (2.71 against 1.75 ms); it stays 2.6 to 3.2
times behind `vello_cpu`'s best. `simd`'s rasterize does not scale
(table at "Rasterize does not scale"). Forma's time depends little on
the scene: Line, with 226 layers, takes 12.4 ms at 1 thread and Glyph,
with 2248, takes 13.9 ms. Where its time goes was not measured.

What is timed: one call of `forma::CpuRenderer::render`, the first
render of a composition built beforehand, on a new renderer, into a
zeroed buffer. It holds Forma's line and segment generation, its sort
and the painting of every tile; it does not hold path building (Forma
flattens curves when a path is put in a layer). Nothing from an earlier
frame is reused, so what Forma saves on a later frame, where it skips
tiles whose layers did not change, is not measured, as `simd`'s render
from retained rasters is not part of this table either. Each row's
thread count is the size of a rayon pool the program builds and runs
the measurement in; the program asserts that the measurement runs on a
thread of that pool, so that Forma's rayon parallel iterators and sort
run on its threads.

The translation is not exact, and the data file lists each
approximation. Forma has no groups: a group's opacity is multiplied
into its instances' alpha, and a group's clip is applied to each of its
instances. Forma blends in linear light and writes sRGB, where Spinext
blends the encoded values, so antialiased edges and translucent colours
differ. Against `cpu`'s frame the file records a mean absolute
difference of 1.6 per channel on the multi-app scenes, with 5.0 % of
pixels more than 16 apart in some channel (0.84 % for `vello_cpu`), and
on the corpus from none (icc-color) to 8.3 with 31 % of pixels
(group-opacity, where the folded group opacity lets the circles show
through each other).

## Not measured, and what rests on few runs

- Every figure outside "Forma" rests on five runs of two builds on a
  loaded machine: runs 1 to 3 before s3-5 and runs 4 and 5 after it, so
  the rounded-window render figures rest on two runs. The figures in
  "Forma" rest on one run of a third build. The single-thread figures
  agree within 5 % between runs; the multithreaded figures for the
  corpus scenes and for 32 × 32 damage do not (up to 90 %), and are
  quoted only with their spread.
- Not measured: where the 8-thread render time goes (inferred above, not
  separated); memory use of `simd`'s tiled rasters; frames after the
  first of a sequence (only single frames are timed); thread counts other
  than 1, 2, 4 and 8; the machine at rest; resvg on the multi-app
  scenes (they have no SVG file); `vello_cpu` with retained recordings or
  partial damage.
- A reviewer's measurement, under load (1-minute load average 70 to 76)
  and not from the data files: a variant of the NEON `close_row` that
  skips each 16-pixel block whose factors are all 0 or all 255 cut the
  1-thread render (whole damage, T16) by about 21 % for Glyph rounded
  and 23 % for Line rounded.
- The fresh target of each render may take its first page faults inside
  the timed region, for `cpu` and `simd` alike.
- `cpu`'s figures here are lower than in `spinext/reports/s2-timing.md`
  (19.4 against 36.8 ms for Glyph). `s2-timing.md` predates the clip
  milestone (design/005), since which a group of opacity 255 without a
  clip gets no buffer of its own (R48);
  `spinext/reports/clips-measurements.md` gives 20.5 ms for the same
  frame after that change.
- Runs 1 to 3 were made while the example was named `timing`, as
  `spinext-cpu`'s is; each went through `cargo run -p spinext-simd`,
  which builds and runs this crate's example. It is named `simd-timing`
  now so that the two do not write the same file under `target/`. A
  further run under the new name, made before run 4 and not kept,
  agreed with run 1 within 10 % on every row above 300 µs.

## Runs 1 to 3 and runs 4 and 5

Before s3-5, while a level with a per-pixel factor was open, every
instance of the window's group was composited by a per-pixel scalar
loop (choosing the receiving level for each pixel, then `source_color`
and `source_over` on one pixel) instead of the `blend_row` kernel,
whichever kernels the renderer was given. Runs 1 to 3 timed that code,
so their rounded-window render rows show it: in run 1, Glyph rounded
(whole, T16, vector) took 10.42 ms at 1 thread, a gain of 1.5× over the
scalar kernels' 15.43 ms, and 1.78 ms at 8 threads. With the scalar
kernels the rounded rows changed by 2 % (Glyph rounded, whole, 8
threads: 2.50 to 2.45 ms) to 8 % (Line rounded, window, 8 threads: 960
to 883 µs) between run 1 and run 4, since that loop did the same
per-pixel arithmetic and differed only in choosing the receiving level
pixel by pixel.

The render rows without window clips, which s3-5 did not change; render,
T16, median. The last column is run 4's median over run 1's.

| scene | damage | threads | kernels | run 1 | run 4 | run 5 | run 4 / run 1 |
|---|---|---|---|---|---|---|---|
| multiapp Glyph | whole | 1 | vector | 2.68 ms | 2.69 ms | 2.69 ms | 1.00 |
| multiapp Glyph | whole | 1 | scalar | 12.63 ms | 12.62 ms | 12.67 ms | 1.00 |
| multiapp Glyph | whole | 8 | vector | 639 µs | 638 µs | 648 µs | 1.00 |
| multiapp Glyph | whole | 8 | scalar | 2.10 ms | 2.11 ms | 2.11 ms | 1.01 |
| multiapp Glyph | window | 1 | vector | 1.08 ms | 1.10 ms | 1.09 ms | 1.02 |
| multiapp Glyph | window | 1 | scalar | 4.36 ms | 4.36 ms | 4.36 ms | 1.00 |
| multiapp Glyph | window | 8 | vector | 407 µs | 402 µs | 401 µs | 0.99 |
| multiapp Glyph | window | 8 | scalar | 938 µs | 945 µs | 941 µs | 1.01 |
| multiapp Line | whole | 1 | vector | 2.24 ms | 2.23 ms | 2.23 ms | 1.00 |
| multiapp Line | whole | 1 | scalar | 12.40 ms | 12.22 ms | 12.14 ms | 0.99 |
| multiapp Line | whole | 8 | vector | 459 µs | 453 µs | 462 µs | 0.99 |
| multiapp Line | whole | 8 | scalar | 1.92 ms | 1.90 ms | 1.90 ms | 0.99 |
| multiapp Line | window | 1 | vector | 845 µs | 845 µs | 845 µs | 1.00 |
| multiapp Line | window | 1 | scalar | 4.23 ms | 4.10 ms | 4.09 ms | 0.97 |
| multiapp Line | window | 8 | vector | 226 µs | 252 µs | 245 µs | 1.12 |
| multiapp Line | window | 8 | scalar | 779 µs | 750 µs | 754 µs | 0.96 |
| multiapp Paragraph | whole | 1 | vector | 2.23 ms | 2.23 ms | 2.23 ms | 1.00 |
| multiapp Paragraph | whole | 1 | scalar | 12.18 ms | 12.15 ms | 12.20 ms | 1.00 |
| multiapp Paragraph | whole | 8 | vector | 456 µs | 455 µs | 443 µs | 1.00 |
| multiapp Paragraph | whole | 8 | scalar | 1.88 ms | 1.93 ms | 1.87 ms | 1.02 |
| multiapp Paragraph | window | 1 | vector | 851 µs | 851 µs | 852 µs | 1.00 |
| multiapp Paragraph | window | 1 | scalar | 4.11 ms | 4.10 ms | 4.10 ms | 1.00 |
| multiapp Paragraph | window | 8 | vector | 239 µs | 248 µs | 243 µs | 1.04 |
| multiapp Paragraph | window | 8 | scalar | 769 µs | 763 µs | 764 µs | 0.99 |

They agree within 4 % of run 1, except Line, window damage, vector, 8
threads (252 µs against 226 µs), a row whose spread over runs 1 to 3
was already 10 %.
