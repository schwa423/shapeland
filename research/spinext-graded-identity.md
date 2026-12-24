# Relaxing pixel identity by degrees: a study and a proposal

Status: Study (2026-12-23). A proposal, not a design. Nothing about
today's checks changes until the owner decides.
Basis: OQ-62, OQ-61, OQ-55; `spinext/SPEC.md` R35, R36, R46, R47;
design/003 (protected tests), design/023 (rule I), design/022 (the
4/255 bound of effects); D-103, D-109.
Reading and arithmetic only: nothing was built, run on a GPU or timed
here.

Marks: [M] measured in the document named; [C] computed here from
such figures (Appendix); [I] inferred; (memory) recalled, not looked
up. FU n: section n of `research/spinext-gpu-scaling-followup.md`.
**Every GPU figure quoted is from one Apple GPU under Metal** (the
development machine); nothing is known for another GPU family, for
Vulkan or for Android.

## Summary

**Terms.** *Identity*: `cpu`, `simd` and `metal` give the same bytes
(R46). *Level*: one step of an 8-bit value, 1/255. *Stage*: one part
of the pipeline (flatten, coverage, blend, an effect). *Seam*: a place
between two stages where the data can be captured and compared.
*Relaxed stage*: one allowed to differ from the reference within a
stated budget. *Budget*: how many values may differ by how much.
*Family*: one GPU model line with one driver.

**The proposal in six lines.**

1. Relax a stage only where no rule exists that every backend can
   compute alike at an acceptable cost. For path coverage such a rule
   exists (rule I), so path coverage stays exact. The first candidates
   are sources of coverage that need a square root or a transcendental
   function (OQ-61), and effects, which already have a tolerance.
2. Compare at seams, a stage at a time. A relaxed stage gets exact
   input and its output is compared with the reference's under a
   budget. Everything after it is checked **exactly**: the reference's
   later stages, run on the device's captured output, must give the
   device's final pixels byte for byte.
3. One device against itself stays exact whatever the budget: run to
   run, items shuffled, kept against redrawn, damage against full.
