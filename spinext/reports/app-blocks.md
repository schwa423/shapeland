# What applications' frames cost here: design/020's predictions against its tables

2026-12-24. [design/020](../../design/020-spinext-application-blocks.md) (D-98)
added counts and timing blocks shaped like applications: a desktop with
windows, a dense page of text, a heavy frame after light ones, and a
side-scrolling game. This report holds each of its predictions against the
committed figure that judges it. **Of its five timing groups only the game has
had its committed run: every time of the text page, of Vello on that page, of
the heavy frame and of a tile copy is still missing.** Nothing was run for this
report.

## The answer

- **A game-shaped frame costs 2.3 to 3.8 ms at 1920 × 1080 and 6.5 to 8.6 ms
  at 3840 × 2160, frames back to back**, on one M1 Max. Where a time was
  predicted, that is 0.64 to 0.81 of the prediction's low end.
- **Shown at a steady rate the same frames take 1.6 to 2.9 times as long**:
  5.4 to 9.5 ms at 1920 × 1080, 11 to 14.5 ms at 3840 × 2160. Back to back
  every way of drawing it at 3840 × 2160 but one would fit 120 Hz; at a steady
  rate none does.
- **Scrolling by fractions of a pixel need not cost time.** Keeping a picture
  of each shape for every quarter pixel costs the same time as rounding to
  whole pixels (1.00) and 3.6 times the memory. Making every shape again each
  frame costs 1.33 to 1.39 times.
- **On the desktop, a frame seldom has to repair what an older screen image
  lacks**: nothing in the median step of eight recordings of nine with two
  images, 148 tiles of 4,000 in the ninth.
- **Text**: a glyph may keep fewer sideways positions as it grows (2 from 32 px,
  1 from 64 px), and joining a line's glyphs gives exactly the line. What a page
  of text costs in time, beside itself or beside Vello, is not measured.

Of 22 predictions: **4 held, 6 missed their figure without meeting the figure
that would refute them, 3 failed, 9 are not measured.**

## Terms

- **Raster**: a filled shape turned into its edge pixels once and kept; placing
  it again costs little. It sits on whole pixels only.
- **Tile**: 16 × 16 pixels. **Candidate**: an (instance, tile of its box) pair.
  **Key**: a candidate with something in the tile. **Depth**: keys left in a
  tile after those hidden under an opaque shape are skipped.
- **Leftover**: with a swapchain of 2 or 3 images, tiles that earlier frames
  changed, this image lacks and this frame does not redraw. **Heal**: draw them
  again. The alternative is to copy them from a newer image.
