# Drawing a blur's input small: charter

Status: run 2026-12-23; findings below the charter.

**Why:** a blur's input is drawn at full size and then halved. That drawing
is over 90% of the GPU time of a remake (rough figures of step e7: 0.55 to
1.07 of 0.58 to 1.15 ms), and the full-size image is most of the memory.
OQ-59 pins the saving, to be looked at once blur works in the demo. It does.

**Questions**

1. Why did step e1 find it too inaccurate, exactly: where strokes cross and
   where shapes meet edge to edge? How large is the error after the blur, by
   sigma and scale, against what an eye can see?
2. What are the ways, and what does each save and break: drawing somewhat
   small and halving the rest; drawing small only where nothing crosses or
   touches; summing coverage in linear form before the fill rule; more
   samples per small pixel; a different rule for judging blurred content?
3. What do Skia, Impeller and others do with a blurred layer's input?
4. What does it ask of retained rasters: a level per scale, a second set of
   rasters, and what that costs beside the time saved when only the strength
   or the place of a blur changes?
5. Which small experiment, with what limit fixed beforehand, would decide?

**Method:** reading, arithmetic, small CPU sums. No build of the workspace,
no GPU, no browser.

---

# Findings (2026-12-23)

Marks: **[M]** measured, with its source; **[S]** summed by me (small
Python sums, alpha channel only, or arithmetic on measured figures);
**[G]** a guess; **[R]** read in a source. No GPU was used and nothing was
built. Errors are in 255ths of a channel; the design's bound is 4.

## Short answer

**Do not draw the input small. Draw it at full size and add it up while
it is written: the renderer's last stage writes one texel for each 2 × 2
or 4 × 4 block of pixels it has composited, so the full-size image is
never stored.** The picture is the one the approved way gives, to
rounding. It saves most of the memory and almost none of the time, and
no way that keeps the picture saves much time.

For a reader who does not know the code. Spinext gives each shape an
exact area coverage in every pixel (a signed-area accumulator, then the
fill rule, as in Spinel or Pathfinder), and joins shapes by source-over,
one shape after the other. A blur of sigma s is computed at 1/2^m size,
with 2.5 to 5 texels a sigma. Today the content is drawn at full size,
halved m times with a box, blurred across and down, and drawn enlarged.
"Drawing small" means rasterizing the same shapes straight into texels of
2^m pixels.

Three things carry the answer:

1. **The error of drawing small is not a filter error. It is the
   coverage-times-alpha rule applied in a large texel**, and it has one
   sign. Two shapes that share a texel without overlapping, with
   coverages a and b, give 1 − (1−a)(1−b): too little by a·b, so whatever
   is behind leaks through. At full size this happens in at most one
   pixel row along a shared edge; at 1/8 size the row is 8 pixels wide. A
   blur does not average a one-signed error away, it spreads it. Dense
   seams become a level shift that grows with sigma.
2. **The time is not in the pixels.** Drawn at 1/16 of the pixels, the
   input's render still costs about 0.74 of full size [S from M]. So the
   most any way of drawing small can save is about a quarter of a remake
   on text, and the measured saving of the plain way is 13% to 27% at
   sigma 10, negative for a partial redraw and at sigma 80.
3. **Nobody else does it.** Skia, Impeller, Vello's sparse renderers,
   the Fuchsia Effects API and Android's compositor all draw or receive
   the input at full size (the Effects API at half, by sampling finished
   pixels) and shrink it by filtering [R].

## 1. Why drawing small failed, exactly

