# S2 measurement data

Counts for S2's report, written by
`spinext/crates/spinext-cpu/examples/measure.rs` (its core is
`examples/measure/harness.rs`). Regenerate the files (`frames.tsv`,
`summary.tsv`, and the clipped variant's `clipped-frames.tsv` and
`clipped-summary.tsv`, below) from the worktree root with

```text
cargo run --release -p spinext-cpu --example measure
```

which needs Noto Sans from the pinned resvg corpus
(`spinext/scripts/fetch-corpus.sh`) and writes the same bytes on every run.
`tables.py` (`python3 -I spinext/reports/s2-data/tables.py`) prints every table and number of `../s2-measurements.md`.

**Recordings.** Each is the multi-app desktop of the test kit's
`multiapp` module (seed 1, three windows: document 0, list 1, form 2;
density 1; Noto Sans), made once per text granularity (`glyph`, `line`,
`paragraph`, `multiapp::Granularity`) and measured at tile sizes T = 4,
8 and 16. All but the last are 30 frames at 1280 × 800: frame 0 is the
starting state and frames 1 to 29 are steps. `idle`: nothing changes but
a cursor blink every 8 frames and a clock tick at frame 15. `typing`: one
character per frame into the document. `scroll`: the document scrolls 5
whole pixels per frame. `scroll_eased`: the document scrolls 240 pixels
over the recording, eased (`Interaction::ScrollEased`). `scroll_fractional`:
the list scrolls 2.25 pixels per frame (`Interaction::ScrollFractional`).
`drag`: the document window moves by (3, 2) pixels per frame. `fade`: the
document window's opacity goes linearly to 0. `highlight`: the list's
highlight moves one row per frame. `mixed`: typing into the document while
the list scrolls 4 pixels per frame, with a cursor blink every 8 frames.
`static_3840x2160`: one frame of the desktop at 3840 × 2160. The program
checks, and stops without writing if one fails: the frame rendered with
the step's damage equals the whole-surface render inside D_T; the
invariants of `spinext-cpu/tests/counters.rs`; that the counts of the
three alignment classes below sum to the frame's; that the line and
paragraph granularities render the same bytes frame by frame; and that the
glyph granularity's render of each frame differs from the line's by at
most 16 levels in any channel, on at most 1% of the surface's pixels.

**`frames.tsv`** has one row per (recording, granularity, T, frame), in
the order of the recordings above, then granularity, then T, then frame.
The key columns are `recording`, `granularity`, `tile` (T in pixels) and
`frame` (from 0); every other column is an integer. The first group is
`workload::FrameStats` of the frame against the one before (frame 0
against nothing, so everything is `added`), counted in instances unless
named otherwise: `instances`, `unchanged`, `moved_whole`, `moved_tile`
(of `moved_whole`, those moved by a multiple of this row's T in both axes,
`moved_tiles`), `new_fill_fractional`, `new_fill_content`, `restyled`,
`added`, `removed`, `moved_at_window`, `moved_inside`, `in_damage`,
`fills_in_use`, `segments_in_use`, `new_fills`, `new_fill_segments`,
`damaged_pixels`, `surface_pixels`, and `instance_segments` (the
`segments` of the `instances` tally). These do not depend on T except
`moved_tile`. The `raster_` columns are COUNTERS.md's rasterization
counts per step: over the fills new in the frame (the `new_fills` of the
workload, each rasterized once and kept until the last frame that uses
it, as `play` does with `Reuse::Retain`), the sums of `segments`
(`raster_segments`), `pieces` (`raster_pieces`), `entries`
(`raster_entries`) and `keys(T, 0, 0)` (`raster_keys`). The `d_` columns
are `counters::FrameCounts` with the step's damage (frame 0: the whole
surface) and the `w_` columns the same with whole-surface damage, each
named after its field: `keys_all`, `keys_damage`, `instances_all`,
`instances_damage`, `sorted_all`, `sorted_damage`, `tiles`,
`tiles_touched`, `edge_keys`, `span_keys`, `entries_read`,
`max_keys_per_tile`, `blends`, `max_depth`, `source_reads`,
`source_entries_read`, `carry_reads`; the histogram `keys_per_tile` is
at the end of the row. The next twelve columns split four `FrameCounts` fields
with the step's damage by the instance's alignment with T (COUNTERS.md
"Tiles": tile-aligned in x when T divides dx): `d_keys_damage_aligned2`,
`_aligned1`, `_aligned0` for instances aligned in both axes, in one, in
neither, then the same for `d_source_reads_`,
`d_source_entries_read_` and `d_carry_reads_`. The two final columns compare the frame's
whole-surface render (which does not depend on T) at the glyph
granularity with the line granularity's: `glyph_line_diff_pixels` is the
number of pixels whose bytes differ and `glyph_line_diff_max` the largest
absolute difference of one channel over the frame. They are set on glyph
rows, repeated for every T, and are 0 on line and paragraph rows.