- **Phase**: the fraction of a pixel a glyph's pen is rounded to; 4 phases is
  every quarter pixel (today's setting).
- **Glyph, Line**: text drawn as one raster a (glyph, phase), or one a line.
- **`rel`**: summed pixel difference from exactly placed text, over the ink.
- **Back to back**: each frame starts when the last ends; these are the judged
  figures. **Paced**: one frame a display period, the thread asleep between;
  reported, not judged (D-44).
- **Smoke run**: a few samples on a busy machine, to see that a block works.
  Its figures are not committed and **judge nothing** here.

## The game-shaped frame

Data: `data/app-game` (2026-12-23, 13:05 to 13:46, build `378bfc0`, the binary
against itself, 8 runs a side, mains power, no drift). By D-136 this scene is
now timed only by hand; regular runs use the drawn side scroller. Figures are medians over
the 16 runs of a run's median [quartiles], ms. They were taken from the local
samples by the rule of `app-counts ratios`; side A's and side B's medians are in
the committed `summary.tsv`. `ratios.tsv`, which the design wants beside them,
has not been made (see "Runs still needed").

The scene: sky, five layers of Tigers, 500 small shared shapes, and 8 characters
of 91 fills that turn, so 728 rasters are made in every frame. Policies for the
layers: `whole` (the camera moves by whole pixels), `snap` (rounded to whole
pixels), `phase` (a raster set for each quarter pixel), `remade` (rasterized
again each frame). "Hills" has five opaque polygons in place of the Tigers.

| Whole frame | `whole` | `snap` | `phase` | `remade` |
|---|---|---|---|---|
| 1920 × 1080, back to back | 2.76 [2.73, 2.77] | 2.75 | 2.75 | 3.82 [3.81, 3.84] |
| at 16.7 ms | 6.77 [6.63, 7.00] | | 6.73 | 9.50 [9.06, 9.63] |
| at 8.33 ms | 6.60 [6.52, 6.74] | | 6.61 | 9.05 [8.96, 9.30] |
| 3840 × 2160, back to back | 6.51 [6.47, 6.62] | 6.55 | 6.56 | 8.63 [8.58, 8.69] |
| at 16.7 ms | 11.6 [11.2, 12.2] | | 12.0 | 13.9 [13.1, 14.3] |
| at 8.33 ms | 11.2 [10.4, 12.1] | | 12.6 | 14.5 [13.4, 14.7] |
| Hills, 1920 × 1080, back to back | 2.26 [2.23, 2.29] | 2.26 | 2.25 | 2.34 [2.31, 2.35] |
| at 16.7 ms | 5.42 [5.35, 5.70] | | 5.44 | 5.70 [5.55, 5.90] |
| at 8.33 ms | 6.49 [6.43, 6.56] | | 6.46 | 6.65 [6.51, 6.75] |

- **The GPU is most of a frame**: 2.33 of 2.76 ms, and 6.06 of 6.51. The CPU
  takes 0.21 to 0.58 ms back to back and 5.7 to 6.8 times that when paced.
- **Paced medians are high because of sleeping, not because of the scene.** The
  thread wakes on a slow core and the GPU's clock falls
  (`research/spinext-paced-frames.md`). On the drawn side scroller at 1920 ×
  1080 a thread that stays awake brings 6.8 ms back to 3.1 at 120 Hz.
- **A frame shorter than its period still misses slots**, since it starts late.
  At 8.33 ms and 1920 × 1080 `whole` ended after its slot in 65 of 241 frames
  (median run; 49 to 84) and `remade` in 202 (150 to 233). At 3840 × 2160 all 241
  did, in every policy's median run: **the "8.33 ms" rows there are not 120 Hz rows.**
- At 16.7 ms and 3840 × 2160, 3% of `whole`'s frames and 9% of `remade`'s were
  themselves longer than 16.7 ms.

### The rest of what the blocks count

| | 1920 × 1080 | 3840 × 2160 | Hills |
|---|---|---|---|
| candidates | 224,741 | 805,650 | 47,345 |
| keys skipped under opaque shapes | 74,370 | 242,148 | 19,296 |
| rasters held, `phase` against the others | 3,317 / 931 | 3,317 / 931 | 59 / 26 |
| their bytes, MB | 23.4 / 6.5 | 48.3 / 13.4 | 2.1 / 0.6 |
| pixels in which `snap` differs from `remade` | 198,013 (9.5%) | 437,676 (5.3%) | 66,099 (3.2%) |

- **The `snap` figure is one step's.** Two frames are compared and the first has
  whole offsets, so it differs nowhere. How the difference varies along the
  camera's way is not known, nor how visible it is (OQ-47).
- **`phase` against `snap` compares two things at once**: how the layers are
  held, and how often the raster pool is compacted (moved together to close its
  holes): 2 or 3 of 31 frames for `phase`, 7 or 8 for `snap`. It hardly matters
  here: mean GPU time a frame, compactions included, is 2.34 against 2.33 ms at
  1920 × 1080 and 6.11 against 6.09 at 3840 × 2160.
- The item `pieces_bound` (edge pieces of the rasters a frame makes) is an upper
  bound, about twice the true count by the module's own note.

### The cost model behind the predictions is false

The design took its game figures from a model in `research/app-side-scroller.md`
section 2 and asked for it to be run again on the block's own counts. It is
false outside 0.75 to 1.33 times its range. Below, pieces are taken as half of
`pieces_bound`; with the bound itself the model lies further off still.

| Frame, back to back | Model, ms | Measured | Measured over the model's low end |
|---|---|---|---|
| 1920 × 1080 `whole` / `remade` | 4.1 to 5.5 / 6.2 to 8.1 | 2.76 / 3.82 | **0.67 / 0.62** |
| 3840 × 2160 `whole` / `remade` | 10.3 to 14.0 / 13.8 to 18.3 | 6.51 / 8.63 | **0.63 / 0.63** |
| Hills `whole` / `remade` | 2.3 to 3.0 / 2.4 to 3.1 | 2.26 / 2.34 | 0.97 / 0.96 |

The hills agree by accident: the model puts their passes too low (0.72 to 0.91
ms; 1.16 measured) and their raster work too high (1.07 to 1.31; 0.67).

**Inferred, a better shape for the passes** (GPU time less the raster flush):
about 0.4 ms, plus 0.076 µs a tile of the surface, plus 2.8 ns a candidate. The
old model had 10 to 14 ns a candidate and nothing for tiles. Three constants
fitted to three frames leave nothing over to test the fit; that 2.8 ns also came
out of the Tiger and Paris (`research/spinext-app-frames-findings.md` section 1)
speaks for it. Raster work costs about 1.3 ns a true piece here, against 2.5 to 3.0
assumed; the kernels have been made faster since the model was fitted.

## Every prediction

"Refuted if" is the design's own figure. **Off** means that the predicted figure
was missed and the refuting one not met.

| # | Prediction (refuted if) | Figure that judges it | Verdict |
|---|---|---|---|
| 1 | Median leftover, two images: 0 on idle, the three scrolls, fade and drag; at most 7 on typing and mixed; 110 to 150 on highlight; drag about 37 tiles in 30% of steps; three images about twice (a median over 7 where 0 or 7 is given; highlight outside 80 to 190) | 0 on all eight, 148 on highlight, at all three text groupings; drag 37 in 30% of steps; three images: highlight 259, drag 37 (`data/app-counts/damage-summary.tsv`) | **Held** |
| 2 | Heal less copy 30 to 40 µs on highlight, twice that at three images, under 10 elsewhere (another recording over 45) | At the design's 0.26 to 0.28 µs a tile a heal alone is 38 to 41 and 67 to 73 µs; elsewhere at most 10.4. No other recording can pass 45 whatever a copy costs; the copy is not measured | **Off** (half judged) |
| 3 | Mean depth at most 4.2 on the surface and 5 on each window (a window over 10) | Surface 3.0 at most; windows 1.6 to 5.15, the 5.15 on one window of the fade recording (`depth.tsv`) | **Off**, by 0.15 |
| 4 | A CPU copy 17 to 28 ns a tile at 4,000 tiles (over 60) | Smoke run only: about 34 | Not measured |
| 5 | `rel` as good as today's 4 phases at 14 px (0.0741) with 2 phases from 28 px and 1 from 56 (still worse at 32 and 64) | 2 phases: 0.0763 at 28, 0.0668 at 32. 1 phase: 0.0774 at 56, 0.0665 at 64 (`quality.tsv`) | **Off**: 32 and 64 px |
| 6 | By the absolute measure 2 and 1 phases fail at every size; largest difference near 64 and 128 levels (2 phases pass at 28 px or more) | Both fail at all 16 sizes; 66 to 80 and 129 to 156 levels | **Held** |
| 7 | Rasters and bytes fall to a half and a quarter; a glyph's raster gets smaller than its bitmap cell at about 80 px (crossing outside 48 to 128 px) | They fall so up to about 64 px. **Crossing between 128 px (raster 1.41 times the cell) and 192 (0.98)** | **Failed** |
| 8 | Glyph rasters summed equal the line's, every line (any unequal line) | All 797 lines at 16 sizes, no entry differs (`concat.tsv`) | **Held** |
| 9 | Glyph, rasters kept: CPU rises 20 to 35 ns a glyph (over 60) | none | Not measured |
| 10 | Glyph less Line 50 to 100 ns a glyph, over 5% from 8,000 glyphs (within 5% at 32,000) | none | Not measured |
| 11 | Typing: Line rises only with the line's width, Glyph with the glyphs on the page (Line over 1.25 or 2 times; Glyph under half its slope) | none | Not measured |
| 12 | Everything made anew: Line at least 3 times Glyph at 32,000 (under 1.5) | none | Not measured |
| 13 | Moving kept pixels costs at least 0.5 of drawing a scrolled page on the CPU renderer (under 0.5) | none | Not measured |
| 14 | Glyph scrolled under a third of Vello's frames that keep nothing, 8,000 glyphs (over a half) | none | Not measured |
| 15 | At 14 px a glyph's raster is 0.6 to 0.75 KB, its cell 0.15 KB (cell over 0.3) | 762 and 74 bytes: the raster at the top of its range, the cell half the figure | **Off** |
| 16 | A heavy frame after 30 light ones 2 to 3.5 times the same back to back; Paris's misses 8.33 ms (under 1.5, 1.3 and 1.3; Paris inside the period) | none | Not measured |
| 17 | After 10 ms of GPU load under 0.6 of that, after 10 ms of spinning at least 0.9, after 1 light frame within 1.3 times (over 0.8; under 0.8) | none | Not measured |
| 18 | 1920 × 1080 `whole` 3.4 to 4.5 ms, paced 7 to 12 (over 6; over 14) | 2.76; 6.77 | **Off**: faster |
| 19 | `remade` 5.7 to 7.8 ms; `phase` within 5% of `snap` (`remade` paced over 16.7; `phase` over 1.1) | 3.82, paced 9.50; `phase` over `snap` 1.001 [0.997, 1.005], the other sizes alike | **Off**: faster; the second half held |
| 20 | 3840 × 2160 `whole` 8.7 to 10.5 ms, `remade` 13.4 to 16.2 (`whole` under 8.3, "4K at 120 Hz then fits", or over 16.7) | 6.51, all quartiles under 8.3; 8.63 | **Failed**: faster |
| 21 | Hills: at least 15,000 keys skipped; `whole` at most the Tigers' (under 13,000; over 1.25) | 19,296 and 19,435; 0.819 [0.816, 0.834] | **Held** |
| 22 | The cost model within 0.75 to 1.33 times its range on the block's counts | 0.62 to 0.67 of its low end on the four Tiger frames | **Failed** |

- **Number 20 failed as written, and its remark is wrong too.** Back to back
  `whole` is under 8.3 ms, yet 4K at 120 Hz does not fit: paced, the frame takes
  11.2 ms. The remark holds only of a thread and a GPU that do not idle.
- **Number 7** is read on glyph rasters, as the study it cites does. Line rasters
  do cross near 80 px (1.24 times the cell at 64, 0.84 at 96), but no cache holds
  a line as one cell.
- **Number 6's gloss is loose.** The design says 4 phases pass at every size. By
  its own formula (pixels over 32 levels a glyph) they pass only up to 16 px, for
  a large glyph has more edge pixels. No pixel is ever more than 41 levels off,
  which is what was meant.

## What the results decide

The rules are the design's; the choices are the owner's.

| Question | What the figures say |
|---|---|
| Heal or copy leftover tiles (copy only where a heal costs 45 µs more) | **Recommend: always heal.** With two images no recording reaches 45. With three, highlight does at the design's rate (67 to 73 µs less 9 for a copy at the smoke rate). That rate is an older build's: today a whole surface of 4,000 tiles takes 0.62 ms of GPU (`data/i5-plain`), at most 0.16 µs a tile, so 259 tiles are at most about 40 µs [inferred, for tiles of average depth]. macOS gains nothing either way (`research/app-damage-swapchain.md`) |
| A cache of a window's pixels (only if a window's depth passes 10) | **Not worth a design for this desktop**: 5.15 at most. Real sessions and nested views are not recorded |
| Phases a glyph pool keeps (relative to size, as the owner chose) | **4 below 32 px, 2 from 32, 1 from 64.** On the counted page this saves 80 of 162 rasters and 139 of 281 KB at 32 px, 94 of 134 and 310 of 446 KB at 64. At 28 px, 2 phases miss by 3% |
| Joining a line's glyph rasters into one | Exactness, the half that could have ruled it out, **holds**. Whether Line is over 5% faster is not measured. Line's rasters are large: 30.7 MB against 0.13 for the 14 px page |
| A bitmap glyph cache | Not measured. In bytes a cell wins up to 128 px, by 10 times at 14 px |
| Snapped or fractional scrolling of text; a kept image of the page | Not measured |
| Keeping the GPU busy so that it stays fast (OQ-45) | Not measured |
| Layers moved as images instead of drawn | **Not needed for speed at 1920 × 1080, nor at 3840 × 2160 and 60 Hz** by the median; needed by the rule at 3840 × 2160 and 120 Hz. But that miss is made by idling: back to back the frame takes 6.5 ms. Settle the pacing first |
| A kept raster set for every phase | By the rule needed only at 1920 × 1080 and 120 Hz, where `remade` misses (9.05 ms) and `whole` does not, and only if snapped layers are not accepted by eye. It costs no time and 3.6 times the bytes |

