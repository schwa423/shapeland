# Spinext S2 measurements: how the work splits, and what translation costs

Plan: [design/003](../../design/003-spinext.md). Counter definitions:
[COUNTERS.md](../COUNTERS.md). Data and column definitions:
[s2-data/](s2-data/README.md). Options and sections of "the renderer
note" cited below are those of
[research/spinel-like-renderer.md](../../research/spinel-like-renderer.md).
Every number here is printed, at the same precision, by
`python3 -I spinext/reports/s2-data/tables.py`, which labels its tables
1a to 7; the labels are cited below. Column names are COUNTERS.md's or
the data README's. Everything is a count; nothing here is a time.

## Terms

- Spinel: Fuchsia's GPU vector renderer. S4, the milestone that builds
  a Metal renderer, plans a pipeline of its kind (rasterize, place,
  sort, composite); these are counts of that pipeline's work.
- Raster: a fill (a prepared path) rasterized once and kept while any
  frame uses it. Its segments and pieces (path segments and their
  per-pixel parts) exist only at rasterization.
- Instance: one use of a raster in a frame, with an offset, clip, colour
  and opacity. A sub-scene is one window's instances.
- Entry: a raster pixel along the outline, whose (cover, area) pair is
  not (0, 0). Compositing reads entries.
- T: the tile size in pixels (4, 8 or 16). Key: one (instance, surface
  tile) pair the instance contributes to. An edge key's tile holds
  entries; a span key's tile is inside the fill and gets only the cover
  carried in from its left.
- Blend: one (instance, pixel of D_T) pair with non-zero coverage.
- D_T: the step's damage grown to whole tiles. `keys_damage` counts keys
  in D_T, `keys_all` keys over the whole surface. Column prefixes: `d_`,
  counted with the step's damage; `w_`, with whole-surface damage.
- Granularity: text as one raster per glyph (per glyph, size and
  quarter-pixel horizontal phase), per line or per paragraph.
- Recordings: made by the generator, the `multiapp` module of
  `spinext-testkit` (`spinext/crates/spinext-testkit/src/multiapp.rs`):
  three windows at 1280 × 800, 30 frames, named for what happens. Scroll
  moves 5 pixels per step, scroll_fractional a list 2.25, drag a window
  (3, 2), and mixed types while a list moves 4; static_3840x2160 is one
  frame at that size. The data README describes each.
- Step: a frame from 1 to 29; frame 0, the starting state, is left out
  of every per-step figure. "Per step" is a mean over the 29 steps;
  ratios are of sums over steps; "pooled" sums every step of the nine
  1280 × 800 recordings.
- Motion class, against the previous frame: `rest` (at rest: same fill
  at the same offset; colour, opacity or clip may differ),
  `moved_window` and `moved_inside` (moved with, or within, its window),
  `new` (absent before, or a changed fill).
- `aligned2`, `aligned1`, `aligned0`: instances whose offset is a
  multiple of T in both axes, in one, in neither.
- Source tile: with render-time translation, a tile of the raster's own
  tiling that a surface tile overlaps; up to 4 per (instance, surface
  tile), 1 when `aligned2`. Section 3 defines the two models counted.
- Carry reads: edge tiles left of a source tile, in its rows, read to
  find the cover carried in. A cover prefix, a running cover sum stored
  per raster tile, makes them unnecessary.

The renderer note's options (section 3 there) that this report weighs:

- (a) a throwaway composition over the damage: place and sort only the keys of damaged tiles, every frame.
- (b) tile translation in keys: move a sub-scene's keys by whole tiles, for offsets that are tile multiples.
- (d) render-time translation: tile each raster once and apply the instance's offset when compositing.
- (e) a persistent key index per sub-scene: keep its sorted keys across frames, assembled per frame from an instance list.

## Summary

