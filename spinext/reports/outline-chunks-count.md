# Count `chunks0`: only the part of a large outline that is in view

Rule: `research/spinext-outline-chunks-findings.md`, section 5. Program:
`spinext-timing`'s example `outline_chunks` (never merged). Nothing was timed:
every ms is a count times an earlier rate (19 ns a segment prepared, 34 ns one
at a new level) less a guessed 15 ns a node.

## In plain words
- **The deep zoom passes clause (a)**: 95% of what is walked there goes, about
  1.2 ms of a 7.6 ms frame, at every run length.
- **Not for the reason expected.** Paris's 130 large shapes are not long
  outlines but 29,956 small closed pieces, four curves each on average (the
  longest 1,074). None of the 15 kept at the deep zoom has a segment in G, the
  guard rectangle. What helps is dropping whole pieces.
- **Ordinary frames gain little**: 2 to 3% of the segments on Paris's steady
  zoom, nothing on Tiger's.
- **A pan that makes G again gets work it does not have today**: 20 to
  25 shapes, 32,500 to 35,700 segments, 0.6 to 0.7 ms at 19 ns.
- **The coast works as hoped**: at 16 and 256 times, what is walked is within
  8% (median) and 21% (worst view) of what lies in G, out of a million. At
  4,096 times only some 50 segments lie in G, and the median view walks 1.5 to
  1.9 times that at runs of 8 and 16, over twice at 32 and 64.
- **Exact**: no pixel differs in 314 comparisons (64 of them all white).

## The rule, clause by clause
| Clause | Result |
|---|---|
| (a) segments walked fall by a quarter on a real row | **passes on the deep zoom only**, 93 to 96%; next best 12.2% (Paris 2048 zoomed in) |
| (a) or the frame by 1 ms at the rates | **passes** on the deep zoom (1.20 to 1.21 ms) and on Paris's crossing in (1.3 to 1.4 at 19 ns; 1.4 to 2.5 at 34); crossing out only at 2048, 34 ns (1.2 to 1.3) |
| (b) coast at 16 and 256 times: at most twice the segments in G | **passes** at every run length, every view |
| (b) coast at 4,096 times | **by the median** and by the sums: passes at 8 and 16, fails at 32 and 64. **Every view**: fails at all four (at 8, 2 and 7 of 64 views are over; at 16, 11 and 20) |
| If only (b) passes, park the idea | does not apply: (a) passes |
| If the deep zoom passes (a), the first step is the clipper choosing by runs | **applies**: `place_instances` to fall by 1 ms of 4.0, the twelve zoom frames' pixels equal |

The rule does not say median or every view for (b); both are given. The
crossings' ms rest on shapes with straight edges: with those shared across
levels (design/027) the flattening saved falls to 2,100 to 3,200 segments of
45,000 to 76,000, 0.1 ms, and the crossing in no longer passes at 34 ns.

## Real scenes, runs of 16
Walked: stored segments of every shape kept (its box meets G); for clipped
shapes, the vertices the clipper makes. `a / b`: 1280 x 800 / 2048 x 2048.

| Frame | Walked today | Off G | With runs | Less | ms at 19 ns |
|---|---|---|---|---|---|
| Paris deep zoom (B view) | 66,998 / 66,326 | 99.9 / 99.9% | 3,447 / 2,775 | 94.9 / 95.8% | 1.21 / 1.21 |
| Paris crossing in (4 times) | 725,289 / 601,556 | 16.0 / 19.9% | 650,606 / 529,399 | 10.3 / 12.0% | 1.39 / 1.34 |
| Paris crossing out | 1,277,120 / 1,447,073 | 3.1 / 3.7% | 1,248,056 / 1,408,856 | 2.3 / 2.6% | 0.50 / 0.67 |
| Paris steady zoom | 1,277,120 / 1,447,073 | 3.1 / 3.7% | 1,247,745 / 1,408,632 | 2.3 / 2.7% | 0.51 / 0.68 |
| Paris pan that makes G again (all kept) | 1,277,071 / 1,447,024 | 4.3 / 4.6% | 1,235,703 / 1,401,132 | 3.2 / 3.2% | none: see below |
| Tiger crossing in | 127,930 / 165,608 | 33.1 / 49.1% | 116,569 / 147,210 | 8.9 / 11.1% | 0.22 / 0.35 |
| Tiger zoom, crossing out, pan | 69,751 / 96,094 | 0 | the same | 0 | 0 |
| Hills, 1920 x 1080, 3 camera places | 1,215 | 49% | no shape has 256 curves | 0 | 0 |

