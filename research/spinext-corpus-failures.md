# Spinext corpus check: the 45 failing entries

Status: the evidence for the 39 approved exceptions in
`spinext/crates/spinext-testkit/corpus-exceptions.txt` (groups S, H, K, C
and L; commit 67be85a) and for the two converter fixes (groups D and B;
commit 4e23d1d). The investigation itself changed nothing tracked. Date:
2026-12-12. Subject: conformance check 12 against `spinext-cpu` on branch
`spinext`, commit e4682f1. resvg/usvg 0.51.0, tiny-skia 0.12.0,
tiny-skia-path 0.12.0, kurbo 0.13.1.

## Summary

The check runs 517 manifest entries; 45 fail. I reproduced the count with
the conformance test and with a scratch harness that repeats
`check_entry` (prepare, rasterize, render at T8, `compare_tolerant`).

**No renderer fault was found.** For every fill of every one of the 45
entries, the renderer's coverage is within the R36 bound of the exact
area of its prepared polygon at every pixel where R36 applies, and at the
remaining pixels (where the winding number takes non-consecutive values)
it equals R32's f(∫w) within the same bound. An independent exact-area
rendering of the same converted scenes (exact areas of the outlines
flattened at 0.002 px, composited in f64) fails against resvg in 44 of
the 45 entries, with bad-pixel counts close to the renderer's. The
remaining entry (`shapes/path/M-A-s.svg`) passes as an exact-area
rendering (36 bad pixels of the 80 allowed) and fails with the renderer
(82) because of error that SPEC.md permits (section "M-A-s" below).

One property of the SPEC, not a fault, is visible throughout: coverage is
f(∫w), so where a stroke outline overlaps itself inside a pixel the
renderer gives more coverage than the exact area. kurbo's stroke outlines
overlap at every inner join. In the corpus this costs 4 pixels per test
on the image frame (255 against an exact 191) and up to 82 levels on the
star of `painting/context/in-use.svg`.

Verdicts by group (counts sum to 45):

| Group | Entries | Cause | Truer rendering of the SVG |
|---|---|---|---|
| D: missing dots | 5 | conversion: kurbo's stroker drops zero-length subpaths | resvg |
| B: background | 1 | conversion: the loader trusts `Path::abs_transform`, which usvg leaves at identity for its background path | resvg |
| S: dashes on curves | 14 | resvg: tiny-skia's dasher measures curves with chords, so dashes drift by up to 0.64 px | exact (kurbo's dashes) |
| H: hairlines | 14 | resvg: tiny-skia draws strokes at most 1 px wide as hairlines | exact |
| K: 45° edges | 5 | resvg: tiny-skia's 4×4 supersampling gives a 45° edge through pixel corners 0.375, not 0.5 | exact |
| C: curve stroke outlines | 4 | resvg: tiny-skia's stroker approximates offsets to about 0.25 px | exact |
| L: line as curve | 2 | real stroker difference: tiny-skia turns a nearly straight cubic into a line; kurbo keeps its horizontal end tangents | exact geometry is kurbo's; the test's intent is resvg's |

The builder's diagnosis was partly right. (a) Missing dots explain 5
entries, not about 17; the other 14 dash entries are dash drift in
tiny-skia. (b) Hairlines explain 14, not about 20; 4 are 5 px curve
strokes and 2 are the line-as-curve tests. (c) The skew mechanism is
confirmed exactly (5 entries, not 8), with one addition: the 80 diagonal
pixels alone would sit exactly at the 80-pixel limit, and the image
frame's 8 pixels push each entry over.

Recommendation, each detailed under "Options":

- D and B: fix the converter (about 35 and 8 lines in
  `spinext-testkit/src/corpus.rs`). Prototyped in scratch: all 6 entries
  pass, no other entry's result changes (pass count 472 to 478).
- S, H, K, C, L (39 entries): list them in `corpus-exceptions.txt`, one
  reason per group, rather than a drop rule or a tolerance change.

## Method

The harness's sources are kept in `research/spinext-corpus-probe/`
(`src/`, `Cargo.toml`, `runone.sh`; its outputs were not kept). It is a
cargo project of its own, not a member of the repository's workspace,
and depends on the Spinext crates by path; build it with
`cargo build --release --manifest-path research/spinext-corpus-probe/Cargo.toml`
and run its binaries from that directory. It was run against commit
e4682f1; the crates have changed since, so a rerun may differ.

