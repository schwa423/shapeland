# s4f2-reference

`stage_timing` runs made on 2026-12-17 after the review's second round of
fixes, to check that the clamps on the rasterize kernels' loop lengths
cost nothing measurable, and then to tell a regression from the machine's
state when many rows unrelated to those kernels came out slower.

- `stages.tsv`, `stages-repeat.tsv`: two runs at the fixed revision
  (`f7f110a`'s code).
- `ab-old1.tsv`, `ab-new1.tsv`, `ab-old2.tsv`, `ab-new2.tsv`: the binary
  built from `4cd058e` (before those fixes) and the binary at the fixed
  revision, run alternately in that order, one after another, right
  after two release builds (load average 6.9 before the first pair, 4.8
  before the second).

What they show. The flush rows (the rasterize chain) agree with
`../s4f-reference/stages.tsv` in all six files (Glyph sum 519 to 533 µs
against 532). Rows of small or retained frames are bimodal in every file,
old binary and new alike: a row is either at its `s4f-reference` value or
about 2 to 2.7 times it, and which rows are slow differs from run to run
(the retained whole-surface Glyph command buffer: 898, 1832, 885, 880 µs
in the four alternating runs). Over all rows the new binary's time
divided by the old binary's has median 1.018. The slow rows are
therefore the machine's state, not the fixes; the cause is not
established.