- **Less walked at runs of 8, 16, 32, 64**, Paris 1280: deep zoom 95.0, 94.9,
  94.7, 94.5%; crossing in 10.5, 10.3, 10.1, 9.9%.
- **Chords, nodes visited at 16**: deep zoom 97, 157; crossing in 336, 2,096;
  steady zoom 204, 3,554. Nodes never pass 0.12 ms.
- **Shapes with runs**: Paris 130 of 50,620 (122,972 of 855,376 curves), Tiger
  5 of 182.
- **Bytes at runs of 8, 16, 32, 64**: Paris 1,222,912, 611,776, 305,856,
  153,024; Tiger 32,608, 16,288, 8,160, 4,064; the coast 8,388,576, 4,194,272,
  2,097,120, 1,048,544.
- **A run must be allowed to pass from one closed piece to the next.** Ended at
  each piece, as the findings word it, Paris needs 62,492 nodes at 16 instead
  of 19,118, and 60,178 at 64 instead of 4,782. The count lets runs pass: a
  piece wholly inside a run needs no chord, one cut by its end needs one.
- **Smaller shapes** (outside the rule): with runs from 64 curves up, Tiger's
  crossing in saves 16 and 21% instead of 9 and 11; Paris 11.5 and 13.9.

**The pan that makes G again.** Today such a frame prepares nothing here:
shapes are held whole. With runs, a shape's raster holds only for its choice,
so 21 and 24 shapes are made again (35,703 and 34,461 segments at 16). Against
the per-tile branch's trimming (437 and 411 shapes, 96,180 and 100,801 segments
here; its own table has 438 and 412), runs would halve it: 50,357 and 50,551.

**A level change** flattens the crossings' figures above; at Paris 2048 in,
573,901 to 529,387, since clipped shapes are not flattened. The whole path's
stored count (R19b's F2) is still needed; that walk is not counted.

## The coast
One closed outline of 1,048,576 points, by dividing a square's edges 18 times
inside nested triangles; the rule forbids self-crossing, and a check of all
pairs found none. 64 views a zoom, centred on points of the outline. Medians at
1280 x 800; today 1,048,576 are walked, and flattened at a new level.

| Zoom | In G | Walked at 8, 16, 32, 64 (runs taken) | Chords / nodes at 16 | Walked over in G, median | Worst view, both sizes |
|---|---|---|---|---|---|
| 1 | all | all | 0 / 1 | 1.00 | 1.00 |
| 16 | 57,000 | 57,096; 57,136; 57,248; 57,344 | 26 / 133 | 1.00 to 1.01 | 1.02 |
| 256 | 1,742 | 1,752; 1,760; 1,792; 1,856 | 18 / 57 | 1.02 to 1.06 | 1.20 |
| 4,096 | 53 | 64; 64; 128; 192 | 17 / 45 | 1.55; 1.70; 2.07; 2.51 | 2.46; 3.00; 5.14; 7.36 |

At 2048 x 2048 the medians at 4,096 are 1.67, 1.85, 2.62, 2.78. No view at
4,096 walks more than 280 segments. Flattening falls as the walk does.

## The two "Not known" points
- **Commands of the clipped shapes at the deep zoom**: 28 or 29 shapes hold
  50,571 or 50,580 commands (15 of them 49,086; the largest 7,233), of which
  the clipper makes about 66,100 vertices; 71 meet G. So its 1.7 to 2.2 ms is
  26 to 33 ns a vertex, and by that rate the saving is 1.6 to 2.1 ms, not 1.2.
- **Segments off G among Paris's kept shapes**: 3.1, 16.0, 99.9% (steady zoom,
  4 times, deep) at 1280; 3.7, 19.9, 99.9% at 2048.