- `list`: renders every manifest entry and prints the failures (the
  table below).
- `oracle <entry>`: for each fill, renders its coverage alone (white,
  opacity 255) and compares it with `spinext_testkit::exact_area` on
  the prepared segments (each directed segment turned into a trapezoid
  reaching left past every vertex, so the winding numbers add to those of
  the prepared polygon). The bound per pixel is R36's with n_v = 0
  (prepared vertices are on the grid): 1/2 + 255·n_c·129/8192. Where the
  error exceeds it, ∫w over the pixel is computed from per-trapezoid
  exact areas and the coverage is compared with 255·f(∫w) under the same
  bound. It then computes the exact area of the converted kurbo outline
  flattened at 0.002 px, composites those coverages in f64 with the
  scene's colours, opacities and groups (the "ideal" image), and compares
  ideal with resvg and renderer with ideal using `compare_tolerant`.
- `truth`, `strokeerr`, `dashpos`: exact stroke coverage by 128×128
  point sampling against the distance to the original curve; deviation
  of tiny-skia's and kurbo's stroke outlines from distance w/2; dash
  boundary positions of both dashers as arc length along the path.
- `convert2` and `fixed`: a copy of the loader with candidate fixes,
  run over all 517 entries.
- `classify`: which entries each candidate drop rule would match.

## The 45 entries

Limit: 80 bad pixels for 200×200 (2 per mille), 40 for 200×100. "Ideal"
is the exact-area rendering of the converted scene against resvg.
"R vs ideal" counts pixels where the renderer and the ideal image differ
beyond the comparison's tolerances; they are the inner-join pixels
described in the summary, all within SPEC.

