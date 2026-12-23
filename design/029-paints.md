# 029 — Paints: gradients, and images at any scale and rotation
Status: In review
Answers: OQ-25 (what design/024 left: gradients, and images at any
position, scale and rotation). Bears on OQ-26 and OQ-52 (a paint kind
read by a switch), OQ-69 (what makes two paints the same), OQ-70 (what
stays open for HDR). Basis: `research/spinext-gradients-findings.md`
(GF below), design/024 section 6 and its prediction 10, design/022 Q1
(b), D-103, D-111, D-126, D-130, D-135. Would amend, in its steps:
`spinext/SPEC.md` (R7, R8, R14, R38, R41, the note after R45, R46, R47;
new rules for the map and its kinds) and one sentence of
`spinext/COUNTERS.md`.

## Summary

**One addition serves both. A paint (design/024: an image read in place
of an instance's one colour) may carry a *map*: six integers that say,
for each surface pixel, where in the image to read. With a map the image
may sit at any position, scale and rotation. A linear gradient is then
nothing new: it is an image K texels wide and one texel high (a *ramp*)
drawn through a map. Radial and sweep gradients differ only in how the
position along the ramp is found: a square root, or an angle. All of it
is integer arithmetic with one rounding, so `cpu`, `simd` and `metal`
agree byte for byte, as they do for images today.**

What a user gets, in plain words:
- **Photographs, emoji and effect outputs at any size and angle**, and
  at a fraction of a pixel. A pinch zoom no longer needs a new copy of
  the picture every frame. Shrinking by more than about two still needs
  a smaller copy from the client, or the picture shimmers (Q6).
- **Linear, radial and sweep gradients**, with any number of stops,
  with the edge colour repeated outside. A gradient's stops are baked
  into a ramp by the layer above the renderer; the renderer never sees
  a stop.
- **Exact, with no tolerance.** An existing image item (whole pixels,
  enlarged by 2^m) keeps every byte: the new rule gives the old rule's
  bytes on 48,000 sampled pixels [C, Appendix]. Against the ideal
  gradient the bytes are within 0.6 of a level for two stops [C, GF
  section 2; radial rechecked here].
- **A frame without these pays nothing**: it runs the kernels it runs
  today, shown by a hash of their source. A frame with today's images
  only pays nothing more either.
- **Speed is not known.** Nothing here has been timed on any GPU. A
  probe (step p0) comes before the GPU work and can send three
  questions back.

What is measured and what is reasoned: no time in this document is
measured. Byte claims marked [C] were computed on the CPU in Python,
here or in GF. Everything about cost is a count of operations [C] or an
inference [I].

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 One rule or two | one: a map on design/024's paint; gradients are ramps | 1, 2 |
| Q2 Arithmetic | two words (64 bits), not one | 1 |
| Q3 Kinds in the first build | image and linear, then radial, then sweep if the probe allows | 2, Steps |
| Q4 Dither | none now; judged by eye later; a bit kept for it | 3 |
| Q5 Stops that are unevenly spaced | resampled into an even ramp by the ramp writer | 3 |
| Q6 Shrinking | bilinear only; the client supplies a copy within a factor of two | 1 |
| Q7 Fixed to the screen or to the shape | the renderer knows the screen only; the layer above ties a paint to a shape | 5 |
| Q8 Where a map travels in Rust | a second list on `Frame`, beside `paints` | Steps |
| Q9 The `SPEC.md` text | written in step p1 from the cores here; shown to the owner before a merge | Steps |

## Terms

- **Paint, texel, source rectangle, narrow item, wide item, plain form,
  image form**: design/024's Terms. **Level**: one step of a byte,
  1/255 of full.
- **Map**: a kind and six integers on a paint. **Kind**: how the map's
  two numbers become a position: *affine*, *radial* or *sweep*.
- **Ramp**: a source rectangle K texels wide and one high that holds a
  gradient's colours, evenly spaced. **Ramp writer**: the code above
  the renderer that turns stops into a ramp.
- **P**: a position in the source rectangle in units of 1/4096 texel,
  measured from the centre of its first texel.
- **Two-word**: arithmetic on 64-bit integers, or on pairs of 32-bit
  words where a GPU has no 64-bit type.
- Marks: [M] measured, in the document named; [R] read in the source
  named; [C] computed or checked (Appendix, or the document named); [I]
  inferred; [N] not known; "(memory)" recalled, not looked up. GF: the
  gradients findings. VF:
  `research/spinext-vulkan-feasibility-findings.md`.

## Context

design/024 gave Spinext images at whole pixels, enlarged by 2^m, and
set five conditions under which a wider item would be its general case
(its section 6). GF then found that a gradient's colour step is that
design's filter in one dimension, so the wide item and gradients should
be one design. Images on all renderers are merged; "opaque" moves to
each use of an image (D-130) before this is built.

## Goals / Non-goals

Goals: the map and its three kinds; exactness on every renderer; no
cost to frames without a map; what the layer above must do for
gradients and for paints tied to a shape; steps with tests first.

Non-goals: a client API; images from outside (design/028); reduction
levels inside the renderer; the spreads repeat, mirror and decal; the
two-circle gradient; a stop table in the kernel; soft shadows as a
paint (OQ-52); any HDR format. Each is left possible (sections 2, 6).

## Design

### 1. The map (Q1, Q2, Q6)

**Conclusion: a paint with a map is evaluated as below. It has no
footprint: its raster alone bounds it, and texels are clamped at the
source rectangle's edge (design/024 section 6, item 5). The core, for
the affine kind:**

> At surface pixel (x, y), with the paint's origin (ax, ay):
> n = 2·(x − ax) + 1, k = 2·(y − ay) + 1,
> U = A·n + B·k + C, V = D·n + E·k + F, exactly.
> Pu = ⌊U / 2^16⌋, Pv = ⌊V / 2^16⌋. i = ⌊Pu / 4096⌋, fx = Pu − 4096·i,
> and j, fy likewise from Pv. U0, U1, V0, V1 are i, i + 1, j, j + 1
> clamped into the source rectangle, as R50. For each byte c:
>
>     p_c = ⌊((4096 − fx)·(4096 − fy)·t_c(U0, V0) + fx·(4096 − fy)·t_c(U1, V0)
>           + (4096 − fx)·fy·t_c(U0, V1) + fx·fy·t_c(U1, V1) + 2^23) / 2^24⌋
>
> then R50's last two steps (alpha 255 where the use says opaque;
> colour cut to alpha).