## Reading the missing groups when they come

- **The rule for a bitmap glyph cache has two readings, and an answer only where
  both agree.** D-108 takes page-building off both sides. Vello's page-building
  row holds less than ours, because its glyph lookups fall in its next row; so
  the rule is read less the first row and less both, and `ratios.tsv` has both.
- **Vello's atlas draws text a little off**: `rel` about 0.12 on two pages (a
  smoke run; the bound is 0.147), against 0.074 for our 4 phases. Under a
  fractional scroll it drops the fraction, so that pair shows unlike pictures
  and no rule reads it.
- **`scroll-kept` reports `rasters_made` while its phases still fill** (its
  third and fourth frame): the item says nothing about a steady scroll.
- **The kept image of the page moves 21 MB a frame at 3840 × 2160, not the 33
  the design gives**: only the drawn lines' rows move (69 rows of 20 px).
- **The comparison with Vello's frames that keep nothing (number 14) has no row
  in `ratios.tsv`**; it is read from `summary.tsv`. So are the slopes a glyph.
- **The keep-alive rule cannot be decided by the text frame**: it asks for a
  frame that meets 8.33 ms back to back and misses it paced, and that frame took
  about 3 ms paced in a smoke run. Paris's move is the frame that can. In four
  smoke runs of the text frame the ratio after a GPU load spread from 0.60 to
  0.95, so eight runs a side may not settle it.