| Entry | Bad | Per mille | Max diff | Group | Ideal bad | R vs ideal |
|---|---|---|---|---|---|---|
| `painting/context/in-nested-use.svg` | 384 | 9.60 | 213 | H | 336 | 12 |
| `painting/context/in-use.svg` | 385 | 9.62 | 151 | H | 336 | 12 |
| `painting/stroke-dasharray/0-n-with-round-caps.svg` | 2728 | 68.20 | 255 | D | 2768 | 4 |
| `painting/stroke-dasharray/0-n-with-square-caps.svg` | 3208 | 80.20 | 255 | D | 3204 | 4 |
| `painting/stroke-dasharray/comma-ws-separator.svg` | 224 | 5.60 | 189 | S | 240 | 4 |
| `painting/stroke-dasharray/em-units.svg` | 222 | 5.55 | 178 | S | 270 | 4 |
| `painting/stroke-dasharray/even-count.svg` | 175 | 4.38 | 190 | S | 179 | 4 |
| `painting/stroke-dasharray/mm-units.svg` | 404 | 10.10 | 187 | S | 465 | 4 |
| `painting/stroke-dasharray/odd-count.svg` | 241 | 6.03 | 179 | S | 262 | 4 |
| `painting/stroke-dasharray/on-a-circle.svg` | 212 | 5.30 | 162 | S | 213 | 4 |
| `painting/stroke-dasharray/path-length-zero-with-leading-zero-dash.svg` | 340 | 8.50 | 255 | D | 336 | 4 |
| `painting/stroke-dasharray/percent-units.svg` | 102 | 2.55 | 174 | S | 112 | 4 |
| `painting/stroke-dasharray/ws-separator.svg` | 259 | 6.47 | 178 | S | 255 | 4 |
| `painting/stroke-dashoffset/default.svg` | 259 | 6.47 | 178 | S | 255 | 4 |
| `painting/stroke-dashoffset/em-units.svg` | 259 | 6.47 | 178 | S | 255 | 4 |
| `painting/stroke-dashoffset/mm-units.svg` | 273 | 6.83 | 179 | S | 276 | 4 |
| `painting/stroke-dashoffset/negative-value.svg` | 259 | 6.47 | 189 | S | 262 | 4 |
| `painting/stroke-dashoffset/percent-units.svg` | 263 | 6.58 | 189 | S | 257 | 4 |
| `painting/stroke-dashoffset/px-units.svg` | 259 | 6.47 | 189 | S | 262 | 4 |
| `painting/stroke-linecap/zero-length-path-with-round.svg` | 1336 | 33.40 | 255 | D | 1332 | 4 |
| `painting/stroke-linecap/zero-length-path-with-square.svg` | 1608 | 40.20 | 255 | D | 1604 | 4 |
| `painting/stroke/line-as-curve-1.svg` | 184 | 4.60 | 255 | L | 180 | 4 |
| `painting/stroke/line-as-curve-2.svg` | 197 | 4.92 | 255 | L | 194 | 4 |
| `shapes/line/no-x1-and-y1-coordinates.svg` | 305 | 7.62 | 226 | H | 282 | 3 |
| `shapes/line/no-x1-coordinate.svg` | 247 | 6.17 | 88 | H | 242 | 4 |
| `shapes/line/no-x2-and-y2-coordinates.svg` | 305 | 7.62 | 226 | H | 282 | 3 |
| `shapes/line/no-y1-coordinate.svg` | 245 | 6.12 | 85 | H | 241 | 4 |
| `shapes/line/simple-case.svg` | 290 | 7.25 | 106 | H | 286 | 4 |
| `shapes/path/M-A-s.svg` | 82 | 2.05 | 68 | C | 36 | 4 |
| `shapes/path/M-C-S.svg` | 149 | 3.73 | 76 | C | 177 | 4 |
| `shapes/path/M-C.svg` | 82 | 2.05 | 82 | C | 110 | 4 |
| `shapes/path/invalid-transform.svg` | 82 | 2.05 | 82 | C | 110 | 4 |
| `shapes/polygon/ignore-odd-points.svg` | 156 | 3.90 | 213 | H | 150 | 5 |
| `shapes/polygon/simple-case.svg` | 293 | 7.33 | 213 | H | 287 | 5 |
| `shapes/polygon/stop-processing-on-invalid-data.svg` | 156 | 3.90 | 213 | H | 150 | 5 |
| `shapes/polyline/ignore-odd-points.svg` | 292 | 7.30 | 213 | H | 286 | 5 |
| `shapes/polyline/simple-case.svg` | 292 | 7.30 | 213 | H | 286 | 5 |
| `shapes/polyline/stop-processing-on-invalid-data.svg` | 292 | 7.30 | 213 | H | 286 | 5 |
| `structure/svg/background-color-with-viewbox.svg` | 10797 | 269.93 | 128 | B | 10797 | 3 |
| `structure/svg/preserveAspectRatio=none.svg` | 492 | 24.60 | 63 | H | 496 | 0 |
| `structure/transform/direct-transform.svg` | 88 | 2.20 | 64 | K | 84 | 4 |
| `structure/transform/nested-transforms-1.svg` | 88 | 2.20 | 64 | K | 84 | 4 |
| `structure/transform/skewX.svg` | 88 | 2.20 | 64 | K | 84 | 4 |
| `structure/transform/skewY.svg` | 88 | 2.20 | 64 | K | 84 | 4 |
| `structure/transform/transform-list.svg` | 88 | 2.20 | 64 | K | 84 | 4 |

## Evidence

### The renderer against the oracle (all 45 entries)

Verified. `oracle` was run on every fill of all 45 entries (not only
representatives). Results:

- No pixel exceeds the R36 bound once the precondition is respected.
- Pixels where the error against exact area exceeds the bound all have
  a winding number taking non-consecutive values. Example: the image
  frame (`<rect x="1" y="1" width="198" height="198" stroke="black"/>`,
  in 44 of the 45 entries). kurbo's inner contour runs (1, 1.5) →
  (1, 1) → (1.5, 1), so the square [1, 1.5]² has winding 2. Pixel
  (1, 1) has exact area 0.75 (191.25) and ∫w = 1.0, and the renderer
  gives 255, which is f(∫w). The same holds at the other three inner
  corners and at the star joins of `in-use.svg` (for example pixel
  (99, 15): exact area 171.8, ∫w = 0.9947, renderer 255, error against
  f(∫w) 1.35 levels).
- The ideal image differs from the renderer only at those pixels (last
  column of the table) and, below the tolerance, by flattening and
  rounding.

### The image frame (cross-cutting)

Verified. Almost every corpus test draws a 1 px frame. resvg draws it as
a hairline (see H), which has no joins: the 4 outer corner pixels get 0
where the exact stroke gives 64. The 4 inner corner pixels get 255 from
the renderer (f(∫w), above) against 191 from resvg. So 8 of the 80
allowed bad pixels are spent in nearly every test before its content is
compared. This decides the K group and `M-A-s`.

### D: missing dots (5 entries)

Verified.