- **Units.** A is texels a half pixel, times 2^28; C is the position at
  the origin. Limits: |A|, |B|, |D|, |E| < 2^31; |C|, |F| < 2^47. So
  the map shrinks to 16 texels a pixel at most and enlarges without
  limit. A paint with a map has m = 0.
- **It is design/024's rule widened, not a second rule.** The map
  (2^(27−m), 0, −2^27, 0, 2^(27−m), −2^27) gives R50's bytes at every
  m from 0 to 8: 48,000 pixels, largest intermediate 4,286,578,688,
  below 2^32 [C]. That is design/024's prediction 10. Its five
  conditions hold: a function of the surface pixel; an origin of its
  own; a kind in the row; one rounding with binary weights; no cut.
- **How exact (Q2).** P is within 0.65 of a unit of the real position
  over surfaces of 8192, at scales from 1/16 to 64 and any angle [C]:
  1/6000 of a texel. A unit of P moves a byte by at most 255/4096 =
  0.06 level. A one-word form is off by up to 0.38 px in position [C,
  GF section 2], which an image shows as a wrong size.
- **Two words.** |U| reached 2^45 in the check and may reach 2^60 [C,
  from the limits], so U and V are 64-bit. `metal`'s kernels already
  use a 64-bit type for keys [R, `composite.metal`]. The colour step
  stays in unsigned 32 bits.
- **Shrinking (Q6).** The rule reads four texels whatever the scale, so
  below about half size it skips texels. The split OQ-25 proposed
  stands: the renderer filters bilinearly; whoever shows a photograph
  small supplies a copy within a factor of two.
- **Both image kinds.** A coverage image under a map is a rotated
  glyph cell, or a one-channel ramp (OQ-52).
