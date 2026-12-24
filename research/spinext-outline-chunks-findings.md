# Findings: working on only the part of a large outline that is in view

Charter: [spinext-outline-chunks.md](spinext-outline-chunks.md). Reading,
arithmetic and a Python reference of the rules; nothing built, nothing timed,
no GPU. Marks: [M] measured in a named report; [T] counted in a report's
table; [C] computed here from those; [R] read in the code or `SPEC.md`;
[P] run in the Python reference; [I] inferred; [G] guessed.

## In plain words

- **It is exact, and simpler than the charter's form.** Any stretch of an
  outline whose box misses the wanted area can be replaced by one straight
  line between its two end points: on the left, the right, above or below
  alike. Every pixel of the area keeps its byte, under today's rule and under
  rule I, both fill rules. The outline stays closed, so no renderer has to
  know. 6,000 random cases and 250,816 pixels: no difference [P].
- **The code already does this for one curve at a time**: the demo's clipper
  lets a chord stand for a curve whose box misses the guard rectangle G [R].
  New is doing it for runs of curves, in a tree kept with the shape, so that
  the part out of view is not even walked.
- **The scenes we time gain little**: at most about 1.5 to 2 ms of a 7.6 ms
  Paris deep-zoom frame [I], under 1 ms elsewhere [G]. Paris is 50,620 small
  shapes, and culling whole shapes already does this work. It matters for a
  single outline far larger than the view: a coast, a river, a long road, a
  contour line. No scene we have holds one.
- **With the grid of pieces it takes the index's place** and, unlike the
  index, survives zoom and rotation. It does not remove the hitch of a level
  change on Paris, which comes from tens of thousands of small curved paths.
- **Recommendation:** record it as the way form B of `pt0q` gets its
  segments; do not build it for today's scenes. First a count (no kernel),
  with a coast made in code beside the real scenes, by the rule in section 5.

## 1. Is it exact

**The rule.** Cut a subpath into runs of consecutive commands. A run's box is
the box of its control points. If the box, placed, misses the area (a
rectangle of whole pixels), the run's inner points are left out: the polygon
goes straight from the run's first point to its last. Runs that meet the area
are processed whole.

**Why it holds** [I, from R24 to R35]. The run and its chord reversed form a
closed polygon inside the run's box (a box is convex, so the chord and every
curve point lie in it). In a pixel row of the area that polygon lies wholly
left or wholly right of the area's pixels, or the row is not the area's.
Wholly right or outside the rows it gives nothing. Wholly left it gives each
pixel 64 times the sum of its covers in that row, and the covers of a closed
polygon in a row sum to zero (P3): a cover is a difference of y values
clamped to the row, and y is never rounded at a row line (R24). So only the
two end points matter, and of them only y.

**Tested** [P]: a reference of R18 to R20 (rounding after the transform),
R24 to R33 (cuts by exact fractions) and rule I as
`spinext-gpu-scaling-followup.md` states it. Random closed outlines of 4 to
15 lines, quadratics and cubics; identity, rotation with scale, shear; runs
of 1 to 4 commands; areas of up to 14 by 10 pixels on, near and far from the
shape. Four seeds of 1,500 cases:

| | Result |
|---|---|
| Runs replaced by chords, box at least a pixel off the area | 14,556, of them 6,025 on the left; 0 cases differ, R31's V and rule I |
| The same, a box that only touches the area's edge counted as missing | 0 differ |
| Box taken in the shape's own coordinates, its four corners transformed (the form that outlives the view), touching allowed | 13,930 chords; 0 differ |
| The charter's form: chord on the left, run dropped elsewhere | 0 differ in the area |
| Planted: every run replaced, those meeting the area too | caught in 2,430 of 3,636 cases |
| Planted: a left chord's end moved one subpixel in y | caught in 195 of 2,245 cases |
| Planted: that end moved one subpixel in x | never differs, as the argument says |

By hand: a left run that leaves the area's rows and comes back three times,
with vertical edges on the area's left line and rows cut by the area's top
and bottom; a run whose box meets the area (a chord there does differ).

**The points the charter names.**

- *Rounding.* The chord's ends must be the very integers their neighbours
  use. Under R19 they are curve end points, transformed and rounded each on
  its own, so they are. Under R19b they must be the stored points of the
  whole path, with the whole path's origin and exponent (F4, F5): a part
  flattened as a path of its own would get another grid and other integers
  [R, I]. R19b itself is not in the reference; its error budget (G7, 1/256
  pixel) is far below the half subpixel that could move a point across the
  area's edge [I].