- usvg passes the geometry through: `zero-length-path-with-round.svg`
  arrives as `M100,70 L100,70`; `0-n-with-round-caps.svg` as the
  rectangle with dasharray `[0, 40]`; the `pathLength="0"` test as
  `M20,100 L180,100` with dasharray `[0, 161]`.
- kurbo's dasher emits the zero-length dashes: for the rectangle,
  `kurbo::dash` yields 12 dashes, each a `MoveTo` and a `LineTo` to the
  same point (8 exactly equal, 4 differing by one ulp, for example
  `LineTo((120.00000000000001, 40.0))`). It emits `subsegment(0.0..t1)`
  with t1 = 0 (kurbo 0.13.1 `src/stroke.rs` lines 846 to 851).
- kurbo's stroker drops them: `stroke_undashed` skips a `LineTo` whose
  end equals its start (`src/stroke.rs` line 320, `if p1 != p0`), and
  `finish` returns without emitting caps when nothing was emitted
  (line 403). The 4 one-ulp dashes survive, which is why our image shows
  4 of the 12 dots.
- So the fault is in kurbo's stroker, reached through the loader's use
  of it; not in usvg, not in kurbo's dasher.
- SVG 2 asks for a dot (round cap) or square (square cap) on a
  zero-length subpath or dash; resvg draws them. resvg is the truer
  rendering here.
- After the prototype fix the dot edges still differ by 33 to 45 levels
  in `0-n-with-round-caps.svg`. At pixel (77, 30) of the dot at
  (80, 40), r = 10: exact coverage 172.9 (point sampling), renderer 163
  (within the 1/16 px flattening of R19), resvg 127. resvg's round cap is
  the less accurate one there. I did not trace why in tiny-skia.

### B: background colour (1 entry)

Verified. usvg turns `style="background-color: ..."` into a path pushed
into the root group, whose transform maps the viewBox
(`usvg-0.51.0/src/parser/converter.rs` lines 346 to 357). It builds that
path with `Path::new_simple` (lines 392 to 406), which sets
`abs_transform` to the identity (`src/tree/mod.rs` lines 1364 to 1375).
Dumping the tree for this test shows the group with translate(100, 100)
and the background path with an identity `abs_transform`, while its
siblings have translate(100, 100). resvg composes group transforms as it
descends (`resvg-0.51.0/src/render.rs` line 57) and draws the background
over the whole image; the loader uses `path.abs_transform()` and draws it
over the top-left quarter only. Fault in the conversion (relying on a
field usvg does not keep consistent). `background-color.svg`, without a
viewBox, passes because there the group transform is the identity.

### S: dashes on curves (14 entries)

Verified. All 14 dash circles (r = 60 or 70, stroke width 10). For
`painting/stroke-dashoffset/default.svg` (dasharray 10 20, path length
439.885) the dash start positions, as arc length along usvg's path:

| Dash | kurbo | tiny-skia |
|---|---|---|
| 0 | 30.000 | 30.061 |
| 3 | 120.000 | 120.247 |
| 7 | 240.000 | 240.427 |
| 10 | 330.000 | 330.544 |
| 13 | 420.000 | 420.638 |

kurbo measures with `arclen(1e-6)` (`src/stroke.rs` line 702). tiny-skia
subdivides curves until a cheap distance test passes at
`CHEAP_DIST_LIMIT = 0.5` px divided by the resolution scale
(`tiny-skia-path-0.12.0/src/dash.rs` lines 255 to 259) and sums chord
lengths, which underestimates length, so each dash starts later than it
should, and the error accumulates around the circle. A shift of 0.64 px
at a dash end changes edge pixels by up to about 160 levels, matching the
observed maxima (162 to 190). kurbo's dashes are the truer rendering of
the SVG.

Inference, partly tested: em-units and mm-units (longer dashes) also
carry stroke-outline differences of the C kind; with tiny-skia's dasher
in the converter they still fail (92 and 125 bad), and with tiny-skia's
dasher and stroker (121 and 130). I did not resolve that residual.

### H: hairlines (14 entries)

Verified in source; consistent with the pixels.

- tiny-skia strokes as a hairline whenever the transformed stroke width
  is at most 1 px: `treat_as_hairline`
  (`tiny-skia-0.12.0/src/painter.rs` lines 544 to 584) maps (w, 0) and
  (0, w) by the transform, takes `fast_len` (max + min/2), and returns
  `Some(len0.ave(len1))` if both are at most 1 (line 579); the caller
  (line 359) then draws `scan::hairline_aa` with that coverage.
