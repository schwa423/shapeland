# The second preparation: measurements (design/016)

**Whole frames (below): on `simd` a transform-change frame is 1.7
to 3.1% shorter with the second preparation; on `cpu` it is 0.7 to
6.1% longer. The cheaper preparation is a small part of these
frames, and rasterizing the extra segments takes most of it back
(`simd`) or more than all of it (`cpu`).**

**The preparation alone (step p3-4's units, CPU only): with a path's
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

## Whole frames on `cpu` and `simd` (step p3-5a)

Tables: `spinext/reports/data/p35-frame/`; ratios by
`frame_ratio.py` there, from the run medians in the samples files.
Binary `2b2c113` as both sides of `compare --name p35-frame --runs
16 --blocks flat-frame`: 32 runs, 2026-12-19 00:39:30 to 01:20:49
PST, one 90 s pause at the start (load average 4.49); no agent and
no other command of ours ran.

A timed frame is one transform-change frame of the scene at 1280 ×
800, the whole frame alternating between scales 1.0 and 1.1:
prepare every fill (`frame-prepare:` by `prepare`; `frame-flat:` by
`place` and `transform_flat` on paths flattened at setup, level 2),
`rasterize_all`, render the whole surface, release the rasters.
`cpu` 181 timed frames, `simd` 241; `simd`'s default is 10 threads
here. No fill was refused.

`frame_wall`, µs (medians of the 32 run medians), flat over prepare
as the per-run median [95% bootstrap interval]:

| scene | renderer | `prepare` | flat | flat over prepare | difference |
|---|---|---|---|---|---|
| Glyph | `cpu` | 25,161 | 25,310 | 1.0067 [1.0039, 1.0099] | +149 |
| Glyph | `simd` 1 thread | 4,338 | 4,258 | 0.9807 [0.9793, 0.9825] | −80 |
| Glyph | `simd` 10 threads | 2,517 | 2,442 | 0.9742 [0.9667, 0.9790] | −74 |
| Line | `cpu` | 41,028 | 43,432 | 1.0580 [1.0572, 1.0605] | +2,403 |
| Line | `simd` 1 thread | 6,105 | 5,984 | 0.9806 [0.9797, 0.9813] | −121 |
| Line | `simd` 10 threads | 4,401 | 4,284 | 0.9738 [0.9725, 0.9779] | −117 |
| Paragraph | `cpu` | 42,739 | 45,321 | 1.0605 [1.0598, 1.0624] | +2,582 |
| Paragraph | `simd` 1 thread | 6,561 | 6,450 | 0.9827 [0.9816, 0.9842] | −111 |
| Paragraph | `simd` 10 threads | 5,106 | 4,948 | 0.9688 [0.9680, 0.9723] | −158 |

The parts, flat over prepare (difference in µs):

| scene | renderer | `prepare_wall` | `rasterize_wall` | `render_wall` |
|---|---|---|---|---|
| Glyph | `cpu` | 0.251 (−141) | 1.094 (+366) | 0.997 (−51) |
| Glyph | `simd` 1 thread | 0.246 (−138) | 1.049 (+58) | 0.999 (−2) |
| Glyph | `simd` 10 threads | 0.252 (−146) | 1.053 (+72) | 1.002 (+5) |
| Line | `cpu` | 0.316 (−464) | 1.156 (+2,829) | 0.995 (−60) |
| Line | `simd` 1 thread | 0.315 (−459) | 1.116 (+341) | 0.999 (−2) |
| Line | `simd` 10 threads | 0.320 (−475) | 1.123 (+368) | 1.000 (+1) |
| Paragraph | `cpu` | 0.322 (−476) | 1.154 (+3,048) | 0.998 (−53) |
| Paragraph | `simd` 1 thread | 0.324 (−470) | 1.108 (+368) | 0.998 (−3) |
| Paragraph | `simd` 10 threads | 0.335 (−493) | 1.089 (+338) | 1.001 (0) |

`release_wall` is within 2% (under 4 µs) everywhere.

- **The preparation** repeats p3-4's ratios inside a frame (0.25 to
  0.33).
- **Rasterizing** 1.33 to 1.39 times the segments costs 5 to 12%
  more on `simd` and 9 to 16% more on `cpu`: less than in
  proportion, the same area being covered by shorter segments.
