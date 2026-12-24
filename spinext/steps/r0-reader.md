# r0-reader: a second reader of rule I's text

Reading and writing only: no cargo, no build, no GPU (a timing run is going
on); a `python3 -I` script of your own may run a few seconds. Terms as in
`steps/r025.md`. Draft: `spinext/reports/rule-i/` (`text.patch` against
`spinext/SPEC.md` and `spinext/COUNTERS.md`, `cases.md`, `files.md`,
`for-owner.md`). Write `spinext/reports/rule-i/second-reader.md`.

1. **From the text alone, first.** Before opening the study's code,
   `cases.md`'s answers or `check_cases.py`, write a small rasterizer from the
   patched rules R8, R24 to R31 and R34, and work every case of `cases.md`
   from its input. Note each place where the text let you choose.
2. Then compare: with `cases.md`; with the exact area in rationals on some
   thousands of random segments, extremes and negative coordinates included;
   with the study's code (branch `spinext-pt1`, worktree beside this one),
   read and transcribed.
3. Check the proofs: "i = r" implied; R35; P1 to P4; the number ranges of R8;
   above all R36's bound of 132/8192 a segment. Look for a counter-example by
   search near the bound, and say what the largest error found is.
4. `files.md`: sample ten rows against the tree; name what is missing.
5. R47 item 2 is to leave this patch: by design/034 it comes with the
   per-tile path (step t2). Say what else then has to change.

Hand back: may the text be shown to the owner, must-fix items with wording,
and the choices the text left open.