Step e2's way (B) rendered each item with exact coverage at 2^-m, over
transparent, each item its own instance [R: the probe's scene code].
Its two failures are one mechanism, shapes side by side in one texel:

- **Tiles that abut** (37 × 29 px, on whole pixels, one opaque colour).
  37 and 29 are not multiples of 2^m, so most texels at m ≥ 3 hold parts
  of two or four tiles. Four quarters give 1 − 0.75⁴ = 0.68 where the
  truth is 1. Full size is exact here, since the tiles meet on pixel
  edges.
- **Strokes that cross** (24 strokes 0.5 to 1.5 px wide through one
  point). The error is not at the crossing, where source-over is about
  right; it is beside it, where several strokes run through one texel
  without touching: n strokes of coverage a give 1 − (1−a)ⁿ, not n·a.
  Lines that cross at right angles are exact: their overlap in a texel
  is a·b.

My sums reproduce both. Largest error after the blur against way (A)'s
picture, which is the box average of the full-size render, and the mean
error before the blur in brackets [S]:

| Sigma, px (m) | Tiles | Strokes | Text stand-in |
|---|---|---|---|
| 5 (1) | 19.2 (−4.0) | 13.4 | 0.0 |
| 10 (2) | 19.4 (−9.3) | 18.8 | 1.2 (−0.7) |
| 20 (3) | 22.7 (−19.3) | 10.7 | 2.7 (−1.6) |
| 40 (4) | 40.8 (−36.8) | 4.3 | 2.8 (−2.2) |
| 80 (5) | 65.8 (−61.0) | 1.2 | 2.9 (−2.8) |

- e2 measured up to 71 on tiles and 21 on strokes [M, D-114]; my 65.8
  and 18.8 are alpha only and leave out (A)'s own error of up to 2.94.
- **Tiles get worse with sigma, strokes better.** Seams every 37 px are
  a mean loss that the blur keeps: 1.6% of alpha at a 2 px texel, 24% at
  32 px. The fan's error is in one place and is spread thin.
- One seam alone, half and half, at the sigma where a level starts:
  255 · (texel/4) / (sigma·√(2π)) = 10.2, at every m [S]. Two that cross
  give the 19 of the first rows.
- The text stand-in (glyphs of two stems and a bar, 2 px apart, each one
  path) stays under 3: glyphs seldom share much of a texel. It is a
  model, not a font [G]; kerned or touching glyphs would be worse.
- Not counted: a single path that overlaps itself. Within one path the
  winding is already summed before the fill rule (SPEC R31, R32), exact
  while a texel sees two neighbouring winding numbers (R36); with three,
  the overlap is counted twice.

**Against the eye [G].** Smooth filter error of 4 is not seen. This
error is structured and is seen sooner: (a) an opaque wall of tiles lets
the backdrop through, by 2% to 24%, as a tint; (b) the level shift jumps
when m steps while sigma is animated (tiles: 4 to 9 to 19, at sigma 10
and 20), over the whole blurred area in one frame, where a step of 2 or
3 levels is seen; (c) lines 5 to 10 levels deep appear over seams that
lie on odd pixels and move as content scrolls under the blur. So a rule
"judged by eye" would not be much looser than 4 for this kind of error,
and (B) fails it on abutting content at every sigma.

## 2. The ways

Memory is for a full-screen blur at 1080 × 2400, m = 2 (sigma 10 to 20
px): way (A) is charged 10.4 MB of input [M, design/022], 6.5 MB of
halvings in 16-bit floats, 0.65 MB of output and 1.3 MB of scratch:
18.8 MB [S].

| Way | Saves | Breaks or asks |
|---|---|---|
| (B), small outright | 16.2 of 18.8 MB; m passes; 13% to 27% of a remake's time at sigma 10, none or worse elsewhere [M, effects probe] | up to 71 [M]; a set of rasters a scale |
| Somewhat small: drawn k levels finer, the rest halved | at k = 1, m = 2: about 13 MB; time less than (B)'s | error about halves a level (table below): tiles pass at no scale but full size; rasters a scale |
| Small only where nothing shares a texel | as (B), for that content | the test is per texel and costs about a render; by bounding boxes, text fails it from m = 2 up (glyphs are closer than a texel) though its error is small |
| Coverage summed across items before the clamp | as (B) | exact for tiles and text [S], but **wrong wherever one thing lies over another**: a card's edge over an opaque panel counts both, error a·(colour beneath), twice a seam's. Strokes: 15.7 at their crossing [S]. A new blend rule in SPEC |
| **More samples a small texel: full-size coverage, added up at the write** | 16.2 of 18.8 MB at 8 bits, 15.5 with exact 16-bit sums; up to 2 passes; about 3% of time [S] | nothing in the picture; a new option of the render call and a new image format |
| A looser rule | lets (B) through on some content | see "Against the eye" |

Drawing k levels finer than the working scale and halving k times, tiles
and strokes, largest error after the blur [S]:

| Sigma (m) | k = 0 | k = 1 | k = 2 | k = 3 |
|---|---|---|---|---|
| 10 (2) | 19.4, 18.8 | 9.9, 9.6 | full size | |
| 20 (3) | 22.7, 10.7 | 14.2, 8.4 | 5.1, 3.6 | full size |
| 40 (4) | 40.8, 4.3 | 21.0, 3.8 | 10.9, 2.6 | 4.2, 1.0 |
| 80 (5) | 65.8, 1.2 | 36.4, 1.4 | 18.7, 1.1 | 9.2, 0.7 |

Even a 2 px texel fails on tiles (5.1 at sigma 20, 19.2 at sigma 5). The
"more samples" way is this table's limit: 4 or 16 samples a texel, each a
full-size pixel with its own exact coverage, so no sample holds two
shapes that full size would not also hold.

**Why the time does not fall [S, I].** Effects probe, 512 × 384 of text,
sigma 10, GPU µs [M]: whole redraw (A) 346, (B) 252; passes alone 29.6
and 17.2. So the render is about 316 at full size and 235 at 1/16 of the
pixels: 0.74. Spinext's composite works a 16 × 16 tile at a time and
every item costs at least one tile; small items do not get cheaper when
drawn smaller, and at 1/32 a tile holds hundreds of them, which is my
reading of (B)'s 2,030 against 347 at sigma 80 (inferred, not profiled).
The halvings are about 12 µs of (A)'s 346 [S]. The charter's 0.55 to
1.07 ms of step e7 is the same render on a larger panel; its split by
stage is not measured.

## 3. What others do with a blurred layer's input

| Who | Input | Shrunk by | Source |
|---|---|---|---|
| Skia (Ganesh, Graphite) | the layer at device scale; the layer's matrix is scaled down only past a size cap, never for a blur | repeated halving until sigma ≤ 4, then 1 or 2 kernel passes; the enlargement is left to the draw | [R] SKIA `SkImageFilterTypes.cpp`, and the taxonomy notes on layers |
| Impeller | a snapshot of the input at full size (an existing mip chain is used if there is one) | one downsample pass by 1 to 1/16, then Y, then X | [R] FLUTTER `gaussian_blur_filter_contents.cc` |
| Vello, sparse renderers | the layer's pixels | decimation until sigma ≤ 2, then a separable kernel | [R] taxonomy notes on VELLO |
| Fuchsia Effects API (in review) | flattened at full or at half size by sampling finished pixels; even alignment needed | box halvings, kept | [R] taxonomy notes, follow-up 7 |
| Android's compositor | the finished frame | to a quarter, then a dual filter | [R] taxonomy notes |

None rasterizes vector content at the blur's scale. All join shapes by
coverage and source-over, so all would meet the same error; the notes'
remark that vector content "can be rasterized directly at the blur's
level" was untested and is what e2 refuted. Core Animation lets an app
choose a lower rasterization scale for a layer: from memory, not read
[G].

## 4. What each way asks of retained rasters

- **(B) and "somewhat small": a second set of rasters for every scale in
  use.** A raster is placed at whole texels only (SPEC R11, R12), so an
  item at a whole pixel has one of 2^m phases an axis at 2^-m: sharing
  between repeated glyphs is mostly lost by m = 3. Rasterizing the
  probe's text costs about 0.34 ms at either scale (first frame less
  redraw: 682 − 346 and 596 − 252) [S from M]. Under (A) these are the
  frame's own rasters and are made once.
