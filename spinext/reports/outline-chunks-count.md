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
