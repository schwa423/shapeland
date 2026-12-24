# Findings: gradients in Spinext

Status: Findings (2026-12-22)
Charter: [spinext-gradients.md](spinext-gradients.md) · Basis: OQ-25,
OQ-26, OQ-52, OQ-62, D-103, design/023, design/024 · Feeds: the design
of the wide image item and of a gradient paint

Marks: [M] measured here or in the document named; [R] read in the
source named; [C] computed or checked here (Appendix); [I] inferred;
"(memory)" recalled and not looked up. SKIA, FLUTTER and VELLO are
local checkouts of Skia (Graphite), Flutter (Impeller) and Vello
(the compute renderer and the sparse-strips crates). SPEC is
`spinext/SPEC.md`; VF is
`research/spinext-vulkan-feasibility-findings.md`. No kernel was built
or timed and the web was not read: every speed statement below is a
count of operations or an inference, and says so.

## Summary

**Can gradients be exact?** Yes, every kind. A gradient is two steps:
a number t for the pixel, then a colour for t. Both can be written in
integers, so `cpu`, `simd` and `metal` agree byte for byte with no
tolerance in any conformance check and no budget under OQ-62. Linear
needs two wide multiplications; radial adds a square root, which is
exact as "the largest integer whose square fits" however a GPU's own
square root rounds [C]; sweep adds one division and a short
polynomial that the rule itself defines [C]. "Exact" means the three
implementations agree. How close the bytes are to the ideal gradient
is a separate matter: within 0.55 of a level for linear and radial
with two stops [C].

**Can they be fast?** Probably, and it is not measured. A linear
gradient pixel does less work than an image pixel at m ≥ 1 of
design/024: two loads against four, two four-channel multiplications
against four [C, a count]. The cost falls only where the source colour
is formed, in `composite` or in design/023's blend. Keys, the sort,
`place` and the opaque skip do not change, and an opaque gradient
hides what an opaque fill hides.

**Does anything approved close a door?** No. design/023 does not touch
paints. design/024 already says the paint is a function of the surface
pixel, that a paint row carries its kind, and that the cut to the
footprint belongs to the narrow kind alone. Three small things keep
the door wide, none of them a change to an approved rule's meaning
(section 6): one phrase in R37's added sentence; a paint kind read by
a switch with spare values; and kernel forms held as a short ladder,
not as "plain or image".

**The finding that matters most:** the colour step of a gradient is
design/024's filter in one dimension. A linear gradient with the edge
colours repeated is, byte for byte, a wide image item drawn from an
image K texels wide and one texel high [C]. So the wide item (D-111,
design/024 section 6) and gradients should be one design with one
coordinate rule, not two rules side by side. Ramps are then ordinary
images in the pool: uploads, the paint's opaque flag and R46 come for
nothing.

**What to do next.**
1. Let design/023 and design/024 go ahead as approved; carry section
   6's three notes into steps i1 and i5.
2. After i5 reports prediction 4 (the image form on frames without
   images) write one design for the wide item and the gradient paint:
   linear and radial first, sweep and the two-circle kind left as
   kinds the row can name later.
3. Before that design, a probe like i0 with gradient frames (section
   9): it is the only way to know the speed.
4. Three choices for the owner in that design: dither or not (section
   2); whether uneven stops get a kind of their own or are resampled
   (section 3); two-word arithmetic or a narrower one-word form
   (section 2).

| Charter question | Pick | Section |
|---|---|---|
| 1 Kinds | linear and radial first, edge colour repeated; ramps of evenly spaced texels | 1 |
| 2 Exactness | exact, in integers, for every kind; no tolerance, no budget; the seam, if one is ever wanted, is the ramp position P | 2 |
| 3 Evaluation | a ramp that is an image in design/024's pool; two texels for two stops | 3 |
| 4 Where the cost falls | in the blend only; opaque is said by the paint, not by the ramp image | 4 |
| 5 Frames with no gradient | marked blocks and the stripped-source hash, as design/024; at most three forms | 5 |
| 6 A door closed | none; three notes | 6 |
| 7 Others | all use floats and a tolerance; most bake ramps | 7 |
| 8 Soft shadows | a rectangle's shadow fits the same lookup; a rounded one does not yet | 8 |

## 1. Kinds, spread modes and stop counts