- The `game` and `text` blocks hand no GPU stage times to the tracer; a trace of
  them shows no GPU tracks.

## Runs still needed

All on the build of the game's table, whose binary exists, as the design wants
one build; it lacks the renderer changes merged since. From the worktree's root:

```
B=target/timing-bin/378bfc0-c1+baselines+app-blocks
export SPINEXT_REQUIRE_METAL=1 SPINEXT_CORPUS=$PWD/spinext/corpus \
  SPINEXT_BENCH_SCENES=$PWD/target/bench-scenes
$B compare $B $B --name app-tile-copy   --runs 8 --timeout-s 900 --blocks tile-copy
$B compare $B $B --name app-text        --runs 8 --timeout-s 900 --blocks text,text-baselines
$B compare $B $B --name app-first-heavy --runs 8 --timeout-s 900 --blocks first-heavy
for g in app-game app-text app-first-heavy; do
  $B app-counts ratios --data target/timing-data/$g --out spinext/reports/data/$g; done
```

| Run | Judges | Rough time |
|---|---|---|
| `tile-copy` | 4; the rest of 2 | a few minutes |
| `text,text-baselines` (one comparison, so that pairs share a run) | 9 to 14 | 1 to 1.6 hours, at 4 to 6 minutes a run |
| `first-heavy` | 16, 17 | about 55 minutes: 60 to 67 s a unit, 3 units, 16 runs |
| the three `ratios` | the design's table of pairs | seconds, CPU only; `app-game`'s needs no new run |

The first three want the machine alone: about 2 to 2.7 hours. Commit `runs.tsv`,
`summary.tsv`, `compare.tsv` and `ratios.tsv`, never samples.

Memory, from smoke runs: the game units peaked at 724 MB, 1,292 MB and 317 MB
(hills), the largest text page at 1.5 GB, the Tiger's heavy frame at 1.4 GB.

## Not known

- Every time of text and of a heavy frame after light ones.
- A heal's µs a tile on today's build. No block found times it alone; the figure
  above is a bound taken from a whole frame.
- What a GPU copy of a tile costs: no such code exists.
- Whether snapped layers, or a 64 px glyph half a pixel off, are accepted by eye.
- A real game's counts, and leftover and depth on real sessions.
- Whether any paced figure holds on a display (OQ-35).
- How today's build stands: the counts are of 2026-12-21, the game's times of
  2026-12-23.