- **A whole-pixel move** of the origin moves the values (P9 holds: U
  depends on x − ax and y − ay only). A fraction of a pixel goes in C
  and F. design/022's step e7 (a kept output slid by a fraction) is
  this map with the identity.

### 2. The kinds (Q3)

**Conclusion: one switch, three kinds now, spare values for more. Only
the step from (U, V) to (Pu, Pv) differs; the colour step is section
1's for all.**

| Kind | Pu | Pv | Extra work a pixel [C, GF section 4] |
|---|---|---|---|
| Affine | ⌊U / 2^16⌋ | ⌊V / 2^16⌋ | none |
| Radial | min(⌊t·(K − 1) / 4⌋, 4096·(K − 1)), t = ⌊√(u² + v²)⌋ | 0 | two squares, a root |
| Sweep | ⌊a·(K − 1) / 16⌋, a the angle in 1/65536 turn | 0 | one division, a short polynomial |

K is the source rectangle's width. For radial, u and v are ⌊U / 2^16⌋
and ⌊V / 2^16⌋ clamped to ±32767, so the map sends the gradient's
circle (or ellipse) to t = 2^14 and u² + v² stays below 2^31.

- **Linear needs no kind.** It is the affine kind on a ramp: with one
  row, V0 = V1 and the vertical weight changes no byte [C, GF section
  2, 40,000 cases]. An implementation may skip V and two loads when
  the source rectangle is one texel high; the bytes are the same.
- **The root is exact** as "the largest integer whose square fits".
  A GPU may start from its float root and correct by comparing squares
  [C, GF]. Worst error against the ideal, two stops, radii 2 to 5,200
  px: 0.58 level; 0.53 on a 256-texel ramp [C].
- **The angle is a function the rule defines** (fold to an octant, one
  integer division, an odd polynomial of degree 9 with integer
  coefficients), so an approximation is part of the definition, not a
  tolerance: worst 2.04 units against the true angle [C, GF]. Its
  coefficients, and how U and V are brought into the division's range
  without bending the angle, are step p1's to write and check [N]. The
  cost of an integer division in a kernel is not known [N].
- **Left as spare kinds or bits**, each definable in integers [I, GF]:
  repeat and mirror (a remainder a pixel); decal (never opaque); the
  two-circle gradient; an inner radius; a stop table searched in the
  kernel; a closed-form coverage (OQ-52); an experimental stage
  (OQ-26).

### 3. Gradients above the renderer (Q4, Q5)

**Conclusion: the renderer draws ramps; a ramp writer makes them.
Spinext's rule never names a stop, a colour space or a gradient.**

- **The ramp writer** is a pure function, stops to K texels of R5
  (sRGB bytes, premultiplied), with a cache keyed by the stops. Ramps
  are rows of one atlas image; the source rectangle keeps a ramp's
  neighbours from being read (design/024). After D-130 opaque and
  translucent ramps share an atlas. New ramps are uploads: one
  dispatch a command buffer however many. A row in use is never
  rewritten; changed stops take a new row (section 5).
- **Two stops are a ramp of two texels.** Stops on a grid of 1/(K − 1)
  are held within one level: stops at 0, 0.3, 1 give 0.91 at K = 11
  and 0.97 at K = 101, against 2.0 at K = 256, whose grid misses 0.3
  [C]. So CSS percentages are served by K = 101.
- **Uneven stops (Q5)** off any small grid are resampled: 2.1 levels
  at K = 4,096 with a smallest gap of 0.0012 [C, GF section 3]. How
  common they are is not known beyond one set of test files [M, GF
  section 1]. A stop-table kind can be added without changing a ramp's
  bytes.
- **A hard stop** is a blend one texel wide: L/(K − 1) px for a
  gradient L px long. The writer picks K for it.
- **Interpolation** between texels is on premultiplied sRGB bytes.
  Straight-alpha, linear-light or Oklab interpolation is the writer's:
  it bakes that curve into enough texels (17 hold the straight form
  within a quarter level [C, GF]).
- **Dither (Q4)** can be exact [C, GF] and costs no time, but makes a
  gradient's bytes depend on its origin modulo 8, is lost wherever
  coverage or opacity is below 255, and would make a ramp differ from
  the same image drawn plainly. Not adopted; one bit of the row is
  kept; judged by eye on a dark gradient once gradients draw.

