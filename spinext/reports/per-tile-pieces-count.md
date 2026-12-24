# Large shapes as a grid of pieces: the count (step pt0q)

2026-12-24. Follows `per-tile-pieces-notes.md`, written before the count.
A CPU-only count over the four bench units; nothing was timed. Program:
`spinext-timing/src/workloads/per_tile_squares.rs`, run by
`tests/per_tile_squares.rs`. "Pieces" and "squares" are the same thing.

**The idea does not meet its rule at any size**, with or without an index.
Every size fails the pan clause. 1,024 also fails the slots clause.
Option (a) stays.

Two things are true beside that:

- In a zoom frame pieces do save what was hoped: at 512, 25 to 47% of the
  slots of the four rows that cross a detail level.
- Option (a) makes *more* slots there than today's trimming, 17 to 50%.

## Is the count right?

For the pan that the harness's `remake` blocks make, its trimmed side gives
the shapes, segments and slots that step pt0p logged, exactly, on all four
units (438 shapes, 93,373 segments, 96,223 slots on Paris 1280). Zoom slots
equal pt0p's on Tiger and differ by at most 510 of 2,074,164 on Paris, which
is counted by the first preparation throughout. Six tests worked by hand
pass.

## The rule, clause by clause

| Clause | 256 | 512 | 1,024 |
|---|---|---|---|
| Worst pan frame, whole outlines walked | fails on 18 of 20 | fails on 17 of 20 | fails on 15 of 20 |
| The same with an index, a row sum counted as a segment | fails on 17 | fails on 15 | fails on 12 |
| Slots of each zoom row, no more than trimming | holds | holds | **fails**: Paris 1280 crossing, 649,561 against 607,932 |
| Items, at most 2% more: a raster a piece | fails: Tiger 2048 crossing 2,305 for 144 | fails: 786 for 144 | fails: 363 for 144 |
| Items: one raster filled piece by piece | holds (no new items) | holds | holds |

"Of 20" is four units times five pans: `remake`; a twelfth of the surface a
frame both ways, and along x; half a surface a frame; a whole surface a
frame. A frame is held to a quarter of the same pan's worst trimmed frame.
In one of the 20 (Tiger 1280 along x) trimming makes nothing, so a quarter
is 0.

**No choice of pan rescues it.** Take `remake` alone, the pan kindest to
pieces and the one the slow-frame figures come from:

| `remake`, segments in the worst frame | A quarter of trimming | 256 | 512 | 1,024 |
|---|---|---|---|---|
| Paris 1280, whole outlines | 23,343 | 59,475 | 52,207 | 32,016 |
| Paris 1280, index, strict | 23,343 | 33,333 | 21,920 | 6,969 |
| Paris 2048, whole outlines | 24,471 | 62,920 | 59,781 | 53,734 |
| Paris 2048, index, strict | 24,471 | 85,908 | 51,054 | 23,691 |
| Both Tigers | 1,003; 1,560 | 0 | 0 | 0 |

Only 1,024 with an index passes on every unit, and 1,024 is the size that
fails on slots.

*Information, decides nothing:* counting segments without row sums, 512
passes `remake` on every unit too (12,336 and 9,166 on Paris). It still
fails 14 of the 20.

## Why the pan clause fails

- **Small shapes coming into view.** In a steady pan on Paris most of the
  worst frame is shapes that enter G for the first time (about 73,500 of
  78,010 segments at 512, a twelfth both ways). Nothing about large shapes
  changes that; trimming and (a) pay it too.
- **Pieces come more often.** Trimming makes shapes again in 2 of 24 frames
  of that pan; pieces are wanted in many.
- **Row sums outweigh segments.** Tiger 2048, same pan, 256: 12,980
  segments and over 30,000 row sums.

Leaving out shapes that had nothing held before, the *mean* frame of that
pan at 512, strict index against trimming, is 2,606 against 8,468 (Paris
1280), 7,956 against 10,082 (Paris 2048), 352 against 579 and 1,812 against
1,218 (Tiger): better on three units, worse on one.

## Zoom frames

Slots made in view B, and MB (4 bytes a slot, 256 a tile passed):

| Row | Trimmed (today) | (a) | 256 | 512 | 1,024 |
|---|---|---|---|---|---|
| Tiger 1280 crossing | 244,763; 5.8 | 287,506; 7.0 | 136,562; 3.4 | 177,930; 4.4 | 235,039; 5.8 |
| Tiger 2048 crossing | 1,136,544; 14.3 | 1,591,826; 20.1 | 509,291; 7.2 | 602,335; 8.4 | 744,384; 10.2 |
| Paris 1280 crossing | 607,932; 39.1 | 808,401; 44.8 | 350,589; 35.2 | 455,986; 38.7 | 649,561; 42.2 |
| Paris 2048 crossing | 2,074,164; 68.6 | 3,107,227; 84.2 | 792,959; 47.7 | 1,112,119; 59.1 | 1,464,992; 66.6 |
| Paris 1280 `bench` | 353,273; 55.9 | 353,497; 55.9 | 302,473; 55.1 | 317,996; 55.4 | 345,496; 55.8 |
| Paris 2048 `bench` | 999,000; 76.5 | 1,010,298; 76.6 | 735,727; 73.8 | 762,366; 74.1 | 841,976; 75.2 |

Both Tiger `bench` rows are the same for every side. Shapes divided at 512:
19 to 138 on Tiger, 23 to 1,135 on Paris.

**Option (a)** makes no shape again on Tiger, but on Paris 9 shapes larger
than G hold 61,026 of the 93,373 segments trimming makes on `remake`: it
removes a third of that work, not most of it.

