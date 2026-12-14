# Clip milestone: measurements

What group clips (design/005, SPEC R13 and R48) cost on the multi-app
desktop of the S2 measurements, when each of its three windows is
clipped to a rounded rectangle. This is the measurement design/005
deferred its corner-pieces decision to. It reports and does not choose.

## What was measured

- **The scene.** The S2 recordings (`s2-data/README.md`), unchanged,
  and the same recordings with `MultiApp::set_window_radius(Some(12))`:
  each window's group carries a clip, a rounded rectangle of the
  window's size (576 × 576, corner radius 12 pixels) built from lines
  and cubics, placed by the clip's whole-pixel offset. The three
  windows are the same size and share one clip fill. Window content is
  as before and runs to the window's rectangle, so the clip alone
  makes the corners.
- **The counters.** `COUNTERS.md` "Group clips". In short: a *clip
  key* is one tile that a clip's raster occupies, placed at its
  offset; nearly all are *span* keys, tiles the clip covers
  completely, which carry no edge data. A group in a tile is
  *skipped* when its factor f_g (R48: clip coverage combined with
  group opacity) is 0 at every pixel of the tile, *passed* when it is
  255 at every pixel, and *isolated* otherwise; only isolated tiles
  need a buffer for the group. Group-tile counts are of (group, tile)
  pairs where some instance of the group has a key under the damage.
- **Data.** `s2-data/clipped-frames.tsv` and `clipped-summary.tsv`,
  written by the same program as the S2 files, which regenerate byte
  for byte. `tables.py` prints the tables cited here as 8a to 8f.
  Figures below are at 8-pixel tiles and per-line text unless stated.
- **Timing.** `cargo run --release -p spinext-cpu --example timing`,
  one run by the main session on the M1 Max with other builds running
  (load average 9 to 14), medians of the program's repeats. The S2
  timing note's caveats apply.

## Results

**Rasterizing a clip is cheap, and happens once.**

| fill, 576 × 576 | prepared segments | prepare + rasterize |
|---|---|---|
| rounded-rectangle clip | 40 | 107 µs |
| plain rectangle | 4 | 97 µs |

The clip fill is rasterized in frame 0 (40 segments, against 65,016
for all of frame 0's fills) and never again: no step of any recording
makes a clip fill (table 8c). A dragged window changes its clip's
offset only. No recording resizes a window, which is the case that
would make a new clip raster.

**The clip's keys are the cost that shows in the counters.** Frame 0,
whole surface (table 8d):

| tile | keys, all instances | clip edge keys | clip span keys | clip keys / instance keys |
|---|---|---|---|---|
| 4 | 193,383 | 762 | 62,008 | 0.32 |
| 8 | 52,017 | 384 | 15,454 | 0.30 |
| 16 | 14,783 | 193 | 3,875 | 0.28 |

Only the edge keys carry coverage data: 384 at 8-pixel tiles for the
three windows. The span keys say "fully inside" once per interior
tile, and a pipeline could hold them as one interval per tile row
instead of a key each.

Over the steps of the nine recordings, clip keys under the damage are
0.25 to 0.34 of the instance keys under the damage at 8-pixel tiles
with per-line text, and 0.18 to 0.37 over every tile size and
granularity (table 8b; the idle recording, with under 150 keys a run,
is left out). 95% to 99% of a frame's clip keys are span keys.

**Few tiles need a buffer, except in a fade.** Sums over steps 1 to
29 (table 8a):

| recording | group-tiles passed | isolated | skipped | keys skipped | most levels |
|---|---|---|---|---|---|
| typing | 11,688 | 188 | 0 | 0 | 1 |
| scroll | 204,554 | 3,873 | 0 | 0 | 1 |
| drag | 239,020 | 10,086 | 63 | 111 | 1 |
| highlight | 60,806 | 1,319 | 0 | 0 | 1 |
| mixed | 285,844 | 9,060 | 58 | 89 | 1 |
| fade | 78,619 | 152,056 | 5,414 | 8,663 | 1 |

- Outside the fade, 1.6% to 4.0% of wanted group-tiles are isolated
  (idle: none).
  In the fade, 64% are: the fading window's factor is below 255
  everywhere, as its opacity alone made it before clips.
- No tile needs more than one level in any recording.
- Almost nothing is skipped: content lies inside its window, so a
  clip's fully-outside tiles rarely hold a key of its group.
- "Isolated" overstates buffers, and `group_tiles_partial` says by
  how much. A tile that a clip's straight edge crosses on a pixel
  boundary has factor 0 at some pixels and 255 at the rest; R48 needs
  no buffer at either, but the tile counts as isolated. The partial
  counter takes only tiles with a pixel whose factor is strictly
  between 0 and 255, where a buffer is needed. Frame 0 of the rounded
  scene:

  | tile | isolated | partial |
  |---|---|---|
  | 4 | 1,172 | 76 |
  | 8 | 588 | 44 |
  | 16 | 364 | 24 |

  Over the steps of each recording at 8-pixel tiles with per-line
  text, at most 0.2% of wanted group-tiles are partial outside the
  fade (isolated: 1.6% to 4.0%), and 63% in the fade (isolated: 64%),
  where the fading window needs its buffer everywhere (table 8b).
  Both counters still count a group inside a group that is skipped in
  the tile, where nothing of it is drawn; `max_levels` is an upper
  bound in the same way.

**Blends and instance keys are unchanged** in eight of the nine
recordings (the blend counter does not count the clip's own work).
Drag differs: its damage grows by the clip's bounds before and after
each move, a ring one pixel wide, which adds 0.5% to its keys and
blends (8b, 8f).

**The `cpu` renderer is about 1.25 times slower with clips.**

| scene (per-line text), 8-pixel tiles | damage | plain | rounded |
|---|---|---|---|
| multi-app | whole surface | 20.5 ms | 25.6 ms |
| multi-app | 640 × 400 | 6.4 ms | 8.2 ms |

One run, load average 12 to 22. Full frames take 1.22 to 1.28 times
as long over the three tile sizes, and the window-sized render 1.26 to
1.30 times. `cpu` gives a clipped group a per-pixel factor map and a
buffer over the whole damage box and decides pixel by pixel; it does
not work per tile. What the remaining 5 ms is spent on was not
profiled. The figure says what the reference renderer does, not what
a tiled renderer must.

The plain rows here (about 20 ms) are not comparable with
`s2-timing.md`'s (37 to 40 ms): since D-11 an opaque group is passed
through and takes no buffer, and the runs were on different days under
different load.

## What bears on corner pieces

design/005 decision 2 left for later whether a rounded rectangle
should be built from a whole-pixel rectangle clip (exact, and free of
keys) plus four small corner clips, which needs inverse clips. The
numbers that bear on it:

- Rasterizing the whole-window clip costs about 0.1 ms once per window
  size, so sharing corner rasters between window sizes would save
  little rasterization here. A resize is the case it would help, and
  no recording has one.
- The whole-window clip's raster has 5,254 keys at 8-pixel tiles, and
  about 5,280 once placed off the tile grid. The three windows' clips
  add 30% to frame 0's instance keys (28% to 32% over the three tile
  sizes), almost all span keys. Corner clips of 12 pixels would occupy
  a few tiles each.
- A span key of a clip could be cheaper than an instance's key in a
  real pipeline (it carries no data and could be a row interval), so
  the key count overstates the sort and placement work by an amount
  these counters cannot show.

## Not shown

Clipped content under render-time translation (COUNTERS.md says it is
not counted); a resize; clips nested inside clips on this scene
(`max_levels` is 1 because the scene has one clip level); an
idle-machine timing run; a profile of `cpu`.