- *A run that touches the area's edge.* V is equal. The stored pair (cover,
  area) of the area's first column is not: a vertical piece on the left line
  belongs to that column with area 0 (R26), and the chord does not put it
  there (3 pixels in the hand case) [P]. Keep the box a pixel off: it costs
  nothing, and raster values then agree too.
- *Open outlines.* R20 closes every subpath and a chord keeps it closed.
  Dropping runs, as the charter words it, opens the outline: equal in the
  area, but the raster then needs pt0's box cut and its flag for rasters
  that do not close. Chords on all four sides avoid that.
- *Both fill rules* work on V. *Group clips*: a clip's raster is read at
  surface pixels only, so the same area serves [I]; no test has one.

**What is not equal, and what follows.**

- Pixels outside the area differ. Such a raster may be read only in its
  area, so its key must name the area or the choice of runs, as a clipped
  raster's key names G today [R]; a raster shared by several instances, or
  read beyond the surface (a blur's margin), needs an area holding every read.
- Errors. A run left out is not range-checked (R17) or counted (R21). Under
  R19b both come from the whole box and a count known at the level (G3, F2),
  so they stay on the whole shape. Under R19 a shape whose box is within a
  pixel of the limit must be walked whole [I].
- A chord never adds work: it crosses no more grid lines than its run [I].

**A second exact form** [P, 400 cases, whole raster value equal]. The outline
equals the polygon through all run ends plus, for each run, the closed loop
of the run and its chord reversed (P4: a reversed segment cancels exactly).
Loops whose box misses the area are left out. Each part is an ordinary closed
subpath, so a run's flattened points can be made once and kept unchanged.

## 2. What the code does today

| Today | Where | What it does out of view | With runs |
|---|---|---|---|
| Culling | the demo's frame pass | a shape whose control box misses G is not made [R] | the same test, one run a shape |
| Clipping of oversized shapes (a control point beyond 2^14 pixels) | the demo's clipper | transforms every control point; a curve off G is not evaluated, its chord stands; then tests every segment against G and projects the rest onto G's border, for R7's range [R] | the walk shrinks to the runs near G; projection stays, since a chord's ends can still be out of range |
| Shapes not oversized | `spinext-core` flattening, the GPU's placing | flattened whole at each new level; a thread a stored segment each frame the view changes [R] | only runs near the area |
| Trimming (`spinext-pt0`, not merged) | `cut_box`, `pt_enumerate` | cuts the box of slots; every segment is still read, and one left of the box adds its cover to column 0 [R] | cuts the segments too; the two fit, and a left chord is an ordinary left segment there |

Counted out of view, from existing tables:

| Frame | In view | Processed | Source |
|---|---|---|---|
| Paris 1280 deep zoom | 31 shapes, 29 or 28 clipped; 1,209 and 1,774 segments kept after clipping | every command of those shapes; their number is in no table | [M, `paris-profile.md`] |
| Paris zoomed in 4 times (crossing) | 20,592 of 50,620 shapes meet G | all of them whole; how many of their segments lie off G is in no table | [M, design/017] |
| Paris 1280, shapes crossing G's edge on the `remake` pans | 438 shapes, 93,373 of 1,096,346 segments (8.5%) | whole | [T, pt0p] |
| Tiger 1280, the same | 3 of 182 shapes, 4,014 of 46,670 segments (8.6%) | whole | [T] |
| Side-scroller hills | 5 outlines of 240 segments, two surfaces wide | about 600 segments off the screen, 0.01 ms at 19 ns | [C, design/020] |

So today's scenes can save less than the 8.5% of segments in shapes that
cross G. Only on the deep zoom is most of what is walked out of view [I].

## 3. The gain

Rates: first preparation 19 ns a segment; a new level 34 ns a stored segment
and 120 ns a path; a culled shape 37 to 46 ns [M, `app-side-scroller.md`,
`spinext-cpu-frame-cost-findings.md`, `review-gpu-placing.md`].

| Frame | Today, ms | Saved at most, ms | Mark |
|---|---|---|---|
| Paris deep zoom | 7.6 | 1.5 to 2: the clipper's share is 1.7 to 2.2, nearly all of it a walk of outlines off G | [I]; less if the GPU's wait (2.9) hides it |
| Paris steady zoom | 24.1 | under 0.5: at most 8.5% of segments, about half of them in G | [G] |
| Paris cold level change | 31 to 61 | under 1: 34 ns times the same few percent | [G] |
| Tiger | 1.9 to 3.9 | under 0.1: 4,014 segments at 19 ns | [C] |
| Per-tile, a pan that leaves G (Paris 1280) | +5.3 for 93,373 segments made again | part of it; keeping the segments saves more (`per-tile-pieces-notes.md`) | [I] |
| One outline of a million segments, seen from close | 34 at a level change, 19 where the CPU prepares it, a GPU thread a segment a frame | all but the part in view | [C] |

**Which content.** A map of single long outlines: a coast, a river, a
motorway as one stroke outline, contour lines; a plan with a long border; a
game level's ground as one polygon. From memory, not read here: map tile
formats cut such outlines to tiles ahead of time for this reason, and CPU
rasterizers clip edges to the device and keep what lies left as vertical
edges.

A coast is straight-edged, and such paths are already shared across levels
(design/027) [M, `shared-levels.md`]: there the gain is the per-frame
placing and, per-tile, the count and write passes, not the level change.

## 4. With the grid of pieces, and at a level change

**It replaces the index** of `pt0q`'s second reading, and is the better form
[I]:

| | Index (row sums a square) | Runs with boxes |
|---|---|---|
| Made | once a shape, transform and phase | once a shape |
| Outlives | whole-pixel pans only; every zoom frame throws it away | zoom, pan, rotation |
| Gives a new square | its segments and its left edge's row sums | the runs that meet it, and chords for the rest |
| Bytes | 1 to 4 a slot of the shape's whole box: megabytes | about 4 a curve (section 5) |
| Kernel change | a seed for column 0 and a skip in `pt_count` | none: a chord is a segment left of the box |

- A tree over the runs (each node the box of its children) gives one chord
  for a whole branch that misses the square: a square costs the runs it
  meets plus a few chords per level of the tree, each adding its cover in
  the square's pixel rows as a row sum would be read.
- Pieces can be made lazily while zooming, because the runs are in the
  shape's own coordinates. Only the choice, a walk of the tree, is per view,
  and a choice made for a region stays right while the area lies inside it:
  zooming in keeps it, and so does a pan inside G [I].

**A level change.** Only the runs chosen are flattened at the new level, the
rest when first needed; the second form of section 1 lets each run's points
be kept unchanged. That removes the hitch for one curved outline larger than
the view. It does nothing for Paris, whose hitch is 35,860 curved paths made
at once [M], each a single run. Preparing a level ahead (design/031) stays
the answer there.

**What it does not solve.** Oversized shapes still fail the range check of
GPU placing (G3) through their far chord ends, so the 28 or 29 shapes of the
deep zoom stay on the CPU's clipper [I].

## 5. Runs: length, bytes, owner, probe

- **Length.** Testing a node is four corner transforms and four compares,
  some 10 to 20 ns [G]; a curve costs at least 34 ns for each stored segment
  [M]. Leaves of 16 curves, counted also at 8, 32 and 64. Only shapes of 256
  curves or more get runs; the rest keep their one box.
- **Inside one curve** the same holds between two of its points. Under R17
  a curve has at most 1,492 points, so this waits.
- **Bytes.** A box of four f64 is 32 bytes and a binary tree has two nodes
  a leaf: 4 bytes a curve at 16, 4 MB for a million curves [C].
- **Who makes them.** Whoever makes the shape's control box: R19b's F3 walks
  every point once already. They belong beside the path in the retention
  layer; the renderer only gets an ordinary closed outline, as Forma would.
- **Probe `chunks0`, a count on the CPU, no kernel, no timing.** For each
  bench view of Paris and Tiger (zoom, the crossings, deep zoom, the pans
  that make G again), the hills, and a coast made in code (one closed outline
  of 2^20 points, at 1, 16, 256 and 4,096 times): shapes with runs; stored
  segments in runs that meet G, against all of the shapes kept; nodes
  visited; bytes; at each leaf size.
- **Rule, fixed before the count.** A design is written if (a) on a real
  scene's row the segments walked fall by a quarter or the frame by 1 ms at
  the rates above, or (b) the coast at 16 times and beyond walks at most
  twice the segments that lie in G. If only (b) passes, the idea is parked
  with pt0q's form B until a scene with long outlines is wanted. If the deep
  zoom passes (a), the first step is the clipper choosing by runs (demo code,
  about 150 lines [G]), judged on `place_instances` falling by 1 ms of 4.0
  with the twelve zoom frames' pixels equal.

## Not known

- How many commands the 29 clipped shapes of the deep zoom hold, and so how
  much of the clipper's time is the walk out of view.
- The share of segments off G among the shapes kept on Paris's zoomed views.
- Whether two rows of the flat stage may name one fill, which the second
  form of section 1 would use; a copy of the chosen points needs no such
  thing [R].
- R19b in the reference; group clips and blurs in any test; GPU time a
  segment out of view.
- Nothing here assumes Metal or an Apple GPU (D-103).
