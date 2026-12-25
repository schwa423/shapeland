# Findings: a standard stroker of our own

Status: Findings (2026-12-24)
Charter: [stroking-charter.md](stroking-charter.md) (OQ-105, D-163) · Basis:
design/036, design/023, design/013, `spinext/SPEC.md` R19, R19b, R20, R31,
R32, R36 · Reading, arithmetic and two small models of the geometry; no
stroker or renderer was run, nothing was timed.

Marks: **[R]** read in source by me (file, function); **[A]** read in source
by a helper agent and not rechecked by me (Skia and Impeller); **[P]** a paper
or specification, linked; **[C]** computed here by a model (winding numbers at
sample points, no renderer); **[I]** my inference or estimate.

Terms. *Stroke-to-fill*: turning a path, a width and a style into an outline
to be filled. *Half-width* h. *Offset curve* (parallel curve): the points at
distance h along the normal of a curve. *Evolute*: the curve of a path's
centres of curvature. *Tight*: a place where the path's radius of curvature is
below h, so the inner offset curve has passed the centre of curvature and runs
backwards. *Weakly correct* outline: the two offset curves, caps and the outer
side of joins. *Strongly correct*: the outline of the set swept by a line of
length 2h held normal to the path, plus caps and joins [P, Levien and Uguray,
after Nehab]. *Flattening*: replacing a curve by lines within a tolerance.

## Summary

**1. Nobody read here makes the inner side of a corner well, so there is
nothing to copy.** kurbo, Skia's path stroker and Vello leave an overlap at
every inner corner; Skia's GPU strokes and Impeller overlap whole triangles
and hide it with the depth buffer, each pixel painted once. An overlap is
harmless to a renderer that asks "is this sample inside" and wrong for one
that sums area over a pixel, which is Vello's and ours. design/036's corner
rule is new work, and it stays the core of any stroker of ours.

**2. Why kurbo goes through the corner point: it is Skia's old safeguard, kept
without its reason.** Skia's inner join always passes through the path's point
and its own comment calls that a makeshift against a hole when a piece is
shorter than the stroke is wide [A, `src/core/SkStrokerPriv.cpp`,
`HandleInnerJoin`]. kurbo does the same at a miter within its limit, and a
straight cut at the other joins, where the hole can indeed appear (design/036)
[R, `src/stroke.rs`, `do_join`]. kurbo gives no reason in either place; one of
its tests notes that inner joins could be simplified by computing crossings [R,
`src/expand.rs`]. So it is not wrong by its own aim, a fill under the non-zero
rule read by samples. It is wrong for area coverage.

**3. Is there a performance gain: probably a large one, but in the curves, not
the corners.** Our renderer draws lines only. Today a stroke is fitted with
cubic curves to 0.01 px and those are then flattened to 1/16 px. The fit is
the dear step: by my count of its arithmetic 5 to 15 times the cost of
emitting the same edges directly [I, section 4]. Vello's GPU stroker and both
triangle strokers skip the fit. The corner rule itself saves edges (a frame
goes from 24 to 8, design/036) and costs a few tens of nanoseconds a corner
[I].

**4. Weak correctness leaves holes, and I could reproduce two in a model.** A
smooth tight bend is safe: the inner curve's loop is covered twice, never
zero times [C]. But where a piece *ends* inside a tight stretch (a cap, a dash
end, a corner), about 0.2 h² of covered area has winding zero; and a circle
stroked wider than its diameter has a hole of radius h minus its own [C].
kurbo's code emits that reversed inner curve [R, `src/offset.rs`, `apply`], so
I expect both faults from it; it was not run.

**5. Three smaller faults in kurbo 0.13.1 that matter to us** [R]: round joins
and caps ignore the tolerance asked for and use 1/1000 of the half-width
(`do_join`, `finish`, both marked as to be scaled); the curve fit stops
dividing at depth 8 and is then out of tolerance (`offset.rs`, `MAX_DEPTH`);
its count grows as tolerance^(−1/4) and its documentation says it is not tuned
for fine tolerances, which is where deep zoom puts it.

**Recommendation in one line: a stroker that emits lines, at a zoom level's
tolerance, from a kept description of the centre line; inner sides by
design/036's rule; never a hole, and overlap only where a local rule cannot
remove it.** Details in "Recommendation". design/036 lands first, as approved.