- (a): placing and sorting the damaged keys is small next to compositing them: per damaged key, 50.9 to 54.6 blends and 2.43 to 2.63 entries read (T = 8, pooled, by granularity, 1d).
- (e): 0.681 to 1.000 of damaged keys belong to instances at rest (T = 8, every recording and granularity, 1g), but they hold few of the entries: in scroll with per-line text, 0.881 of keys and 0.259 of entries.
- (d): translating everything reads 3.50 to 3.88 source tiles per damaged key (pooled, 3a); translating only what moved reads 1.297 to 1.347 (T = 8, pooled, 3h), leaving re-binning at rest unpriced (section 3).
- Without a cover prefix, carry reads add 6.03 to 9.62 per damaged key for line and paragraph rasters and 1.64 to 2.22 for glyph rasters when translating everything, and 2.30 to 4.26 and 0.10 to 0.18 when translating only what moved (pooled, 3j).
- (b): tile-multiple moves occur only where the generator's step is a multiple of T (section 2); these recordings cannot support it.
- From T = 8 to 16 whole-surface keys fall 3.15 (glyph) and 3.52 (line) times at idle while entries read barely move; median keys per tile is 3 at every T (4a to 4c).
- Per-line text has 10.72 times fewer instances than per-glyph and nearly the same keys, renders byte-identically to per-paragraph, differs from per-glyph on at most 8 pixels per frame at 1280 × 800 and 30 at 3840 × 2160, by at most 7 levels, and re-rasterizes its line per keystroke (1166.9 segments per step, typing).

## 1. How the work splits between stages

Placing and sorting the damaged keys is, by count, the same size as the
key reads of compositing, and small next to its blends: pooled at
T = 8, compositing does 50.9 (glyph), 54.6 (line) and 54.6 (paragraph)
blends and reads 2.43, 2.62 and 2.63 entries per damaged key (1d).
Rebuilding the whole composition places 1.71 to 2.01 times the keys of
damage-only placement in scroll, scroll_eased, scroll_fractional, drag,
fade and mixed, whose damage is about a window's content, and 9.44 to
58.59 times in highlight and typing (1b). In the counted pipeline,
segments exist only at rasterization; its pieces and entries carry the
work into keys, so the later stages are counted in keys and entries.

T = 8, used here, is the middle size measured and one of Spinel's
per-target sizes (renderer note, section 1); section 4 gives the other
two. Rasterization per step, of the fills new in that step, is largest
where text is replaced: 1166.9 segments, 2558.2 pieces, 1567.4 entries
and 79.6 keys in typing per line, 3018.3 segments in typing per
paragraph and 1296.8 in mixed per line (1a). Typing per glyph, and
drag, fade and highlight, rasterize nothing.

Placement, sorting and compositing per step (1b; the script prints all
27 rows); `sorted_damage` equals `keys_damage` by definition:

| recording | gran | keys_all | keys_damage | tiles | entries_read | blends | all/damage |
|---|---|---|---|---|---|---|---|
| typing | glyph | 54807.9 | 935.4 | 149.3 | 2462.9 | 47607.4 | 58.59 |
| typing | line | 52021.2 | 1425.8 | 265.4 | 4597.5 | 77888.9 | 36.48 |
| scroll | line | 52267.2 | 26165.7 | 4727.2 | 78016.1 | 1438049.1 | 2.00 |
| scroll_fractional | line | 52176.1 | 25897.1 | 5110.0 | 56322.8 | 1388600.7 | 2.01 |
| drag | glyph | 54663.1 | 31879.2 | 5346.4 | 79377.5 | 1635152.0 | 1.71 |
| highlight | line | 52017.0 | 5487.6 | 1084.9 | 11834.9 | 289249.7 | 9.48 |
| mixed | line | 52046.7 | 26545.8 | 5281.2 | 59118.9 | 1423658.9 | 1.96 |

What the ratios rest on:

- Span keys are 61.7% to 84.4% of `keys_damage` (1c). Text contributes
  none: whole-surface `span_keys` in frame 0 are equal at every
  granularity (44785 at T = 8, 4a), verified. That they come from large
  fills under the text (wallpaper shapes, window backgrounds) is
  inferred from the layout.
- `blends` include layers hidden under opaque fills; nothing models
  occlusion. That a span key usually blends all T² = 64 pixels of its
  tile is inferred, not counted.
- Typing's means are dominated by frame 26, where 1155 glyph instances
  move inside the document window by a multiple of 4 pixels but not of 8
  or 16, damaging 251713 pixels; the other 28 steps average 53.2 damaged
  keys for glyph, 633.8 for line and 1668.6 for paragraph (1e). That the
  typed paragraph wrapped onto one more line is inferred.
- Typing's damage depends on granularity (8850.0, 14133.5 and 25450.5
  pixels per step, 5c), since a replaced line or paragraph raster is
  larger than a glyph, so its key counts mix this with the granularity.