4. The budget has three parts: a set of values that must be equal
   (where the stage's own error model says no error can arise), a
   largest difference for any value, and counts by size of difference
   for a scene, a raster and a tile.
5. The budget is not what the daily check uses. A relaxed stage is
   still deterministic on one family, so each family's output is
   pinned like a golden and compared exactly every day. The budget
   decides only whether a new or changed family golden may be accepted.
6. A budget may be raised by the owner only, and never past the point
   where a listed seeded fault passes. The faults are the measure of
   whether a budget is honest.

**What the data on hand says** (section 4):

| Trial | Largest difference | Values differing | Usable as a budget? |
|---|---|---|---|
| Rule I against today's rule, coverage [M, FU 7] | 8 or 9 levels | 1.3 to 2.3% of listed values | No: wide enough to hide a shape moved by 1/32 px. One rule for all is the right tool (D-109) |
| Float against today's rule, coverage [M, FU 5] | 7 or 8 levels | 2.9 to 4.6% of edge values | No, for the same reason; and its bytes vary run to run |
| Float against the same formula computed exactly [C from FU 4] | 1 level | about 0.001 to 0.003% | Yes: a few hundred values on Paris, none by 2 |
| A frame's pixels, rule I against today's [M, FU 7] | 6 to 9 levels | 1.5 to 12.9% | No: grows with how many layers cross a pixel |

**The finding that matters most: a budget is only as useful as it is
tight, and it is tight only when the relaxed stage approximates the
reference's own formula.** Two different rules for the same shape
differ by the rounding of both, about 8 levels on a few percent of
values; a fault of the size worth catching fits inside that. A fast
form of the *same* formula differs by under one level on a few values
in a hundred thousand, and nearly every fault stands out.

**Which stages gain speed from being relaxed** (section 5): coverage
of paths (staged GPU time to pixels 0.65 and 0.74 of rule I's on
Paris [M, FU 9], but most of that is hidden in a frame); flattening on
the GPU (only if the integer rule sketched for it is refused); soft
shadows and blur (already relaxed); distance fields with smooth
falloff. Sorting, key building and blending gain nothing: they are
integer work already.

**Questions for the owner**, with a pick each:

| Question | Pick |
|---|---|
| Q1. Is path coverage relaxed? | No. Rule I or today's rule, identical on every backend |
| Q2. Where does a budget apply first? | Coverage from a distance field (OQ-61), on paper and on the CPU only; then effects are restated in the same form |
| Q3. The seam for coverage | 8-bit coverage after the fill rule, one byte a pixel of a raster or coverage image (this also answers OQ-55) |
| Q4. Daily check | Exact, against a pinned result per family; the budget judges only a new pinned result |
| Q5. How budgets are set | Rates per stage and family (a handful of numbers), never a free number per scene |
| Q6. Who may raise one | The owner, with the cause named; refused if a listed seeded fault then passes |
| Q7. Next step | A CPU-only count: full histograms, signs and run lengths for the trials of section 4 (no GPU) |

**Not known** (section 8, in short): the full histograms (only largest
and share were recorded); whether differences cluster; any second GPU;
the speed of a float kernel that sums in a fixed way; a proof of how a
coverage difference grows through blending.

## 1. What can go wrong with a budget

Stated first, because the check below is built against these.

1. **Creep.** A run fails by three pixels, the budget is raised by
   five, and after ten such raises it means nothing. The corpus
   comparison met this already: making five failing groups pass by
   tolerance would have needed the limit raised from 2 to 24.6 per
   mille or the edge tolerance from 32 to 226, at which "a renderer
   fault that moves an edge by half a pixel" passes
   (`research/spinext-corpus-failures.md`, option 4, rejected there).
2. **A real fault inside the noise.** A budget of "up to 8 levels on
   2% of values" accepts one shape drawn 1/32 px to the left: each
   pixel of a vertical edge changes by 255/32 ≈ 8 levels [C], and a
   100-pixel edge is 100 values among several hundred thousand
   allowed.
3. **A fault in one region.** A count over the whole picture cannot
   tell 300 scattered values from one 16 × 16 tile that is wholly
   wrong (256 values).
4. **Compounding.** Two relaxed stages in a row, or a relaxed stage
   under 30 blended layers (Paris's median list depth, FU 10), spread
   small differences: rule I changes 1.3 to 2.3% of coverage values
   and up to 12.9% of a frame's pixels [M, FU 7].
5. **The worst driver sets the budget.** With several families, one
   shared budget rises to whatever the loosest needs.
6. **No repeatability.** If a relaxed stage gives different bytes on
   each run, a rare fault looks like noise and cannot be reproduced.
   The float kernel as probed is such: its sums follow the order in
   which threads arrive (FU 5).
7. **A reference that moves.** If the budget is measured against
   another approximate renderer, both can drift together.
8. **Nobody looks.** A budget that passes with a large margin for a
   year hides that the stage improved, or that the test stopped
   reaching the stage at all.

## 2. The check proposed

### 2.1 What is compared, and where

Four comparisons for a stage S that is relaxed on a device D, with R
the reference (`cpu`):

| | Input | Compared | Rule |
|---|---|---|---|
| A. The stage | exact (R's, or checked equal to R's) | D's output of S against R's | the budget (2.2) |
| B. Everything after | D's captured output of S | R's later stages on that capture against D's final pixels | byte equality |
| C. D against itself | any | run to run; items shuffled; kept against redrawn; damage against full; tile sizes as R45 | byte equality |
| D. End to end | the scene | D's frame against R's frame | reported, with one loose bound (2.4); never the deciding check |

B is what keeps "everything after a relaxed stage still
deterministic" a tested claim and not a hope. It needs the stage's
output to be readable in a test, which `metal`'s stage tests already
do for today's buffers (`stage_check`, design/006): the model's input
buffers go in and each stage's output is compared with the model's.
The new part is that for one stage the comparison is graded.

C is R46 with one phrase removed for that stage: "or the
implementation". All its other clauses stand.

**The seam for coverage** (pick): the 8-bit coverage after the fill
rule (R32, R33), one byte a pixel of a raster. It is what the per-tile
path keeps (design/023 section 4), what its blend reads, and what a
coverage image of design/024 holds. V before the fill rule would be
finer (2,048 steps a pixel against 255), but no kernel keeps it. On
the present sort-based path the seam is the raster value (R30), which
a relaxed kernel would have no reason to produce; so a relaxed source
of coverage belongs with the per-tile path or with a coverage image.

### 2.2 The budget of a stage

Three parts, all three required.

**(a) Values that must be equal.** Every stage has a set of values
where its own arithmetic cannot round: for path coverage, a pixel no
segment crosses (R35: 0 or 255 exactly), and every tile classed solid
or empty; for a distance field, a pixel farther from the edge than the
falloff. The budget there is zero. This is the part that catches a
dropped carry, a tile classed wrongly, a wrong fill rule or a wrong
tile index: all of them put large errors where none is allowed. On
Paris at 1280 × 800, 58% of the bytes allocated to slots are edge
bytes, the only ones that could differ at all (27.3 of 47.0 MB)
[C from FU 10]; the rest are in set (a).

**(b) A largest difference for any value**, derived from the stage's
error model as R36 is, not observed. For a fast form of the
reference's formula the model gives a bound in units of V; divided by
2048/255 ≈ 8.03 units a level [C] it becomes levels. A value over it
fails the check whatever the counts say.

**(c) Counts by size, as tails.** For d = 1, 2, 3, ...: at most
B(d) values differing by d or more. Stated as tails, "many by one, few
by six" is one decreasing row. B(d) = rate(d) × (values not in set
(a)) + a small constant, with the rates a property of the stage and
the family, not of the scene (Q5). The same tails are applied at three
scales: the scene, each raster, each 16 × 16 tile. The tile and raster
limits are what stop a regional fault (failure 3): they are set from
the scene rate so that a tile exceeding them by chance is rare
(section 4.3 gives the arithmetic).

**Signs and runs.** Two more statistics are recorded: the sum of
signed differences in each tile, and the longest run of adjacent
differing values of one sign. A moved edge gives one sign along its
length; rounding should not. Whether to make them limits depends on
data that does not exist yet (section 8); under a tight budget the
tile count already does their work. For a smooth ramp they must *not*
be limits: there a difference of one level lies along a contour line,
connected and of one sign, and is legitimate (section 6).

### 2.3 How the budget is kept honest

1. **Pinned results, compared exactly.** By C a relaxed stage gives
   the same bytes every run on one family. So for each family and
   scene the check stores the hash of the stage's output, and its
   histogram against R. Day to day the comparison is equality with the
   pinned hash: no slack to creep into. The budget is consulted only
   when the hash changes or a family is added; the new result is
   accepted only inside the budget, and its histogram is stored beside
   the old one. The pinned file is protected like `goldens.txt`.
2. **Few numbers.** Rates per stage and family. A scene cannot get its
   own allowance, so adding scenes cannot loosen anything.
3. **Seeded faults.** The check is run on deliberately faulty outputs,
   as `stage_checks.rs` and `spinext-sort/tests/faulty.rs` do today.
   The list at least: one edge moved by 1/32 px; one fill moved by
   1/32 px; one carry dropped in one tile; one tile's fill rule
   swapped; one tile's records taken from its neighbour; every value
   of one raster raised by one level; a uniform bias of one unit of V.
   **A budget under which a listed fault passes is too loose by
   definition, and a raise that makes one pass is refused.** This
   gives a raise an objective ceiling.
4. **A raise names its cause**: which term of the error model grew and
   why, as each entry of `corpus-exceptions.txt` names its mechanism.
   A raise is a decision of the owner, recorded in
   `plan/decisions.md`.
5. **Headroom is reported, both ways.** The check prints each tail
   beside its limit. A result under a tenth of its limit is flagged:
   the limit is stale, or the test no longer reaches the stage. The
   corpus check does the like for an exception that starts passing.
6. **Per family.** A family that needs more gets its own entry and
   cause; the others' limits do not move (failure 5).
7. **Accuracy does not get worse.** The mean distance from exact area
   coverage on a fixed set (as pt1 reports it: Tiger 0.85 and 0.54,
   Paris 0.74 and 0.60 levels for today's rule and rule I) is recorded
   for the relaxed stage and may not rise without a decision. This
   ties the budget to the true shape and not only to another renderer
   (failure 7).

### 2.4 End to end

D's frame against R's is reported as a histogram and limited by one
bound a pixel: the sum, over the keys blended at that pixel, of each
key's coverage difference, plus a constant for rounding. It is
expected to hold because each blend step moves its result by no more
than the coverage difference it is given [I, not proved; section 8].
It is deliberately not the deciding check: comparison B already says
that the pixels are exactly what the captured coverage implies, and a
count over a frame's pixels grows with the depth of the layers
(failure 4).

## 3. What stays exact whatever is relaxed

- One backend against itself (comparison C).
- `cpu` against `simd`: neither has a reason to be relaxed.
- Every integer stage on every backend: keys, sorting, placing, the z
  list, blending, groups and clips, damage, images at whole pixels
  (design/024), gradients (exact in integers by
  `research/spinext-gradients-findings.md`).
- The set (a) of each relaxed stage.
- Preparation (R19, R19b), unless GPU flattening is taken up and its
  integer rule refused.

## 4. The proposal tried on paper

Only largest differences and shares were recorded for these runs; the
full histograms were not (the study tool of pt1 writes pixels,
differing, largest and mean a scene). So each trial below fills in the
first and last columns of a budget and not the middle.

### 4.1 Rule I against today's rule

Measured [FU 7; design/023 section 1]: coverage differs by at most 8
of 255 (9 on Tiger at 1280 × 800) on 1.3 to 2.3% of listed values; a
frame's pixels by at most 6 to 9 on 1.5 to 12.9% of pixels, "mostly by
1". Over the goldens [pt1, `spinext/PROGRESS.md` 2026-12-22 18:01]:
292 of 729 scenes differ, by up to 7 levels.

As a budget [C; the shares are a range over four scenes and it is not
recorded which scene has which]: on Paris at 1280 × 800, 29.1 million
listed values, so 380,000 to 670,000 may differ; of 1,024,000 pixels,
15,000 to 132,000.

Against the seeded faults: an edge moved by 1/32 px changes its pixels
by about 8 levels, inside the largest difference allowed, and a
hundred or a thousand of them vanish in the count. **This budget
fails its own test (2.3, point 3) and so would be refused.** Nothing
is lost: rule I is a rule every backend computes alike, so identity
holds under it with no budget (D-109). The trial shows what budgets
are *not* for: standing in for a change of rule.

### 4.2 Float coverage against today's rule

Measured [FU 5]: at most 8 of 255 after the fill rule (7 on Tiger at
1280 × 800); 2.9 to 4.6% of edge-slot values differ; values in
interior and empty slots equal. Before the fill rule [FU 4]: at most
89 to 97 units of 1/2048 (11 to 12 levels), 92.3 to 94.6% equal.

Set (a) passes: interior and empty slots are equal. Parts (b) and (c)
are as loose as in 4.1 and fail the same seeded faults. And
comparison C fails outright: the hash differs from run to run. So the
float kernel as probed is not admissible under this proposal, for two
separate reasons.

### 4.3 Float coverage against the same formula computed exactly

FU 4 separated the two sources of difference: the distance above "is
the spec's own rounding, not the kernels'". Against the closed form on
the true line in f64, the float kernels are off by at most 1 unit of
1/2048, on 0.008 to 0.026% of values, and the fixed-point one by at
most 3.

After the fill rule [C; assumes the difference falls evenly among the
units and the shares are of edge-slot values]: a change of one unit
moves the byte only when V sits at one of 255 thresholds in 2,048, a
chance of 12.5%. So about 0.001 to 0.003% of edge values differ, each
by exactly one level:

| | Edge values | Expected to differ by 1 | By 2 or more |
|---|---|---|---|
| Tiger 1280 × 800 | 1.5 million | 15 to 48 | 0 |
| Tiger 2048 × 2048 | 4.1 million | 41 to 134 | 0 |
| Paris 1280 × 800 | 27.3 million | 270 to 880 | 0 |
| Paris 2048 × 2048 | 53.7 million | 530 to 1,740 | 0 |

A budget from this: (a) as above; (b) one level; (c) B(1) at a rate of
about 6 in 100,000 edge values (twice the higher figure), B(2) = 0.
Tiles [C; assumes differences fall independently, which is not
known]: a tile then expects under 0.01 differing values; over a Paris
frame about 0.3 to 7 tiles would hold two, and a tile holding three
would occur in about one frame in 50 to 3,000. So "no tile holds three
or more" is a usable limit, with two as a warning.

Against the seeded faults: every one that moves a value by 2 levels or
more fails at (b), including the edge and the fill moved by 1/32 px.
A dropped carry, a swapped fill rule and a neighbour's records fail at
(a) or (b). "Every value of one raster raised by one level" fails the
tile limit on every tile of that raster. **The one fault of the list
that could pass is a bias of one unit of V confined to few tiles**: it
moves about one edge value in eight by one level, two to four in a
tile with 16 to 32 edge values, so it fails the tile limit in most
tiles it touches but can pass in a tile with few edge values. That is
the resolution of this budget, said plainly: **a fault smaller than
one level on a handful of values is accepted. That is what relaxing
means**, and the owner should decide knowing it.

What this trial does not give: a reference. The closed form on the
true line in f64 is no rule of `SPEC.md`. The nearest rule is rule I,
which is the exact area beside a straight band piece with one floor
(design/023 section 1). A float kernel that took rule I's band pieces
(its integer row cuts) and only the area in float would differ from
rule I by under one unit a crossed column line plus the float's own
error [I]; such a kernel has not been written or timed, and its row
cuts are the divisions the float form was fast for lacking.

### 4.4 The accuracy check (R36, check 7) as a model

Check 7 is a relaxed check that exists today: coverage against an
exact-area oracle, within a derived bound. Observed [SPEC, informative
note under R36]: largest error 9.03 levels where the bound was 38.1;
the largest ratio of error to bound 0.965. Rule I [design/023, 6,000
polygons]: at most 8.05 levels (today's 9.22), 0.970 of the bound;
pt1's own set reads the other way (6.8 for today's rule, 8.3 for rule
I), so the worst pixel depends on the set.

Two lessons. A derived bound is safe against creep (it is a theorem)
but loose: the mean error is 0.5 to 0.85 levels [pt1] under a bound of
4.5 and more, so a kernel several times worse on average would pass.
That is why 2.2 asks for the bound *and* the counts, and why 2.3
records the mean. And the bound is per pixel from the geometry at that
pixel (the number of crossing segments), which is the form part (b)
should take.

## 5. Which stages gain speed from being relaxed

| Stage | Exact today by | Gain from relaxing | Source |
|---|---|---|---|
| Flattening | f64 with correctly rounded roots, on the CPU | On the GPU only. A cold crossing on Paris at 1280 × 800 from 73 ms to about 39 to 46 [I there]. An integer rule is sketched that keeps identity, so the gain of relaxing over that rule is unknown | `research/spinext-gpu-flattening-findings.md` |
| Path coverage | integer walk, or rule I | Staged GPU ms to pixels, Paris: float 4.09 and 8.07, rule I 6.25 and 10.92, present 7.20 and 15.27: float is 0.65 and 0.74 of rule I | [M, FU 9] |
| Key building, sort, place, z list | integers | none | [I] |
| Blending, groups, clips | 8-bit integers | none known. Fixed-function blending by a render pass would be a relaxation; its rounding is not specified exactly (memory) and nothing is measured | [I] |
| Gradients | integers, proposed | none needed | gradients findings |
| Images at any scale | open (design/029) | not known | |
| Blur, shadows | already relaxed: within 4/255 of an f64 reference | already taken | design/022 |
| Coverage from distance fields | nothing yet | section 6 | OQ-61 |

**The coverage figure needs a caution.** Staged gains have not reached
frames. Rule I's staged time was 0.73 and 0.72 of today's rule in the
per-tile path, and judged as frames it reads 0.84 to 1.04 of it
(`spinext/reports/per-tile-zoom-trimmed.md`), because most raster work
runs while the CPU prepares (design/019). So float over rule I, worth
2.2 and 2.9 ms staged on Paris, is likely worth less in a frame on
this machine [I], on Paris frames of 17 to 64 ms. It could be worth more
where the GPU is the slower side, as on a phone (D-103): not known.

## 6. What a distance-field source of coverage would need

OQ-61: rounded rectangles, soft shadows, glows, smooth unions, noise.

1. **Its own definition of coverage.** A distance field gives coverage
   as a function of the distance at the pixel, not as an area. No
   budget relates it to a path's coverage; it needs its own rule text,
   and a reference that computes that rule on the CPU.
2. **Exact first, where it can be.** The gradients study found that a
   square root can be exact on every backend as "the largest integer
   whose square fits", whatever a GPU's own root rounds to. By the
   same step a circle, a rounded rectangle and a capsule with a linear
   falloff can be exact in integers [I, not checked here]; so can a
   polynomial smooth union, a noise built on an integer hash, and any
   falloff the rule defines by a table. Those need no budget. A budget
   is left for what has no cheap exact form: a Gaussian falloff
   computed directly, exponentials, arc tangents.
3. **The set (a).** A bound on the distance over a tile classes it
   empty or solid without evaluating its pixels (OQ-61's "cheaply").
   The class must be safe: a tile is classed solid only where the
   reference gives 255 at every pixel. With that, a class error is a
   large difference where none is allowed, and fails.
4. **The largest difference (b)** from the function's slope: a falloff
   over w pixels changes by 255/w levels a pixel, so an error of e
   pixels in the distance is 255·e/w levels [C]. A wide soft shadow
   (w = 100) forgives a coarse distance; a crisp edge (w = 1) needs
   the distance to 1/255 px for one level.
5. **Repeatability is easier than for paths.** The value is a function
   of one pixel with no sum over records, so no order can change it
   [I]. Family by family it may still differ: shader compilers may
   contract a multiply and an add into one operation and need not
   round a root correctly (memory; to be checked for Metal and for
   SPIR-V before any design).
6. **The cluster rule changes.** On a smooth ramp a one-level
   difference lies along a contour: connected, one sign, long. The
   signs and runs of 2.2 must not be limits here. In their place, as
   design/022's step e2 has it for blur: no step along the ramp more
   than one level above the reference's.
7. **Whether 8 bits are enough** for a wide ramp is a question of
   banding in the reference itself, apart from the budget; e2's ramp
   test is the model.
8. **The seam** is the coverage byte a pixel: a slot of the per-tile
   path, or a coverage image of design/024 on the present path. The
   blend after it does not change and stays exact (comparison B).
9. **One dispatch a kind**, never one an item (OQ-61, and the rule
   that nothing scales dispatches with the item count).

## 7. Files that would change, if adopted

None changes now. All of these are protected under design/003 or are
approved texts:

- `spinext/SPEC.md`: R46 ("or the implementation", for a relaxed stage
  only); R47 items 2, 8, 11 and 12 ("byte-identical to `cpu`"); a new
  rule for a budget's three parts; a rule for each new source of
  coverage.
- `spinext-testkit`: `compare.rs` (a graded comparison beside
  `compare_exact` and `compare_tolerant`, whose three constants do not
  change) and `tests/compare.rs`; `conformance.rs` (check 2, as OQ-55
  asks; a new check for comparisons A and B); `goldens.txt` or a file
  beside it for the pinned results a family.
- `spinext-metal`: `tests/stage_check` and `stage_checks.rs` (a graded
  stage and its seeded faults), `model_conformance.rs`,
  `gpu_render.rs`.
- design/003: "changes to an oracle, a comparison tool or a tolerance
  stop the run" gains the rule on raises (2.3).
- design/023: its alternative "float coverage ... no exact oracle for
  a port" would point here.
- `plan/open-questions.md` and `plan/decisions.md`, by the main
  session, when the owner decides.

## 8. Not known

- **The histograms.** No table holds counts by size of difference, by
  sign, by tile or by run length for any trial of section 4. The
  middle of every budget above is empty for that reason. A CPU-only
  count would fill it: pt1's study tool compares two CPU renderers and
  could write them; a float form of the same formula on the CPU would
  give 4.3's figures directly. No GPU is needed (Q7).
- **Independence.** The tile arithmetic of 4.3 assumes differing
  values fall independently. Along a straight edge rounding repeats
  with the slope's period, so they may not.
- **The share's base in FU 4** (0.008 to 0.026%): taken here as edge
  values; the text says "pixels".
- **A float kernel that repeats.** Rounding each term to a whole unit
  before an integer sum would make the sum independent of order [I];
  its cost, and how it then compares with the 32-bit fixed-point form
  (2 to 3 times slower than float, FU 4) and with rule I, is not
  measured.
- **Growth through blending.** The bound of 2.4 is argued, not proved,
  and not checked against the 12.9% figure.
- **Other families.** Whether one family gives the same bytes across
  driver versions; how many pinned results an Android target would
  mean. If the number is large, pinned results cover only the devices
  in a lab and the budget becomes the only check elsewhere, with
  creep (failure 1) held back by the seeded faults alone.
- **Metal and SPIR-V precision rules** for roots, contraction and
  fast math: quoted from memory above, to be read before a design.
- **Two relaxed stages in one frame.** Each is tested with exact
  input; their joint effect is covered only by comparison B and the
  bound of 2.4.
- **Whether the owner's eye agrees with the counts.** Ten pixels in a
  row show and ten scattered do not (OQ-62); the tile limit is a
  stand-in for that, not a model of vision.

## Appendix: the arithmetic

- Levels a unit: 255/2048 = 0.1245; units a level: 8.03. A shift of
  1/32 px at a vertical edge: 255/32 = 7.97 levels.
- Edge values: edge slots × 256 (FU 10): 5,750, 16,167, 106,493 and
  209,673 slots give 1.47, 4.14, 27.26 and 53.68 million. Listed
  values, Paris 1280 × 800: 29.11 million (FU 10, bytes written).
- Differing by one level: edge values × share × 0.1245, with shares
  0.00008 and 0.00026.
- A tile: 256 values, so a mean of 0.0026 to 0.0083 differing; by a
  Poisson count, the chance of two or more is 3.2 to 34 in a million
  and of three or more 2.8 to 94 in a thousand million; times 106,493
  and 209,673 tiles.
- Ratios of section 5: 4.09/6.25, 8.07/10.92 (FU 9).