## Exactness and checks
- **Pixels by `cpu`**, whole against chorded, area G, both fill rules, runs of
  8 and 64: up to 12 shapes of each 1280 frame of Tiger and Paris, both at
  1,000 times centred on outlines (these shapes are white at the bench's deep
  zoom), the coast at 16, 256 and 4,096. 314 comparisons, 4,390 nodes replaced,
  174 million covered pixels, 1.47 million of them partly: **none differs**. A
  planted fault (a run that meets G replaced as well) was seen in 234 of 234.
  For clipped shapes the outermost pixel of G is left out, as the clipper
  promises nothing there.
- **The counts of whole shapes** equal the demo's own frame builder on all 20
  rows: shapes kept, clipped, level, segments placed.
- **Not covered**: group clips, blurs, rotated views; in the pixel check, runs
  of 16 and 32 and 2048 x 2048.

# The simplest form: a box for each closed piece

A shape of several closed pieces keeps one box a piece, in path units, and a
piece whose placed box lies a pixel or more off G on any side is left out. No
stand-in lines, no tree. Same program, parts `pieces`, `exact-pieces`, `walk`.

- **It does all of the full form's work on the deep zoom, and passes the rule**:
  1.20 ms less there at 19 ns a segment, box walk paid, against 1.21.
- **Put in the clipper alone, it costs nothing elsewhere**: only shapes too
  large for the grid reach it, so no other shape is tested, looked up or keyed
  anew. It is about 45 lines and touches neither renderer nor retained layer.
- **It does nothing for the coast**, which is one piece: 1,048,576 walked still.
- **Exact, in one line**: in each pixel row a closed piece's covers sum to zero,
  so a pixel outside its box gets 0 from it, right of it too (the piece on the
  left side), and both fill rules read only the sum of the pieces.

## The rule

| Clause | Result |
|---|---|
| A frame held today falls by 0.8 ms or more | **passes**: Paris deep zoom, both sizes, 1.24 less 0.04 of box walk (0.01 by groups). At the clipper's own 26 to 33 ns a vertex, 1.7 to 2.1 |
| No scene that gains nothing pays over 0.05 ms | **passes**: in the clipper alone 0 boxes are tested in every frame of Tiger, the windows, the page by glyph and the meadow |

The 1.24 is a count times a rate: the clipper with pieces left out has not been
timed.

## Counts

Boxes for shapes of 256 commands or more and at least two pieces. "Clipper":
only shapes the demo clips. "Every shape": all that cross G. ms at 19 ns, before
the box walk. `a / b`: 1280 x 800 / 2048 x 2048.

| Frame | Pieces kept today | Clipper: pieces tested, segments less, ms | Every shape: pieces tested, segments less, ms |
|---|---|---|---|
| Paris deep zoom b | 15,176 / 15,176 | 15,166; 65,128 of 66,998 / 66,326; 1.24 | the same |
| Paris crossing in | 52,965 / 42,234 | 0 / 6,380; 0 / 27,655; 0 / 0.53 | 22,014 / 20,531; 11.4 / 13.2%; 1.58 / 1.51 |
| Paris steady zoom | 103,508 | 0 | 14,885 / 15,502; 3.1 / 3.7%; 0.75 / 1.01 |
| Tiger crossing in | 338 / 291 | 0 | 4 / 8; 0 / 0.2%; 0 / 0.01 |
| Windows, a fill a line, crossing in | 4,303 / 7,423 | 0 | 2,786 / 4,342; 37.6 / 32.2%; 0.99 / 1.45 |
| Windows, a fill a paragraph, crossing in | 4,372 / 7,988 | 0 | 2,855 / 4,907; 38.5 / 37.0%; 1.03 / 1.79 |
| Page, a fill a line, crossing in | 4,354 / 18,548 | 0 | 4,353 / 18,547; 46.5 / 48.3%; 1.81 / 7.97 |
| Page, a fill a line, deep zoom | 1 / 349 | 0 / 348; 0 / 5,044; 0 / 0.10 | the same |
| Windows and page, a fill a glyph, every frame | up to 33,188 | 0 | 0 |
| Tiger, windows, page: steady zoom, crossing out | all | 0 | 0: nothing crosses G |
| Meadow, 1080p and 4K, 128 frames | whole shapes | not clipped | 0 (no shape has 256 commands) |

