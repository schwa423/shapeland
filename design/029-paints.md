# 029 — Paints: gradients, and images at any scale and rotation
Status: Approved (2026-12-24); the error beside a narrow gap (section 3) and the colour of a gradient without a map (section 5) amended by D-174
Answers: OQ-25 (what design/024 left: linear and radial gradients, and
images at any position, scale and rotation). Bears on OQ-26, OQ-52,
OQ-69, OQ-70. Basis: `research/spinext-gradients-findings.md` (GF),
design/024 section 6 and prediction 10, design/022 Q1 (b), design/028
(in review), D-103, D-126, D-130, D-135. Would amend, in its steps:
`spinext/SPEC.md` (R7, R8, R14, R37, R38, R41, the note after R45, R46,
R47, the opening of R50; new rules for the map and the radial kind) and
one sentence of `spinext/COUNTERS.md`.

## Summary

**A paint (design/024: an image read in place of an instance's one
colour) may carry a *map*: six integers that say, for each surface
pixel, where in the image to read. With a map the image may sit at any
position, scale and rotation. A linear gradient is then nothing new: it
is an image K texels wide and one high (a *ramp*) drawn through a map.
A radial gradient differs only in how the position along the ramp is
found: a square root. All of it is integer arithmetic with one
rounding, in 32-bit words in the kernel, so `cpu`, `simd` and `metal`
agree byte for byte.**

In plain words:
- **Images at any size and angle**, and at a fraction of a pixel; a
  pinch zoom needs no new copy every frame. A client supplies a copy
  within a factor of two of the drawn size, or a photograph shimmers;
  below one sixteenth the layer above draws one colour (Q3). No frame
  fails for a small or flat shape.
- **Linear and radial gradients**, any number of stops, the edge colour
  repeated outside. The layer above bakes stops into a ramp: 8 bytes
  for two stops, 1 KB at 256, uploaded when the stops change; 64 bytes
  of rows a frame. Sweep is left to a later design (section 2).
- **Exact.** Today's image item keeps every byte [C]. Two stops are
  within 0.6 level of the ideal [C]; stops on a grid about one; a
  hard stop stays one pixel wide.
- **A frame without a map runs today's kernels**, shown by a hash of
  their source.
- **Speed is not known.** Nothing here is timed; costs are counts [C]
  or inferences [I]. design/024's speed predictions (4 and 9) are not
  measured either, so no bar here rests on them; probe p0 times every
  form against today's kernel.

Five questions end the document, each with a pick. Chosen without a
question: one rule, not a gradient rule beside the image rule (GF
section 3); the map travels in a second list, `Frame::maps`, so that
`Paint`'s 67 literals stay [C, a count].

## Terms

- **Paint, texel, source rectangle, footprint, plain form, image
  form**: design/024's. **Level**: one step of a byte. **Map**: a kind
  (*affine* or *radial*) and six integers on a paint. **Ramp**: a
  source rectangle K texels wide and one high holding a gradient's
  colours, evenly spaced; the **ramp writer** above the renderer makes
  it from stops. **P**: a position in the source rectangle in units of
  1/4096 texel, from the centre of its first texel.
- Marks: [M] measured, in the document named; [R] read in the source
  named; [C] computed (Appendix, or the document named); [I] inferred;
  [N] not known; "(memory)" recalled.

## Context

design/024 gave images at whole pixels, enlarged by 2^m, and five
conditions under which a wider item is its general case. GF found a
gradient's colour step to be that design's filter in one dimension.
"Opaque" moves to each use of an image (D-130) before this is built.

## Goals / Non-goals

Goals: the map; the radial kind; exactness; no cost to other frames;
what the layer above does. Non-goals: sweep and two-circle gradients;
repeat, mirror, decal; a stop table; reduction levels in the renderer;
a client API; images from outside (design/028); any HDR format.

## Design

### 1. The map (Q3)

**Conclusion: a paint with a map has no footprint. Its raster alone
bounds it; texels are clamped at the source rectangle's edge. The
affine kind:**