| Kind | t at a point | Who has it |
|---|---|---|
| Linear | distance along a line | all |
| Radial | distance from a centre, after an affine map (so ellipses) | all |
| Two circles (focal) | a square root and, in one case, a division | SVG's focal point (memory); Skia, Flutter, Vello [R] |
| Sweep (conic) | angle about a centre | Skia, Flutter, Vello [R]; CSS, Android, not SVG (memory) |

- **Spread.** Repeat the edge colour (pad), repeat, mirror; Skia and
  Flutter add decal, transparent outside [R, SKIA
  `sksl_graphite_frag.sksl` `$tile_grad`; FLUTTER
  `linear_gradient_uniform_fill.frag`]. Pad is the default everywhere
  (memory).
- **Stops, measured on one small set.** SKIA's resources hold 187
  Lottie animation files with 78 gradient fills: 57 linear, 21 radial;
  stop counts 2 (8 fills), 3 (19), 5 (17), 7 (8), 9 (22), 13 (4) [M,
  a script over the files]. They are test files, not a census, and
  whether their stops are evenly spaced was not counted. Its 14 SVG
  files hold no gradient [M].
- **Other sources, not measured.** Android's drawable XML takes two
  or three colours; CSS hard stops are common for stripes (memory).
  FLUTTER's uniform path allows 256 stops; Graphite keeps 4 or 8 in
  uniforms before a texture or buffer [R, FLUTTER
  `gradient_generator.h`; SKIA `sksl_graphite_frag.sksl`].
- **Pick [I].** Linear and radial with pad cover most of what a UI
  draws. Sweep and the two-circle kind are definable (section 2) and
  can wait. Repeat and mirror need a remainder by the ramp's length a
  pixel; cheap when the length is a power of two, otherwise a
  division.

## 2. Exactness

**Conclusion: every kind is exact in integers. The rule fixes the
function, as R50 does, so an approximation inside it (the arctangent)
is part of the definition and not a tolerance.**

A sketch, not proposed text. w = 12 weight bits, the most that keeps
design/024's two-dimensional form inside 32 bits (255·2^24 + 2^23 =
4,286,578,688 [C]).

**The colour step (all kinds).** A ramp is K ≥ 2 texels. P is t in
units of 1/4096 texel, clamped to 0..(K − 1)·4096. i = ⌊P / 4096⌋,
f = P − 4096·i, and for each byte c

    p_c = ⌊((4096 − f)·t_c(i) + f·t_c(min(i + 1, K − 1)) + 2048) / 4096⌋

- It is R50 with the vertical weight gone: on a K × 1 image the
  two-dimensional form with 12-bit weights gives the same byte for
  every vertical weight, 40,000 random cases [C]. Largest
  intermediate 1,046,528 [C].
- Premultiplied in, premultiplied out; opaque in, opaque out; a whole
  P gives the texel; monotone along an interval [C].

**Linear.** n = 2·(x − ax) + 1, m = 2·(y − ay) + 1, as R50.
U = A·n + B·m + C exactly, P = ⌊U / 2^e⌋. The caller turns its two
points into A, B, C, e by a stated rounding, as R19b's G5 does.

| Form | A, B | U | Worst error against the real gradient, two stops, surfaces to 8192 [C] |
|---|---|---|---|
| i, two words | below 2^31 | to 2^45.3 seen | 0.54 level; position 0.000006 px |
| ii, one word | below 2^15, origin on the surface | below 2^31 | 0.87 level; position 0.38 px |

- Form i needs the high word of a 32-bit product. From 16-bit halves
  it is four multiplications in 32-bit words, checked equal to the
  exact product on every sampled pixel [C]. `mulhi` is in Metal
  (memory); VF's table has it unknown on every Android part. No
  64-bit integer type is needed, which about half of recent Android
  reports lack (VF 3.1).
- The floor is 0.5 for the rounding plus 255/4096 = 0.06 for P's
  step; form ii adds what its narrow slope costs far from the origin.