### 4. Storage, kernels, and what other frames pay

**Conclusion: nothing before the last kernel changes. A frame with no
map runs today's kernels, unchanged in source.**

- **Rows.** `PaintRow` keeps its 32 bytes and field names [R,
  `msl.rs`]. Four bits of `form` hold the kind (0: no map); its `pad`
  word holds the index plus one of a *map row* in a second table: A,
  B, D, E and the two words each of C and F, 32 bytes. An image item
  of today has no map row.
- **`place`, `segment`, the sort, the keys:** unchanged. The CPU writes
  alpha 255 into the instance's colour word for an opaque use, as now.
  For a paint with a map it does not cut the clip rectangle, since
  there is no footprint; `COUNTERS.md`'s sentence on placed tiles says
  "cut" of R50's paints only.
- **Three forms of `composite`** from one source, held as an index, not
  a flag (GF section 6): plain; image (today's); paints (image plus
  blocks between markers of their own). A frame runs the lowest form
  that covers it. Shown as design/024 section 5 shows it: the plain
  form's source stripped of every marked block, and the image form's
  stripped of the new blocks, keep the hashes stored before the first
  edit; and `compare`, base against step, finds no row slower.
- **A frame with one map** runs the paints form on every tile; a key
  without a paint meets one test of a word already loaded. Above 1.05
  of the image form's composite time on other pixels the tiles are
  split, as design/024's Q10. Whether sweep's division needs a fourth
  form is p0's to say (GF section 5's ladder).
- **Work a pixel, counted, not timed** [C, GF section 4]: a linear
  gradient is 2 loads and 2 two-word products, less than an image at
  m ≥ 1 (4 loads). An image under a map is that image plus 4 two-word
  products. `composite` runs a thread a pixel [R], so U is formed a
  pixel; a path that walks a row may add 2·A a step instead, exactly.
- **`cpu`** evaluates the rule in `i64`; **`simd`** fills a row of
  source colours in scalar code, as it does for R50. design/023's
  blend forms its source colour in the same place and gains the same
  blocks if that path is adopted.
- **Opaque skip (R41):** a paint with a map hides what an opaque fill
  hides where coverage and opacity are 255 and its use says opaque.
  Every kind here is defined at every pixel.
- **Damage:** R43 to R45 as written; a pixel reads at most four
  texels. The caller damages what a changed texel reaches; the
  instance's box is always enough.

### 5. Fixed to the screen or to the shape; what makes paints equal (Q7)

**Conclusion: in the renderer a paint is always fixed to the surface.
Its origin and map do not follow the instance's offset (R50 already
says so for the origin). Tying a paint to a shape is the layer above's
work: each frame it writes the map that goes with the shape's
transform.**

- **Fixed to the shape:** the layer composes the paint's own placement
  with the inverse of the shape's transform and rounds to the six
  integers by one stated function (pure, in `spinext-core`, nearest).
  A whole-pixel move changes only the origin, so values move with the
  shape exactly. Cost: a 2 × 2 inverse and 64 bytes a paint a frame,
  on the CPU [I].
- **Fixed to the screen:** the same rows frame after frame while the
  shape moves under them. This is the case OQ-69 can exploit: interior
  tiles keep their pixels.
- **Equal paints, for a later comparison (OQ-69, parked by D-133).**
  Two uses draw alike when image, source rectangle, origin, kind, map,
  the opaque word and the coverage colour are equal and the texels in
  the rectangle are unchanged. The comparison is on `spinext-core`'s
  values, never on pool addresses. This design asks one thing of the
  content version design/028 defines: that it can say *where* an image
  changed, so that an upload of one ramp does not change every other
  ramp of the atlas. The ramp cache's rule (a row in use is never
  rewritten) covers gradients without it.
- **`crates/render`** takes paints in surface coordinates too. Which
  is the default in a client API is left to that API's design; the
  pick there would be the shape, since SVG, CSS and Lottie mean that
  (memory).

### 6. HDR and wide colour (OQ-70): what must stay open

Nothing here adds a format. Six things are kept so that none is closed:

