# 005 — Path clips for Spinext
Status: Draft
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
- No existing fixture, pinned hash or golden changes.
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
rectangle. For a group with a clip, at each pixel:

- c = 0: the group and everything in it contribute nothing.
- c = 255 and group opacity 255: the group is not opened at that
  pixel. Its instances and subgroups composite onto the enclosing
  level directly.
- otherwise: the group is isolated as groups are today, and on close
  its layer is scaled by one factor that combines c and the group's
  opacity, then blended (R40 step 4).

This is the definition of the pixel's value, not an optimization. So a
renderer may skip a clipped group in a tile the clip does not touch,
and draw its contents directly in a tile the clip covers fully, and
get exactly the defined bytes. A group without a clip is unchanged.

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

1. `SPEC.md`: R13 gains the optional clip; R40 gains the three cases
   and the exact integer formula for the combined factor; R41's
   examples gain the two per-tile shortcuts; new worked examples; new
   rule numbers after R47. No existing rule's result changes for a
   frame without clips. The main session writes the text under this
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
6. Goldens: new entries only. The 580 existing hashes must not change.
7. `COUNTERS.md`: a clip adds keys for the clip raster and a group
   level only in tiles its edge crosses; definitions are extended, and
   existing counters keep their values on scenes without clips.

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
- resvg's plain-shape clip-path corpus entries.
- Mutations for each new test, as in S1 and S2.

## Alternatives considered

- **A, clip per instance.** Simple, and wrong where clipped contents
  overlap along the clip's edge: the background shows through as a
  seam. It also repeats the clip for every instance.
- **B, clip as an always-isolated group.** Simpler to state. It costs
  a layer across every clipped view, where C costs one only along the
  edge.
- **A separate clip scope beside groups.** A clipped translucent view
  would then cost two levels, not one.

## Open questions introduced

1. Whether the clip belongs on the group, as proposed, or should be a
   separate kind of scope.
2. Whether a resizing rounded view is common enough to want the
   corner decomposition (inverse clips) in this milestone. Proposed:
   no; measure the clip's rasterization cost in step 5 first.
3. Whether the SPEC text may be written under this doc's approval, as
   item 1 above proposes, or needs its own approval before code.