> At surface pixel (x, y), with the paint's origin (ax, ay):
> n = 2·(x − ax) + 1, k = 2·(y − ay) + 1,
> U = A·n + B·k + C, V = D·n + E·k + F, exactly.
> Pu = ⌊U / 2^16⌋, Pv = ⌊V / 2^16⌋. i = ⌊Pu / 4096⌋, fx = Pu − 4096·i;
> j, fy likewise. U0, U1, V0, V1 are i, i + 1, j, j + 1 clamped into
> the source rectangle, as R50. For each byte c:
>
>     p_c = ⌊((4096 − fx)·(4096 − fy)·t_c(U0, V0) + fx·(4096 − fy)·t_c(U1, V0)
>           + (4096 − fx)·fy·t_c(U0, V1) + fx·fy·t_c(U1, V1) + 2^23) / 2^24⌋
>
> then R50's last two steps.

- **Limits and errors (R7).** |A|, |B|, |D|, |E| < 2^31; |C|, |F| <
  2^47. A is texels a half pixel times 2^28, so a map shrinks to 16
  texels a pixel at most and enlarges without limit. A frame's maps
  are checked after its paints, in list order, each in this order: its
  instance exists and is above the previous map's (so none is out of
  order or named twice); that instance has a paint; the kind is known;
  the paint's m is 0; the six limits. R14 gains the list.
- **R37 and R50.** R37's cut is said of "a paint that has no map".
  R50's opening says a paint may have one.
- **design/024's rule widened.** The map (2^(27−m), 0, −2^27, 0,
  2^(27−m), −2^27) gives R50's bytes at every m: 48,000 pixels,
  largest intermediate 4,286,578,688, below 2^32 [C]. That is
  design/024's prediction 10, and its five conditions hold.
- **32-bit words in the kernel.** The rule is stated in exact
  integers; |U| is below 2^53.1 within R7 [C]. A renderer restates
  each map about the surface's corner on the CPU, once a paint a
  frame: C' = C − 2·ax·A − 2·ay·B, each of A, B, C' split as
  2^16·high + low. With n = 2x + 1 and k = 2y + 1, both 1..16383,

      P = Ah·n + Bh·k + Ch + ((Al·n + Bl·k + Cl) >> 16)

  The low sum is at most 2,147,385,345 and |Ah·n + Bh·k| at most 2^30
  [C]. Where P lies wholly outside the source over the whole surface,
  the CPU moves Ch so that it still does and |P| < 2^31. Ch itself may
  pass 32 bits before the sum does, so the kernel's additions wrap
  (`uint`), as `composite`'s do elsewhere. On 360,000
  values with every number at and between its limits, what the colour
  step and the radial clamp see never differs [C]. So: 8 products of
  32-bit words a pixel for an image, 4 for a linear gradient; no
  64-bit type, no high word of a product, no negative coordinate.
- **How exact.** With the origin within 8192 px of the pixel, P is
  within 0.65 unit of the real position at scales 1/16 to 64 and any
  angle [C]; a unit moves a byte by at most 0.06 level. At R7's
  origin limit A's rounding costs 32 units [C], so the layer keeps
  origins on the surface (section 5).
- **Both image kinds** take a map. A whole-pixel move of the origin
  moves the values (P9); a fraction goes in C and F. design/022's step
  e7 is the identity map with a fraction at m = 0, the narrow map with
  one at m ≥ 1; a sharp image so moved softens, which e7 tests for.

### 2. The radial kind, and what is left out (Q1)

**Conclusion: one switch on a kind, two kinds now. Only the step from
(U, V) to (Pu, Pv) differs.**

> Radial: u, v = ⌊U / 2^16⌋, ⌊V / 2^16⌋, each clamped to ±32767;
> t = ⌊√(u² + v²)⌋; Pu = min(⌊t·(K − 1) / 4⌋, 4096·(K − 1)); Pv = 0.

