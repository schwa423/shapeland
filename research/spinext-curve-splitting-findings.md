# Findings: splitting curves into lines, unevenly

Status: Findings (2026-12-24) · Charter:
[spinext-curve-splitting.md](spinext-curve-splitting.md) · Builds on
[stroking-findings.md](stroking-findings.md),
[spinext-gpu-flattening-findings.md](spinext-gpu-flattening-findings.md), the
stroke probe's tables, and fl1, the count on real drawings
(`spinext/reports/curve-lines-count.md`, on its own branch). Reading and small
Python models; nothing compiled or timed.

Marks: **[P]** paper, article or published source, linked · **[R]** read in
source by me · **[A]** read by a helper agent, not rechecked · **[C]** computed
here (scripts not kept) · **[M]** measured by fl1 or the stroke probe · **[I]**
inferred · **[mem]** from memory.

Terms. *Flattening*: replacing a curve by a chain of lines within a tolerance
*tol*. *Step*: one line and the stretch of curve it replaces. *Wang's count*:
R19's n, from the largest second difference of the control points, steps equal
in the parameter t. *Fewest*: the least number of lines with every vertex on
the curve, found by taking the longest passing step each time, error measured
at 24 points a step. *Ratio*: a method's lines over the fewest. *Leg*: the
vector between neighbouring control points. *Parabola measure*: Levien's
closed form for where to put points on a quadratic. *Dyadic*: at t = k/2^j.

## Summary

1. **The published best is the parabola measure (quadratics) and its extension
   to cubics through quadratics, as in kurbo: ratio 1.03 and 1.09 [C]. Its
   tolerance is not a bound.** On random cubics 8 to 10% of curves exceed it,
   at worst 1.35 times [C]; fl1 found the same on real drawings (34 of the
   Tiger's 1,859 curves, worst 1.68; Paris worst 1.91) [M]. The underlying law,
   lines in proportion to the integral of the square root of curvature, is
   asymptotic, proved only for convex curves as the tolerance goes to zero [P,
   McClure and Vitale via Glasauer and Schneider]. Nothing newer was found;
   Vello's Euler spirals are the same law with a tuned error estimate [P] [R].
2. **A bound that is proved and nearly tight exists, and it is small.** A step
   errs by at most (Δt²/8) times the part of c″ across its chord, and the
   chord's direction lies within the cone of the legs. Taking the longest step
   that this bound passes gives ratio 1.04 (quadratics) and 1.07 to 1.09
   (cubics), never over tolerance [C]. So the bound is not what costs lines;
   equal steps are.
3. **Once the tolerance must hold, the parabola route loses its lead.** Run at
   0.8 tol with each step checked by the bound and halved on failure, it is
   1.16 and 1.27; equal steps inside dyadic pieces chosen by the same bound are
   1.20 and 1.32 to 1.35, with R19's arithmetic only [C].
4. **Weighed with fl1** [M]: on Paris and text nothing with vertices on the
   curve removes over 5% of stored lines, so R19 need not change for them.
   Uneven steps pay where curves are long and unevenly parametrized: the Tiger
   (55 to 58%), curvy art, our own stroker (section 5 says why). Only vertices
   off the curve, and merging across smooth joints, reach text (section 6).

**Recommendation.** Count and time two candidates, on the Tiger, the meadow and
the stroker's centre lines: **P**, equal steps in dyadic pieces under the proved
bound; **G**, the longest proved step. Do not adopt the parabola route as a
rule. Formulas in section 7.

## 1. The methods

Ratios [C]: 150 random quadratics, 150 random cubics, 150 "smooth" cubics
(legs 0.1 to 0.6 of the chord, within 1.2 rad of it), in a 200 px box, tol
1/16 px; 1/4 px gave the same order. Wang's count as a power of two (Skia's
fills) is 2.0 to 2.6. *Over*: curves whose worst step exceeds tol.