- `raster_keys` / `keys_damage` is 0.00 to 0.01 at T = 8 outside idle
  and typing, and 0.06 (line) and 0.09 (paragraph) in typing (1c).

What a persistent index would skip: the share of each recording's
damaged work on instances at rest, T = 8, summed over steps 1 to 29 (1g;
other rows in the script's output):

| recording | gran | keys_damage | rest keys | rest blends | rest entries | moved keys | new keys |
|---|---|---|---|---|---|---|---|
| typing | line | 41349 | 0.878 | 0.956 | 0.292 | 0.060 | 0.062 |
| scroll | line | 758805 | 0.881 | 0.958 | 0.259 | 0.118 | 0.001 |
| scroll_fractional | line | 751016 | 0.694 | 0.740 | 0.591 | 0.040 | 0.265 |
| drag | glyph | 924497 | 0.681 | 0.753 | 0.322 | 0.319 | 0.000 |
| fade | line | 824122 | 1.000 | 1.000 | 1.000 | 0.000 | 0.000 |
| mixed | line | 769828 | 0.700 | 0.749 | 0.555 | 0.296 | 0.004 |

Pooled over typing, scroll, scroll_eased, scroll_fractional, drag and
mixed, the rest share of damaged keys is 0.796, 0.774 and 0.743 for line
at T = 4, 8 and 16, and 0.787, 0.742 and 0.658 for glyph (1h, 1i); their
rest share of blends stays between 0.828 and 0.837. That the key share
falls with T because a moving instance's keys fall more slowly with T
than the span keys of large resting fills is inferred.

Two limits on these shares, cited from here on. Rest keys are mostly
span keys of large fills, inferred from the low rest share of entries
(scroll, line: 0.881 of keys, 0.259 of entries), so what an index skips
may be cheap per key, and the moving text, which it still places, holds
most entries. And the new keys of typing and scroll_fractional (0.062
and 0.265 of damaged keys, line) are re-rasterized content, which no
index saves.

## 2. Where translations occur and how often they are aligned

Moves happen inside a window (scroll, list scroll, typing) and at a
window (drag), by whole pixels except in scroll_fractional, where 1182
instances over the 29 steps get new fills from fractional moves, and
one instance each in typing and mixed per glyph (2a). Moves by a
multiple of T occur only where the generator's step is a multiple of T,
so their rates say nothing general. The alignment that matters for
render-time translation is the instance's absolute offset, and for most
keys it is aligned in neither axis.

Instance moves summed over the 29 steps (2a, a subset):

| recording | gran | moved_whole | moved_tile T4 | T8 | T16 | new_fill_fractional | at window/inside |
|---|---|---|---|---|---|---|---|
| typing | glyph | 1182 | 1174 | 11 | 0 | 1 | 0/1183 |
| scroll | line | 701 | 0 | 0 | 0 | 0 | 0/701 |
| scroll_eased | line | 703 | 266 | 97 | 0 | 0 | 0/703 |
| scroll_fractional | line | 580 | 0 | 0 | 0 | 1182 | 0/1762 |
| drag | line | 841 | 0 | 0 | 0 | 0 | 841/0 |
| mixed | line | 1814 | 1806 | 11 | 0 | 0 | 0/1814 |

The last column is the workload statistics' `moved_at_window` and
`moved_inside`, which count fractional moves too; the motion classes of
sections 1 and 3 count those instances as `new`, so the two differ in
scroll_fractional (data README).

What the generator does, verified against the recording definitions in
`spinext/crates/spinext-cpu/examples/measure.rs`: scroll's 5 pixels and
drag's (3, 2) are never a multiple of 4, mixed's 4 is a tile multiple
at T = 4 only, scroll_eased's steps vary, and typing's 1174 at T = 4
are almost all frame 26's 1155 (1e). In scroll_fractional the fills
repeat every four steps (2.25 = 9/4 pixels) and rasters are kept, so new
fills come in steps 1 to 3 and a few later ones (7, 7, 7, then 0 to 2,
2e). The data README describes each recording.

What may generalize is the absolute alignment. Share of keys by the
alignment of their instance's offset (2c, pooled steps):

| T | gran | keys_damage | aligned2 | aligned1 | aligned0 |
|---|---|---|---|---|---|
| 4 | glyph | 18111674 | 3.5% | 14.3% | 82.1% |
| 4 | line | 17897066 | 3.4% | 13.2% | 83.4% |
| 8 | glyph | 5253422 | 2.1% | 3.8% | 94.0% |
| 8 | line | 4922285 | 2.2% | 2.8% | 95.1% |
| 16 | glyph | 1785727 | 0.0% | 4.4% | 95.5% |
| 16 | line | 1446975 | 0.0% | 3.6% | 96.4% |

Fade, where nothing moves, has 0.0% of its damaged keys aligned in both
axes at every T (2d, line). Over the whole surface at 3840 × 2160 the
aligned2 share is 0.5% to 1.1% (2b). The layout places windows at
seeded positions and glyphs by advance width, so this too is the
generator's, but any layout placing content at arbitrary whole pixels
would give similar shares; that is inference, untested on recorded
content.

## 3. What render-time translation would cost in tile reads

Two models are counted. Translate everything tiles each raster once in
its own grid and translates every instance at every render: 3.50 to
3.88 source tiles per damaged key, pooled, and 3.27 to 3.91 times the
entries; coarser tiles do not reduce the ratio. Moved-only translates
only what moved this step and tiles every other instance at the shift
where it sits, read once per key; it is the one a design would build,
and reads 1.257 to 1.497 per damaged key pooled, and 1.093 to 1.793 per
recording at T = 8 where something moves. Carry reads add 1.64 to 2.22
per key for glyph rasters and 6.03 to 9.62 for line and paragraph
rasters under the first model, and 0.10 to 0.18 and 2.30 to 4.26 under
the second (3j).

Translate everything, pooled over every step (3a):

| T | gran | source_reads/keys | source_entries/entries | carry/keys | aligned1 reads/key | aligned0 reads/key |
|---|---|---|---|---|---|---|
| 4 | glyph | 3.50 | 3.27 | 2.22 | 1.96 | 3.87 |
| 4 | line | 3.56 | 3.53 | 9.58 | 1.97 | 3.92 |
| 8 | glyph | 3.54 | 3.68 | 2.07 | 1.83 | 3.67 |
| 8 | line | 3.79 | 3.82 | 7.67 | 1.97 | 3.90 |
| 16 | glyph | 3.50 | 3.83 | 1.64 | 1.86 | 3.58 |
| 16 | line | 3.88 | 3.91 | 6.78 | 1.93 | 3.96 |
| 16 | paragraph | 3.82 | 3.91 | 6.03 | 1.92 | 3.89 |

Moved-only reads are the keys of rest and new instances plus the source
reads of moved ones. T = 8, steps 1 to 29 (3f; idle, fade and highlight
read 1.000 per key; other rows in the script's output); "window keys"
and "inside keys" are shares of `keys_damage`:

| recording | gran | all | moved-only | window keys | window reads/key | inside keys | inside reads/key |
|---|---|---|---|---|---|---|---|
| typing | line | 3.958 | 1.159 | 0.000 | - | 0.060 | 3.65 |
| scroll | line | 3.898 | 1.299 | 0.000 | - | 0.118 | 3.52 |
| scroll_fractional | line | 3.646 | 1.119 | 0.000 | - | 0.040 | 3.96 |
| drag | line | 3.736 | 1.654 | 0.287 | 3.28 | 0.000 | - |
| mixed | line | 3.672 | 1.793 | 0.000 | - | 0.296 | 3.68 |

Both models pooled (3h):

| T | gran | reads all | reads moved-only | entries all | entries moved-only |
|---|---|---|---|---|---|
| 4 | glyph | 3.496 | 1.257 | 3.265 | 2.072 |
| 4 | line | 3.560 | 1.271 | 3.530 | 2.196 |
| 8 | glyph | 3.544 | 1.297 | 3.676 | 2.254 |
| 8 | line | 3.786 | 1.347 | 3.816 | 2.312 |
| 16 | glyph | 3.503 | 1.497 | 3.826 | 2.324 |
| 16 | line | 3.885 | 1.485 | 3.908 | 2.345 |

Under translate everything, fade reads 3.63 (glyph) and 3.90 (line)
source tiles per key with nothing moving (3b); under moved-only, 1.000.
Moved-only reads rise with T (scroll line 1.184, 1.299 and 1.537 at
T = 4, 8 and 16; drag line 1.477, 1.654 and 1.862; 3g), as the moving
content's share of keys does (1h). Moved instances themselves read,
pooled (3i), 2.72, 3.11 and 3.46 source tiles per key for window moves
and 3.37, 3.27 and 3.53 for moves inside a window at T = 4, 8 and 16.
Entries stay amplified under moved-only (2.072 to 2.345 times, 3h):
every entry of a source tile is read, and the moving text holds most
entries (inferred from 1g's entry shares).

The moved-only model takes re-binning as free, a limit cited from here
on: when an instance comes to rest, its raster must be tiled at its new
shift before it can be read once per key, and the counters price
neither that work nor how often it happens. Content that moves every
step (scroll, drag) is translated every step and never re-binned within
these recordings. Instances aligned in both axes read exactly one source
tile per key in either model (3c), as the harness checks.

On the definitions (COUNTERS.md): `source_reads` / `keys_damage` is not
strictly reads per key, because a surface tile meeting an instance's
clip counts its source tiles even where that instance has no key, so
the ratio can pass 4. It does in 88 steps, all typing at T = 8 and 16 or
line-granularity scrolls at T = 16, with a largest per-frame aligned0
ratio of 4.74 (3c, 3d). `source_entries_read` is what a kernel scans,
not what it uses. The carry gap between glyph and line is inferred to
come from raster width (a line raster has many edge tiles to the left of
any tile in its rows); no column splits carry reads by raster.

Carry reads under moved-only are those of the moved instances; rest and
new instances, read once per placed key, are counted with none. At
T = 8 per line, translating everything against only what moved: scroll
8.52 and 5.92 per damaged key, drag 7.74 and 5.32, mixed 6.91 and 1.90
(3k). The moved line instances read 18.57 (window) and 25.85 (inside)
carry tiles per key of their own, glyph instances 1.03 and 0.71 (3j).
Alignment does not remove carry reads: at T = 8 aligned2 instances read
0.94 (glyph) and 0.96 (line) per key in the first model (3j).

## 4. Tile size

At idle, 1280 × 800, doubling T divides whole-surface keys by 3.15 to
3.72, because span keys scale with tile area and dominate; edge keys
fall by only 1.71 to 2.37 (4c). Entries read are nearly unchanged, keys
per tile have median 3 at every T, and the maximum rises at T = 16 (4a).
Over both surfaces of 4a and 4c the ranges are 3.15 to 3.87 for keys and
1.63 to 2.37 for edge keys, and the maximum rises at T = 16 in three of
the four cases. Translation amplification (section 3) does not fall
with T.

Idle, 1280 × 800, whole surface, frame 0 (4a), and keys per tile (4b;
idle sums its 30 near-identical frames' histograms):

| gran | T | keys_all | edge_keys | span_keys | entries_read | median | p99 / max |
|---|---|---|---|---|---|---|---|
| glyph | 4 | 195703 | 19487 | 176216 | 101964 | 3 | 8 / 11 |
| glyph | 8 | 54801 | 10016 | 44785 | 102989 | 3 | 10 / 12 |
| glyph | 16 | 17406 | 5872 | 11534 | 103434 | 3 | 14 / 18 |
| line | 4 | 193383 | 17167 | 176216 | 101946 | 3 | 8 / 10 |
| line | 8 | 52017 | 7232 | 44785 | 102976 | 3 | 9 / 10 |
| line | 16 | 14783 | 3249 | 11534 | 103430 | 3 | 10 / 12 |

At idle, span keys fall 3.88 to 3.93 times per doubling (4c), and 7.2%
to 8.4% of tiles have no key (4b). At 1280 × 800 `entries_read` grows
slightly with T; at 3840 × 2160 it is 196838 (glyph) and 196777 (line)
at every T (4a). The inferred cause, not verified: a placed tile counts
all the raster's entries landing in it before the clip, so larger tiles
count more clipped-away entries, and the smaller desktop clips more.

Larger tiles also grow D_T past the damage (4d, line, per step):

| recording | T | damaged_pixels | D_T pixels | keys_damage | entries_read | blends |
|---|---|---|---|---|---|---|
| typing | 4 | 14133.5 | 15267.3 | 4857.6 | 4439.3 | 71028.1 |
| typing | 8 | 14133.5 | 16984.3 | 1425.8 | 4597.5 | 77888.9 |
| typing | 16 | 14133.5 | 20285.8 | 461.9 | 5093.4 | 91636.3 |
| scroll | 4 | 292193.9 | 294245.5 | 95111.9 | 77216.1 | 1404784.7 |
| scroll | 8 | 292193.9 | 302539.0 | 26165.7 | 78016.1 | 1438049.1 |
| scroll | 16 | 292193.9 | 310042.5 | 7527.2 | 78900.3 | 1464876.6 |

## 5. Text granularity

Per glyph against per line (idle, frame 0, T = 8): 10.72 times the
instances, 1.05 times the keys and 1.38 times the edge keys, the same
entries within 13, and 0.18 times the segments held (5b, 5b2). Per
paragraph matches per line at rest and costs more when text changes.
Per-line and per-paragraph renders were byte-identical in every frame.

At idle, frame 0, per paragraph holds 194 instances, 107 fills and
68747 segments and places 52015 keys, 7230 of them edge keys, against
per line's 209, 122, 64976, 52017 and 7232 (5a); 6a gives glyph and line
at both surface sizes.

What typing and scrolling re-rasterize, T = 8, per step (5c):

| recording | gran | raster_segments | max segments | raster_keys | keys_damage | instances_damage |
|---|---|---|---|---|---|---|
| typing | glyph | 0.0 | 0 | 0.0 | 935.4 | 67.3 |
| typing | line | 1166.9 | 1990 | 79.6 | 1425.8 | 16.3 |
| typing | paragraph | 3018.3 | 4062 | 208.9 | 2447.0 | 20.6 |
| scroll | glyph | 3.4 | 35 | 0.5 | 28455.8 | 1841.9 |
| scroll | line | 347.5 | 2073 | 23.2 | 26165.7 | 115.8 |
| scroll | paragraph | 217.5 | 6307 | 14.6 | 26175.1 | 98.9 |

Per glyph, typing rasterizes nothing here; the inferred reason is that
every typed glyph's raster is already held, so a glyph cache starting
cold would rasterize each new glyph once. Per line, every keystroke
re-rasterizes the line; per paragraph, the paragraph. In scrolling,
lines and paragraphs entering the window are rasterized, a paragraph at
once (up to 6307 segments in one step).

Pixels. Per-glyph and per-line renders differed in every frame: on 2 to
8 pixels of 1024000 at 1280 × 800 and on 30 pixels at 3840 × 2160, by at
most 7 levels in one channel (5d). The cause: adjacent glyphs sharing a
pixel blend one after another as separate instances, while one fill sums
their coverage before a single blend, so rounding differs. The data is
consistent with this without proving it pixel by pixel: in all 271
frames the glyph render has 13 to 50 more whole-surface `blends` than
the line render, and in none does it have more differing pixels than
that excess (5f). Per line and per paragraph rendered the same bytes in
every frame of every recording: the measurement program compares their
render hashes frame by frame and writes no file if one differs.

## 6. 3840 × 2160 against 1280 × 800

Span keys, blends and tiles with keys scale with area (7.93, 7.67 and
7.61 against an area ratio of 8.10); edge keys and entries scale with
the content (1.87 to 1.91), as do instances (1.88 glyph, 1.47 line).
The largest keys per tile does not grow.

Frame 0, T = 8, idle (1280 × 800) against static_3840x2160 (6a):

| counter | glyph 1280 | glyph 3840 | ratio | line 1280 | line 3840 | ratio |
|---|---|---|---|---|---|---|
| instances | 2241 | 4211 | 1.88 | 209 | 308 | 1.47 |
| segments_in_use | 11429 | 13800 | 1.21 | 64976 | 123314 | 1.90 |
| w_keys_all | 54801 | 373936 | 6.82 | 52017 | 369038 | 7.09 |
| w_edge_keys | 10016 | 18730 | 1.87 | 7232 | 13832 | 1.91 |
| w_span_keys | 44785 | 355206 | 7.93 | 44785 | 355206 | 7.93 |
| w_entries_read | 102989 | 196838 | 1.91 | 102976 | 196777 | 1.91 |
| w_blends | 2887971 | 22145516 | 7.67 | 2887957 | 22145466 | 7.67 |
| w_max_keys_per_tile | 12 | 11 | 0.92 | 10 | 10 | 1.00 |

The content growth is the generator's: windows take a fixed fraction of
the surface while text keeps its size, so a larger surface shows more of
each window's finite content (verified in the layout code of
`multiapp.rs`). The `keys_all` ratio falls with T (7.31, 6.82, 5.95 for
glyph; 6b) because the area-bound span keys are a smaller share of keys
at T = 16. Per glyph, the held segments grow 1.21 times against 1.90 per
line: the glyph cache grows with distinct glyphs, not with text.

## 7. What the data cannot say

- Counts are not times. `s2-timing.md` times `cpu`, which stores rasters
  untiled and composites row by row over D_T's bounding box, a different
  structure from the one counted here. The relative cost of a sorted
  key, a source-tile read and a blend on a GPU is unmeasured.
- One seed, one desktop layout of three windows, generated interactions
  rather than recorded ones, Noto Sans only. Nothing here is "typical".
- No nested groups: `max_depth` is 1 in every row (7), so group cost,
  and the enter and leave records option (e) would need, are unmeasured.
- Tile-multiple moves follow from the generator's step sizes (section 2).
- No path clips, images or gradients; the clip is a rectangle.
- Bytes per key and per entry are S4 design choices the counters do not
  fix; every comparison here is in counts.
- Rasters are kept until the last frame that uses them, which no real
  cache can know; with eviction, scrolling back and fractional phases
  would rasterize more than 1a shows.
- Re-binning under the moved-only model is unpriced (section 3), and the
  motion classes, which compare each step with the previous frame only,
  do not price building or updating a persistent index.
- Still missing: keys per group or sub-scene.

## 8. What this suggests for S4 (inference)

Everything in this section is inference from the counts above, for the
owner to weigh; design/003 plans a re-evaluation of what to build
before S4.

Option (a). Supported: compositing does 50.9 to 54.6 blends per sorted
key at T = 8 (1d), so if a sorted key costs no more than a few blends,
place and sort are a small share of a damaged frame; for large damage a
full rebuild places only 1.71 to 2.01 times as many keys (1b). Not
shown: the relative costs. Settled by timing place, sort and composite
per key on Metal.

Option (b). Not supported by these recordings (section 2). Settled by
recorded scroll and drag traces, or a toolkit that snaps scroll steps
to T.

Option (d). Translating everything costs 3.50 to 3.88 tile reads per
damaged key, mostly on content that does not move (3a, 3b), so a design
would not do that. Translating only what moved this step costs 1.093 to
1.793 reads per damaged key at T = 8 where something moves (3f), and
1.000 elsewhere; the moved instances themselves read 3.11 to 3.27 tiles
per key and their entries stay amplified (3h, 3i). Supported: (d) as a
path for content in motion, against re-placing and re-sorting its keys
each step. Without a cover prefix it adds 1.24 to 5.92 carry reads per
damaged key for line text at T = 8 where something moves (3k), 18.57 to
25.85 per moved key (3j), which argues for a stored cover prefix on
rasters that move. Not shown: re-binning (section 3) and any time.
Settled by counting re-bins per recording and timing a 4-source-tile
composite against a 1-tile one.

Option (e). Supported: 0.681 to 1.000 of damaged keys at T = 8 belong to
instances at rest in every recording and granularity (1g), and 0.774
pooled over the six recordings with moving or new content (line, 1i);
fade and highlight re-place 824122 and 159140 keys over 29 steps with
nothing moved (1f). Qualified by section 1's limits on these shares and
by the index's own per-frame cost, O(instances × damaged tiles): 1841.9
damaged instances per scroll step per glyph against 115.8 per line (5c).
Combined with moved-only (d), moving content would need no placement.
Not shown: group logic (depth 1 only), the cost of maintaining the
index, and times. Settled by timing placement and sort per key against
the index's per-frame work per instance, and by recordings with nested
views.

Tile size. T = 8 is a defensible start: at 1280 × 800, T = 4 has 3.57
to 3.72 times its keys for little change in entries (4a, 4c), and
T = 16 raises the maximum keys per tile (18 for glyph) and the pixels
of D_T past the damage (4d) without reducing translation reads. Apple
GPU costs are unmeasured.

Text. Per line keeps instances, and with (e) the per-frame instance
work, low, at the cost of re-rasterizing the line per keystroke
(1166.9 segments per step) and holding more segments (glyph holds 0.18
of line's); per paragraph adds cost in typing and scrolling with no
saving at rest (5a, 5c). Per glyph has the fewest segments and no
re-rasterization but 10.72 times the instances. The sum-of-glyph-rasters
middle path of the renderer note (section 7) is unmeasured.
