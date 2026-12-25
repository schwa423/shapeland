# r-loops: review of loop skipping (D-150; reader)

Branch `spinext-loops` (`0e898b3e`) against `refs/heads/spinext`. Read and
write only: no cargo, no GPU. Terms: `spinext/steps/r025.md`; rules:
"Rules" of `spinext/steps/d025.md`.

What it claims: while clipping to the guard rectangle G, a closed loop whose
bounds lie off G is not walked, and the frame's output is byte for byte what
it was. Check, by reading and by hand on small cases:
1. Loops to the left of G on G's rows still change the winding there: how are
   they kept? Loops above, below, right of G.
2. Bounds: computed from what, in which space, rounded which way; kept across
   frames under pan, zoom, rotation; a bound touching G exactly; NaN,
   empty loops, an open subpath, a loop of one point; the change of bounds
   when a path is edited or its id is used again.
3. Counters, damage, retained slots and the remake decision: do any of them
   see the skipped segments?
4. Cost where nothing is skipped (Tiger, text, full redraw): extra work per
   loop and per segment, memory a path.
5. Tests: does one fail for each fault you can think of? Name the faults
   none would catch.
6. Fit with the per-tile path (design/034) and with straight lines kept once
   (design/027, 032): does it stay useful, does it conflict?

Write `spinext/reports/review-loops.md`: must fix, should fix, questions, each
with file and line and a case that shows it. Do not commit.
