# fl1: how many lines do our curves need? (count, throwaway)

The stroking probe (`spinext/reports/data/stroke-probe/`) made the Tiger's stroke
edges with 0.47 of today's lines at the same tolerance, mostly by placing the
points better, not by a better stroker. R19 and R19b split every curve in equal
steps of its parameter, as many as Wang's bound asks for. Lines are what every
later stage pays for: clipping, sending, drawing. How much would fills gain?

On `probe-stroke`, CPU only, no renderer changed. For each set and zoom level:

- **Sets:** fills only: the Tiger, Paris, the glyphs of the dense text page (each
  glyph once, and weighted by use), the meadow. Say how many of a set's stored
  lines come from curves at all: that caps the gain.
- **Ways, same tolerance as today's at that level:** (a) today's; (b) the fewest
  possible, by greedy search, vertices on the curve; (c) the best that one closed
  form gives: for quadratics the parabola's own measure, for cubics whatever the
  literature gives without a search (name it); (d) today's count with a tighter
  bound for each curve, still equal steps. Measure the true distance densely for
  all; count what exceeds tolerance.
- **Vertices off the curve** (error on both sides of it) may halve the error for
  the same count: count it once for (b), and say what it does to closedness and to
  neighbours that share an edge.

**Rule, fixed now:** worth a design if (c) or (d) removes at least 20% of all
stored lines on two of the four sets, Paris or the text page among them. If only
(b) does, say what stands between. Under 10% everywhere: closed, with the figures.

Costs to name, not measure: a change to R19 and R19b, so new goldens for every
curve; the work a curve needs on the CPU, and whether a GPU could do it (tables,
square roots, bit equality between our renderers); points that stay put from level
to level. Findings: `spinext/reports/curve-lines-count.md`, at most 700 words.
