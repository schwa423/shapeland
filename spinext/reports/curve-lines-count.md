# How many lines do our curves need? (fl1, a count)

**By the rule: no design for fills.** Placing points better removes 55% of the
Tiger's stored lines, but 0.3% of Paris's and 4% of the text page's; the rule
asked for 20% on two sets, one of those two among them. It is not "closed"
either, because of the Tiger and, barely, the meadow. Even the fewest lines with
vertices on the curve pass 20% on the Tiger only, so nothing stands between.

Program: `spinext-timing`, example `curve_lines`. All tables:
[data/curve-lines/count.md](data/curve-lines/count.md). Tolerance 15/256 px at
the level, before rounding to the grid. Levels as the renderers choose them.

Share of **all** stored lines removed, at home zoom:

| set | stored | from curves | lines a curve | b | b-off | c | d | d-best |
|---|---|---|---|---|---|---|---|---|
| Tiger, 130 fills | 46,551 | 99% | 24.8 | 58% | 68% | **55%** | 10% | 26% |
| Paris | 1,277,120 | 36% | 3.2 | 2% | 7% | **0.3%** | 0.2% | 1% |
| text, by use | 1,328,353 | 80% | 2.6 | 4% | 15% | **4%** | 3% | 3% |
| text, each glyph once | 1,442 | 73% | 2.5 | 5% | 14% | **4%** | 3% | 4% |
| meadow | 34,013 | 98% | 26.1 | 15% | 38% | **11%** | 2% | 6% |

At 16 times the zoom: Tiger c 56%, Paris 0.6%, text 7%, meadow 11%. No level
changes the verdict.

- **b**: greedy search, vertices on the curve. **b-off**: inner vertices up to a
  tolerance beside it.
- **c**: the parabola's own measure (Levien 2019). Cubics go to quadratics first,
  as in `kurbo::flatten`, whose points it gives on 200,000 random curves (but for
  end points that kurbo now and then repeats).
- **d**: equal steps; the bound takes only the part of c'' across the curve,
  within the cone of the control legs. **d-best**: the fewest equal steps that
  pass, by search: no bound can beat it.

**Errors.** a, b and d never exceed the tolerance. c does: 34 of the Tiger's
1,859 curves, at worst 1.68 tolerances; Paris 18 of 146,725 (1.20; 1.91 zoomed
in); meadow 7 of 1,278; text none. Giving those curves today's lines leaves the
Tiger 54%, so the gain does not rest on the misses. b-off exceeds by at most 0.02.

## Why so different (inferred from the columns, not looked at curve by curve)

- Paris is 64% straight lines, and its curves gain nothing even by search: equal
  steps are already nearly the best.
- A glyph's curve has 2 to 3 lines; rounding up to whole lines eats the gain.
- The Tiger's curves bend unevenly. A better bound for equal steps could at most
  take 26%; the rest needs uneven steps.

So the stroke probe's gain was mostly the Tiger's. A stroker of our own can still
take it: it hands over finished lines, so no rule changes.

## Vertices off the curve

This is the only way that reaches the text page: 15% at home, 18% at twice,
22% at 4 times, 28% at 16; Paris 7%, 10%, 13%, 19%. Lines shrink by up to
sqrt 2, as if the tolerance were doubled. (Doubling it would buy the same without
a new formula, at twice the error.)

- **Closed:** yes, if a curve's two ends stay on it, as counted here.
- **Neighbours:** two fills sharing a whole curve match if both get the same
  vertices whichever way they run: a closed form can, greedy search cannot. A
  neighbour that cuts the curve elsewhere can be 2 tolerances away, not 1.

## What a change would cost (not measured)

- R19 and R19b change: new goldens for every curve.
- CPU, for c: square and fourth roots for each quadratic, a square root a point,
  a sixth root for each cubic. d: a few products and roots a curve.
- GPU: c needs no table, but its counts hang on roots and divisions, which would
  have to be bit equal everywhere. Today only the CPU flattens.
- From level to level today's points do not stay put either. Equal steps with
  counts rounded up to powers of two would, for more lines.

## Limits

- Curves are taken one by one; merging across smooth joints is not counted.
- "Fewest" is greedy: equal steps beat it, by one line, on 1 of 20,000 random
  curves.
- The meadow counts each shape once a level, not by how often it is drawn.
- Predicted beforehand: Tiger c 30%, d 20%; meadow c 15%; Paris and text right.
