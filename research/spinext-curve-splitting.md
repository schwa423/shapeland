# Charter: splitting curves into lines, unevenly

Asked for by Josh, 2026-12-24. Findings go to `spinext-curve-splitting-findings.md`.

**Why.** Every curve becomes lines before anything else happens, and every later
stage pays for each line: clipping, sending, coverage. Rules R19 and R19b of
`spinext/SPEC.md` cut a curve in equal steps of its parameter, as many as Wang's
bound asks for, so a curve that bends in one place is cut finely everywhere. A
probe of strokes needed 0.47 of today's lines on the Tiger at the same tolerance,
mostly by placing points better (`spinext/reports/data/stroke-probe/`). A count for
fills runs beside this study (`spinext/steps/fl1.md`).

**Question.** What is the state of the art in placing the points, for quadratics,
cubics (and conics and arcs, briefly), and which method suits us?

1. **The methods**, each with its idea in a few lines, its source, its error bound
   (proved, or observed), and lines needed against the fewest possible: the
   parabola's integral and its approximations (Levien); cubics by way of quadratics,
   and by Euler spirals; curvature-based density (steps in proportion to the square
   root of curvature); recursive halving and its flatness tests; forward
   differencing, plain and adaptive; optimal polylines (greedy, dynamic); points off
   the curve; and what is newer than these.
2. **What shipping renderers do**: Vello, Skia (Ganesh, Graphite), Impeller, Rive,
   Pathfinder, lyon, FreeType, Cairo, resvg/tiny-skia, from source where at hand.
3. **What we need of a method.** The same bits from independent implementations on
   CPU, SIMD and GPU (which operations: division, square root, tables, 64-bit
   floats, which most GPUs lack); a count known before the points; each point
   computable alone; inflections and cusps; a tolerance that holds under a scale
   and under a general affine map; points that do not jump as the zoom changes;
   closed outlines, and shapes that share an edge.
4. **Where the work is done.** We flatten once per zoom level on the CPU and keep the
   lines, so a dearer method may pay. When would it not (a zoom's every frame)?
5. **Recommendation**: at most two candidates to count and time, with their
   formulas complete enough to write down as a rule, and what would rule each out.

Every statement marked cited, read in source, computed, or inferred. No statement
from memory without its mark.