- A hairline is one pixel along the minor axis: for a mostly horizontal
  line (`src/scan/hairline_aa.rs` line 363) each column gets two pixels
  with coverages 255 − a and a (line 699). The ink per column is 1
  whatever the slope, against √2 for a 1 px stroke at 45°; caps are cut
  across the major axis; there are no joins.
- Pixel evidence: `shapes/line/simple-case.svg` (two 1 px strokes on the
  45° line y = x + 20): the renderer gives the neighbours of the
  diagonal alpha 106 (exact, two layers), resvg 0. In `in-use.svg` and
  the polygon entries the largest differences are at miter tips
  (for example (49, 175) and (160, 180)), which a hairline does not
  draw. In `preserveAspectRatio=none.svg` (scale 1 × 0.5) the frame has
  lengths 1 and 0.5, so resvg draws it as a hairline at coverage 0.75:
  the horizontal frame sides get 191 where the exact 0.5 px band gives
  128.
- The exact-area rendering is the truer rendering of the SVG's geometry;
  the hairline is a speed approximation. The renderer matches the ideal
  image in these entries except at the inner-join pixels.

### K: 45° edges (5 entries)

Verified. In `skewX.svg` the red parallelogram and the skewed green
square share the edge (20, 60) to (100, 140), both filled on its right.
Of the 88 bad pixels, 80 are that diagonal and 8 are the frame.

- Renderer: [64, 64, 0, 192] per diagonal pixel. Each fill covers 0.5;
  green 0.5 over red 0.5 gives red 0.25 (64), green 64, alpha 0.75. This
  is exact.
- resvg: [60, 48, 0, 156]. Green 48/128 = 0.375; red 60 = 255·c·0.625
  gives c = 0.376.
- Why 0.375: tiny-skia fills at 4×4 supersampling (`SUPERSAMPLE_SHIFT =
  2`, `src/scan/path_aa.rs` line 21), each sample worth 16/256
  (`coverage_to_partial_alpha`, lines 284 to 286). Edges are evaluated at
  sub-scanline centres (`src/edge.rs` lines 87 to 101 with `compute_dy`,
  line 502: `top·64 + 32 − y0`) and the crossing is rounded half up
  (`src/scan/path.rs` line 223, `fdot16::round_to_i32`, which is
  `(x + HALF) >> 16`, `src/fixed_point.rs` lines 109 to 111). A 45° edge
  through the pixel's corners crosses sub-row k at k + 0.5, which rounds
  to k + 1, so the region to the right gets 3 − k samples per row:
  3 + 2 + 1 + 0 = 6 of 16 = 0.375. (The region to the left gets 10/16.)
- One layer differs by 32 levels (128 against 96), which is within the
  edge tolerance; two stacked layers differ by 36 in alpha
  (192 against 156). The 80 diagonal pixels alone equal the limit
  (80 × 1000 ≤ 2 × 40000 passes); the frame's 8 make 88.
- Exact area is the truer rendering.

### C: curve stroke outlines (4 entries)

Verified for M-C; inferred for the others from the same pattern.

- `shapes/path/M-C.svg` (and `invalid-transform.svg`, the same path) is
  a 5 px stroke of one cubic. tiny-skia's stroke outline (via
  `tiny_skia_path::Path::stroke` at resolution scale 1, as resvg uses
  for the identity transform) deviates from distance 2.5 px to the curve
  by up to 0.176 px; kurbo's (tolerance 0.01 px) by 0.0098 px. tiny-skia's
  stroker sets its tolerance to 1/(4·res_scale) = 0.25 px
  (`tiny-skia-path-0.12.0/src/stroker.rs` line 338) and tests it at quad
  midpoints.
- Exact stroke coverage by point sampling at the worst pixels, against
  renderer and resvg (alpha): (162, 116) 69.6 / 78 / 160; (34, 67)
  113.0 / 117 / 191; (170, 118) 195.7 / 197 / 128; (171, 119)
  118.7 / 116 / 48; (167, 114) 168.7 / 161 / 96; (37, 72)
  59.2 / 64 / 128. The renderer is within 8 levels of exact; resvg is off
  by 45 to 90.

#### M-A-s