| Method | Idea | Bound | Quadratics | Random cubics | Smooth cubics | Over |
|---|---|---|---|---|---|---|
| Wang, equal steps (R19) | n from max second difference | proved [P, Goldman via Skia's source] | 1.47 | 2.16 | 1.72 | 0 |
| Halving, control points within tol of chord | hull property | proved [I] | 2.01 | 1.71 | 1.68 | 0 |
| Halving, best possible (true error) | floor for any halving | n/a | 1.40 | 1.44 | 1.42 | 0 |
| Parabola measure (Levien) | steps equal in ∫(1+4x²)^(−1/4) dx | none | 1.03 | n/a | n/a | 0; 1 at tol 1/4 (1.02) |
| kurbo's cubic route | cubic to quadratics at 0.1 tol, measure summed across them | none | n/a | 1.09 | 1.08 | 15 and 12 of 150, worst 1.35 |
| √curvature density, integrated numerically | the asymptotic law itself | none | 1.00 | 1.01 | 1.01 | 47 and 45, worst 2.6 |
| kurbo's route at 0.8 tol + proved check | halve a step the bound rejects | proved | 1.16 | 1.27 | 1.27 | 0 |
| **P**: equal steps in dyadic pieces | section 7 | proved | 1.20 | 1.35 | 1.32 | 0 |
| **G**: longest proved step | section 7 | proved | 1.04 | 1.09 | 1.07 | 0 |

- **Parabola measure.** Any quadratic is a piece of y = x² up to a similarity;
  holding the chord error (κ·Δs²/8) fixed gives steps equal in the integral
  above, approximated with its inverse by x/(0.33 + (0.67⁴ + x²/4)^(1/4)) and
  x·(0.61 + √(0.39² + x²/4)); the article says rounding up keeps the error
  inside the tolerance, and gives no proof [P, Levien 2019]. kurbo adds a case for a quadratic that contains the parabola's tip [R,
  `quadbez.rs`, `estimate_subdiv`].
- **Cubics through quadratics.** kurbo cuts the cubic into
  ⌈(|p0 − 3p1 + 3p2 − p3|²/(432·(0.1 tol)²))^(1/6)⌉ quadratics, equal in t,
  sums their measures and places points at equal shares of the sum, so a line
  may span several quadratics [R, `bezpath.rs`, `flatten`; `cubicbez.rs`,
  `to_quads`]. Of 34 steps over tolerance, 19 spanned an inflection [C]. My
  figures are from a port; fl1's port reproduced kurbo's points and found the
  same faults [M]. A collinear quadratic that doubles back comes out as one
  line, its tip lost [C, the port].
- **Euler spirals.** Curvature linear in arc length makes ∫√|κ| ds a 3/2 power,
  inverted by a 2/3 power. The cubic is halved until a fit estimate passes;
  the estimate is tuned, conservative in the authors' random tests [P, Levien
  and Uguray]. The shader needs atan2, sin, cos and pow in 32-bit floats and
  caps a piece at 100 lines [R, `flatten.wgsl`].
- **Halving and its tests.** Hull distance (Ganesh); control points against
  the chord's third points, 1/2 px (FreeType's cubic); second difference
  (FreeType's conic: Wang's count as a power of two) [A] [P]. Even a perfect
  test leaves halving at 1.4 [C]. Hain's parabolic test, once lyon's [P,
  Levien 2019], was not read.
- **Forward differencing.** Equal steps by additions; Skia's CPU edges: 16.16
  fixed point, 2^shift steps, at most 64 [A]. The adaptive form was not read.
- **Optimal polylines.** With vertices on the curve the longest-step search
  is the optimum but for rare cases (1 of 20,000 curves) [M, fl1].
- **Vertices off the curve**: section 6.

## 2. What shipping renderers do

