# 005 — Path clips for Spinext
Status: Approved (2026-12-12)
Answers: none; amends the scope of [design/003](003-spinext.md)

## Context

Spinext clips an instance to a rectangle and nothing else (SPEC R12).
Josh requires clipping to a path: a view with rounded corners, for
example. [research/spinext-path-clips.md](../research/spinext-path-clips.md)
compares three semantics; Josh chose its option C on 2026-12-13. This
doc turns that choice into a plan. One renderer exists today (`cpu`);
after S3 and S4 there would be three to change, so clips are built
before S3.

Terms, as in SPEC.md: a *raster* is a rasterized fill; an *instance*
places a raster at a whole-pixel offset with a colour; a *group* is a
set of instances composited on their own layer, which is then scaled
by the group's opacity and blended onto what is beneath.

## Goals / Non-goals

Goals:

- A group can carry a clip, and its contents show only inside it, with
  an antialiased edge and no seams between the contents.
- The three renderers stay byte-identical, and tile-size independence,
  translation invariance and the damage rules (R43 to R45) hold as
  written.
- Existing results change only where the pass-through rule below
  requires it: a group of opacity 255 without a clip is no longer
  isolated. Measured on the frozen goldens, that changes 4 of 580
  hashes, by one level in one channel at a few hundred pixels each,
  and no fixture or worked example.
- A tile needs an extra layer only where the clip's edge crosses it.

Non-goals:

- Inverse clips and alpha masks. Both fit the same slot later.
- Clips on single instances (the rectangle of R12 stays).
- Cheaper clips for content that scales or rotates every frame. Such a
  clip is rasterized again each frame, as any raster is.

## Design

**Data model.** `Group` in `spinext-core` gains
`clip: Option<GroupClip>`, where `GroupClip` is a raster id and a
whole-pixel offset. A clip raster is an ordinary raster: prepared,
rasterized, retained, released and reused by the existing rules, with
its own fill rule. Validation: the raster exists; the existing limits
apply. A rounded-rectangle clip that moves by whole pixels is never
rasterized again.

**Semantics.** Let c be the clip raster's coverage at a surface pixel,
0 to 255, computed as an instance's coverage is (R37) with no clip
rectangle; a group without a clip has c = 255 everywhere. Each group
has, at each pixel, one *factor* f that combines c with the group's
opacity o by the integer formula R38 uses, so that f = 255 exactly when
c = 255 and o = 255, and f = 0 when either is 0. Then, for every group,
clipped or not:

- f = 255: the group is *passed through* at that pixel. It is not
  opened; its instances and subgroups composite directly onto the
  enclosing level, as if they were not in a group.
- otherwise: the group is isolated. Its contents are composited onto a
  transparent layer, and on close the layer is scaled by f and blended
  (R40 step 4). With f = 0 the group and everything in it contribute
  nothing.

This is the definition of the pixel's value, not an optimization. So a
renderer may skip a clipped group in a tile the clip does not touch,
and draw a group's contents directly in a tile where its factor is 255
throughout, and get exactly the defined bytes.

One rule covers clipped and unclipped groups, so a clip that fully
covers a pixel gives the bytes that no clip gives. It changes the SPEC
for frames without clips in one respect: a group of opacity 255 was
isolated, and is now passed through. Integer source-over is not
associative, so that can move a byte by one level where the group's
contents overlap with partial alpha. An opaque group then costs no
layer in any renderer.

**Coverage is one number per pixel.** A clip acts on a pixel through c
alone, and the content through its own coverage a, so the result is
a·c/255 whatever the geometry inside the pixel. The true area of the
intersection can be anywhere from max(0, a + c − 255) to min(a, c), so
the result can be off by up to a quarter of a pixel's coverage, only at
pixels that both an edge of the clip and an edge of the content cross.
Content on the far side of the clip's edge leaks a little; content
whose edge coincides with the clip's edge is eroded. This is accepted
and documented, as in other renderers that clip by coverage. The SPEC
states the bound with a worked pixel for each case, and advises that
content in a clipped group extend past the clip's edge (a plain
rectangle for a background), so the clip alone supplies the edge.
Exact alternatives (intersecting geometry before rasterizing, or a
sample mask per pixel) give up raster reuse or replace the coverage
model, and are not pursued.