1. **Position and colour are separate steps.** (Pu, Pv) knows nothing
   of channel depth or colour space; every implementation keeps it a
   function of its own. A deeper image kind reuses it whole.
2. **The 12 weight bits belong to 8-bit channels** (255·2^24 + 2^23
   fits 32 bits; 65535·2^24 does not). A 16-bit kind takes its own
   colour step, with 8-bit weights or two words. The row does not
   store the weight width.
3. **Depth is the image's (R49's kind), not the paint's.** A new image
   kind changes no paint or map row.
4. **A gradient in another space or range is a ramp of that image
   kind**; the rule names no space beyond R5.
5. **The cut of colour to alpha, and alpha read as 255, are said of
   R5's colour images**, not of paints. HDR colour may exceed its
   alpha.
6. **Dither is tied to an 8-bit target**; if adopted it is a bit a
   use, so a deeper target leaves it off. The gradient item of
   `crates/render` takes stops in that crate's colour type, not as
   bytes.

### 7. Behind the abstraction; Forma and Vello

- `crates/render`'s image capability becomes a set: plain, scaled
  (design/024), affine, linear, radial, sweep. A gradient item carries
  its kind, geometry and stops; the Spinext adapter calls the ramp
  writer; a renderer without a kind is never handed it.
- **Vello** has all of them in floats [R, GF section 7]: it can say
  yes, with no promise of equal bytes, as design/024 already says
  across renderers. **Forma** has linear and radial only (memory; its
  source was not read) and stays unmodified.

### 8. Assumed of Metal or of Apple GPUs (D-103)

| Assumption | On Vulkan and mobile GPUs |
|---|---|
| A 64-bit integer type in the kernel | `shaderInt64` is a checked feature of design/026 (Vulkan 1.3, D-135); about half of recent Android reports lack it (VF 3.1). Without it: the high word of a product (`umulExtended`, design/026's table) or four 16-bit multiplications, checked equal [C, GF] |
| The float root's rounding does not matter | true anywhere: the correction makes the floor exact [C, GF] |
| Integer division is affordable (sweep) | not known on any GPU [N] |
| Word loads from a buffer are as fast as texel loads | measured on one Apple GPU: no texture form more than 1.5% faster [M, `spinext/reports/image-probe.md`]; a tiler may differ |
| The larger form still compiles for 256 threads a group | `make_pipeline` panics if not [R, design/024 section 5]; the step stops |

Texel and row indices are clamped before every read (VF 3.7).

## Steps

Tests first (design/003); each step waits for the one before; a failed
must-pass stops for the owner. p0 is a probe on a branch off `spinext`,
never merged. p1 to p4 use no GPU and may run beside it. All follow
D-130's step.

| Step | Does | Must pass |
|---|---|---|
| p0 | Probe: the rule in a copy of `composite`. Full-screen opaque frames at 1280 × 800 and 2048 × 2048: a fill; an image at m = 0; the same image under the identity map, and at 30° and 1.37 times; linear at K = 2 and 256; radial; sweep. The paints form forced onto Paris and Tiger without paints. Composite GPU time, 16 runs, alternated | bytes equal to a Python reference; each ratio with its interval |
| p1 | The `SPEC.md` text from sections 1 and 2; the prototype; a new fixture | the narrow map gives R50's bytes; every existing fixture byte-identical; the text goes to the owner (Q9) |
| p2 | `spinext-core`: the map type, `Frame::maps`, validation and its errors, the rounding function; a conformance check for maps with its own entry point, outside `Check::ALL` | every existing test unchanged but for the `Frame` literals; the new check fails on every renderer only for want of maps |
| p3 | `cpu`; `COUNTERS.md`'s sentence | the new check clean; no existing golden changes |
| p4 | `simd` | byte-equal to `cpu`, tile sizes 4, 8, 16 |
| p5 | `metal` and its model: map rows, the paints form. The check joins `Check::ALL`; goldens in a file of their own | clean on all four; both hashes of section 4; predictions 3 to 6 |
| p6 | The ramp writer and its cache; `crates/render`'s gradient item and capability set (after i6) | inside the damage equal to a full render; a ramp's error within section 3's figures |
| p7 | The report | fails if a prediction has no row |

**What p0 decides.** It returns to the owner before p5 if a linear
gradient pixel costs more than 1.5 times a fill's, if an image under
the identity map costs more than 1.5 times the same image at m = 0, or
if the forced paints form is above 1.05. Sweep is built in p5 only if
its pixel is within 3 times a fill's; otherwise it waits (Q3). The
three figures are yardsticks with no measurement behind them [I]. GPU
time at a timing gate [I]: p0 about 20 minutes, p5 about 15.

**Q8, where a map travels.** `Paint` has 67 literals in the crates,
most of them in tests and the test kit, and `paints:` appears 18 times
[C, a count over the sources]. Picked: a second list, `Frame::maps`, each entry naming an
instance that has a paint. `Paint` and its literals are untouched;
each `Frame` literal gains one line.

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | `cpu`, `simd`, `metal` and the model give equal bytes on every frame with maps, every kind, both image kinds, tile sizes 4, 8, 16, full and damaged | a byte differs |
| 2 | The narrow map gives R50's bytes at every m (design/024's prediction 10) | a byte differs |
| 3 | No existing golden, fixture or counter changes; both stripped hashes hold; no `frame_wall` or composite row of a frame without maps is established slower | a hash differs, or a row is slower in two comparisons (D-66) |
| 4 | The paints form on frames without maps: composite within 1.05 [I] | above: tiles are split |
| 5 | A frame's dispatch count does not depend on its maps or ramps, beyond the one for a command buffer's uploads | a counter shows one more |
| 6 | A full-screen opaque linear gradient costs at most 1.5 times a fill's composite time [I] | above: stops for the owner |
| 7 | Two stops, any length and angle on surfaces to 8192: within 0.6 level of the ideal gradient | a pixel is further |

