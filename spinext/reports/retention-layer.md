# The demo on the retention layer (rl4): A/B against the commit before

Design: [design/015](../../design/015-spinext-retention-layer.md)
(approved, D-64; D-69), "What to measure"; method as
[design/009](../../design/009-spinext-timing-harness.md),
"Measurement method". Figures are **[M]** (measured here) or **[I]**
(inferred). Nothing was tuned after the runs.

## What was compared

- **A** `ad3043c` (the commit before rl3: the demo's own map, index
  and stale filter, fills prepared by the one-shot `prepare`), **B**
  `be753d1` (rl3: `spinext_retain::Layer`, misses prepared through
  the layer's reused `Preparer`). Both are after design/011's rs1.
- `compare --runs 16 --blocks bench`: the twenty bench blocks (Tiger
  and Paris at 1280×800 and 2048×2048; move, zoom, rotate, fracpan,
  and for Paris deep-move and deep-zoom), each without markers and
  sampled; 2026-12-18 15:13 to 16:04 PST, one 90 s pause at the start
  (load 4.13). Tables: [data/rl4](data/rl4/).
- A second run of `bench:paris-2048x2048` alone (16:04 to 16:28 PST,
  no pause), for the rows the first established slower and the two
  blocks its drift guard withheld (D-66):
  [data/rl4-paris2048-rerun](data/rl4-paris2048-rerun/).
- Judged (design/015): back-to-back `frame_wall`, `frame_cpu` and
  `prepare_wall` of the blocks without markers. GPU rows are reported,
  not judged.

## Result

**Zoom, rotate and fracpan frames are faster by 2 to 15% in
`frame_wall`, from 7 to 18% less `prepare_wall`; move frames do not
move; one block, Paris 2048×2048 deep-zoom, is about 2% slower in
`frame_cpu` and `prepare_wall`, in both runs.** [M]

First run, 540 rows: 80 established (77 faster, 3 slower), 181 not
established, 29 drift, 10 near zero, 240 probe. Medians of run
medians, µs, blocks without markers:

| Block | `frame_wall` A → B (ratio) | `prepare_wall` A → B (ratio) |
|---|---|---|
| tiger-1280x800 zoom | 2847.8 → 2738.5 (0.962) | 1030.0 → 929.3 (0.902) |
| tiger-1280x800 rotate | 2821.7 → 2734.5 (0.969) | 1030.0 → 928.2 (0.901) |
| tiger-1280x800 fracpan | 2779.7 → 2715.4 (0.977) | 996.7 → 895.4 (0.898) |
| tiger-2048x2048 zoom | 5754.2 → 5649.7 (0.982, not established) | 1433.5 → 1333.3 (0.930) |
| tiger-2048x2048 rotate | 5667.8 → 5582.5 (0.985, not established) | 1430.9 → 1327.7 (0.928) |
| tiger-2048x2048 fracpan | 5686.8 → 5583.0 (0.982, not established) | 1396.7 → 1294.9 (0.927) |
| paris-1280x800 zoom | 82958.8 → 71623.2 (0.863) | 62715.7 → 52432.7 (0.836) |
| paris-1280x800 rotate | 84344.1 → 72067.2 (0.854) | 64017.5 → 52665.2 (0.823) |
| paris-1280x800 fracpan | 83125.3 → 72363.2 (0.871) | 62654.5 → 52563.0 (0.839) |
| paris-2048x2048 zoom (second run) | 93941.7 → 83205.9 (0.886) | 64836.1 → 54116.2 (0.835) |
| paris-2048x2048 rotate | 94840.5 → 83968.4 (0.885) | 65615.8 → 54912.1 (0.837) |
| paris-2048x2048 fracpan (second run) | 93284.9 → 83489.5 (0.895) | 64279.0 → 54632.1 (0.850) |
| paris-1280x800 deep-zoom | 17517.2 → 17406.7 (0.994, not established) | 13009.5 → 12980.3 (0.998, not established) |
| paris-2048x2048 deep-zoom | 18335.0 → 18400.1 (1.004, not established) | 12916.6 → 13101.6 (1.014, not established) |
| paris-2048x2048 deep-zoom (second run) | 18075.8 → 18290.1 (1.012, not established) | 12725.9 → 13016.6 (1.023, established) |

The eight move and deep-move blocks: every `frame_wall` and
`frame_cpu` ratio between 0.987 and 1.001, none established; Paris
1280×800 move's `prepare_wall` 82.0 → 79.8 µs (0.973, established).

## The rows established slower

- First run: `gpu_cb_plain` of tiger-1280x800 fracpan without markers
  (1.033; a GPU row, not judged), and `frame_cpu` (1.021) and
  `prepare_wall` (1.021) of paris-2048x2048 deep-zoom, sampled. The
  same block without markers: 1.016 and 1.014, not established.
- Second run of paris-2048x2048: deep-zoom without markers,
  `frame_cpu` 12947.3 → 13230.7 (1.022) and `prepare_wall` 12725.9 →
  13016.6 (1.023), established; sampled, `prepare_wall` 1.021
  established. `frame_wall` 1.012 and 1.014, not established. So the
  verdict repeats (D-66), on a judged row: design/015's criterion
  ("no such row is established slower") is not met for this one
  block, by about 0.29 ms of 12.7 ms.
- The block's GPU rows did not move in either run (second run:
  `gpu_cb_plain` 4174.3 → 4190.6, 1.004; sampled `gpu_cb` 0.996,
  `place` 0.999, `composite` 0.994; none established), and
  `frame_cpu`'s increase (0.28 ms) is `prepare_wall`'s (0.29 ms): the
  slowdown is CPU only, in preparation. [M]
