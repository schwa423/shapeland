# Charter: working on only the part of a large outline that is in view

**Question** (from the owner, 2026-12-24). A large shape's outline is walked,
and at a new detail level flattened, as a whole, even when a zoom shows a small
part of it. Can only the part in view be processed, by cutting the outline
before it is flattened?

**The idea to test.** Cut the outline once, in the shape's own coordinates,
into runs of consecutive curves, each with a box. Under any view, a run whose
box is right of, above or below the wanted area is dropped. A run wholly to its
left is replaced by one straight line from its first point to its last: the
winding a connected run hands to its right depends, row by row, on its ends
alone. Runs that touch the area are processed as now. Runs and boxes outlive
zoom, pan and rotation.

**To find out**

1. Is it exact: are the bytes equal under today's rule and under rule I, with
   rounding of points to the grid, open outlines, both fill rules, a run that
   touches the area's edge, group clips?
2. What the code does today for large shapes (the clipping of shapes too large
   for the grid, trimming on `spinext-pt0`, culling), and what of it this would
   replace. What is processed out of view today, counted from existing tables:
   Paris `deep-zoom` and crossings, Tiger, the side-scroller's hills.
3. The gain in ms from measured rates, for the present renderer and for
   per-tile; which real content it matters for (a map's coast or a long road
   seen from close by).
4. Together with the grid of pieces (`spinext/steps/pt0q.md`): does it replace
   the index there, and does it serve a level change, where a hitch remains?
5. Length of a run; bytes; who makes them; the smallest probe with a rule.

**Method.** Reading and arithmetic, a small model in Python for the exactness;
no builds or GPU. Findings: `research/spinext-outline-chunks-findings.md`.