- **Rendering** does not change: it works on the rasters.
- **The frame.** `prepare` is 4 to 16% of a `simd` frame and under
  2% of a `cpu` frame here, so its saving is small against the
  frame, and on `cpu` the rasterizer's extra work is about six times
  it on Line and Paragraph.
- `frame_cpu` follows `frame_wall` except on `simd` at 10 threads,
  where it is the measuring thread's share only (Paragraph 0.884).
- **The picture.** On `cpu`, 20,219 of 1,024,000 pixels differ
  between the two preparations at scale 1.0 (the three scenes draw
  the same picture) and 18,741 to 19,839 at scale 1.1. Both are
  within R36's bound by the conformance checks (p3-3); by how much
  a pixel differs was not recorded.
- **The A/A check:** 216 rows, 108 of them probes; 84 not
  established, 0 established, 24 withheld for drift (4 blocks).
- **Process names:** 93 names in the run's local files, 6 exported
  files, 0 occurrences; no samples file exported.

### What this says and does not say

- For these three text scenes on the CPU renderers, the second
  preparation is worth 2 to 3% of a transform-change frame on
  `simd` and costs up to 6% on `cpu`.
- It does not say what it is worth where preparation dominates the
  frame: the demo's Paris zoom frames spend about 51 of 75 ms in
  the build (`spinext/reports/retention-layer.md`), on `metal`.
  Paris is mostly straight lines and is clipped when zoomed, so
  neither p3-4's ratio nor this section's carries over; not
  measured.
- `metal` was not timed with R19b fills (design/016 names `cpu` and
  `simd`).

## The A/A check of the p3-4 run

The same binary on both sides: 72 rows compared, 54 of them probes;
of the 18 others 0 established faster, 0 established slower, 18 not
established, none withheld for drift. Interval hi over lo of the 18
rows: median 1.0043, all under 1.05.

## Process names in the p3-4 run

104 names in the run's local files. One of them occurs 66 times in
the exported tables: it is the harness binary's own file name, the
commit's short hash, and every occurrence is the commit hash in the
`build` and `commit` columns and one comment line. No other name
occurs; no samples file was exported. The harness's own process was
listed among the GPU clients at the end of 4 of the 64 observations,
so those counts are one too high (a harness binary named by its
commit is not recognized as the harness; not fixed).

## Not measured

- A frame with R19b fills on `metal`; `place` on the demo's scenes
  (Tiger, Paris); mixed frames' time.
- Transforms other than two scales of the identity; refusals in the
  timed region (none arose).
- `flatten` at other levels; why `flatten` costs 13.8 ns a segment.
- More than one thread.

## The demo's scenes: Tiger and Paris at the zoom block's views (step p3-6, D-81)

Tables: `spinext/reports/data/p36-flat-bench/`; ratios by
`ratio.py` there. Binary `ad5649f` as both sides of `compare --name
p36-flat-bench --runs 8 --blocks flat-bench`: 16 runs, 2026-12-19
06:45:53 to 07:01:07 PST, one 90 s pause at the start; no agent and
no other command of ours ran. At 8 runs a side the harness gives
no A/A verdict ("not enough runs").

