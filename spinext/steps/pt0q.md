# pt0q: large shapes kept as a grid of pieces

The owner's idea (2026-12-24) for the slow frame in long pans, in place of
trimming a shape to the guard rectangle G: divide a large shape's plane into
fixed coarse squares, and make a square's coverage only when a frame first
needs it. A square is a raster of its own in the cache, its key the shape, its
transform and phase, and the square's place in the shape's own grid.

**Expected.** A pan makes only the squares that come into view; nothing is made
again when the view leaves a rectangle, and squares left behind are still held
when it turns back. A zoom frame makes only the squares on the screen, where
trimming to G keeps up to four screens' area. Cost: more rasters and items, and
the outline cut once a square.

**To answer first, by reading and counting, no kernel:**

1. Pixels: with squares on the 16-pixel tile grid, are a tile's bytes the same
   as uncut? Winding from edges to the left of a square; fill rules;
   translucent shapes, groups and clips; whole-pixel pans, phases, rotation.
2. Counts at squares of 256, 512 and 1,024 pixels, beside today's trimming and
   beside option (a) of `research/spinext-per-tile-open-points.md` section 3,
   for its 12 zoom rows and the pans: shapes divided, squares made in the first
   frame, in a zoom frame, and in the worst and the mean pan frame; segments
   prepared; slots and MB held; items a frame.
3. Where the outline is cut, and whether one walk can hand segments to all the
   squares a frame needs.
4. When squares are dropped, and what a fast pan does.
5. Size in lines, tests, and what of design/023 it changes.

**Rule, fixed before the count:** the idea replaces (a) if at one size the
worst pan frame makes at most a quarter of the segments trimming makes on
leaving G, the slots of each zoom row are no more than with trimming, and items
grow by at most 2%.

**Now: reading, and the counting program written, uncompiled**, on
`spinext-pt0`. Building anything more waits for the owner. Rules: `o1.md`
("Rules (also for steps o2 and o3)"), `night-rules.md`.

**Added before the count was run (2026-12-24, from the owner's second
thought).** The owner asks whether the squares not made yet could be stood in
for by long straight edges, so that a shape never needs its whole outline
again. What such an edge has to carry is only the winding it hands to the
squares on its right. Exactly that is one sum of covers a pixel row, which the
kernels already take in at a square's left edge, and it depends on the outline
alone, so nothing has to be kept up to date as squares are added. An index made
once a shape and transform, listing for each square its segments and the row
sums at its left edge, would give a new square only its own segments. The count
therefore reports the pan clause twice: by whole outlines walked again (no
index), and by segments handed to new squares plus their row sums (with one),
with the index's bytes and the work to build it.

How the second reading counts, fixed before the run: a row sum counts as much as
a segment, the strict way, though reading one stored integer is far less work
than walking a segment. Segments alone are printed beside it and decide nothing.