`shapes/path/M-A-s.svg` is the one entry whose ideal image passes
(36 bad). The renderer has 82: 33 pixels bad in both, 49 bad only for the
renderer. Of those 49, 4 are the frame's inner corners and 45 differ
from the ideal image by 3 to 18 levels. The renderer's coverage is
within 10.7 levels of the exact area of its prepared polygon and within
19.5 of the exact area of the true outline; the difference is R19's
flattening at 1/16 px plus R36's rounding, both permitted. So the entry
fails because resvg's outline is about 30 levels off at many edge pixels
and the renderer's permitted error tips them over 32. The underlying
difference is still resvg's (exact area against resvg passes).

### L: line as curve (2 entries)

Verified in source and pixels; which rendering a reader wants is a
judgement.

- `line-as-curve-1.svg` is `M 20 160 C 20.0001 160 160 20 160.0001 20`
  with stroke width 20 (`-2` uses 20.1 and 160.1). The curve's end
  tangents are horizontal, so its exact stroke has butt caps across
  vertical lines and a swept wedge where the tangent turns. kurbo
  follows that; pixel (156, 11) is fully inside the exact stroke (point
  sampling 255), the renderer gives 255, resvg 0.
- tiny-skia reduces the cubic to a line: `check_cubic_linear` returns
  `Line` when `cubic_in_line` holds with `line_slop = pt_max² · 1e-5`
  (`tiny-skia-path-0.12.0/src/stroker.rs` lines 1934 to 1974, 2034),
  and `cubic_to` then strokes a straight line (lines 557 to 559). The
  resvg test's own reference PNG shows a plain diagonal bar.
- The exact geometry of the path as written is kurbo's. The test's
  intent (a curve that is visually a line should stroke like one) is
  resvg's.

## Options and their costs

What the corpus check is for: an independent reference for the whole
pipeline from SVG to pixels, where the renderer is the part under test.
Each option below says what it gives up.

### D: converter fix (recommended)

Where: `stroke_item` in `spinext-testkit/src/corpus.rs`. Dash the path
with `kurbo::dash` explicitly instead of `Stroke::with_dashes`; split the
result into subpaths; for a cap other than butt, remove subpaths whose
points all coincide (within a small epsilon, to catch the one-ulp
dashes) before calling `kurbo::stroke`, and append a circle of radius w/2
(round) or a square of side w (square) at each. For square caps SVG 2
orients the square along the path direction for a zero-length dash and
along the x axis for a zero-length subpath; the 5 entries only use axis
directions, so the prototype used axis-aligned squares. About 35 lines
plus a unit test. `compare.rs` and `exact_area.rs` are untouched.

Measured with the prototype (`convert2.rs`): the 5 entries go from
1336 to 3208 bad pixels to 8 to 80; `0-n-with-round-caps.svg` lands at
exactly 80, the limit, so it passes with no margin (72 of its 80 are dot
edges where resvg's round caps are the less accurate side). No other of
the 517 entries changes. Coverage gained: zero-length dashes and
subpaths become real tests.

The landed fix also flattens round dots at a tenth of the stroke
tolerance and orients squares along the path. `0-n-with-round-caps.svg`
depends on the tighter tolerance: it has 80 bad pixels of the 80
allowed, and 200 at the normal tolerance. Josh's approval of the
converter fixes covers this tolerance and the path-oriented squares.

Without removing the near-zero subpaths first, the dot and kurbo's stroke
of the same dash overlap, and the f(∫w) over-coverage at their edges
gives 248 bad pixels; the removal is needed.

### B: converter fix (recommended)

Where: `convert_group` and `convert_path` in `corpus.rs`. Pass the
accumulated transform down the tree (parent × `group.transform()`) and
use it in place of `path.abs_transform()`. About 8 lines. Measured: 0 bad
pixels; no other entry changes. Coverage: none lost; the loader stops
depending on a usvg field that usvg does not always set.

### S, H, K, C, L: options

1. **Exceptions in `corpus-exceptions.txt` (recommended for all five).**
   39 entries, each with a reason naming the mechanism, for example
   "tiny-skia's dasher drifts by up to 0.64 px on curves (dash.rs
   CHEAP_DIST_LIMIT); exact dashes differ", "tiny-skia draws strokes of at
   most 1 px as hairlines (painter.rs treat_as_hairline)", "tiny-skia's
   4×4 supersampling gives a 45° edge 0.375 (path.rs round_to_i32);
   stacked layers exceed 32", "tiny-skia's stroker approximates curve
   offsets to about 0.25 px (stroker.rs inv_res_scale)", "tiny-skia
   strokes a nearly straight cubic as a line (stroker.rs cubic_in_line)".
   What it keeps: the entries still load, convert, prepare, rasterize and
   render, so R7 and render errors still fail them; check 12 reports an
   exception that starts passing, so a change in either renderer is
   noticed. What it gives up: the pixel comparison for these 39 entries,
   that is dashed curves (all 14 of the corpus), non-frame hairline strokes
   in 13 entries (15 other hairline entries pass today and stay), the
   5 skew entries, 4 curve strokes, 2 degenerate cubics. Per design/003,
   adding exceptions is Josh's decision.