**Rectangular clips stay whole-pixel.** An instance's clip rectangle
(R12) is unchanged and remains the way to clip to a rectangle: it is
exact, so two views that share an edge meet with no seam. The scene
layer snaps rectangular view bounds to device pixels. Flatland does the
same today: its global clip regions are integer rectangles, converted
from the transformed float rectangle by truncation
(`MatrixMultiplyRectHelper()` in Scenic's `global_matrix_data.cc`). A
path clip is for shapes a rectangle cannot give, such as rounded
corners. A rectangle at a fractional position can be had as a path
clip, with an antialiased edge that shows the background where two such
views meet.

**The two clips agree where they overlap.** They are separate in the
data model, for cost: a rectangle clip is four integers on an instance
and needs no raster, no keys and no layer, while a path clip is a
raster on a group. They are one notion in meaning. A path clip whose
path is a whole-pixel rectangle has c = 0 or c = 255 at every pixel, so
by the three cases above it renders the same bytes as intersecting that
rectangle into the clip rectangle of every instance in the group. The
SPEC amendment states this as a property, the combined factor is chosen
so that it also holds with group opacity below 255 (c = 255 must give
exactly the opacity), and a conformance check tests it. A renderer or
the scene layer may therefore lower a rectangular path clip to
rectangle clips.

**What forces a new clip raster.** The same things as for a fill: a
fractional translation, a scale, a rotation or a change of shape. A
clip's cost follows its outline, so this is small next to rasterizing
the contents, except for a view that is resized while its contents do
not change, where the clip is the only raster made each frame. Building
a rounded rectangle from a whole-pixel rectangle and four shared corner
rasters would avoid that; it needs inverse clips and is left for later.

**Nesting.** Nested clipped groups follow the stack procedure, so
their coverages multiply at edge pixels. Two clips with a coincident
edge give c² there, the usual limit of coverage as alpha. The depth
limit of 32 (R13) counts clipped and unclipped groups together.

**Damage.** Unchanged in the renderer, since a pixel's value still
depends on the scene at that pixel only. The scene layer damages the
union of a clip's old and new bounds when it moves or changes.

**Crates touched.** `spinext-core` (`Group`, validation, `Frame`
helpers), `spinext-cpu` (R40's procedure and the counters' group
depth), `spinext-testkit` (generators, fixtures loader, a conformance
check, goldens), `spinext/spec-check` (the Python prototype),
`spinext/SPEC.md`, `spinext/COUNTERS.md`.

### What approval of this doc covers

Per design/003's clarification 8, each change to approved text or to a
protected test input is listed. Approval covers these and no others:

1. `SPEC.md`: R13 gains the optional clip; R40 gains the factor with
   its exact integer formula and the pass-through rule for every
   group; R41's examples gain the two per-tile shortcuts; new worked
   examples; new rule numbers after R47. For a frame without clips,
   results change only for groups of opacity 255, which are now passed
   through. The main session writes the text under this
   doc's semantics, and the milestone report lists the diff. A choice
   this doc does not determine stops the run and asks.
2. Fixtures: new files only, generated by the extended prototype.
   `check-fixtures.sh` must still reproduce the existing ones.
3. Conformance: one new check for clipped frames, and the existing
   random-sequence and tile-size checks run on clipped scenes too.
4. Generators: clipped groups behind a setting that is off by default,
   so every pinned hash holds.
5. Corpus manifest: resvg's `masking/clip-path` entries that use plain
   shapes are added. resvg clips with an isolated mask, which agrees
   with this design up to rounding. An entry that fails is not excepted
   without Josh, as today.
6. Goldens: new entries, and the existing hashes that the
   pass-through rule changes are regenerated: the three multi-app
   scenes and `corpus/painting/context/in-nested-use.svg`, as measured.
   Before regenerating, the step shows that each changed golden differs
   from the old render by at most one level per channel and that no
   other hash changes. A different set of changed hashes stops the run
   and asks.
7. `COUNTERS.md`: a clip adds keys for the clip raster and a group
   level only in tiles its edge crosses; definitions are extended, and
   existing counters keep their values on scenes without clips.
   The group-tile counters include one for tiles that have a pixel
   whose factor is strictly between 0 and 255, the tiles where a
   renderer needs a buffer.

`exact_area.rs` and `compare.rs` do not change.

### Steps

A short milestone, tagged `spinext-clips`, run as design/003 runs
milestones, after S2 closes and before S3:

1. SPEC amendment, worked examples, prototype and new fixtures.
2. `spinext-core` types and validation; tests first, ignored.
3. `cpu`.
4. Test kit: generators, the new check, corpus entries, goldens.
5. Counters and a multi-app scene variant with rounded window clips;
   rerun the S2 measurements on it and add a section to the report.
6. Panel review, fixes, report, tag, push.

## Portability notes

Core-portable. Flatland clips views to rectangles today; a path clip
on a group is the same notion with a general shape, and nothing here
is prototype-only. The renderer boundary is unaffected, and Forma is
not involved.

## Testing plan

- The prototype's fixtures for clipped frames, including the three
  cases at single pixels, a nested clip, and a clip with group opacity.
- The oracle bounds the clip raster's coverage as it does any raster's.
- Tile-size independence and "incremental equals fresh" on random
  clipped scenes.
- A test that a clipped pair of overlapping opaque instances shows no
  background at the clip's edge beyond what c allows (the seam that
  per-instance clipping would give).