- A whole-pixel move of the origin moves the values (P9's analogue):
  U depends on x − ax and y − ay only.

**Radial.** Two affine rows give (u, v) in units of radius/2^14;
t = ⌊√(u² + v²)⌋, saturated when |u| or |v| reaches 2^15; P from t by
a shift (or one multiplication for an inner radius). Worst error 0.55
level over 18,000 pixels, radii 2 to 5,200 px [C].

- **What the square root costs.** The rule says "floor of the exact
  root". An implementation may start from the GPU's float square root
  and correct it by comparing squares: with the start off by up to 2
  either way, at most 3 corrections gave the exact floor on 65,327
  values, each perfect square and its neighbours among them, wholly in
  32-bit words [C]. Vulkan allows a float square root a few units in
  the last place (memory); the correction makes that harmless.

**Sweep.** t is the angle in 1/65536 turn: fold to one octant, one
integer division q = ⌊min·2^15 / max⌋, a degree-9 odd polynomial in
q with integer coefficients, unfold. In 32-bit words throughout, worst
error against the true angle 2.04 units (2^−15 turn, 0.4 px on a
circle of radius 2,000 px) over 60,000 points [C]. The integer
polynomial is the definition, so implementations cannot differ.
Integer division in a kernel is the cost that is not known [I].

**Two circles.** Skia's reduction, which Vello copies [R, VELLO
`vello_common/src/encode.rs`, comment at its radial case], gives
three cases: a plain radial; a square root and a multiplication; and,
with the focal point on the circle, a division. Each is integer
arithmetic of the kinds above [I]; not checked here. Where the
gradient is undefined the pixel is transparent, so such a paint is
never opaque [R, same file, `has_undefined`].

**Under OQ-62 (a budget of differing pixels a pipeline part).**

- **No kind needs a budget.** Linear, radial and sweep are exact
  above [C]; the two-circle kind by the same means [I]. The square
  root and the arctangent are hard only if the rule is "the true
  function, correctly rounded"; stated as an integer function they
  are ordinary.
- **Where a budget would buy something:** only if a probe shows the
  integer division of the sweep, or the root's corrections, too slow
  on some GPU, and a float form is wanted there.
- **The seam.** P, the ramp position, one integer a pixel and paint.
  A loose part computes P; the colour step, R38 and R39 after it stay
  exact when fed a captured P. It is a narrower seam than the paint's
  bytes, and it sits beside coverage bytes, OQ-62's natural seam: a
  pixel's source colour has two inputs, coverage and P.
- **What budget a float t would need [I, not checked].** P off by one
  unit moves a byte of p by at most one level, whatever the ramp
  (adjacent texels differ by at most 255, a unit is 1/4096 of that).
  Float linear t in 32 bits is off by a unit or less, so: pixels off
  by 1 only, a small share of the gradient's pixels (those whose value
  lies within the error of a rounding boundary). A device arctangent
  off by 2^−12 turn on a ramp of 256 texels is 16 units of P: off by
  1 on a smooth ramp, off by up to 16 levels on the few pixels along
  a hard stop. So the histogram is "many by 1" for smooth ramps and
  "a line of pixels by more" for steep ones, and the second is a
  cluster, which OQ-62 asks about.
- **After the seam** a difference of d levels in p reaches the target
  as at most d: R38 and R39 scale it by factors of at most 1 and round
  once each [I].
- **Kept exact whatever the budget:** one backend against itself, a
  moved origin against the moved values, damage against full.

**Colour, premultiplication, banding, dither.**

- Ramp texels are R5's bytes: sRGB-encoded, premultiplied. Blending
  between texels is on those bytes, as all of SPEC section 6 is.
- **Which interpolation.** Between two texels the rule is
  premultiplied interpolation, CSS's (memory). SVG, Skia's default
  and Impeller interpolate straight colours and premultiply after [R,
  FLUTTER `linear_gradient_uniform_fill.frag`: `mix` then
  `IPPremultiply`; the others from memory]. The two differ only where
  alpha changes along the gradient. The straight form is a curve in
  premultiplied bytes; a ramp of 17 texels holds it within a quarter
  level [C, by hand: error ≤ Δc·Δa / (1020·(K − 1)²)]. Linear-light
  or Oklab interpolation is likewise the ramp writer's choice, not the
  rule's.
- **Banding** is the 8-bit target's: a ramp from 0 to 255 over 2,000
  px has bands 8 px wide whatever the rule.