| | Fill curves to lines | Source |
|---|---|---|
| Vello (GPU) | Euler spirals, uneven, f32, 0.25 px | [R] |
| Vello sparse strips, kurbo | parabola measure through quadratics; SIMD f32 copy; sixth root replaced by a table of i⁶ | [R, `flatten_simd.rs`] |
| Skia Ganesh and Graphite, tessellated | Wang, power of two, at most 32 a patch, 1/4 px, f32 | [A] |
| Skia Ganesh, CPU paths | halving, hull test | [A, `GrPathUtils.cpp`] |
| Skia CPU rasterizer, tiny-skia (resvg's rasterizer) | forward differences, power of two, at most 64 | [A] |
| Impeller | Wang, equal steps, exact count, f32 | [A] |
| lyon | Wang, equal steps, fourth root by a table; quadratics only on request | [P, source file] |
| FreeType | conic: Wang-like, power of two, forward differences in 64-bit integers; cubic: halving against third points | [P, source file] |
| Rive | Wang, counted on the CPU | [R, earlier findings] |
| Pathfinder, Cairo | not read | |

## 3. What we need of a method

| Need | Wang (R19) | Parabola route | P | G |
|---|---|---|---|---|
| Operations beyond + − × | 1 to 3 √ a curve, 1 ÷ a point | per quadratic 4 ÷, 5 √ (a fourth root is two); per cubic a sixth root or a table; per point 1 √, 1 ÷ | per piece as R19, or none (integer comparisons, section 7); 1 ÷ a point | none: the test is products and comparisons |
| Bit equality, CPU and SIMD | yes | yes in f64 with a fixed order: √ and ÷ are correctly rounded [I] | yes | yes |
| On a GPU | integers (earlier findings, way 1) | no: needs fixed-point roots written for the purpose | as R19: the CPU counts, the kernel reads (start, width, n) a piece | poor: each point needs the one before |
| Count before points; each point alone | yes | yes | yes, given its piece | no; a walk |
| Cusps, inflections | safe | steps over tolerance across inflections [C] | safe: falls back to Wang's term where the legs' cone is wide | safe |

- **Under a map.** All hold under any map within the level's scale (R19b);
  they are fewest only under a similarity [I].
- **Across levels.** None keeps its points; only halving does. Two on-curve
  chains of one curve differ by at most tol [I].
- **A curve shared by two fills.** Flatten it in one agreed direction (say
  from the lesser end point) and reverse the points; then any method gives
  both fills equal vertices [I]. All keep both end points, so outlines close.

## 4. Where the work is done

- We flatten once a level and keep the lines, at 16 ns a line today [M, GPU
  flattening findings]. P tries at most 63 pieces a curve, usually a few:
  perhaps 1.2 to 2 times today's time [I]. G as modelled makes
  23 trials a line, perhaps 30 times today's cost a line; a first guess from
  the previous step should need 3 or 4 [I]. Nothing was timed.
- A dearer method does not pay if flattening returned to every frame of a
  zoom; and a cold crossing on Paris has nothing to gain from it.

## 5. Why the Tiger differs [I, from theory] [C]

Wang's count takes the whole second difference, but only its part across the
curve bends anything; the part along the curve is change of speed. A cubic
whose legs are each a third of its chord moves at even speed, and Wang's count
is then near the fewest. Legs of other lengths cost in proportion [C, chord
200 px, legs at 30° to it unless said]:

| Legs, as shares of the chord | Wang | Fewest | Ratio |
|---|---|---|---|
| 1/3, 1/3 | 23 | 21 | 1.10 |
| 0.6, 0.6 | 40 | 18 | 2.22 |
| 1.0, 1.0 | 64 | 23 | 2.78 |
| 0.9, 0.9 at 5° | 64 | 11 | 5.82 |
| straight, control points at 0.05 and 0.1 | 32 | 1 | 32 |

The Tiger's 25 lines a curve leave that ratio whole (58% removed is 2.4).
Paris's and text's curves have 2.6 to 3.2 lines, where rounding up hides it.


## 6. The three open questions

**Vertices off the curve.** For a convex arc the best chain with free vertices
needs 1/√2 of the inscribed chain's lines: a step may sag 2 tol when its ends
stand tol outside [I]; the asymptotic theory is McClure and Vitale's [P, by
citation; constant mem]. A closed form: steps sized for 2 tol, each inner
vertex moved tol along the normal, away from the centre of curvature. Proof
sketch [I]: the on-curve chord's signed error lies in [0, 2 tol]; moving both
ends by tol puts it in [−tol, tol], less a second-order term in the turn.
Limits: (a) a curve's own ends stay on it, so its end steps may sag only
1.46 tol [C]; a curve of U on-curve steps gets about 2 + (U − 2.41)/1.41,
which is why text gains 15% and not 29% [M]. (b) A step across an inflection
stays on the curve. (c) Fills sharing a whole curve agree, given the agreed
direction; a neighbour that cuts the curve elsewhere is up to 2 tol away,
today tol [M]. No renderer read does this.

