# s4f2-reference

`stage_timing` runs made on 2026-12-17 after the review's second round
of fixes (steps s4-f13 and s4-f14), to check that the clamps on the
rasterize kernels' loop lengths cost nothing measurable, and then to
tell a regression from the machine's state when many rows came out
slower than in `../s4f-reference/stages.tsv` (the reference below).

## Files

- `stages.tsv`, `stages-repeat.tsv`: two runs at the fixed revision
  (`f7f110a`'s code).
- `ab-old1.tsv`, `ab-new1.tsv`, `ab-old2.tsv`, `ab-new2.tsv`: the binary
  built from `4cd058e` (old: before those fixes) and the binary at the
  fixed revision (new), run in that order right after two release
  builds (load average 6.9 before the first pair, 4.8 before the
  second).
- `balanced-summary.tsv`: one row per run of two later comparisons made
  on a settled machine (load average 1.3 to 1.6), each run about 17 s.
  Series `r`: new and old alternated in a balanced order, 16 runs each.
  Series `t`: old, mid (`bc4335e`: after s4-f13, before s4-f14's
  clamps) and new in the order old, mid, new, new, mid, old, ten times,
  20 runs each. Per run: each scene's flush sum (the rasterize chain),
  which scenes were slow, and how many rows exceeded 1.25 times the
  reference.
- `balanced-medians.tsv`: per row, the median over each binary's runs in
  each series. The 92 runs' own files were not kept.

## What they show

**The fixes add no steady cost.** Over the medians of 20 runs (series
`t`), new divided by old is 0.986 to 1.028 on the flush rows (median
1.001) and has median 0.999 over all rows; mid divided by old is 0.979
to 1.019 on the flush rows. Series `r` agrees (flush rows 0.994 to
1.029, median 1.003).

**Any one run has slow rows, whichever binary made it.** A row is at
its reference value or above it by a factor that ranges from about 1.3
to 3.3: in the balanced runs a quarter of all rows exceed 1.25 times
the reference, and of those the middle nine tenths lie between 1.37 and
2.75. In the first six files 25 to 61 of 121 rows exceed 1.25 times, 8
to 24 of them at or below 1.9. Which rows are slow differs from run to
run. They are mostly rows of small or retained frames, but not only:
the full-redraw command buffer is at 1.5 to 1.8 times in three of those
six files. One row is not part of this: the two-corner-tiles composite
frame on Glyph rounded sits at 1.43 to 1.59 times the reference in
every file here and at 1.49 to 1.54 in the medians of 20, for all three
binaries, so it is the reference's value for that row that is the
unusual one.

**A scene's whole rasterize chain is sometimes slow**, every stage
together, by a factor of 1.6 to 2.8 where it happened (its flush sum
above 1.4 times the reference). In the first six files this happened only in the two new
runs (`ab-new1`: Glyph rounded at 1235 µs against 524, and the
worst-case scene at 843 against 306; `ab-new2`: Glyph rounded at 1304),
which is why the balanced runs were made. Runs with at least one slow
scene, by binary:

| | old | mid | new |
|---|---|---|---|
| first two pairs (old ran first) | 0 of 2 | | 2 of 2 |
| series `r` | 1 of 16 | | 5 of 16 |
| series `t` | 2 of 20 | 4 of 20 | 4 of 20 |

All three binaries enter the state, and mid, which has no clamp and
whose kernels differ from old's by a comment, enters it as often as new
in series `t`, so the clamps are not what provokes it. Whether the
binaries after the fixes enter it more often than the one before is not
established: over the balanced runs it is 3 of 36 for old against 9 of
36 for new, a split that chance gives about one time in 18 (one-sided).
The slow stages include ones the fixes did not touch (init, count, emit
and sort). The cause is not known; neither the GPU's clock state nor
its other clients were recorded.

## Reading later runs against these

A single run's row at 1.3 to 3.3 times an earlier value is not evidence
of a regression. Compare medians over alternated runs of both binaries.