The motion-class columns follow. Each instance of frame k is put in one
class against frame k − 1, instances matched by `InstanceKey` (in frame
0 every instance is `new`): `rest`, the same fill at the same offset
(colour, opacity, clip or group opacity may have changed); `moved_window`,
the same fill at another offset, where some group of its chain is a moved
window: every instance of that group or of a group below it that is
present in both frames kept its fill and moved by the same nonzero
amount (an instance of the root, whose chain is empty, is never
`moved_window`; `spinext/COUNTERS.md` has the full definition);
`moved_inside`, the same fill at
another offset otherwise; `new`, absent from frame k − 1 or with a
changed fill. `instances_rest`, `instances_moved_window`,
`instances_moved_inside` and `instances_new` are the class sizes. Then
for each of the `FrameCounts` fields `instances_damage`, `keys_damage`,
`entries_read`, `blends`, `source_reads`, `source_entries_read` and
`carry_reads`, in that order, one column per class in the order above, named
`d_<field>_<class>`: the field from `frame_counts` on the frame
restricted to that class's instances, groups unchanged, with the step's
damage. The program fails unless the four classes sum to the frame's
`d_` value of each of these seven fields. Against `workload::FrameStats`:
`rest` is `unchanged` + `restyled`, `moved_window` + `moved_inside` is
`moved_whole`, and `new` is `added` + `new_fill_content` +
`new_fill_fractional`, which the program checks. The workload's
`moved_at_window` and `moved_inside` are a different notion and are not
checked against the classes: they include fractional moves (here `new`),
and the workload's window test treats an added instance in the group as
not moved, where the classes look only at instances present in both
frames. The last two columns, `d_keys_per_tile` and `w_keys_per_tile`,
are the frame's `keys_per_tile` histograms in the summary's `n:count`
notation.

**`summary.tsv`** has one row per (recording, granularity, T), in the
same order, with the key columns `recording`, `granularity`, `tile`, then
`frames` (the number of frame rows) and the numeric columns of
`frames.tsv` up to `glyph_line_diff_max` in the same order, summed over all the frames, frame 0
included; `d_max_keys_per_tile`, `w_max_keys_per_tile`, `d_max_depth`,
`w_max_depth` and `glyph_line_diff_max` are instead the largest value
over the frames. The two
columns after them, `d_keys_per_tile` and `w_keys_per_tile`, are the
`keys_per_tile` histograms of the frames summed bucket by bucket, written
as `n:count` pairs for the buckets that are not 0, comma separated (`n`
keys on `count` tiles of D_T over the recording); `-` when every bucket
is 0. After them come the motion-class columns of `frames.tsv`, in the
same order, summed over all the frames.

**Reading the files.** The two files share column names but not
positions: the histogram columns are last in `frames.tsv` and come before
the motion-class columns in `summary.tsv`. Read columns by name, as
`tables.py` does.

Some columns always equal others, by definition, and add no
measurement: in both prefixes `sorted_all` equals `keys_all` and
`sorted_damage` equals `keys_damage`; `keys_all`, `instances_all` and
`sorted_all` do not depend on the damage, so each `d_` column equals its
`w_` column; and with whole-surface damage `w_keys_damage` and
`w_sorted_damage` equal `w_keys_all`, and `w_instances_damage` equals
`w_instances_all`. Every row of both files agrees.

**The clipped variant.** `clipped-frames.tsv` and `clipped-summary.tsv`
hold the same recordings, granularities, tile sizes and checks as the two
files above, made from the same desktop with rounded windows
(`MultiApp::set_window_radius`, radius 12 pixels, `WINDOW_RADIUS` in
`measure.rs`): each window's group has a clip (R13), a rounded rectangle
of the window's size made of lines and cubic curves, at the window's
position. The three windows have the same size, so they share one clip
fill; dragging a window moves its clip's offset and makes no fill; fading
keeps the clip. The step's damage also covers the union of a clip's
bounds before and after when a group's clip changes
(`workload::keyed_damage`), which happens in `drag` only. Rows have
every column of the files above, in the same order and with the same
meaning, and after the motion-class columns 26 more (in
`clipped-frames.tsv` before the two histograms, in `clipped-summary.tsv`
at the end):

- `d_` then `w_` of the eleven counters of `spinext/COUNTERS.md` "Group
  clips", from `counters::FrameCounts` with the step's damage and with
  whole-surface damage: `clip_keys_all`, `clip_keys_damage`,
  `clip_edge_keys`, `clip_span_keys`, `clip_entries_read`,
  `group_tiles_skipped`, `group_tiles_passed`, `group_tiles_isolated`,
  `group_tiles_partial`, `keys_skipped`, `max_levels`.
  `group_tiles_partial` is the part of `group_tiles_isolated` where some
  pixel of the tile has a group factor strictly between 0 and 255; the
  tables of section 8 show it beside `isolated`. The summary sums them, except
  `d_max_levels` and `w_max_levels`, which are the largest value over the
  frames;
- `clip_raster_segments`, `clip_raster_pieces`, `clip_raster_entries` and
  `clip_raster_keys`: the `raster_` columns restricted to the new fills
  that a group clip of the frame names (so they are part of the
  `raster_` columns, and of `new_fills` and `new_fill_segments`, which
  count clip fills with the others). A fill named both by a clip and by
  an instance would count here; none is.

The motion classes, the alignment classes and every column of the files
above count instances only: a clip belongs to no class, and its keys are
only in the `clip_` columns. Group 1 (the launcher) and the system UI's
group have no clip.