- Kept by the owner's decision (D-75), the diagnosis to come with
  the next timing run on these blocks.
- Not explained. Deep-zoom fills are mostly clipped, prepared by the
  clipper, which the migration did not change and which does not use
  the `Preparer`; the same kind at 1280×800 shows 0.998. Whether the
  cause is the layer's path for clipped fills or the placement of
  unchanged code in the new binary is not known. [I]

## What the result is and is not

- The gain is the reused `Preparer`'s (design/011: 1.5× on Line and
  Paragraph, 2.3× on Glyph for `prepare` alone), reached by the demo
  through the layer; design/015 expected no gain from the layer
  itself, and none is shown apart from it. [I]
- A Paris zoom frame at 1280×800 is 71.6 ms of which 52.4 ms is
  preparation and 57.6 ms CPU; `frame_wall` less `frame_cpu` is about
  14 ms in which the CPU does not compute. [M] How much of that is a
  wait for the GPU that design/014's tl4 and tl5 would remove is not
  measured here. [I]
- Paris 2048×2048 zoom and fracpan without markers were withheld by
  the drift guard in the first run (ratios 0.887 and 0.892) and
  established in the second.

Committed tables hold the count of GPU clients and whether the
harness was frontmost, and no process name (D-41; checked: 0
occurrences of 134 names in the 10 exported files).

## rl5 as a reorder (D-80): measured, slower in CPU time, reverted

rl5 moved the release of a frame's stale rasters from after the
frame's wait to before it, in the demo's window and the bench blocks
(`c9f113f`). Tables: `spinext/reports/data/rl5-bench/` (A `cb1fbf0`,
B `c9f113f`; `compare --runs 16 --blocks bench`, 2026-12-18 22:29:21
to 23:24:40 PST, one 90 s pause at the start) and
`spinext/reports/data/rl5-bench-rerun/` (the same builds, `--runs 8
--blocks bench:tiger-1280x800,bench:paris-1280x800`, 23:26:16 to
23:38:11 PST). No agent and no other command of ours ran.

**Result: no frame got shorter, and every frame that releases
rasters costs more CPU time: 7 to 11% on Tiger, 32 to 36% on Paris
at 1280 × 800, 46 to 56% on Paris at 2048 × 2048. The reorder is
reverted (`ebdc858`).**

Without markers, µs, medians of run medians, A → B (B over A):