- **Dither can be exact.** Replace the rounding term 2048 by a term
  from an 8 × 8 ordered matrix, indexed by (x − ax, y − ay) so that a
  whole-pixel move still moves the values. Checked: a value that is
  already a whole level is unchanged, outputs differ by at most one
  level, and the mean over a cell is within 1/128 level of the exact
  value [C]. It needs R50's last step (colour bytes cut to alpha).
  Impeller and Graphite both dither gradients with such a matrix [R,
  FLUTTER `dithering.glsl`; SKIA `sk_dither`, `PaintParams.cpp`
  `should_dither`]. Dither is lost where coverage or opacity is below
  255, since R38 rounds again. Whether to have it is the owner's: it
  costs no time and makes a gradient's bytes depend on its origin
  modulo 8.

## 3. Evaluation: stops a pixel, a ramp in a buffer, a ramp as an image

**Conclusion: a ramp that is an R49 colour image (a row of an atlas
image, named by a source rectangle one texel high). Two stops are a
ramp of two texels.**

| | From stops a pixel | Ramp, evenly spaced, as an image (pick) |
|---|---|---|
| Work a pixel | a search over the stops, then one blend | two loads, one blend; none of it grows with stops |
| Two stops | no load beyond the row | K = 2: exact to the rounding |
| Evenly spaced stops | exact | K = the stop count: 0.55 level on 9 stops [C] |
| Uneven stops | exact | resampled: K must be near 1/(smallest gap) |
| Hard stops | a sharp, aliased edge | a blend one texel wide |
| Memory | 2 words a stop | 4 bytes a texel: 1 KB at K = 256, 1 MB for 1,000 such |
| Animated stops | rewrite the stops | upload K texels; design/024's uploads are one dispatch a command buffer |
| New machinery | a stop table, a loop with a bound | none: the pool, the upload kernel, the paint's opaque flag |

A ramp in a buffer of its own differs from the pick only in being a
second pool.

- **Resampling uneven stops, measured against the stops [C].** Three
  stops at 0, 0.3, 1: worst error 1.66 levels at K = 64, 1.96 at 256,
  0.91 at 1,024, 0.60 at 4,096. Nine stops at random offsets, smallest
  gap 0.0012: 33 levels at K = 256, 11 at 1,024, 2.1 at 4,096. So an
  even ramp is right for even stops and poor for close ones.
- **If uneven stops matter**, a second ramp kind keeps one texel a
  stop plus a row of offsets and reciprocal gaps, searched in at most
  log2 K steps, as Graphite does above 8 stops [R, SKIA
  `$colorize_grad_buf`]. All integers; a kind the row can name later.
- **Two colours in the paint row** (no load at all) is a further
  kind if loads prove dear: kind, two colours, A, B, C in two words
  and e are eight words, which is the 32-byte row [C].
## 4. Where the cost falls

**Conclusion: in the last kernel only, for keys that have the paint.
Nothing before it reads a ramp.**

| Stage | Changes for a gradient |
|---|---|
| Rasters, pieces, the piece sort, the pool | nothing: the shape is a raster |
| Keys, the key sort, `segment` | nothing: a key is still (instance, tile) |
| `place` and its solid test | nothing: it reads the alpha of the instance's colour word, which the CPU sets to 255 for an opaque paint, as design/024 section 3 does for images [R, `place.metal` `solid_mark`] |
| `composite`, or design/023's blend | the source colour of R38 comes from the paint |
| Damage | nothing: the value depends on the pixel alone; the caller damages what a changed ramp touches |

- **What an opaque gradient may hide:** exactly what an opaque fill
  hides (R41), where the raster's coverage is 255 over the tile, the
  opacity is 255, the paint is opaque (R50), the spread is not decal
  and the kind is defined everywhere. The flag is meaning, as in
  design/024's Q5: it forces alpha to 255. Vello's sparse strips make
  the same test on the CPU [R, VELLO `encode.rs`
  `may_have_transparency`; `vello_cpu` `bucketer.rs`].
- **Work a pixel, counted from the formulas [C].** "Wide" is a 32 × 32
  product with its high word. Every row then goes through R38 and R39
  as a fill does.

| Paint | Loads | Multiplications before R38 |
|---|---|---|
| One colour | 0 | none |
| Image, m = 0 | 1 | none |
| Image, m ≥ 1 | 4 | 4 for weights, 4 of four channels |
| Linear, ramp | 2 | 2 wide, 2 of four channels |
| Radial, ramp | 2 | 4 wide, 2 squares, the root's corrections, 2 of four channels |
| Sweep, ramp | 2 | 4 wide, 1 division, 7, 2 of four channels |