- A whole-pixel rectangular path clip renders the same bytes as the
  rectangle intersected into each instance's clip, with group opacity
  255 and below.
- A group of opacity 255 without a clip renders the same bytes as its
  instances outside any group, including nested inside an isolated
  group and around one.
- The two worked pixels for coverage at a clip's edge (leak and
  erosion) give the stated values.
- resvg's plain-shape clip-path corpus entries.
- Mutations for each new test, as in S1 and S2.

## Alternatives considered

- **A, clip per instance.** Simple, and wrong where clipped contents
  overlap along the clip's edge: the background shows through as a
  seam. It also repeats the clip for every instance.
- **B, clip as an always-isolated group.** Simpler to state. It costs
  a layer across every clipped view, where C costs one only along the
  edge.
- **C as first approved: pass through only clipped groups.** It left
  an unclipped group of opacity 255 isolated, as the SPEC had it, so
  no existing result changed. But a clip covering a pixel fully then
  gave different bytes from no clip, and the rectangle equivalence
  needed an exception at opacity 255. Passing every group through at
  factor 255 removes both, for four regenerated hashes.
- **A separate clip scope beside groups.** A clipped translucent view
  would then cost two levels, not one.

## Open questions introduced

None open. Decided by Josh at approval:

1. The clip belongs on the group, not on a separate kind of scope.
2. Rounded rectangles are not built from shared corner pieces in this
   milestone. Step 5 measures what rasterizing clips costs first.
3. The SPEC text is written under this doc's approval, and the
   milestone report lists the diff. A choice this doc does not
   determine stops the run and asks.
4. Pass-through applies to every group whose factor is 255, clipped or
   not (2026-12-13).
5. The coverage error at pixels where a clip's edge and a content edge
   meet is accepted and documented (2026-12-13).

## Amendments

- **2026-12-13, pass-through for every group ("C′").** As approved on
  2026-12-12, only a clipped group was passed through, and an unclipped
  group of opacity 255 stayed isolated. Josh chose the single rule
  after seeing its measured cost: in a scratch copy, 4 of 580 golden
  hashes changed (the three multi-app scenes at 273 of 256,000 pixels
  each, and one corpus entry at 302 of 40,000), every difference one
  level in one channel, with no frame fixture or worked example
  changing. "Semantics", the goals, items 1 and 6 of the approval
  list, the testing plan and the alternatives were rewritten to match.
- **2026-12-13, coverage at clip edges.** The paragraph "Coverage is
  one number per pixel" was added after Josh asked about it and chose
  to accept and document the limit.
- **2026-12-13, after the milestone's first review round (Josh).**
  - The SPEC text has four additions beyond item 1, approved: R48 (the
    factor) sits before R38, where it is first used; R41's allowed
    examples gain lowering a clip to clip rectangles and removing a
    group of opacity 255 that has no clip; R41's forbidden "merging
    groups" excepts that removal; R46 adds "whether a clip raster is
    also used by an instance". The lowering example is narrowed to one
    rectangle on whole-pixel boundaries, which is what P5 states.
  - Item 5's corpus scope is every clip the converter maps exactly,
    not only clips made of plain shapes; ten entries of
    `masking/clipPath` are left out. After S3 (Josh, 2026-12-14, D-22)
    clip paths are mapped for every corpus file: 120 further files
    (markers, nested viewports and the like) load; 107 pass and join
    the manifest, and 13 that fail only on hairline strokes join the
    exceptions under Group H.
  - Item 3 also covers `with_rasters()` and `FrameCase::frame_with()`
    in `fixtures.rs` substituting a group clip's raster.
  - Item 7 gains the counter described there.
  - Steps c-3 and c-5 wrote their own tests, where design/003 has
    tests written first by another agent. The review's mutations found
    those tests effective; the departure is named in the milestone
    report.
  - Decision 2 (corner pieces) is settled by the measurements: not
    built. Rasterizing a window-sized clip costs about 0.1 ms once. Its
    cost is about 5,000 keys a window at 8-pixel tiles, nearly all span
    keys, which S4's design is to hold as intervals of a tile row. S4's
    measurements price what clip keys cost in `metal`; corner pieces
    are reconsidered only if that is more than a few percent of a
    frame.
