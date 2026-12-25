# Spinext counters

Definitions of the counts that S2's measurement report uses
([design/003](../design/003-spinext.md), milestone S2). They describe
the work a tiled, key-sorting pipeline of the kind S4 plans (rasterize,
place, sort, composite) would do on a frame. Options (a) and (d) below
are those of the renderer note,
[research/spinel-like-renderer.md](../research/spinel-like-renderer.md),
section 3. `cpu` stores rasters untiled and composites row by row over
D_T's bounding box, so it does none of this work itself:
the counters are computed from raster values and frames, beside the
renderer, and change no pixel.

Everything here is defined from `SPEC.md`'s terms: the raster value
(R29), the accumulated value V (R31), an instance's offset and clip
(R12) and its coverage (R37), the tile size T and the written set D_T
(R42, R43).
Where a definition below and SPEC disagree, SPEC wins and this file is
wrong.

## Tiles

For tile size T, tile (tx, ty) is the pixel square
[T·tx, T·tx + T) × [T·ty, T·ty + T). A raster's grid and the surface
each have their own tiling, anchored at their own pixel (0, 0). An
instance with offset (dx, dy) is *tile-aligned* in x when T divides dx,
and in y when T divides dy.

## Per raster

For a raster with raster value (cover, area), an *entry* is a pixel
whose pair is not (0, 0). The counts below depend on how the raster's
pixels fall into tiles, so they take a shift (sx, sy) with
0 ≤ sx, sy < T: pixel (i, j) is assigned to tile
(⌊(i + sx)/T⌋, ⌊(j + sy)/T⌋). Shift (0, 0) is the raster's own tiling.

- `segments`: the prepared fill's segment count (R21 counts the same).
- `pieces`: the number of contributions (R26) other than (0, 0), over
  all band pieces (R24) of all segments: the pairs (band piece, pixel)
  for which R26 gives a cover or an area that is not 0. They are
  counted before any summing, so two that cancel in one pixel count as
  two. A band piece has at least one (the pixel of its cover) and at
  most one a pixel column from ⌊xl / 32⌋ to ⌈xr / 32⌉ − 1 (in the one
  column ⌊xl / 32⌋ where that range is empty); a horizontal segment has
  none (R23). The name is kept from the rule this one
  replaced, under which it counted the pieces between a segment's cuts.
- `entries`: the number of entries.
- `edge_tiles(T, sx, sy)`: tiles that contain at least one entry.
- `span_tiles(T, sx, sy)`: tiles that contain no entry, and that
  contain a pixel (i, j) whose accumulated value V (R31) is not 0 and
  whose row j has an entry to its right. These are the interior tiles
  a pipeline must still visit, with nothing to read but the cover
  carried in from the left. The test is V, not coverage: under
  `EvenOdd` a tile where V is ±4096 everywhere has coverage 0 and is
  still a span tile, because a key is made before the fill rule is
  applied.
- `keys(T, sx, sy)` = `edge_tiles` + `span_tiles`: one key per tile the
  raster contributes anything to.