- **Present path and per-tile path.** Both form the source colour in
  the same place (design/024 section 5, last point), so the paint's
  work is the same in each. The per-tile blend does less a key (a
  byte read where `composite` walks entries), so a paint is a larger
  share of it [I]. No rule of design/023 reads a colour.
## 5. Frames with no gradient

**Conclusion: the same proof as design/024 section 5, with one more
set of marked blocks. Two forms may stay enough; three at most.**

- Gradient code sits between markers of its own; the plain form's
  generated source, stripped of marked blocks, keeps its hash. A frame
  with no paint runs the plain form and pays nothing.
- **How many forms.** Not one a combination of kinds. A ladder: plain;
  paints without division (image, linear, radial); everything. A key
  without a paint meets one test in any of them, and a kind's code
  costs a frame that does not use it only the size of the kernel and
  its live values. Prediction 4 of design/024 measures exactly that
  for the image blocks; the same run with gradient blocks added says
  whether the second and third rungs are one [I].
## 6. Does anything approved close a door?

**Conclusion: no. Three notes, each the smallest change that keeps
the door open; none alters a pixel or an approved pick.**

| Approved text or table | Risk | Smallest change |
|---|---|---|
| R37, added: "For an instance with a paint, the coverage is also 0 ... outside the paint's footprint" | read literally it cuts every future paint; a gradient has no footprint | "with a paint of R50's kind". R50 already says the cut belongs to this kind |
| Paint row, 32 bytes, "carries its kind" (design/024 section 6); `reserved0` holds its index | a kind field of one bit, or code that reads it as "coverage or colour" | at least 4 bits; the image form's paint code a switch on it; other kinds may be other tables |
| Two forms of `composite`, compiled in `Kernels::new` (section 5) | "plain or image" written as a boolean through the encoder | hold the form as a small index from the start |

Looked at and found open:

- **R14, "at most one paint an instance".** A gradient is that one
  paint. It rules out a gradient seen through a coverage image
  (gradient text from a glyph atlas; from glyph rasters it is fine).
  A limit to remember, not a closed door.
- **Opaque is said by the paint (R50), not by the image:** opaque and
  translucent ramps can share an atlas image. **R50's source rectangle
  and clamp** are what a ramp row in an atlas needs.
- **The narrow item cannot itself draw a gradient,** even an upright
  one: a ramp one texel high enlarged by S has a footprint S pixels
  high [C, from R50]. It is why the wide rule is the place.
- **R5** (sRGB bytes) is the web's default gradient space (memory);
  other spaces are the ramp writer's.
- **design/023.** Slots hold coverage; the solid mark is about
  coverage and the instance's alpha. A later shortcut "a solid tile
  is one colour, fill it" would have to test for a paint; none is in
  the design.

## 7. How others do it

| | Where t is computed | Colour from t | Exact across devices |
|---|---|---|---|
| VELLO, compute | float in the fine shader; arctangent by a degree-7 polynomial | 512-texel ramp, nearest texel | no |
| VELLO, sparse strips | float, CPU and fragment shader; same polynomial | ramp of 256 to 4,096, in a texture | no |
| SKIA Graphite | float in the fragment shader; `atan` of the device | stops in uniforms (4 or 8), else a texture or buffer searched by halving; then dither | no |
| FLUTTER Impeller | float, `mediump` with `highp` for position | stops in a buffer or uniforms (to 256, scanned), or a ramp texture; a two-colour linear case through vertex colours; dither | no |
| Rive | float | ramp texture, 512 wide [R, `research/rive-renderer.md`] | no |
| Forma | float a pixel on the CPU; linear and radial only (memory, no source read) | from stops | one CPU |
| Spinel | a linear opcode defined and disabled [R, `research/spinel-styling.md` section 7] | | |

[R] for the first four rows: VELLO `fine.wgsl`, `render.wesl`,
`ramp_cache.rs`, `encode.rs`; SKIA `sksl_graphite_frag.sksl`; FLUTTER
`entity/shaders/gradients/`, `linear_gradient_contents.cc`.

