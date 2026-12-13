# Path clips in Spinext: a proposal

Status: proposal for Josh, 2026-12-12. Nothing here is built, and
`spinext/SPEC.md` and design/003 are unchanged. Josh has said path clips
will be a Spinext requirement; this note says how they could be
specified so that the byte-exact rule, damage and raster reuse all
survive. Rule numbers are SPEC.md's.

## What exists

- An instance has a clip rectangle of whole pixels (R12). It is exact
  and costs nothing, and it stays.
- Groups (R13, R40): a stack of colours per pixel. Opening a group
  pushes transparent black; closing it scales the top by the group's
  opacity and composites it onto the level below.
- Integer source-over is not associative, so R41 forbids merging a
  group into its parent, except for a single-instance group at opacity
  255.

## The three candidate semantics

**A. Clip per instance.** Each instance's coverage is multiplied by the
clip's coverage. No stack level; full and zero clip coverage are exact
shortcuts by construction. But where two instances overlap under an
antialiased clip edge, each is scaled separately: with clip coverage c
and two opaque instances, the result has alpha 1 − (1 − c)² instead of
c, and the lower instance shows through at weight c(1 − c). For a
window with an opaque background and opaque content, every rounded
corner gets a one-pixel halo of the background colour. Rejected.

**B. Clip as an isolated group.** A group gains an optional clip (a
raster and a whole-pixel offset). Closing it scales by
m = div255(c·o_g), where c is the clip raster's coverage at the pixel
under its own fill rule (R31 to R33 and R37, as for any raster). With
no clip, c = 255 and m = o_g, which is today's rule, so every existing
frame keeps its bytes. This is the correct semantics, and it is what
Vello does. Its cost: R41 does not let a full-coverage pixel skip the
stack level, so the whole interior of every clipped view pays for one
more level (a clear, a scale and a blend per pixel), and Vello's
"clip covers the tile, drop the begin and end" shortcut would change
bytes.

**C. Clip as a group that is isolated only where it has to be
(recommended).** As B, plus one rule written into the definition of
F(x, y) itself, for a group that has a clip and opacity 255:

- where c = 0, the group and everything in it contribute nothing;
- where c = 255, the group is not opened at that pixel: its instances
  (and subgroups) composite onto the enclosing level directly;
- elsewhere, B applies.

Because this is the definition and not an optimization, both of Vello's
per-tile shortcuts become exact: a tile the clip does not touch skips
the range, a tile the clip covers fully drops the group, and only tiles
on the clip's edge carry a stack level. Within such a tile the kernel
selects per pixel whether an instance composites into the group's
buffer or the parent's. In real arithmetic isolated and direct
compositing agree at c = 1, so the switch between a 254 pixel and a 255
pixel is a rounding-level difference on an antialiased edge.

A clipped group with opacity below 255 stays fully isolated (B): the
opacity needs the level anyway. A group without a clip is untouched,
which keeps the fixtures and the 580 frozen goldens valid.

## What follows from C

- **Clip rasters are ordinary rasters.** They are prepared and
  rasterized by the existing rules, retained, released and reused like
  any other, and placed at a whole-pixel offset. A rounded-rectangle
  window clip that moves by whole pixels is never rasterized again.
- **Nesting.** Nested clipped groups multiply their coverages at edge
  pixels, by the stack procedure. Two clips with a coincident edge give
  c² there instead of c, the usual limit of coverage-as-alpha (Vello has
  it too). The depth limit of 32 (R13) covers clips and opacity groups
  together.
- **Damage** is unchanged in the renderer: F(x, y) is still a function
  of the scene at one pixel, so R43 to R45 hold as written. The scene
  layer damages the union of a clip's old and new bounds when it moves
  or changes.
- **Tile-size independence and translation invariance** hold for the
  same reason.
- **Later extensions that fit the same slot:** inverse clips
  (255 − c), and alpha masks (a mask value in place of c). Not proposed
  now.

## What it would change

- SPEC.md: R13 gains the optional clip; R40 step 2 and step 4 gain the
  three cases; R41's list gains the two per-tile shortcuts as examples;
  new worked examples (a clipped pair of overlapping opaque instances
  at an edge pixel, showing B's result and why A is wrong; a nested
  clip; a clip with group opacity). New rule numbers after R47.
- `spinext-core`: `Group` gains `clip: Option<...>`; validation (the
  raster exists; limits).
- The Python prototype and its fixtures: new frame cases only.
- `spinext-cpu`: about one function.
- Test kit: generators emit clipped groups; the corpus loader can take
  in resvg's `masking/clip-path` tests that use plain shapes (resvg
  clips with an isolated mask, so it agrees with C to rounding).
- Goldens: new entries only.

## When

Before S3. Today one implementation exists; after S3 and S4 there are
three to retrofit, and the Metal stage interfaces (ledger F2) should be
designed with clip begin and end in the per-tile stream from the
start. Proposed: close S1 as planned, then a short milestone of its
own (SPEC amendment approved by Josh first, then prototype and
fixtures, core, `cpu`, test kit, review), then S2, whose measurements
would then include the cost of clipped views.

## Open points for Josh

1. C or B. C makes a clipped group non-isolated at fully covered
   pixels, which is a rule a reader must learn; B is simpler to state
   and costs a level across every clipped view.
2. Whether a clip belongs on the group (proposed) or should be a
   separate kind of scope beside groups. On the group, a clipped
   translucent view costs one level, not two.
3. Whether Flatland-style use needs anything a raster plus a
   whole-pixel offset cannot express (a clip that scales or rotates
   every frame is rasterized again every frame, as any raster is).