## Testing plan

- **Conformance:** the new check, frames with maps against `cpu`: each
  kind; maps at the limits; the narrow map against R50; a ramp against
  the same texels as a taller image; coverage images; atlas neighbours
  that differ; the root at perfect squares and beside them; the angle
  on the axes and at the seam; the new errors in their order.
- **Properties:** whole-pixel moves; opaque in, opaque out; a constant
  image gives a constant; monotone along a ramp interval.
- **`metal`:** the three forms on one frame give equal bytes where
  each applies; a frame that gains its first map between two renders.
- **Ramp writer:** against stops in rationals; cache rows never
  rewritten while used.

## Portability notes

Core-portable: nothing new. Prototype-only: maps and gradients.
`spinext-core` gains no graphics dependency; no Vello type leaves
`crates/render`; Forma is not modified and no lighting or shadow logic
enters the renderer.

## Alternatives considered

- **Gradient kinds evaluated from stops in the kernel:** a search a
  pixel that grows with stops, a stop table, a second set of rules;
  exact for uneven stops. Lost to ramps on machinery (GF section 3);
  kept possible as a later kind.
- **A hardware sampler for the wide item:** not specified to the bit;
  design/024 section 6 rules it out as a second rule beside R50.
- **One-word arithmetic:** half the products; 0.38 px of position
  error [C, GF].
- **The renderer composes the map with the instance's offset:** covers
  translation only, and makes a paint depend on the raster, which
  design/024 section 6 item 1 forbids.
- **Fields on `Paint`, or `Paint` as an enum:** 67 literals change.

## Open questions introduced

Numbered when recorded in `plan/open-questions.md`.

- **Who makes reduced copies of an image**, and whether R49 gains
  levels (OQ-25's proposed split; the cache of derived images it
  shares with blur).