The fills and transforms are those the demo's zoom frame prepares
(views A and B of `BenchKind::Zoom`, as `build_frame_guarded`
places them; the first preparation's output is checked bit for bit
against the stage's own batch at setup). Frames alternate A and B.
No fill is clipped, refused or failed at these views. One thread.

`prepare_wall`, µs (medians of the 16 run medians):

| scene | fills | `prepare` | `place` | place over prepare [95% interval] | `flatten`, once | stored segments over `prepare`'s |
|---|---|---|---|---|---|---|
| Tiger 1280 × 800 | 182 | 332.5 | 132.0 | 0.397 [0.396, 0.398] | 724 | 1.49 (level 8) |
| Tiger 2048² | 182 | 477.8 | 182.8 | 0.382 [0.382, 0.383] | 933 | 1.31 (level 16) |
| Paris 1280 × 800 | 50,620 | 13,256 | 4,572 | 0.345 [0.344, 0.347] | 22,340 | 1.16 (level 2) |
| Paris 2048² | 50,620 | 13,691 | 4,916 | 0.358 [0.357, 0.360] | 24,160 | 1.18 (level 4) |

(Segment factors from the builder's items: stored 69,751 / 96,094 /
1,277,120 / 1,447,073 against `prepare`'s 46,670 / 73,164 /
1,096,346 / 1,224,006 at view A.)

- **Against the frame.** The demo's Paris zoom frame takes 74.8 ms
  at 1280 × 800 and 86.5 ms at 2048², of which the build and the
  release are 51.6 and 53.8 ms (`rl5-bench`, build A). `prepare` is
  13.3 and 13.7 ms of that: a quarter of the build. `place` would
  save 8.7 and 8.8 ms a frame, 12% and 10% of the frame, before
  what 16 to 18% more segments cost in `rasterize_all` and on the
  GPU (not measured). Tiger: 0.20 of 2.73 ms and 0.30 of 5.18 ms
  (7% and 6%), with 31 to 49% more segments.
- **Three quarters of the Paris build is not `prepare`**: about 38
  ms at 1280 × 800 is the rest of the build (the per-instance pass,
  the retention layer's requests and commit, `rasterize_all` and
  its walks) and the release. Which of them, at this build, is not
  measured; `paris-profile.md` is of an older build.
- Tiger at 1280 × 800 (`simd`): 38,388 and 38,617 of 1,024,000
  pixels differ between the two preparations.
- Process names: 80 names in the run's local files, 6 exported
  files, 0 occurrences; no samples file exported.

## `metal`: whole frames from `place` against `prepare` (step u1)

Tables: `spinext/reports/data/u1-flat-metal/`; ratios by
`pair_ratio.py` there (`... RUN_DIR flat-metal`). Binary `9d9c32f`
as both sides of `compare --name u1-flat-metal --runs 8 --blocks
flat-frame-metal`: 16 runs, 2026-12-19 13:18:13 to 13:32:43 PST,
machine freed by the owner, nothing else of ours running; no
harness verdict at 8 runs a side. A timed frame prepares every fill
(the text scenes at alternating scales as `flat-frame`; Tiger and
Paris at the zoom block's views as `flat-bench`), `rasterize_all`,
renders the whole surface in place on `metal` at T16, waits,
releases. `metal`'s frame equals `simd`'s byte for byte from each
preparation's fills (checked before timing). The demo's stage is
not in these frames (no culling pass, no retention layer).

Flat (`place`, `transform_flat`) over `prepare`, medians of 16
per-run ratios [M]; µs:

| scene | `frame_wall` prepare to flat | ratio | `prepare_wall` | `rasterize_wall` | `gpu_cb_plain` ratio |
|---|---|---|---|---|---|
| Glyph | 1,858 to 1,768 | 0.952 [0.949, 0.954] | 174 to 43 | 131 to 172 | 0.998 |
| Line | 3,431 to 3,346 | 0.975 [0.972, 0.977] | 660 to 211 | 718 to 988 | 1.050 |
| Paragraph | 3,570 to 3,461 | 0.968 [0.967, 0.970] | 686 to 223 | 759 to 1,045 | 1.040 |
| Tiger 1280 × 800 | 2,551 to 2,691 | **1.053** [1.048, 1.056] | 347 to 134 | 449 to 656 | 1.094 |
| Paris 1280 × 800 | 44,359 to 37,585 | **0.848** [0.846, 0.849] | 13,212 to 4,705 | 12,814 to 14,557 | 0.983 |

- **Paris gains 6.8 ms a frame (15%)**: `prepare` falls by 8.5 ms,
  queueing 16% more segments costs 1.7 ms, the GPU's time is
  unchanged (0.983).
- **Tiger loses 0.14 ms (5%)**: `prepare` falls by 0.21 ms, but 49%
  more segments cost 0.21 ms in `rasterize_all` and 0.13 ms on the
  GPU (1.094). Tiger's level is 8 at this size: its curves are
  flattened for a scale up to 8 and drawn at about 5.
- **The text scenes gain 2.5 to 5%**, less than the CPU alone
  saves, since `rasterize_all` pays for 33 to 39% more segments.
- So the CPU-side second preparation pays where segments are
  already short (Paris, 16% more) and not where a level's range
  costs many more segments (Tiger). design/017 removes
  `rasterize_all`'s walk for these fills, which is the cost that
  grows here; the GPU's own cost of the extra segments (Tiger's
  +0.13 ms) stays.
- Process names: 78 names in the run's local files, 6 exported
  files, 0 occurrences; no samples file exported.