K is the source rectangle's width. The map sends the gradient's circle
or ellipse to t = 2^14; the clamp cannot change a pixel inside it.

- **Linear needs no kind**: it is the affine kind on a ramp. With one
  row the vertical weight changes no byte [C, GF section 2], so an
  implementation may skip V and two loads.
- **The root is exact** as "the largest integer whose square fits";
  u² + v² is below 2^31. A GPU may start from its float root and
  correct by comparing squares [C, GF]. Two stops, radii 2 to 5,200
  px: within 0.58 level [C].
- **Sweep, for a later design.** It needs: tighter limits for its map
  (so that u and v fit a word unclamped; clamping each bends the
  angle), a shift of both to 16 bits, one integer division, GF's
  polynomial as rule text, a value at the centre (0), and the
  division's time on a GPU. A kind value is kept for it, and spare
  ones for repeat, mirror, decal, the two-circle kind, a stop table,
  a closed-form coverage (OQ-52) and an experimental stage (OQ-26).

### 3. Gradients above the renderer (Q1, Q2)

**Conclusion: the renderer draws ramps; a ramp writer, a pure function
with a cache, makes them. No rule of Spinext names a stop.**

- **K.** The smallest K whose grid of 1/(K − 1) holds the stops; two
  stops are always K = 2, whose bands on a long shallow gradient are
  even [I]. Where two stops share an offset (a hard stop), or no grid
  up to 257 holds them, K − 1 is the least power of two not below the
  drawn length in pixels, at most 4,096 (16 KB). Otherwise K − 1 is
  halved, rounded up, while it exceeds 8 times that length. K so
  changes only at octaves of a zoom and the map stays in its limits.