2. **Drop rules in the manifest.** Measured with `classify`:
   - "a dashed stroke on a path with curves": exactly the 14 S entries,
     no passing entry lost. Clean, but it removes the entries from every
     check, including R7 coverage, and hides the cause in a rule.
   - "a stroke other than the frame at most 1 px wide after transform"
     (tiny-skia's test): 28 entries, 13 failing and 15 passing. It
     drops 15 passing tests and still misses `preserveAspectRatio=none.svg`
     (whose hairline is the frame). Not recommended.
   - "skew in the source": 7 entries, 5 failing, 2 passing. Not
     recommended.
   - No sensible rule isolates C or L ("stroke on a curved path" matches
     45 entries, 25 passing).
3. **Make the converter imitate tiny-skia's geometry.** Prototyped: using
   `tiny_skia_path`'s dasher (reachable through `usvg::tiny_skia_path`)
   with kurbo's stroker makes 12 of the 14 S entries pass; using
   tiny-skia's dasher and stroker for every stroke makes 492 of 517 pass
   but turns 3 passing pattern entries into failures (58 to 86 bad,
   because their 1 px strokes are hairlines in resvg) and leaves in-use,
   in-nested-use, em-units, mm-units and `0-n-with-round-caps` failing.
   Cost: the converted scene would no longer represent the SVG; it would
   carry tiny-skia's dash and offset errors into Spinext's input, so the
   check would test "rasterizes tiny-skia's geometry like tiny-skia", not
   "renders the SVG". It does nothing for H or K, which happen in
   tiny-skia's rasterizer. Not recommended.
4. **Tolerance change (worst).** To pass, K needs the bad-pixel limit
   above 2.2 per mille or the edge tolerance at 36; S needs 10.1 per mille
   or 190; H needs 24.6 per mille (`preserveAspectRatio=none.svg`) or 226.
   Any of these applies to all 517 entries. A renderer fault that moves an
   edge by half a pixel produces differences of about 128 levels on edge
   pixels and would pass under the S or H settings in most tests. It also
   changes protected numbers (`compare.rs`) that were fixed before any
   renderer was compared.

### The frame

Not a separate option, but it matters for margins: the frame's 8 pixels
are 10% of every 200×200 test's budget. The 4 outer corners are resvg's
hairline; the 4 inner corners are kurbo's overlapping inner join meeting
SPEC's f(∫w). A converter that produced stroke outlines without
self-overlap (a boolean union) would remove the inner 4 but is not a
small change. With exceptions in place the frame needs nothing; noted
because `M-A-s` and the K entries would otherwise be within a few pixels
of passing.

## Could not determine

- Why em-units and mm-units still fail when the converter uses
  tiny-skia's dasher (and stroker); probably outline differences on the
  longer dashes, not verified.
- Why resvg's round dots are about 45 levels under exact coverage at their
  edges in `0-n-with-round-caps.svg`; not traced in tiny-skia.
- What browsers draw for the line-as-curve tests (nothing downloaded);
  only resvg's own reference PNG was consulted.

## Upstream reports to consider

Josh asked (2026-12-12) that these be noted for reporting upstream.
Nothing has been filed; filing is his decision.

- **kurbo.** The stroker drops a zero-length segment and then emits no
  caps for it, so a zero-length dash or subpath with round or square
  caps draws nothing, where SVG requires a dot (group D).
- **tiny-skia.** The dasher measures curves by chords at a 0.5 px
  tolerance, so dash positions on a large circle drift by up to
  0.64 px (group S). The stroker's 0.25 px tolerance leaves curve
  outlines up to 0.18 px from the true offset (group C). Both may be
  deliberate, inherited from Skia; a report would ask.
- **usvg.** The synthesized background path carries an identity
  `abs_transform` although it sits inside transformed groups (group
  B). This may be intended, with resvg composing transforms itself.