- **Groups of 16** test 1,082 boxes on the deep zoom instead of 15,166, but
  9,449 of 14,885 on the steady zoom: pieces near in order are often far apart.
- **The box walk alone**, one thread, median of 301, on battery, other work on
  the machine: deep zoom 35 to 38 us flat and 4 us by groups (36 to 39 and 6 to
  8 after reading 64 MB of other memory); Paris steady zoom, every shape, 34 to
  40 and 22 to 27; crossing in 49 to 58 and 17 to 30. About 2.5 ns a box.
  **The flat list is enough**: groups save 0.03 ms.

| Boxes from | Paris: shapes, pieces, bytes flat (with groups) | Windows by paragraph, 1280 |
|---|---|---|
| 2 commands | 8,689; 61,577; 2.22 MB (2.56) | 72; 5,892; 0.21 MB |
| 64 | 1,018; 42,109; 1.52 MB (1.62) | 56; 5,808; 0.21 MB |
| 256 | 167; 32,029; 1.15 MB (1.22) | 18; 5,059; 0.18 MB |

- **Which shapes**: 256 commands and two pieces. Lower thresholds save nothing
  more on the deep or steady zoom, and 1.5 to 2.8 points more on Paris's
  crossing in, every shape (on Tiger's, 4.9 and 6.9%). At 256 Tiger has 4 such
  shapes; the text by glyph, the meadow and the hills none.
- **When**: made the first time a shape is clipped, the boxes cost a scene that
  never clips one nothing, in bytes or time; Paris's 21 shapes need 0.55 MB. The
  making is one pass over those shapes' points, not timed.

## Where it goes

- **The clipper alone**: a type with its making and its filter, 45 lines of code
  (54 with comments), written and used by the pixel check; in `demo/clip.rs`. A
  map of boxes by fill in the demo's cache, dropped with the scene, and the
  filter before `clip_fill` in `demo/frame.rs`: some 25 lines more [guess], and
  tests. A clipped raster's key already names its place in G, so nothing is made
  again that is not today. The clipper's walk of every point to decide that a
  shape is too large stays, and is not in the saving.
- **Every shape, in the retained layer**: a different size of change. A flattened
  path is held once a level and shared by all views; cut to G it would be made
  and uploaded for each choice, on every zoom frame. A pan that makes G again
  makes 24 / 31 shapes again (27,270 / 22,842 segments, 0.5 / 0.4 ms), where
  today it makes none. It would help text drawn a line a fill and zoomed in,
  which text drawn by glyph does not need. Not advised on these counts.

## Against the full form (runs of 16)

| | Pieces, clipper alone | Pieces, every shape | Full form |
|---|---|---|---|
| Paris deep zoom, ms less, 1280 | 1.20 | 1.20 | 1.21 |
| Paris crossing in, 1280 / 2048 | 0 / 0.51 | 1.52 / 1.45 | 1.39 / 1.34 |
| Paris steady zoom | 0 | 0.72 / 0.97 | 0.51 / 0.68 |
| Tiger crossing in | 0 | 0 / 0.01 | 0.22 / 0.35 |
| Coast at 16 times and beyond | nothing | nothing | all but what is in view |
| Boxes, bytes on Paris | 15,166, 0.55 MB | 32,029, 1.15 MB | 19,118, 0.61 MB |
| Stand-in lines, tree | no | no | yes |

Pieces drop more than runs on Paris because a run holds whatever pieces follow
each other, and because 256 commands admit 167 shapes, 256 curves only 130.

**Checks.** Pixels by `cpu`, G, both fill rules: 320 comparisons over Paris,
Tiger, the windows and the page at each 1280 frame and at 1,000 times centred on
outlines (44 of them white), 104,176 pieces dropped, 205 million covered pixels:
**none differs**; a planted fault (a piece in G dropped) seen 266 of 266 times.
Whole-shape counts equal the demo's frame builder on all 80 rows, windows and
page included. Not covered: rotation, group clips, 2048 x 2048 pixels.