- **Error.** Stops on a grid: within about one level (0.5 for a
  texel's rounding, 0.5 for the pixel's, 0.06 for P's step). A hard
  stop stays one pixel wide at lengths of 40 to 6,000 px; a fixed K
  of 257 would spread it over 8 pixels of 2,000 [C]. **Uneven stops**
  cost at most a quarter of a texel times the change of slope more,
  beside the stop where the slope changes (D-174). Nine of them with
  a smallest gap of 0.0012 and random colours are 4 to 13 levels off at
  2,000 px and up to 6 at 6,000, on one to three pixels beside that
  gap, and within about one level elsewhere [C]; a fixed 257 gives 23
  to 50. **What remains:** stops closer than a pixel, or than a texel past 4,096 px, are off
  by tens of levels (41 seen at 200 px) on the one or two pixels they
  fall in [C]. A stop table would not sharpen those pixels either;
  how common uneven stops are is not known [N].
- **The cache** is keyed by stops and K. Ramps are rows of an atlas
  image; the source rectangle keeps neighbours unread. A row is not
  rewritten while an item drawn in the last frame names it, so that
  equal rows mean equal pixels (section 5). Unused rows are reused; a
  full atlas gets a second image. An animated gradient uploads K
  texels a frame, all ramps in one dispatch (design/024).
- **Hard stops** are a blend one texel wide. Between texels the
  blend is on premultiplied sRGB bytes; other curves (straight alpha,
  linear light, Oklab) are baked by the writer into more texels.
- **Dither (Q2)** can be exact [C, GF] but makes bytes depend on the
  origin modulo 8, is lost where coverage or opacity is below 255, and
  makes a ramp differ from the same image drawn plainly. Not adopted;
  a bit is kept.

### 4. Storage, kernels, other frames, and design/028

**Conclusion: nothing before the last kernel changes. A frame with no
map runs today's kernel source.**

- **Rows.** `PaintRow` and `ImageHead` keep their sizes and field
  names [R, `msl.rs`]: four free bits of `form` hold the kind;
  `PaintRow.pad` holds the index plus one of a 32-byte map row (Ah,
  Al and the like, restated); `ImageHead.pad` their count.
- **Kernel forms**, one ladder with design/028: plain, image, paints,
  outside. A frame runs the lowest that covers it. This design owns
  the map blocks and the paints form (the image form plus them);
  design/028 owns the outside blocks and the outside form, which
  holds every block. Position (here) and the texel load (one
  function, design/028's to vary) meet only at "four texels at these
  indices", so an outside image under a map needs no text of its own.
  The paints form is compiled by an explicit call, `enable_maps`,
  never inside a frame; a frame with a map before it is refused.
- **Shown unchanged:** the image form's hash is stored first (only the
  plain form's is today [R, `tests/image_sources/`]), after D-130's
  step; then both stripped hashes hold and `compare` finds no row
  slower. A frame with one map runs the paints form on every tile,
  its plain images included; above 1.05 of the plain form, the
  stricter of the two designs' bounds, tiles are split (design/024
  Q10).
- **Who cuts to a footprint today** [R]: `painted_clip` (`spinext-cpu`
  and its counters), `Painted::footprint` (`spinext-simd`),
  `footprint` (`spinext-metal`'s model). Each asks one new method of
  `spinext-core`, which answers from both lists: a paint's cut, none
  where it has a map. No function can then take a mapped paint for a
  narrow one.
- **Damage.** `Paint::pixels_reading` is design/028's (its step o1)
  and stays the narrow paint's. This design owns its sibling for
  mapped paints, which answers with the instance's clip box, always
  enough. design/028's list for OQ-69 gains the kind and the map.
- **`place`, `segment`, the sort, keys:** unchanged. The clip rectangle
  is not cut for a map; `COUNTERS.md` says "cut" of paints without one.
- **Work a pixel** [C, counts]: section 1's products, 4 loads (2 on a
  ramp), R50's weights. On one Apple GPU the weights and three more
  loads cost 330.9 against 333.1 us a frame [M,
  `spinext/reports/image-probe.md`]: the unknown is the position.
- **`cpu`** uses `i64`; **`simd`** fills a row in scalar code. If
  design/023's per-tile path is adopted before p5, p5 builds in its
  blend and the hashes are that file's. R41 and R43 to R45 hold as
  for an image; both kinds are defined at every pixel.

### 5. Screen or shape; maps that cannot be made (Q3, Q4)

**Conclusion: in the renderer a paint is fixed to the surface; origin
and map do not follow the instance's offset. Tying a paint to a shape
is the layer's: each frame it makes the map from the shape's
transform, by one pure function in `spinext-core`.**

- **That function never fails a frame.** It rounds to nearest; keeps
  the origin on the surface, putting the difference in C and F (so a
  whole-pixel move is exact only while the origin itself moves: C
  rounded afresh can change a byte); and
  where no valid map exists (a transform with no inverse, a shape
  below one sixteenth of its image, a number past a limit) returns
  the constant map of the source's centre texel: one colour; for a
  gradient, of its last texel, the last stop's colour, which is what an
  ellipse shows as it shrinks to nothing (D-174). A shape
  of no area draws no pixel anyway.
- **Fixed to the shape** costs a 2 × 2 inverse and 64 bytes a paint a
  frame on the CPU [I]. **Fixed to the screen** leaves the rows equal
  while the shape moves: the case OQ-69 (parked, D-133) can use.
- **Equal paints:** image, version (design/028), source rectangle,
  origin, kind, map, the opaque word, the coverage colour. One ramp's
  upload raises the atlas's version, so gradients go by the cache's
  rule (section 3) or by a version that says where.
- **`crates/render`** takes surface coordinates too. A client API's
  default is that API's design; the pick there would be the shape,
  as SVG and CSS mean (memory).

### 6. HDR, other renderers, and what is Metal's (OQ-70, D-103)

- **Kept open for HDR:** (Pu, Pv) knows no channel depth; the 12
  weight bits belong to 8-bit channels (65535·2^24 passes 32 bits), so
  a deeper image kind brings its own colour step and changes no row.
  The cut of colour to alpha and alpha read as 255 are said of R5's
  images, not of paints. A gradient in another space or range is a
  ramp of another image kind.
- **`crates/render`**'s image capability becomes a set: plain, scaled,
  affine, linear, radial. A gradient item carries geometry and stops
  in the crate's colour type. Vello has all in floats [R, GF section
  7], with no promise of bytes; Forma has linear and radial (memory,
  not read) and is not modified.