- **None is exact, and two show why floats are hard here.** Graphite
  carries workarounds for devices whose `atan` of two arguments is
  wrong and for a compiler that merges `floor` and `abs`, and adds a
  small constant so that pixels of one row choose the same stop [R,
  SKIA `sksl_graphite_frag.sksl`]. Vello's hybrid shader snaps small
  coordinates to zero at the sweep's seam [R, VELLO `render.wesl`].
  An integer rule has none of these cases.
- **Vulkan and mobile GPUs (D-103).** The sketch needs 32-bit
  integer multiply, shift and compare, which every stage uses; the
  high word of a product (unknown on Android in VF; the fallback is
  four multiplications); for sweep, a division. Ramp indices are
  clamped before the read (VF 3.7). Float precision qualifiers do
  not enter. Nothing here is measured on any GPU.

## 8. Soft shadows as a gradient-like paint (OQ-52)

A closed-form coverage is a paint whose value is one byte, which R38
already has for coverage images. For a **rectangle** the Gaussian
shadow separates: coverage = (E(x − x0) − E(x − x1))·(E(y − y0) −
E(y − y1)), E the integral of the Gaussian. With E held as a
one-channel ramp, that is four lookups of section 2's colour step and
two multiplications, exact, with no target and no pass: tier 0 gets
"no target" back for rectangular casters [I, not checked]. A
**rounded rectangle** does not separate; Vello has a paint for it [R,
VELLO `vello_common/src/blurred_rounded_rect.rs`; never opaque, per
`encode.rs`], a float approximation with a power and an error
function (memory). An integer rule for it would have to define those
functions, as section 2 does the arctangent; until someone does, a
rounded shadow stays design/022's image, or is the first paint to ask
for a budget under OQ-62. Either way it is one more paint kind, which
section 6's switch allows.

## 9. Measurements that would settle what is left

1. **Speed, on the Apple GPU:** a probe after i0's model. Full-screen
   opaque frames at 1280 × 800 and 2048 × 2048: a fill; a linear
   gradient at K = 2 and K = 256; a radial; a sweep; beside
   design/024's image at m = 0 and m = 3. Composite time, 16 runs,
   alternated. A yardstick in the style of prediction 9: a linear
   gradient pixel at most 1.5 times a fill's.
2. **The larger kernel:** prediction 4's run repeated with gradient
   blocks in the form, on frames that use none. It decides the ladder
   of section 5.
3. **The root and the division:** the float start with corrections
   against a pure integer root; the integer division of the sweep.
   Both again on a Mali and an Adreno when a port exists. Only a bad
   figure here would bring OQ-62's budget into gradients.
4. **`mulhi` on Android:** VF's unknown row. Decides form i's cost
   there.
5. **Content:** stop counts and whether stops are even, on real SVG
   icon sets, Lottie files and design-tool exports. Decides whether
   the uneven-stop kind is in the first design.
6. **Dither by eye:** a dark gradient across 2,048 px on the target
   display, with and without. It costs no time either way.

## Not known

- Any time on any GPU, for any kind.
- Whether one form with every kind stays within design/024's 1.05.
- The two-circle kind's integer statement and its error: not written
  or checked.
- Repeat and mirror with a ramp length that is not a power of two.
- The histogram a float t would give: reasoned in section 2, not run.
- Stop statistics beyond one set of test files.
- Forma's gradient code was not read.

## Appendix. Checks

On the CPU, in Python, seeded, in a scratch directory, not committed;
a design would commit their like. Every assertion held.

- **Colour step:** 40,000 cases, K from 2 to 256, P to one texel
  outside the ramp; monotone on 2,000 intervals.
- **Linear:** 400 gradients a form, lengths 1 to 10,400 px, any
  angle, surfaces of 256, 2,048 and 8,192, 24,000 pixels a form,
  against the gradient in rationals.
- **Square root:** 65,327 values times five starts. **Radial:** 300
  gradients, 18,000 pixels, against floats. **Arctangent:** 60,000
  points, coordinates to 2^23, coefficients of Abramowitz and Stegun
  4.4.47 (memory) scaled to 2^18 a turn, every product below 2^31.
- **Dither:** 3,000 values over a cell. **Uneven stops:** 20,001
  samples of t a case. **Lottie:** every `.json` under SKIA's
  resources that parses, fills and strokes of gradient type.

Not checked: any frame, any kernel, any timing, R38 and R39 after the
paint (unchanged from design/024's checks).