| block | `frame_wall` | `frame_cpu` | `prepare_wall` (build + release) | GPU command buffer in B |
|---|---|---|---|---|
| tiger 1280 × 800 zoom | 2,736 → 2,735 (0.999) | 1,038 → 1,149 (1.107) | 940 → 1,045 (1.111) | 1,400 |
| tiger 1280 × 800 rotate | 2,737 → 2,727 (0.996) | 1,038 → 1,147 (1.106) | 940 → 1,044 (1.110) | 1,397 |
| tiger 1280 × 800 fracpan | 2,729 → 2,733 (1.001) | 1,001 → 1,110 (1.108) | 904 → 1,007 (1.114) | 1,450 |
| tiger 2048² zoom | 5,179 → 5,183 (1.001) | 1,521 → 1,625 (1.068) | 1,346 → 1,445 (1.073) | 3,357 |
| tiger 2048² rotate | 5,149 → 5,169 (1.004) | 1,512 → 1,622 (1.073) | 1,339 → 1,443 (1.077) | 3,355 |
| tiger 2048² fracpan | 5,132 → 5,166 (1.007) | 1,479 → 1,584 (1.071) | 1,307 → 1,405 (1.075) | 3,393 |
| paris 1280 × 800 zoom | 74,810 → 74,950 (1.002) | 56,739 → 74,951 (1.321) | 51,568 → 69,844 (1.354) | 17,309 |
| paris 1280 × 800 rotate | 74,783 → 74,910 (1.002) | 56,912 → 74,879 (1.316) | 51,830 → 69,751 (1.346) | 17,162 |
| paris 1280 × 800 fracpan | 74,867 → 74,951 (1.001) | 56,399 → 74,944 (1.329) | 51,256 → 69,845 (1.363) | 17,365 |
| paris 2048² zoom | 86,466 → 86,132 (0.996) | 59,161 → 86,125 (1.456) | 53,810 → 80,810 (1.502) | 25,846 |
| paris 2048² rotate | 88,736 → 88,803 (1.001) | 59,335 → 88,804 (1.497) | 54,034 → 83,590 (1.547) | 27,151 |
| paris 2048² fracpan | 87,178 → 88,896 (1.020) | 58,995 → 88,899 (1.507) | 53,637 → 83,700 (1.560) | 26,403 |