**Merging across smooth joints.** kurbo does it inside a cubic: one running
sum, joints between quadratics not emitted [R]. Across curves the saving is
the rounding, about half a line a smooth joint at most: up to some 6% of
Paris's stored lines and 15% of a glyph's [I, from fl1's counts; uncounted].
The bound holds if each merged step passes the hull rule over both curves'
pieces. Both fills sharing an edge must cut the run alike.

**Curvy art and the stroker.** Here uneven steps pay, and the stroker hands
over finished lines, so no rule of `SPEC.md` changes [M, I]. The probe's
steps, each checked at its middle, reached 1.15 of the fewest [M]; G's test
would make that check a proof.

## 7. The candidates, written out

Both use one test. A *piece* is the curve over [a, b], with control points
c_0 .. c_d by de Casteljau; legs d_i = c_(i+1) − c_i (zero legs left out);
second differences w_i = c_i − 2·c_(i+1) + c_(i+2); k = 1/4 (quadratic), 3/4
(cubic); × is the 2D cross product.

    need(piece):
      if every inner control point is within tol of the segment c_0 c_d: 0
      narrow = (d_i · d_j ≥ 0 for all i, j)
      for each w: if narrow and the w · d_i are all ≥ 0 or all ≤ 0:
                      b_w = max_i |w × d_i| / |d_i|
                  else b_w = |w|                      (Wang's term)
      return k · max_w b_w                 (n equal steps err ≤ need / n²)
    count(piece) = max(1, ceil(sqrt(need / tol)))

Why it holds [I]: across a chord of unit direction ĉ the error is at most
(Δt²/8)·max|c″ × ĉ|; c″ is a mix of the w (times 2 or 6); ĉ is a mix of
tangents, which lie in the legs' cone; over a cone |w × ĉ| peaks at an edge
unless the cone holds the normal of w; a cone of at most 90° keeps the curve
between the chord's ends. Without roots: n is the least integer with
n⁴·tol²·|d_i|² ≥ k²·(w × d_i)² for every pair.

**P.** best(piece, depth): n = count(piece); if n = 1 or depth = 5, keep the
piece with n; else if best(left half) + best(right half) < n, split; else
keep. Points of a kept piece: t = a + (b − a)·i/n, i = 1..n, on the original
curve by R19's formulas. Depth 7 gave the same lines as 5 [C].

**G.** From a = 0: if need([a, 1]) ≤ tol, finish. Else bisect 22 times for the
largest b with need([a, b]) ≤ tol, emit c(b), set a = b. Flatten in the agreed
direction.

**What rules each out.** P: under 20% of the Tiger's stored lines removed
(fl1's bar; its one-piece form took 10%, and the best equal steps 26% [M]; on
random cubics P removes 37% of Wang's lines [C]). G: not 10 points better than
P on the Tiger, or more than a few times P's time a level.

## Not known

- My samples are random curves; fl1 covers drawings, but not P with pieces
  or G.
- Errors were sampled at 16 points a step; "never over" means that.
- The proofs are sketches. The distance to a chord's line against its segment,
  and the second-order term for moved vertices, need writing out.
- The off-curve closed form and merging were not modelled here.
- Hain, Pathfinder and Cairo were not read; McClure and Vitale only through
  citing papers.
- Times in section 4 are guesses.

## Sources

- Levien, [Flattening quadratic Béziers](https://raphlinus.github.io/graphics/curves/2019/12/23/flatten-quadbez.html), 2019.
- Levien and Uguray, [GPU-friendly Stroke Expansion](https://arxiv.org/abs/2405.00127), 2024.
- McClure and Vitale, Polygonal approximation of plane convex bodies, J. Math. Anal. Appl. 51, 1975; as cited in [Glasauer and Schneider](https://www.tha.de/~glasauer/publ/glasschn.pdf) and [arXiv 2111.07306](https://arxiv.org/abs/2111.07306).
- lyon, [`cubic_bezier.rs`](https://github.com/nical/lyon/blob/main/crates/geom/src/cubic_bezier.rs).
- FreeType, [`ftgrays.c`](https://github.com/freetype/freetype/blob/master/src/smooth/ftgrays.c).
- Local checkouts: kurbo 0.13.1; Vello at `9f56470`; Skia; Impeller;
  tiny-skia 0.12.0; files as named in the text.
- This repository: `SPEC.md` R19, R19b; `stroking-findings.md`; `spinext-gpu-flattening-findings.md`; `spinext/reports/data/stroke-probe/count.md`; `spinext/reports/curve-lines-count.md` (fl1).