- **When only the strength changes:** inside one m, 29.6 µs under (A),
  17.2 under (B) [M]. Across an m (sigma passing 5, 10, 20, 40, 80 px),
  (A) still costs about 30 µs, since the full-size input serves every m;
  (B) rasterizes and renders everything again, about 0.6 ms [M: its
  first frame], five times in a fade-in to sigma 80. This alone outweighs
  what (B) saves on a remake.
- **When only the place changes:** a whole-pixel move redraws what comes
  into view under every way. Under (B) the grid is 2^m px, so a move by
  whole pixels that is not whole texels is a remake, or needs the
  rasters' phases again.
- **"More samples" asks nothing of rasters:** the frame's own, whole
  pixel offsets and clip rectangles as they are. It keys the input by
  its reduction j. With j = min(m, 2) the input is redrawn when sigma
  passes 5 and 10 px (about 0.32 ms each, no rasterizing) and never
  above; the levels from 2 up are halved as now.

## Recommendation

**One way: the render call gains a reduction j ∈ {0, 1, 2}; the
composite writes, for each 2^j × 2^j block of a 16 × 16 tile, the exact
sum of its pixels' channels in 16 bits a channel.** Level two is kept at
2^-j with j = min(m, 2); the m − j remaining halvings are as now.

- A tile stays whole (8 × 8 or 4 × 4 texels), so damage, tiles and
  section 5's rule are unchanged, and a sum of 16 bytes (at most 4,080)
  is exact: more exact than today's halvings in 16-bit floats, and the
  same on every renderer.