- **Assumed of Metal or an Apple GPU:** that word loads are as fast as
  texel loads (measured on one, above; a tiler may differ); that the
  larger form compiles for 256 threads a group (the step stops if
  not). Not assumed: a 64-bit integer (`shaderInt64`, design/026) or
  a float root's rounding. The Metal compiler's integer faults are
  met by the kernel rule of `spinext/steps/pt0k.md`: no real call, no
  reciprocal by a high product, each kind dispatched twice on
  realistic input and compared with the CPU.

## Steps

Tests first (design/003). p0 is a probe on a branch, never merged, and
needs only this document's cores. p1 to p4 use no GPU, follow one
another, and may run while p0 does. p5 waits for p0 and p4. All follow
D-130's step.

| Step | Does | Must pass |
|---|---|---|
| p0 | Probe: both kinds in a copy of `composite`, in 32-bit words. Full-screen opaque frames at 1280 × 800 and 2048 × 2048: a fill; an image at m = 0 in the image form and in the paints form; that image under the identity, at 30° and 1.37 times, and shrunk to 2 texels a pixel; linear at K = 2 and 257; radial. Plain, image and paints forms on Paris and Tiger without paints. 16 runs, alternated | bytes equal a Python reference; the kernel rule; each ratio with its interval |
| p1 | The `SPEC.md` text; the prototype; a new fixture | the narrow map gives R50's bytes; existing fixtures identical; the text goes to the owner (Q5) |
| p2 | `spinext-core`: the map, `Frame::maps`, errors, the method of section 4, the function of section 5; a conformance check with its own entry point | existing tests unchanged but for seven `Frame` literals; a scale animated through zero and an origin far away give valid maps |
| p3 | `cpu`; `COUNTERS.md` | the check clean; no golden changes |
| p4 | `simd` | byte-equal to `cpu`, tiles 4, 8, 16 |
| p5 | `metal` and its model; the check joins `Check::ALL`; goldens in a file of their own | clean on all four; the model asserts every intermediate's range; both hashes; predictions 3 to 5 |
| p6 | The ramp writer and cache; `crates/render`'s items (after i6) | damaged equals full; ramp errors within section 3's |
| p7 | The report | fails if a prediction has no row |

**p0 returns to the owner** before p5 if, against the fill, a linear
gradient pixel is above 1.5; if the mapped image is above 1.5 of the
same image at m = 0; or if the paints form on frames without paints is
above 1.05 of the plain form. The figures are yardsticks [I]. GPU time
at a timing gate [I]: p0 about 20 minutes, p5 about 15.

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | `cpu`, `simd`, `metal` and the model give equal bytes on frames with maps, both kinds, both image kinds, tiles 4, 8, 16, full and damaged | a byte differs |
| 2 | The narrow map gives R50's bytes at every m | a byte differs |
| 3 | No existing golden, fixture or counter changes; both stripped hashes hold; no row of a frame without maps is established slower | a hash differs, or a row is slower in two comparisons (D-66) |
| 4 | The paints form on frames without maps: composite within 1.05 of the plain form [I] | above: tiles are split |
| 5 | A frame's dispatch count does not depend on its maps or ramps, beyond the uploads' one | a counter shows one more |
| 6 | Two stops, origin on the surface, surfaces to 8192: within 0.6 level of the ideal | a pixel is further |

## Testing plan

Conformance: each kind; maps at every limit and of no area; the narrow
map against R50; a ramp against a taller image of the same texels;
coverage images; unlike atlas neighbours; the root at and beside
perfect squares; the new errors in order. Properties: whole-pixel
moves; the restated form against the exact rule. `metal`: the
twice-dispatched test; a first map between two renders.

## Portability notes