- **The kinds left out** (section 2's last point): which content asks
  for which first.

## Questions for the owner

**Q1. One rule or two.** (a) A map on design/024's paint; gradients
are ramps (pick): one filter, one set of tests, uploads and the opaque
skip for nothing. (b) Gradients as kinds of their own, from stops:
exact for uneven stops; a second rule and a stop table.

**Q2. Arithmetic.** (a) Two words (pick): position within 1/6000 of a
texel; four wide products a pixel for an image. (b) One word: half the
products; images up to 0.38 px out of place.

**Q3. Kinds built first.** (a) Image and linear, then radial, then
sweep if p0's figure allows (pick). (b) Image and linear only. (c)
Also repeat, mirror and the two-circle kind now: more rule text before
any content asks.

**Q4. Dither.** (a) None; decided by eye later; a bit kept (pick).
(b) An ordered 8 × 8 matrix now: less banding on long dark gradients;
bytes depend on the origin modulo 8.

**Q5. Uneven stops.** (a) Resampled into an even ramp (pick): within a
level on a grid, worse for stops closer than a texel. (b) A stop-table
kind in the first build.

**Q6. Shrinking.** (a) Bilinear only; the client supplies a copy
within a factor of two (pick). (b) Levels in R49 and a rule that
blends two of them: eight loads a pixel and a second image rule now.

**Q7. Screen or shape.** (a) The renderer and `crates/render` take
surface coordinates; the layer above ties a paint to a shape; the
client default waits for the client API (pick). (b) A flag on the
paint that the renderer honours: translation only, and a second
meaning of "origin".

**Q8. The map in Rust.** (a) `Frame::maps` (pick). (b) Fields on
`Paint`: 67 literals. (c) An enum.

**Q9. The `SPEC.md` text.** (a) Written in p1 from the cores of
sections 1 and 2, checked by the prototype, shown to the owner before
anything merges into `spinext` (pick): the angle's text cannot be
written before its checks. (b) The full text added to this document
and approved first: p1 waits for a second round here.

## What approval covers

This design with its picks; probe p0 and steps p1 to p7 in order, each
on its must-pass; about 35 minutes of GPU time at timing gates. The
protected files that change, and no others:

- `spinext/SPEC.md` (the rules the header names), with the text shown
  before a merge (Q9); the prototype and a new fixture under
  `spinext/spec-check/`, none altered.
- `spinext/COUNTERS.md`: the placed-tiles sentence.
- `spinext-testkit/src/conformance.rs` (a new check, later in `ALL`),
  `fixtures.rs`, `generate.rs`, `goldens.rs`, and a new goldens file;
  `goldens.txt` and `goldens-flat.txt` untouched.
- The tests that run the new check and goldens:
  `tests/conformance.rs` and `tests/goldens.rs` of `spinext-cpu` and
  `spinext-simd`, `spinext-testkit/tests/conformance.rs`,
  `spinext-metal/tests/gpu_render.rs`, `tests/model_conformance.rs`,
  `tests/model_goldens.rs`.
- One line in each `Frame` literal of the tests (Q8).

Not covered: a client API; design/028's content; reduction levels;
the kinds left out; dither; any HDR format; any change to `place`,
`segment`, the sort, R50's bytes or a golden already recorded.

## Not known

- Any time, on any GPU, for any kind; whether three forms are enough.
- Design/024's predictions 4 and 9 as measured in its step i5: the
  report (i7) is not written, and the figures were not found.
- The angle's coefficients and range reduction as rule text.
- How a 64-bit product, a division and the root's corrections cost on
  Mali and Adreno; `umulExtended` there (VF's unknown row).
- How common uneven stops are in real content.
- Forma's gradient code; whether MSL's 64-bit product is one
  instruction on an Apple GPU.

## Appendix. Checks made here

On the CPU, in Python, seeded, in a scratch directory, not committed;
step p1 commits their like. Every assertion held.

- **Narrow against the map:** 48,000 pixels, m = 0 to 8, images of 1
  to 5 by 1 to 4 texels with bytes 0, 255 and mixed, origins −50 to
  49, pixels to S + 2 outside the footprint; equal bytes; largest
  intermediate 4,286,578,688.
- **Position:** 3,000 maps, scale 1/16 to 64 px a texel, any angle,
  origins on a surface of 8192, 24,000 pixels, against rationals:
  worst 0.65 unit; |U| to 2^45.1.
- **Stops on a grid:** stops 0, 0.3, 1 at K = 11, 64, 101, 256; 20,001
  samples each: 0.91, 1.66, 0.97, 2.0 levels.
- **Radial:** 300 gradients, radii 2 to 5,200 px, 18,000 pixels a
  ramp, K = 2 and K = 256, against floats: 0.58 and 0.53 level.

Not checked here: sweep (GF's check is cited); any frame, kernel or
timing; a map on a coverage image; maps at the limits of A and C.
