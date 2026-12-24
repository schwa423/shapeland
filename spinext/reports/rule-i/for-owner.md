# Rule I, for the owner (step r0)

**What changes.** How much of a pixel a slanted edge covers. Today a
straight segment of an outline is cut wherever it crosses a pixel-row
line or a pixel-column line; each cut is rounded to 1/32 pixel, and
each small piece adds its area to one pixel. Under rule I a segment is
cut at row lines only (the same cuts as today). Each stretch between
two row lines stays whole, however many columns it passes. At each
column line it crosses, the rule takes the exact area between the
stretch and that line and rounds it down once, to 1/2048 of a pixel. A
pixel's share is the difference of the figures at its two sides.

**Why.** A pixel's value then depends only on the stretch and the
pixel's own two sides, with no ordering of cuts and no 64-bit
arithmetic. A GPU can work out any 16 × 16 square of pixels alone,
which the per-tile path needs (D-151).

**What a reader of pictures will notice.** Probably nothing by eye; no
one has compared pictures yet. The figures below are from the study, a
trial of the rule on the CPU (branch `spinext-pt1`), as design/034
section 1 cites them. 292 of 729 reference scenes change, only in
pixels a slanted or curved edge passes, by at most 7 of the 255 steps
of coverage, 1.4 on average. Against the true area the new rule is
closer on average in every set measured. It is not closer at every
pixel, and on random polygons its worst pixel was worse: about 8.2 of
the 255 steps off, where today's rule was 6.8 off (the study's table
of errors).

A second test set, 4,000 random simple polygons checked by the second
implementation, says the same: at the worst pixel 9.8 steps off, where
today's rule is 9.0 off. The limit the rule promises at that pixel is 38.

**What will not change.** Vertical and horizontal edges, so rectangles
with upright sides, at any position. Pixels no edge passes are still
exactly full or empty. Two shapes sharing an edge leave no gap and no
overlap, as today, when the edge is the same segment in both. Moving a
shape by whole pixels moves its picture exactly. Blending, clips,
images and damage are untouched. The stated error bound (R36) keeps
its figure, 129; only its proof is new.

**Rules whose meaning or wording changes** (`SPEC.md`; 16 rules and
properties, 3 examples, as design/034 counts):

- R8: number ranges; the largest area stored is 2047, was 2016.
- R24: was "cuts"; now the stretches, which the text calls band pieces.
- R25: was "pieces"; now the area left of a column line.
- R26: what a stretch adds to each pixel.
- R27 to R30, P1 to P4, R35: same meaning, new wording or reason.
- R31, R34: a pixel's value is the true area less the rounding down.
- R36: same bound, new derivation.
- Section 9: its opening and examples 9.1, 9.2, 9.3. Only 9.2's
  numbers change: 84, 94, 11 and 104, 207, 193, 107, 17.
- `COUNTERS.md`: `pieces` counts what stretches add to pixels.

Outside the text (`files.md`): fixtures and goldens made anew; stored
hashes in `image_sources/mod.rs` and `demo_second_checked.rs`; 24 test
files whose wording names today's pieces.

**The clause "i = r".** Proved implied, and dropped; the proof is in
R26. A second reader wrote a renderer from the text alone: all 26 hand
cases agree.

**What I am unsure of.**

- R36's "Observed" paragraph is a marked gap: its figures need the
  rewritten second implementation (step r1).
- R36's proof rests in one part on a computation (every case of a
  full-height stretch at most 2 pixels wide), made by the second
  reader and repeated by me, not on an argument.
- `pieces` could count stretches instead; I followed the study.
- I compared the hand cases with the study's code by reading it, not
  by running it.
