# Rule I, for the owner (step r0)

**What changes.** How much of a pixel a slanted edge covers. Today a
segment is cut wherever it crosses a pixel-row line or a pixel-column
line, each cut is rounded to 1/32 pixel, and each small piece adds its
area to one pixel. Under rule I a segment is cut at row lines only (the
same cuts as today). Each stretch between two row lines stays whole,
however many columns it passes. At each column line it crosses, the
rule takes the exact area between the stretch and that line and rounds
it down once, to 1/2048 of a pixel. A pixel's share is the difference
of the figures at its two sides.

**Why.** No ordering of cuts, no 64-bit arithmetic, and a pixel's value
depends only on the stretch and the pixel's own two sides. A GPU can
then work out any 16 × 16 square alone, which the per-tile path needs
(D-151).

**What a reader of pictures will notice.** Nothing by eye. In the study
292 of 729 reference scenes change, only in pixels a slanted or curved
edge passes, by at most 7 of the 255 steps of coverage, 1.4 on average.
Against the true area the new rule is closer on average in every set
measured; it is not closer at every pixel, and its worst pixel is no
better.

**What will not change.** Vertical and horizontal edges, so rectangles
with upright sides at any position. Pixels no edge passes are still
exactly full or empty. Two shapes sharing an edge leave no gap and no
overlap. Moving a shape by whole pixels moves its picture exactly.
Blending, clips, images and damage are untouched.

**Rules whose meaning or wording changes** (`SPEC.md`):

- R8: number ranges; the largest area stored for a pixel of one
  segment is 2047, was 2016.
- R24: was "cuts"; now the stretches ("band pieces").
- R25: was "pieces"; now the area left of a column line.
- R26: what a stretch adds to each pixel.
- R27 to R30: same meaning, said of stretches.
- R31, R34: a pixel's value is the true area less the rounding down.
- R35: same guarantee, new reason.
- R36: the error bound's constant, 129 to 132 (4.02 to 4.11 steps a
  segment), with a new derivation.
- P1 to P4: same properties, new reasons.
- R47 item 2: a renderer that keeps only coverage is compared by
  coverage.
- Section 9: its opening and examples 9.1, 9.2, 9.3. Only 9.2's
  numbers change: 84, 94, 11 and 104, 207, 193, 107, 17.
- `COUNTERS.md`: `pieces` counts what stretches add to pixels.

**The clause "i = r".** Proved implied, and dropped; the proof is in
R26.

**What I am unsure of.**

- R36's "Observed" paragraph is a marked gap: its figures need the
  rewritten second implementation (step r1).
- R36's derivation is my own argument. The study measured errors up to
  0.966 of the bound, which agrees with it and does not prove it.
- R47 item 2 is needed by the per-tile path, not by the rule. It is
  here because design/034 lists it, and can be taken out.
- `pieces` could count stretches instead; I followed the study.
- design/034 lists example 9.9 as changed; I found nothing to change
  there. It does not list 9.1 and 9.3, whose wording had to change.
- I checked the hand cases against the study's code by reading it and
  by my own copy of its logic, not by running it.