- j stops at 2: that already removes 15/16 of the input's bytes, and at
  j = 5 a texel would span four tiles.
- It is not blur logic in the renderer: "write this render reduced by
  2^j" is generic, as a scale is. Forma lacks it and keeps (A). It needs
  a design: an amendment to design/024's render call and to SPEC for
  the format, and to design/022's P4 and P1.
- **Saving expected:** kept and scratch bytes of a full-screen blur at m
  ≥ 2 from 18.8 to about 3.3 MB [S]; at m = 1 from about 23.4 to 13.0
  [S]; up to 2 passes fewer on a miss; GPU time of a remake 0% to 4%
  less [S, G]. The 90% of a remake that is the input's render stays.
- **Main risk:** the composite kernel gets slower for every render, or
  only the reduced one, because a thread now sums a block; and the
  redraw at sigma 5 and 10 shows as a hitch in a sigma animation that
  (A) does not have.

**The time is a separate problem.** It is the cost of a fragment render
of many small items, and is the same cost the frame itself pays. It
belongs with the work on place and sort, not with blur.

## The deciding experiment

A probe on a branch that is never merged: the reduced write in the
Metal composite and in the CPU reference, used for level two of e2's
four scenes and of e7's panel, at sigma 5, 10, 20, 80.

Limits, fixed now. The way is taken to a design only if all hold:

1. Level one differs from (A)'s by at most 1 anywhere, and the ramp
   has no step more than 1 level above the reference's.
2. A remake's GPU time is not established slower than (A)'s on any row,
   and no render with j = 0 is established slower than before, by the
   judged comparison (D-66).
3. Bytes kept and scratch at sigma 10 are at most 0.25 of (A)'s.
4. The redraw when sigma passes 10 costs at most 1.25 of a plain
   redraw of the input.

The same run reports, without a limit, the composite's share of the
input's render on e7's panel: the ceiling of any small drawing.

If 2 fails: (A) stays as built and OQ-59 closes on time and memory both,
until memory is shown to bind.

## What would change my mind

- **The composite is over 60% of the input's render on real panels.**
  Then pixels are the cost after all and a true small draw is worth its
  price: merge same-colour neighbours into one fill (exact by R36) and
  draw small only what passes a per-tile test.
- **Memory never binds:** no demo scene nears the 6 display areas. Then
  nothing here is worth a SPEC change, and (A) stays.
- **Josh, looking at pictures, accepts the leak** on the content that
  products blur (text and icons over one panel pass in my model). Then
  (B) for content marked so, with its second set of rasters, saves the
  same memory and up to 27% of a full redraw.
- **OQ-67 picks a dual filter** in place of the Gaussian: its first step
  down is a 2 × 2 sum too and can be the same write.
- **Real text is worse than my stand-in** by a factor of 2: it would
  take away the one content class where (B) was close.

## Not done

No run on a GPU; no font (the text is a stand-in); colour channels and
the enlargement left out of the sums (alpha only, at the working scale);
a path that overlaps itself not counted; other tile sizes than 16 not
considered; Core Animation, Chrome and WebRender not read. The sums'
script is not kept in the tree.
