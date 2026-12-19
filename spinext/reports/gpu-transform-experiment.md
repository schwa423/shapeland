# The experiment before design/017's build (step g0)

Design: [design/017](../../design/017-spinext-gpu-transform.md)
(Draft), "The experiment before the build". Figures are [M]
measured here or [I] inferred. Counts: `spinext-timing flat-counts`
of build `df1cc35` (CPU only; table
`spinext/reports/data/g0-counts/counts.tsv`; the per-path run
counts are not committed). Timing: tables
`spinext/reports/data/g0-chains/`, binary `df1cc35` as both sides
of `compare --name g0-chains --runs 8 --blocks flat-frame-chains`,
16 runs, 2026-12-19 14:14:40 to 14:26:51 PST, machine freed by the
owner, nothing else of ours running; ratios are medians of the 16
per-run ratios with a bootstrap 95% interval. The frames of `metal`
with second-preparation fills are in
[second-preparation.md](second-preparation.md), "`metal`: whole
frames from `place` against `prepare`".

## The bounds hold, and what they cost in chains

No fill of the corpus (665 scenes), Tiger or Paris has more pieces
than P or P', or more items than I. The run count R by the sweep
equals R by brute force on every path [M].

| scene, view A | Σ n | pieces today | Σ P | Σ P' | chains: today / P / P' |
|---|---|---|---|---|---|
| Tiger 1280 × 800 | 69,751 | 198,835 | 352,017 | 214,829 | 1 / 1 / 1 |
| Tiger 2048² | 96,094 | 439,393 | 648,353 | 456,873 | 1 / 1 / 1 |
| Paris 1280 × 800 | 1,277,120 | 3,050,806 | 5,898,003 | 4,124,142 | 2 / 3 / 2 |
| Paris 2048² | 1,447,073 | 6,053,386 | 9,268,210 | 7,146,023 | 3 / 5 / 4 |

("Pieces today" is the bound `walk_box` gives from the segments,
which sizes today's chains; SPEC R25's exact count is lower and is
in the table file. Items: actual 66 k to 1.55 M against Σ I 97 k to
2.32 M. The corpus cuts 662 chains under each count: one a scene
but for three.)

- Paris already needs 2 chains at 1280 × 800 and 3 at 2048² today.
  P adds 1 and 2; P' adds 0 and 1.
- **One more chain costs about 0.3 ms**: Paris 1280 × 800, 2 to 3
  chains, `frame_wall` 37,737 to 38,030 µs, 1.0073 [1.0069,
  1.0092], `gpu_cb_plain` 1.022; Tiger, 1 to 2 chains, 2,698 to
  2,957 µs, 1.095 [1.094, 1.099], `gpu_cb_plain` 1.160 [M]. Tiger
  needs no extra chain under either bound.
- **R is dear to compute**: the sweep takes 46.7 ms on Paris's
  paths against 23.3 ms for `flatten` (36.6 ns a stored segment),
  and 2.8 to 3.0 times `flatten` on Tiger [M, one informal
  timing]. design/017 Q4 put the threshold for P' at a tenth of
  `flatten`.
- Largest per-fill ratio of bound to actual: P 10.5 to 11.5 on
  Paris, 2.2 to 3.5 on Tiger; P' 7.1 to 11.5 and 1.3 to 1.7.

## Boxes, culling, levels

- Place-item candidates from the corner box are within 2 of those
  from `walk_box`'s box at the zoom views; at the rotate view B
  they are 1.8% (Paris 1280 × 800), 2.5% (Paris 2048²), 4.7% and
  6.0% (Tiger) more.
- At views A and B every fill is in view, so no fill is kept by
  the control box that `transformed_box` culls; no G3 refusal at
  the rotate views.
- ‖L‖_F of views A and B and the level: Tiger 1280 × 800 5.657 and
  5.713 (8); Tiger 2048² 14.48 and 14.63 (16); Paris 1280 × 800
  1.065 and 1.076 (2); Paris 2048² 2.633 and 2.659 (4). No bench
  view pair crosses a level: no existing block times a crossing.

## What the design's text left open (chosen here, to settle there)

- The corpus has no placement: the testkit's R19b adapter was used
  (level from the fill's own transform, t = 0).
- "Actual pieces" is taken as `walk_box`'s bound, which sizes
  today's chains; R25's exact count is reported beside it.

Process names: 76 names in the timing run's local files, 8
exported files, 0 occurrences; no samples file exported.