V depends only on the row to the left, so for a closed fill (every
row's covers sum to 0, P3) a tile that is neither an edge tile nor a
span tile contributes coverage 0 everywhere under either fill rule and
needs no key. A hand-built prepared fill need not be closed; the
"entry to its right" condition keeps its span tiles finite, and the
counters do not model the coverage to the right of such a row's last
entry.

## Per instance in a frame

For an instance of raster R at offset (dx, dy) with clip rectangle C on
a surface of W × H, at tile size T, the instance's *placed tiles* are
the surface tiles (tx, ty) such that

- the tile meets C ∩ [0, W) × [0, H), and
- under the shift (dx mod T, dy mod T), with mod taken as a
  non-negative remainder, the raster tile that lands on (tx, ty) is an
  edge tile or a span tile.

For an instance with a paint, C is its clip rectangle cut to the paint's
footprint.

Each placed tile is one *key*. Its kind (edge or span) is the raster
tile's kind. The clip is not applied to the raster's pixels when
deciding the kind: a clipped edge tile is still an edge tile.

A placed tile's `entries` is the number of the raster's entries that
land in it (before the clip).

## Per frame

A frame is counted for one tile size T and one damage list, which give
D_T. The damage list is the one passed to the counting call, not the
frame's own. Instances are taken in the frame's draw order.

| Stage | Counter | Definition |
|---|---|---|
| place | `keys_all` | keys of every instance, over the whole surface |
| place | `keys_damage` | keys whose tile lies in D_T |
| place | `instances_all`, `instances_damage` | instances with at least one key, anywhere and in D_T |
| sort | `sorted_all`, `sorted_damage` | equal to `keys_all` and `keys_damage`: a sort handles each key once per pass |
| composite | `tiles` | surface tiles that meet D_T, including tiles the surface edge cuts |
| composite | `tiles_touched` | tiles of D_T with at least one key |
| composite | `edge_keys`, `span_keys` | the split of `keys_damage` by kind |
| composite | `entries_read` | sum of `entries` over the edge keys in D_T |
| composite | `max_keys_per_tile`, and the histogram of keys per tile | over the tiles of D_T; the histogram has `max_keys_per_tile + 1` buckets, so an empty damage gives one bucket holding 0 |
| composite | `blends` | pairs (instance, pixel of D_T) whose instance coverage (R37) is not 0 |
| composite | `max_depth` | the largest number of groups in the chain (R13) of an instance with a key in D_T, whether R48 opens them or passes them through; 0 when there is none |

`keys_all` is what a pipeline that rebuilds the whole composition every
frame places and sorts. `keys_damage` is what one that builds a
composition over the damage only places and sorts (option (a) of the
renderer note), and also what compositing reads in either case.

Rasterization is counted per sequence step, not per frame: for the
fills that are new in a step (the test kit's workload module decides
which), the sums of `segments`, `pieces`, `entries` and
`keys(T, 0, 0)`. The measurement harness forms these sums from the
per-raster counts; there is no separate call for them.

## Render-time translation

If rasters are binned once, in their own tiling, and an instance's
offset is applied when a tile is composited (option (d) of the renderer
note), a surface tile that is not tile-aligned with the raster reads
several of the raster's tiles. For an instance and a surface tile
(tx, ty) in D_T that meets the instance's clip, its *source tiles* are
the raster's tiles under shift (0, 0) that are an edge tile or a span
tile and that overlap the surface tile's pixels moved back by
(dx, dy). For one (instance, surface tile) pair there are at most 1
when the instance is tile-aligned in both axes, 2 when in one, and 4
when in neither. Here a surface tile's pixels are those on the
surface: a tile cut by the surface's right or bottom edge counts only
the part inside it.

- `source_reads`: the sum, over instances and the surface tiles of D_T,
  of the number of source tiles.
- `source_entries_read`: the sum of the entries of the edge tiles
  among them (a source tile's entries are all read, though only some
  land in the surface tile).
- `carry_reads`: for each (instance, surface tile) pair with at least
  one source tile, the number of edge tiles of the raster that lie in
  the raster tile rows the surface tile's moved-back pixels overlap,
  and wholly to the left of the leftmost raster tile column those
  pixels overlap. These are what a kernel must also consult to get the
  cover carried in from the left when span keys are not stored per
  surface tile; a design that stores a cover prefix per raster tile
  reads none of them, so the report gives both.

The source reads per damaged key of render-time translation are
`source_reads` / `keys_damage`, and the entries read per entry
`source_entries_read` / `entries_read`. The 1, 2, 4 bound above is per
(instance, surface tile) pair, not per key: `source_reads` counts every
surface tile of D_T that meets the instance's clip, whether or not the
instance has a key there, while `keys_damage` counts only the tiles
where it has one, so the ratio can exceed 4.

## Motion classes and the moved-only model

The measurement harness (`spinext-cpu/examples/measure/harness.rs`,
`motion_classes()`) puts each instance of frame k of a recording in one
motion class against frame k − 1, instances matched by their key in the
recording. Every instance of frame 0 is `new`.

- `rest`: present in frame k − 1 with the same fill at the same offset.
  Colour, opacity, clip and group opacity may differ.
- `moved_window`: present in frame k − 1 with the same fill at another
  offset, and some group of its chain (R13) is a moved window. A group
  is a moved window when every instance of that group or of a group
  below it that is present in both frames kept its fill and moved by
  the same nonzero amount. Instances absent from frame k − 1 do not
  count for or against a group. The whole chain is looked at so that
  content moved with an enclosing group counts as a rigid group move;
  with nested groups this includes a child group moved as a whole
  inside its window, such as a scrolled view. An instance of the root,
  whose chain is empty, is never `moved_window`. Every recording S2
  measures has groups of depth 1 only, so this reading changes no
  number.
- `moved_inside`: present in frame k − 1 with the same fill at another
  offset, and not `moved_window`.
- `new`: absent from frame k − 1, or present with a different fill.

A class's counts are those of the frame restricted to that class's
instances, groups unchanged, with the step's damage; the four classes
sum to the frame's counts.

Two models of render-time translation are counted from them.
*Translate everything* is the one defined in the previous section:
every instance is read from its raster's own tiling at every render.
*Moved-only* translates only what moved this step and tiles every other
instance at the shift where it sits:

- reads: `keys_damage` of `rest` and `new` instances (one read per key)
  plus `source_reads` of `moved_window` and `moved_inside` instances;
- entries: `entries_read` of `rest` and `new` plus
  `source_entries_read` of the two moved classes;
- carry reads: `carry_reads` of the two moved classes; `rest` and `new`
  instances, read through their placed keys, have none.

Moved-only counts nothing for tiling an instance again at its new shift
when it comes to rest (re-binning).

## Group clips

On a frame whose groups have no clip (R13), the counters above are
unaffected by this section, and its clip-key counters are 0;
its group-tile counters, `keys_skipped` and `max_levels` then describe
groups by opacity alone. The counters above never count a clip's
raster: a clip is not an instance.

**A clip's keys.** The clip of group g, raster R at offset (dx, dy),
has *placed tiles* as an instance of R at (dx, dy) would with a clip
rectangle covering the surface: the surface tiles on which, under the
shift (dx mod T, dy mod T), an edge tile or a span tile of R lands.
Each is one *clip key*, of the raster tile's kind, with that tile's
`entries`. A clip key is counted whether or not any instance of g's
subtree has a key in its tile, since that is what placing a clip
without looking at its group's content costs.

**A group in a tile.** For a group g and a surface tile t, take the
factor f_g (R48) at the pixels of t that are on the surface. g is

- *skipped* in t when f_g is 0 at every one of them: nothing of g's
  subtree is drawn in t;
- *passed* in t when f_g is 255 at every one of them: g's subtree is
  composited as if g were not there;
- *isolated* in t otherwise: t needs a buffer for g.

g is *wanted* in t when some instance whose chain contains g has a key
in t. Only wanted pairs are counted below: a group with nothing to
draw in a tile costs that tile nothing but its clip key.

| Stage | Counter | Definition |
|---|---|---|
| place | `clip_keys_all` | clip keys of every group, over the whole surface |
| place | `clip_keys_damage` | clip keys whose tile lies in D_T |
| composite | `clip_edge_keys`, `clip_span_keys` | the split of `clip_keys_damage` by kind |
| composite | `clip_entries_read` | sum of `entries` over the clip edge keys in D_T |
| composite | `group_tiles_skipped`, `group_tiles_passed`, `group_tiles_isolated` | pairs (group, tile of D_T) in which the group is wanted, by the three cases above |
| composite | `group_tiles_partial` | the pairs counted in `group_tiles_isolated` in which some pixel of the tile that is on the surface has 0 < f_g < 255 |
| composite | `keys_skipped` | keys of `keys_damage` whose instance has, in its chain, a group that is skipped in the key's tile |
| composite | `max_levels` | the largest number, over the keys of `keys_damage`, of groups in the key's instance's chain that are isolated in the key's tile; 0 when there is none |

`keys_skipped` is what a pipeline that knows each clip's tiles when it
places instances need not place or sort. `group_tiles_isolated` times
T² pixels is an upper bound on the buffer area clips and group opacity
cost, and `max_levels` on the depth of the per-tile stack. Both
overstate in two ways: they count a group inside a group that is
skipped in the tile, and they count a tile where the factor is only 0
or 255 at each pixel, where R48 needs no buffer.
`group_tiles_partial` leaves the second kind out, since it takes only
tiles with a pixel whose factor is strictly between 0 and 255; it
still counts a group inside a group that is skipped in the tile.
`max_depth` stays the bound for a pipeline that opens every group. A
group of opacity 0 is skipped everywhere, and one of opacity 255
without a clip is passed everywhere.

A clip's raster is rasterized, and counted per sequence step with the
other new fills, when its fill is new in the step. A clip that only
moves by whole pixels has no new fill.

In the motion classes, a clip has no class and the four classes'
counts do not include this section's counters: they are counted for
the frame as a whole.

## What the counters do not model

- Bytes per key or per entry, block sizes and block reuse: those are
  S4 design choices. The report gives counts, and bytes only as a
  stated multiple of them.
- Groups as keys. A pipeline may need enter and leave records per tile
  for each group. `max_depth`, `max_levels` and the group-tile counts
  of "Group clips" are reported, but no enter or leave keys are
  counted.
- Clips under render-time translation: `source_reads` and its
  companions are not counted for clip rasters.
- Time. Counts say how the work splits and scales; `s2-timing.md` has
  `cpu`'s times, which are for a different structure.