## The index

Its bytes, most in any pan, segments not counted, at 256, 512 and 1,024: Paris
1.4, 0.7 and 0.5 MB at 1280 by 800, and 7.1, 3.5 and 1.7 MB at 2048 by 2048;
Tiger under 0.8 MB. Built when a shape is first made, it is wasted in every
zoom frame. Built at need, the pan frame that needs it walks the outline once
more: 74,127 segments on Paris 1280 `remake` at 512, not 21,920.

## The slow pan frame, if prepared segments are kept

**All of its extra preparation goes away on `remake`.** Of the 93,373
segments trimming prepares in Paris 1280's worst frame, 93,324 are of shapes
already held cut to the previous G (Paris 2048: 97,838 of 97,887; Tiger:
all). They are unchanged; only the box moves. Keeping the segments of the
shapes that cross G is enough: 1.5 and 1.6 MB (16 bytes each).

What that is worth, from pt0p's smoke tables, not timed here: the trimmed
side's extra CPU time in that frame, 5.3 ms on Paris 1280 (13.25 to 18.55)
and 2.2 on Paris 2048 (13.76 to 15.93). The form whose outlines already
stay on the GPU shows no such extra. The other 13 ms, a walk of every shape,
stays. In a long pan less goes away: 101,615 of 175,136 in Paris 1280's
worst frame, since the rest is shapes never prepared before.

## How far the tile bound lies above use (D-140)

Blocks a chain reserves against blocks its tiles use, for the twelve zoom rows,
from the logs of step pt0p (trimmed path; same code). "Placed" is a row whose
shapes the GPU transforms, so that the bound comes from the outline's length.

| Row | Chains | Blocks reserved, A + B | Used, A + B | Ratio A, B, both | Bound |
|---|---|---|---|---|---|
| tiger-1280x800/bench-zoom | 1,1 | 8,403 + 8,483 | 5,735 + 5,775 | 1.47, 1.47, **1.47** | CPU |
| tiger-1280x800/bench-second-zoom | 1,1 | 21,574 + 21,771 | 5,736 + 5,776 | 3.76, 3.77, **3.77** | GPU, placed |
| tiger-1280x800/crossing-back-in | 1,1 | 21,574 + 117,770 | 5,736 + 18,674 | 3.76, 6.31, **5.71** | GPU, placed |
| tiger-2048x2048/bench-zoom | 1,1 | 22,239 + 22,515 | 16,123 + 16,296 | 1.38, 1.38, **1.38** | CPU |
| tiger-2048x2048/bench-second-zoom | 1,1 | 74,517 + 75,568 | 16,122 + 16,297 | 4.62, 4.64, **4.63** | GPU, placed |
| tiger-2048x2048/crossing-back-in | 1,2 | 74,517 + 310,232 | 16,122 + 38,130 | 4.62, 8.14, **7.09** | GPU, placed |
| paris-1280x800/bench-zoom | 2,2 | 266,329 + 266,909 | 212,636 + 213,098 | 1.25, 1.25, **1.25** | CPU |
| paris-1280x800/bench-second-zoom | 3,3 | 338,825 + 340,363 | 212,658 + 213,114 | 1.59, 1.60, **1.60** | GPU, placed |
| paris-1280x800/crossing-back-in | 3,3 | 338,825 + 458,184 | 212,658 + 143,370 | 1.59, 3.20, **2.24** | GPU, placed |
| paris-2048x2048/bench-zoom | 3,3 | 380,559 + 382,842 | 282,535 + 283,948 | 1.35, 1.35, **1.35** | CPU |
| paris-2048x2048/bench-second-zoom | 5,5 | 690,127 + 696,303 | 282,556 + 283,963 | 2.44, 2.45, **2.45** | GPU, placed |
| paris-2048x2048/crossing-back-in | 5,4 | 690,127 + 1,031,490 | 282,556 + 236,451 | 2.44, 4.36, **3.32** | GPU, placed |

Prepared shapes reserve 1.25 to 1.47 blocks for each one used. Placed ones
reserve 1.6 to 4.6 at one detail level and up to 8.1 where a level is crossed.


What the reserve is made of, both views, from one run with a print added to
the renderer (one sample, nothing timed; the print is not in the branch). A
shape's bound is its box where that is the smaller, else 4 blocks a subpath
plus 4 for each 16 pixels of outline. "3 for 4" is the tighter bound of OQ-83:

| Row, GPU placed | Reserved | By box | By subpaths | By length | With 3 for 4 |
|---|---|---|---|---|---|
| Tiger 1280 second zoom | 43,345 | 22,133 | 384 | 20,828 | 0.87 |
| Tiger 1280 crossing | 139,344 | 37,052 | 844 | 101,448 | 0.81 |
| Tiger 2048 crossing | 384,749 | 32,765 | 1,388 | 350,596 | 0.77 |
| Paris 1280 second zoom | 679,188 | 592,416 | 42,908 | 43,864 | 0.98 |
| Paris 1280 crossing | 797,009 | 632,853 | 45,672 | 118,484 | 0.96 |
| Paris 2048 second zoom | 1,386,430 | 820,534 | 190,496 | 375,400 | 0.93 |
| Paris 2048 crossing | 1,721,617 | 842,969 | 150,836 | 727,812 | 0.89 |

So Tiger 2048's crossing row, the one over the agreed memory, is a matter of
length: 91% of its reserve. The tighter bound takes it to 0.77 of today's. It
needs 0.715 to come under 1.25 at growth by a quarter
(`research/spinext-per-tile-open-points.md`, section 2), so the tighter bound
alone does not end the exception of D-140. It gives Paris 2 to 11%.
