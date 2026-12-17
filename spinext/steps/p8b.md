# p8b: the performance report restated on the final run

Read `spinext/steps/README.md` (binding where it applies; you
write a report, no code), `spinext/reports/s4-metal-performance.md`
(the report as it stands, on the run in
`spinext/reports/data/p8-reference/`), `spinext/steps/p9.md` (what
changed after that run: `queue_fill` no longer walks pieces on the
CPU; `copy_damaged` copies contiguous spans), the Goals sections of
`design/007-spinext-metal-performance.md` and
`design/008-spinext-emit-items.md`, and the new full run's data
`spinext/reports/data/p9-reference/reference-timing.tsv` (commit
and conditions in its header; machine idle, load 1.5 at the end).

Rewrite the report in place so that it states the renderer as it is
at the p9 run, as one coherent document (it does not narrate its
own revisions; where a figure comes from the p8 run because it was
not remeasured, say so at the figure: the per-stage GPU tables, the
emit diagnosis, the composite decomposition, the copy loop's
isolated timings):

- every goal of both designs, met or not, per scene, at both
  cadences, against the reference at that cadence (the faster of
  `vello_hybrid` and compute Vello), from the p9 data; ratios
  where missed; order halves named where they disagree by more
  than 15%;
- design/007's Goals table restated with the p9 numbers, all six
  scenes;
- the paced copy back: its cause (found on the p8 run) and that it
  is fixed, with before and after;
- the CPU piece walk at queue time: found after the p8 run, fixed,
  before and after;
- CPU time per flush by part on the Glyph and Line scenes (from
  `spinext/steps/p9.md`'s builder, given here: segments 14 / 28 µs,
  bound 122 / 568, items 62 / 335, queue 19 / 24, staging 37 / 81;
  11,693 and 73,709 segments; the bound is three separate walks of
  a fill's segments);
- what remains largest and what would lower it, named, not built:
  at least the per-piece 64-bit division in emit (design/008 names
  a division-free form), the two sorts, composite, the three bound
  walks, and the paced full redraw's CPU time (several times its
  back-to-back value; not explained);
- what was not measured or not explained (keep the list honest:
  the e2 builder's 0.74 ms emit figure not reproduced; compute
  Vello's wall time; Line and Paragraph not broken down by GPU
  stage; goal 3 checked by tests, not by timing).

Plain statements; every figure with its conditions; no adjectives
about the result; define each term at first use (the reader may
not have read the designs). Compute every figure you state from
the TSV with a script (`python3 -I`), not by eye.

Change only `spinext/reports/s4-metal-performance.md`. You commit
nothing. No GPU or cargo command is needed.

Reply in at most 150 words: each goal's verdict in one line, and
anything in the data that contradicts the earlier report.