Verdicts: the `frame_cpu` and `prepare_wall` rows are established
slower except in the four Paris blocks withheld for drift (1280 ×
800 zoom, 2048² zoom and fracpan without markers; their intervals
are as far from 1 as the others'). No `frame_wall` row is
established either way. The move, deep-move and deep-zoom blocks
are unchanged (they release few rasters or none [I]). The repeat gives
the same ratios (Tiger 1.105 to 1.114, Paris 1.315 to 1.360, every
interval above 1.29 on Paris and 1.10 on Tiger); at 8 runs a side
the harness labels every row "not enough runs", so the repeat is in
the numbers, not in a verdict (D-66).

### Why

- **A release made while a command buffer is in flight costs about
  0.55 µs more than one made when none is** [I from three sizes].
  Tiger releases 182 rasters a frame: 105 µs more at 1280 × 800
  (0.58 µs each), 99 µs more at 2048² (0.54). Paris releases up to
  50,620: at 0.55 µs that is 28 ms, more than the GPU's 17 ms at
  1280 × 800, so the release runs slowly until the GPU finishes and
  quickly after: 18.3 ms more, the GPU's time plus about 1 ms. At
  2048² the GPU takes 26 to 27 ms and the release 27 to 30 ms more.
  In B `frame_cpu` equals `frame_wall` on Paris to within 0.05%:
  the thread works through the whole of the GPU's time.
- **The code** [read, not profiled]: `release` (`renderer.rs`) is a
  fold point on every call: it polls the timeline, and the poll asks
  the oldest in-flight command buffer for its status. With nothing
  in flight the poll has nothing to ask. The stale rasters here are
  all learned and nothing is pending, so the poll changes nothing
  that this release needs.
- **Nothing to gain on the wall either way here.** With the release
  overlapping the GPU entirely (Paris), `frame_wall` is unchanged,
  so the release after the wait costs too little to see: the caller
  waits for each frame, and the reorder only moves work under a
  wait that was happening anyway.
- The same cost explains the gap 2 test's failure un-ignored
  (`gpu_gap2_releases_across_a_compaction`): its 4,000 releases take
  2.5 to 3.8 ms, 0.63 to 0.95 µs each, and the render completes
  within that.

### What follows

- design/014's rule is that a held, learned raster folds at once and
  that pending releases fold at the next release. A release with no
  pending release and a learned raster has nothing to learn from a
  poll; skipping it there is within that rule. Not built.
- A release with something pending still polls per call; a caller
  releasing many unlearned rasters in flight pays 0.55 µs each. A
  release of many ids at once would poll once (an API change, not
  designed).
- Process names: 102 and 76 names in the two runs' local files, 5
  exported files each, 0 occurrences; no samples file exported.

## The deep-zoom slowdown of rl3 (D-75): gone two builds later, the layer unchanged

D-75 kept rl3 with `prepare_wall` on Paris 2048² deep-zoom about 2%
slower (12.73 to 13.02 ms), and owed a diagnosis: a cost in the
layer's handling of clipped fills, or code placement. The later
runs answer it without timing the clipper alone:

| run | A | B | `prepare_wall` without markers, µs | B over A |
|---|---|---|---|---|
| `tl5-bench` | `be753d1` (rl3) | `f2b51cc` (tl5) | 13,243 → 12,765 | 0.964 [0.948, 0.994], established |
| `rl5-bench` | `cb1fbf0` (p3-4) | `c9f113f` (rl5) | 12,875 → 12,760 | 0.991 [0.978, 1.000], not established |

Between `be753d1` and `f2b51cc` nothing changed in the demo
(`spinext-timing/src/demo`) or in the retention layer's sources
(`spinext-retain`: one test file); `spinext-core` gained `flat.rs`
and error variants, and two functions of `prepare.rs` became
`pub(crate)`. The time is back at the figure from before rl3 with
the layer's handling of clipped fills as rl3 left it, so that
handling is not what cost the 2% [I]. What moved it both times is
not measured; code placement or inlining in `prepare` fits, since
the build's only changes near that path were of that kind. The
clipper was not timed alone.

## The reorder again, after tl6 (D-81): no CPU cost left on zoom, no gain, reverted

Tables: `spinext/reports/data/rl5b-bench/` and
`rl5b-bench-rerun/`. A is `65cb67e` (tl6: a release polls, learns
and folds only with a pending release or an unlearned raster); B
is `e5de066` (tl6, the reorder, and the gap 2 test switched on).
`--runs 16 --blocks bench`, 2026-12-19 07:35:12 to 08:24:05 PST;
repeat `--runs 16 --blocks
bench:tiger-1280x800,bench:paris-2048x2048`, 08:24:42 to 08:50:25
PST. One 90 s pause in the first run; nothing else of ours ran.

- **tl6 removed the cost that sank the reorder.** Paris zoom,
  rotate and fracpan `frame_cpu`, B over A: 1.006 to 1.012 (drift
  or not established), where the reorder without tl6 gave 1.32 to
  1.56. Tiger 2048² within 1% on every row.
- **The reorder gains nothing here.** No `frame_wall` row is
  established faster in either run; Paris zoom `frame_wall` 0.996
  to 1.001. The demo waits for each frame, so a release moved
  under that wait saves no wall time.
- **One cost repeats: Paris 2048² deep-zoom, about 2% of CPU
  time.** First run: `frame_cpu` 1.021 [1.010, 1.034] and
  `prepare_wall` 1.021 [1.010, 1.034], established slower. Repeat:
  `prepare_wall` 1.018 [1.010, 1.028] (12,615 to 12,842 µs; the
  harness says not established on this row and established, 1.020
  [1.014, 1.031], on the sampled block's), `frame_wall` 1.013
  [1.007, 1.020]. Cause not investigated; a pending release while
  a compaction is in flight makes every release poll, and the
  deep-zoom block churns most [I].
- **The Tiger 1280 × 800 rows did not repeat.** First run: zoom
  `frame_wall` 1.030 [1.017, 1.045] and `gpu_cb_plain` 1.050,
  established slower. Repeat: 1.000 [0.999, 1.001] and 0.998.
- **Outcome.** By the rule agreed for this step (kept if not
  slower; D-66's repeat), the reorder is reverted (`d1d957f`); tl6
  stays; `gpu_gap2_releases_across_a_compaction` stays switched on
  (it does not depend on the window's order and passes: 360 passed,
  0 failed, 0 ignored on `spinext-timing` and `spinext-retain`
  with the GPU).
- **To bring the reorder back** (D-82: it stays out for now, for
  a caller that does not wait per frame): `git cherry-pick c27f34a`
  on `spinext`; tl6, which it needs to be cheap, is in.
- Process names: 99 and 90 names in the runs' local files, 5
  exported files each, 0 occurrences; no samples file exported.