Core-portable: nothing new. Prototype-only: maps and gradients.
`spinext-core` gains no graphics dependency; no Vello type leaves
`crates/render`; Forma is unmodified.

## Alternatives considered

- **Gradients from stops in the kernel:** exact for uneven stops; a
  search a pixel, a stop table, a second rule (GF section 3).
- **A sampler:** not specified to the bit (design/024 section 6).
- **64-bit arithmetic in the kernel:** the same bytes; brings back
  what step n3 removed from this loop. **One-word coefficients:** 0.38
  px of position error [C, GF].
- **A map as fields of `Paint`:** 67 literals change.
- **Refusing a frame whose map is out of range:** a pinched photograph
  would fail the screen.

## Open questions introduced

Numbered when recorded.
- **Who makes reduced copies of an image**, and whether R49 gains
  levels (with blur's cache of derived images, OQ-25).
- **Sweep and the other kinds left out:** which content asks first.

## Questions for the owner

**Q1. Kinds and stops.** (a) Image and linear, then radial; uneven
stops resampled; sweep a later design (pick). (b) Image and linear
only. (c) A stop-table kind now: exact for any stops; a search a
pixel.

**Q2. Dither.** (a) None; a bit kept; judged by eye later (pick).
(b) An ordered 8 × 8 matrix now.

**Q3. Small and impossible maps.** (a) The layer bounds K by the drawn
length, supplies reduced photographs, and draws one colour where no
map exists (pick): always defined. (b) Reduction levels in R49 and a
rule blending two: eight loads a pixel, a second rule. (c) A wider
coefficient: shrinks further; more products a pixel, and still
shimmer.

**Q4. Screen or shape.** (a) The renderer and `crates/render` take
surface coordinates; the layer ties a paint to a shape (pick). (b) A
flag the renderer honours: translation only.

**Q5. The `SPEC.md` text.** (a) Written in p1 from sections 1 and 2,
checked by the prototype, shown before anything merges (pick). (b)
Added here in full and approved first.

## What approval covers

This design with its picks; p0 to p7, each on its must-pass; about 35
minutes of GPU time. The protected files that change, and no others:
`spinext/SPEC.md` (the rules the header names; Q5) with the prototype
and a new fixture under `spinext/spec-check/`; `spinext/COUNTERS.md`'s
placed-tiles sentence; `spinext-testkit/src/conformance.rs`,
`fixtures.rs`, `generate.rs`, `goldens.rs` and a new goldens file; the
tests that run the new check and goldens (`tests/conformance.rs` and
`tests/goldens.rs` of `spinext-cpu` and `spinext-simd`,
`spinext-testkit/tests/conformance.rs`, `spinext-metal/tests/`
`gpu_render.rs`, `model_conformance.rs`, `model_goldens.rs`); one line
in seven `Frame` literals; the `ImageTables` literal of
`spinext-metal/tests/model_images.rs`; a stored hash of the image form.
Not covered: sweep; a client API; design/028's content; reduction
levels; dither; any HDR format; `place`, `segment`, the sort, R50's
bytes or any recorded golden.

## Not known

Any time on any GPU; whether the paints form stays within 1.05; how
common uneven stops are; how uneven bands look on long shallow ramps
of many texels; Forma's gradient code. Not checked: a frame, a kernel,
a map on a coverage image.

## Appendix. Checks made here

Python, seeded, in a scratch directory; step p1 commits their like.
Narrow against the map: 48,000 pixels, m = 0 to 8. The 32-bit form:
60,000 maps with A, B, C, ax, ay at and between their limits, 6
pixels each, every intermediate asserted to fit. Position: 3,000
maps, 24,000 pixels, against rationals. Stops 0, 0.3, 1 at K = 11,
64, 101, 256: 0.91, 1.66, 0.97, 2.0 levels. A hard stop at one half,
lengths 40 to 6,000 px, and three sets of nine uneven stops at 200,
2,000 and 6,000 px, under section 3's K and under 257. Radial: 300 gradients,
18,000 pixels, K = 2.