| Question for the owner | Pick |
|---|---|
| Q1. What the stroker emits | lines at a level's tolerance; no curve fit |
| Q2. What "right" means | the swept shape; never a hole; winding 0 or 1 wherever a local rule can give it |
| Q3. Where to put the points on a curve | steps by curve and by angle together, each step checked at its middle |
| Q4. Tight curves and short pieces | through the centre points now; trimming only if a count says it shows |
| Q5. Levels | the fills' own levels, a factor of 2 apart |
| Q6. Where it runs, and when it is built | CPU when a level is entered; a design after design/036 has landed, starting with probe P1 |

## 1. What "right" means

- **SVG 2** defines the stroke as a union: for each dash of each subpath, the
  body, its two caps and the joins between its pieces. A union counts
  overlapping parts once, so the definition is of a covered set, with no
  winding numbers. It allows the result to differ between platforms at very
  tight curves, and says nothing more about them [P,
  [SVG 2, painting](https://www.w3.org/TR/SVG2/painting.html)].
- **Joins.** Miter when 1/sin(θ/2) is within the limit (θ the angle between
  the pieces, default limit 4), else bevel [P, SVG 2]. kurbo's, Vello's and
  Skia's tests are that formula rearranged [R, `do_join`; `flatten.wgsl`,
  `draw_join`] [A, `MiterJoiner`]. No join where the tangents agree. SVG 2's
  candidate text also names a clipped miter and an arc join, both marked as
  at risk [I, from memory; the page as I read it today did not show them];
  our loader refuses the clipped miter.
- **Zero-length subpaths.** SVG 2: nothing with butt caps, a circle with
  round, a square with square caps, aligned with the path's direction there,
  which for a lone point is the x axis [P]. PDF draws the circle but nothing
  for square caps, since the direction is unknown [I, from memory of ISO
  32000-1 section 8.5.3; not reread]. kurbo draws nothing in all three cases;
  our loader adds the dots itself [R, `spinext-testkit/src/corpus.rs`]. Skia
  draws the dot with an upright default direction [A, `preJoinTo`].
- **Cusps of the path itself** (the tangent turns round at a point). The
  literature's answer is the limit of a very tight curve: a round join,
  whatever join was asked for [P, via kurbo's comment in `do_linear`, citing
  [Nehab 2020](https://dl.acm.org/doi/10.1145/3386569.3392392); the paper
  itself was not read for this study]. kurbo does that for nearly straight
  cubics that double back [R]; Skia adds a full circle at a cubic's cusp [A,
  `cubicTo`, `SkFindCubicCusp`]; so does Graphite [A].
- **Tight curves.** The swept set is bounded by pieces of the offset curves
  and, where a piece ends in a tight stretch, by pieces of the evolute. Strong
  correctness needs those, and the inner side of joins beside short pieces
  [P, [Levien and Uguray 2024](https://arxiv.org/abs/2405.00127), section on
  correctness].
- **Closed paths** get a join at the start, and no caps. **Very wide strokes**
  need no rule of their own under a union; they are where weak outlines fail
  (Summary, 4).
- **Where the definitions differ:** square dots (SVG yes, PDF no); the default
  miter limit (SVG 4, PDF 10 [I, from memory]); and everything at tight curves,
  which SVG leaves open. A union is the only reading all of them share.

**For our renderer "right" has a second half.** R31 sums winding times area
over a pixel and R32 cuts off at one pixel. R36's bound holds only where the
winding number inside a pixel takes at most two neighbouring values. So an
outline is right for us when (a) its non-zero set is the swept set, and (b) at
every pixel the edge runs through, the winding number is 0 or 1 and nothing
else. Overlap deep inside the shape is free: 2 cut off at 1 is 1. A reversed
loop is worse than an overlap: −1 beside +1 in one pixel cancels [I, from R31
and R32].

## 2. What others do

| | Offset curves | Tolerance | Inner side of a join | Tight curves | What hides overlap |
|---|---|---|---|---|---|
| **kurbo 0.13.1** [R, `src/stroke.rs`, `src/offset.rs`] | a cubic fitted to each side: a first guess from the turn of the tangent, up to two least-squares steps over 8 sample points, split at the offset's cusps and where the error is over, depth at most 8 | the caller's, in path units; joins and caps fixed at h/1000 | miter in its limit: through the path's point; otherwise a straight cut | the true offset, reversed part and all; nearly straight cusps become round joins | nothing |
| **Skia, path stroker** [A, `src/core/SkStroke.cpp`, `SkStrokerPriv.cpp`] | quadratics on each side, built from perpendicular rays at both ends; one ray at the middle tests the fit; halving, depth 15 to 24 by kind | 1/4 px, from the larger column of the matrix | always through the path's point | no test of radius against h; a full circle at a cubic's cusp | nothing; no overlap removal is called |
| **Skia Graphite** [A, `src/sksl/sksl_graphite_vert.sksl`, `tessellate_stroked_curve`; `src/gpu/tessellate/`] | no outline: a triangle strip per curve, made in the vertex shader; edges at the union of steps even in the parameter (Wang's formula) and steps even in tangent angle | 1/4 px for each kind of step | nothing: neighbouring strips overlap | curves cut at cusps, a circle at each | depth test, each pixel once; multisampling only |
| **Vello, GPU** [R, `vello_shaders/shader/flatten.wgsl`, `flatten_euler`, `draw_join`, `flatten_arc`] | lines at once: the cubic is cut into Euler spiral pieces (curvature linear in length), whose offset has a closed-form rule for where to put points | 0.25 px, 32-bit floats; at most 100 lines a piece | a straight cut; the miter's tip on the outer side only | the count takes the absolute value across the offset's cusp; no evolute piece in the shader I read | nothing; its area coverage shows it |
| **Vello, sparse strips** [R, `sparse_strips/vello_common/src/flatten.rs`, `stroke`] | `kurbo::stroke_with`, then flattened | 0.25 px over the larger diagonal entry of the matrix, marked as a temporary hack | kurbo's | kurbo's | nothing |
| **Impeller** [A, `impeller/entity/geometry/stroke_path_geometry.cc`, `StrokePathSegmentReceiver`] | no outline: the centre line is flattened by Wang's formula, each line gets a box, and a round join goes between two lines of one curve when they turn by more than one step of its circle table | 1/4 px at a scale multiplied by max(1, h); circles 0.1 px | nothing: boxes overlap | nothing special | depth test, each pixel once; no coverage on the vertices |

- **Papers they rest on.** kurbo: its author's curve-fitting method for
  parallel curves, which its source says has no paper yet [R, `offset.rs`
  header]. Vello: Levien and Uguray, with strong correctness after Nehab [P].
  Graphite: the two kinds of step are those of polar stroking [P,
  [Kilgard 2020](https://arxiv.org/abs/2007.00308); found by search, not
  reread] [I, the link between the two is mine]. Skia's path stroker and
  Impeller cite none in the files read [A].
- **Error bounds.** None is proven. kurbo measures its fit at 8 points and
  accepts what passes [R, `eval_err`]. Skia tests one ray a piece; the Vello
  paper reports that Skia's result can exceed its tolerance [P]. The Vello
  paper calls its own error measures tuned by experiment, conservative on the
  range tested [P]. Wang's formula is a true bound for the centre line only.
- **The Vello paper against the Vello shader.** The paper describes evolute
  pieces, emitted twice so that winding numbers stay consistent [P]. The
  shader in the checkout I read has none: no such word, and `flatten_euler`
  emits only the two offset sides [R]. Either the paper's version did not
  ship or it lives elsewhere; I did not find it.
- **Edges.** For lines the best possible count on a curve is
  (∫√|κ| ds)·√(1/(8·tol)), κ the offset's curvature: it grows as tol^(−1/2)
  [P, Levien and Uguray]. A round join or cap of radius r takes one line per
  2·acos(1 − tol/r) of angle [R, `flatten_arc`]. Published counts: 13,308
  input pieces of the `waves` drawing give 475,855 lines at 0.25 px [P].
- **Speed, published.** On the CPU the Vello paper found Skia's stroker the
  fastest of those it tried, in a figure without numbers in the text; on an
  M1 Max its GPU stroker takes about 3.1 ms for `waves` [P].
- **Dashes.** All of them dash on the CPU before stroking; Vello says GPU
  dashing is unexplored [R, `vello/src/scene.rs`] [P]. Impeller has no general
  dashing that the agent found [A].
- **Thin strokes.** Skia draws strokes of at most 1 px as hairlines in a
  separate rasterizer with scaled coverage; Impeller clamps the width to 1 px
  and scales alpha [A, `SkDraw.cpp`; `Geometry::ComputeStrokeAlphaCoverage`].
- **Special cases worth having** [A]: Skia strokes a rectangle directly and
  drops the inner one when the stroke is wider than the rectangle
  (`SkStroke::strokeRect`); Impeller has direct forms for lines, rectangles,
  circles, ovals and rounded rectangles.
- **Licences.** kurbo and Vello: Apache-2.0 or MIT, the same as ours [R,
  `Cargo.toml`]. Skia and Impeller: BSD 3-clause [A]. Ideas are free to use;
  adapted code keeps its notice.

## 3. Our renderer's needs

- **Lines, directly.** A path of lines only is ordinary input: R18 and R20
  apply, R19 has nothing to do. R19b already flattens a fill once for a level
  and keeps the points [R, `SPEC.md`]. A stroker that emits lines at a level's
  scale is the same event as R19b's flattening, with a different source of
  points.
- **What that saves.** Today's chain is fit (0.01 px), then flatten (1/16 px).
  The fit's error is added to the flattening's. Directly, every emitted point
  lies on the true offset curve, so the only error is the chord's.
- **What it costs.** Lines are bulkier than curves: a cubic is 3 points for
  the n lines it becomes. And a level must then be narrow. Stroke outlines
  today are remade every factor of 16 in zoom (design/013); lines made for the
  top of such a level are 4 times too many at its bottom (the count grows as
  the root of the scale). At a factor of 2, as fills have, it is at most 1.41
  times [I].
- **The tolerance.** The stroke is defined in the path's own units and the
  outline is then transformed, so a tolerance of (pixels wanted) over (the
  matrix's largest stretch) holds under every rotation and every smaller
  scale [I]. Skia and Vello's sparse strips use a cheaper stand-in for the
  largest stretch (section 2's table); Vello's GPU shader computes it exactly
  [R, `flatten_euler`].
- **What is kept.**

| Change | Kept | Remade |
|---|---|---|
| Pan | everything | nothing |
| Rotation | the outline | nothing |
| Zoom inside a level | the outline | nothing |
| Zoom to a new level | the centre line's description, and which case each corner takes (design/036's rule depends on h and lengths, not on zoom, save its threshold for very small turns) | the points |
| Width | the centre line's description | the corner cases and the points |
| The path | nothing | all |

  The *centre line's description* is: each piece's end tangents and length,
  each corner's turn, each curve's inflections and its count by Wang's
  formula, and later a table of arc length. It is small and has no width in
  it. kurbo keeps nothing of the kind; Vello's cut into Euler spiral pieces is
  the same idea and is also free of the width [R, `flatten_euler`: the offset
  enters only after the cut].
- **Overlaps.** By section 1 the stroker must give winding 0 or 1 at the
  shape's edge. Three local sources of overlap remain after design/036: tight
  curves, pieces too short for the corner rule, and a stroke that crosses
  itself. The first two are local and can be reduced; the third needs general
  removal of overlaps or a different coverage rule (design/036, OQ-104).
- **No hole, ever.** A dependable fallback exists for any stretch where the
  local rules give up: flatten the centre line there and take the inner side
  through each centre point, as Skia does at joins. That is a sum of
  rectangles and outer wedges of one direction, so nothing covered can have
  winding zero (design/036's argument). It overlaps, by design.
- **Thin strokes need no hairline mode for correctness**: the area rule gives
  a 0.3 px stroke 0.3 of a pixel. What suffers is R20's rounding: both sides
  of a stroke are rounded to 1/32 px on their own, so a stroke 1/8 px wide can
  be off by a quarter of its weight [I, from R36's term for vertex rounding].
  That, and what to do below some least width, is a renderer question, as the
  owner expects.

## 4. Cost

All figures here are estimates [I]. The one measured anchor is the renderer's
own preparation of a line, 11.65 ns a segment (design/013).

- **A corner between lines**: two normals (a square root and a division
  each, shared with the pieces), a cross and a dot product, the tests, one
  division for the crossing: 10 to 20 ns. A round join: one rotation per
  line, about 3 ns each, as Vello does it without trigonometry per point.
- **A curve, directly**: a point and a tangent of the cubic, one square root,
  two offset points: 15 to 25 ns for a pair of edges, so about 10 ns an edge
  before the renderer's 12.
- **A curve, by kurbo's fit**: each trial evaluates 8 points with a Newton
  step each, up to three trials, an arctangent and two trigonometric calls,
  for each side: 0.3 to 1 µs per output cubic. If a cubic becomes 4 to 8
  lines, that is 50 to 170 ns an edge before the renderer's 12. Hence the 5
  to 15 times of the Summary, on curves only, and unmeasured.
- **Edge counts**, round parts at 1/16 px: a full circle of radius 0.5, 2, 8
  and 50 px takes 7, 13, 26 and 63 lines [I, from the formula in section 2].
  Whether direct lines are fewer than kurbo's cubics flattened by Wang's
  formula is not known; Wang's formula is a bound, so I expect somewhat fewer.
- **The Tiger** has 52 strokes among about 32,600 segments. If a third are
  stroke edges, a new level costs 0.1 to 0.3 ms of stroking where it now costs
  kurbo's time, which nobody has measured.

**Where it runs.**

| Place | Verdict |
|---|---|
| Once at import | the centre line's description only |
| At each fresh level, CPU | the outline's points (pick): the same moment as R19b |
| Lent threads | fits: strokes are independent of each other, and each is a pure function of path, style and level |
| Every frame | no: it would add the stroker to each zoom frame for nothing a level does not give |
| GPU | not now. Vello shows a segment needs only its neighbour's tangent; design/036's rule also needs the neighbours' lengths, and its rule for closed paths looks at the whole path, so the corner cases would be worked out on the CPU and sent as a few bits a corner. Equal bytes between CPU and GPU would need the integer care that GPU flattening needs (`spinext-gpu-flattening-findings.md`) |

**Probes that would decide** (none run):

- **P1. Edges and time, both routes, on the Tiger and the stroked corpus
  files, at three levels.** kurbo then R19b against a direct prototype: edges
  made, ns per edge, worst distance from a finely sampled true offset. Decides
  Q1 and Q3, and whether the 5 to 15 times is real.
- **P2. A census of tight stretches**: how many curve pieces have a radius
  below h, how many pieces end inside one, how many pixels show it. Decides
  Q4.
- **P3. The covered shape**: the existing exact-area oracle against a swept
  model, over random paths with curves, tight bends and wide strokes: no hole,
  and no winding outside 0 and 1 at the edge except where listed.
- **P4. kurbo on the two predicted holes** (a circle stroked wider than its
  diameter; a tight parabola ending at its tip): confirms or refutes Summary 4
  in a minute.

## 5. Room for later

| Later wish | What it needs | What would shut it out |
|---|---|---|
| Width that varies along the stroke | offset points c(t) ± r(t)·n(t), or the envelope of circles of radius r, whose points lean by r′: c + r·(−r′·T ± √(1 − r′²)·N), valid while \|r′\| < 1 [I, the standard envelope]; an arc-length table | any method whose mathematics assumes one distance: kurbo's fit and the closed-form offset of an Euler spiral both do [R]. Sampling points does not |
| A brush along a curve | arc length and a normal at each point, to carry the brush's points (u along, v across) to c(s(u)) + v·N; the result is a fill, not a stroke | nothing, given the arc-length table |
| Dashes | arc length; cutting the centre line's description, not the path | a stroker that only takes whole paths: cut pieces lose their neighbours' tangents. Dash ends inside tight stretches are Summary 4's fault, so dashes raise the worth of Q2 |
| Hairlines | a least width and a coverage scale, in the renderer or above it | nothing in the stroker; it should pass very thin strokes through unchanged |
| Joins and caps on thin strokes | none: with the angle rule a round join of radius under the tolerance is one line by itself | nothing |
| Overlap removal for crossings (OQ-104) | lines on a grid | curve output would have to be flattened first; line output is ready for it |

design/036's proof is for one h. With a varying width the two inner edges at a
corner are no longer parallel to their pieces, and the proof must be redone
[I].

## Recommendation

1. **Land design/036 as approved.** Its corner rule, its closing rule and its
   tests are what any stroker of ours keeps. It mends the fault that is seen.
2. **Then design a stroker in two layers.**
   - *Layer A, per path, kept:* the centre line's description of section 3.
     Zero-length pieces and dots are settled here, once.
   - *Layer B, per width and level:* lines for both sides, joins and caps, at
     the level's tolerance, with the sum of all its errors held to the 1/16 px
     that fills have.
3. **Points on a curve by two step rules together, then a check.** Steps by
   Wang's formula bound the centre line's error; steps by tangent angle,
   2·acos(1 − tol/h) each, bound the turning of the normal; each step is then
   tested at its middle against the true offset point and halved if over.
   The two rules are Graphite's; the check is Skia's idea, and it is what
   makes the tolerance a fact, since nobody's count formula is proven: turning
   crowded at one end of a step can cost up to 8 times the even case [I, a
   line followed by a quick turn]. The Euler spiral rule would give fewer
   edges; it is tied to one width and to tuned constants. P1 says how many
   fewer.
4. **The inner side, in order:** design/036's rule at corners; plain offset
   points where the radius is above h; through the centre points wherever a
   stretch is tight or a piece ends in one. That last form cannot leave a
   hole. Trimming the inner side at its own crossing would remove the overlap
   at a tight bend's tip; it waits for P2.
5. **Direct forms for rectangles and circles**, as Skia and Impeller have:
   the corpus frame is a rectangle, and Shapeland's scenes are rectangles and
   circles.
6. **A crate of its own when it is built**, depending on no renderer and, if
   Layer A needs nothing from it, not on kurbo's stroker either. D-164
   applies: each choice above is the kind that needs its reason in the code.

What I would not do: fit curves; adopt Vello's shader as it stands (same inner
corners as kurbo, 32-bit floats, no evolutes found); remove overlaps in
general inside the stroker (design/036's remedy 2 belongs to OQ-104).

## Questions for the owner

**Q1. What does the stroker emit?** (a) Lines at a level's tolerance (pick):
no fit, one error instead of two, ready for varying width; bulkier, and tied
to a level. (b) Cubics, as kurbo: valid over a wide range of zoom; the fit is
the dear and least dependable part. (c) Both, lines by default.

**Q2. What does "right" mean for us?** (a) The swept shape, never a hole, and
winding 0 or 1 at the edge wherever a local rule can give it (pick). (b) Weak
correctness, as kurbo: simpler; holes at dash ends in tight stretches and in
very wide closed shapes [C]. (c) Winding 0 or 1 everywhere: needs general
overlap removal.

**Q3. Where do points go on a curve?** (a) Curve steps and angle steps
together, each checked at its middle (pick). (b) Euler spiral pieces with the
closed-form rule: fewest edges, one width only, constants tuned by its authors
for 32-bit floats. (c) Flatten the centre line, then stroke the polygon, as
Impeller: simplest, and the outer side then needs a round join at every vertex
to stay within tolerance.

**Q4. Tight curves and short pieces?** (a) Through the centre points now,
overlap accepted, trimming only if P2 shows it (pick). (b) Trim at once. (c)
Leave the reversed inner curve, as kurbo.

**Q5. Levels for stroke outlines?** (a) The fills' levels, a factor of 2
apart (pick): at most 1.41 times the edges needed. (b) A factor of 16, as
design/013 has for kurbo's cubics: up to 4 times the edges with lines. (c) No
levels, restroke on every change of scale.

**Q6. Where does it run, and when is it built?** (a) On the CPU when a level
is entered, lent threads allowed; a design doc after design/036 has landed,
with P1 run first as its evidence (pick). (b) Design now, in place of
design/036's step s2: one change of goldens less, a longer wait for the
Tiger's corners. (c) On the GPU from the start.

## Not known

- Nothing was run: no stroker, no renderer, no timing. Every cost is an
  estimate, and the two holes of Summary 4 are a model's, with 300 steps and
  about 1,900 sample points.
- Skia and Impeller were read by helper agents; I checked none of their file
  and function names myself.
- Nehab's and Kilgard's papers were not reread. What is said of Nehab comes
  through kurbo's comments and Levien and Uguray's summary; the PDF rule for
  dots and SVG 2's at-risk joins are from memory.
- Whether the two step rules with a middle check bound the error everywhere:
  one check at the middle can miss a peak elsewhere in the step, as kurbo's 8
  points can. P1 measures it; a proof is wanting.
- Whether trimming the inner side at its crossing gives exactly the swept
  shape's edge. The model says the loop is fully covered at a smooth bend; I
  did not test the trimmed outline.
- Why the Vello shader lacks the paper's evolutes.
- Forma's stroking and coverage, which a drop-in would bring: not read (out of
  bounds for this study).
