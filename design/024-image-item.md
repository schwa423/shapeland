# 024 — An image item for the renderer abstraction and for Spinext
Status: Draft
Answers: OQ-51. Answers in part OQ-25 (images; gradients stay open)
and OQ-53 (the image word of a renderer's capabilities). Basis: D-111,
design/022 section 2 (call B), step e3. Would amend, in steps this
draft asks approval for: `spinext/SPEC.md` (R7, R12, R14, R16, R37,
R38, R41, R44's note, R46, R47; new R49, R50, P7 to P9, example 9.11).
Raises OQ-57, OQ-58.

## Summary

**An image item is an instance whose colour is read from an image
instead of being one colour. Its shape is still a raster, so z-order,
groups, clips and damage are today's rules, unchanged. The colour at a
pixel is four texels combined with integer weights and rounded once:
`cpu`, `simd` and `metal` agree byte for byte at every enlargement 2^m,
m = 0 to 8. At m = 0 the colour is the texel itself, and an image drawn
with an opacity is exactly a group whose buffer was computed earlier
(R40 step 4). On `metal` images are regions of plain buffers, read as
words by the composite kernel: no texture, no sampler, no dispatch
more. A frame with no image runs today's kernel text. An image is
finished by queue order, never by a wait.**

What changes: `SPEC.md` gains two rules (image, paint), three
properties and an example, and R38 two lines; no rule of sections 3
to 5 or 7 changes. `spinext-core` gains three trait methods with
refusing defaults and one field on `Frame`; `cpu` and `simd` one
function each before the blend; `metal` an image pool, a table of
paints and a second compiled form of `composite` (`place`, `segment`,
the sort and the keys do not change); `crates/render` one item kind
and a three-valued capability.

What it costs [C unless marked]:
- A frame without images: nothing on the GPU by construction (the same
  kernel text); one length test on the CPU.
- A pixel of an image: 4 word reads, 16 multiplications a pixel in
  32-bit vectors, one shift. Its time is not known on any GPU.
- An item: one instance row as today (48 bytes) and one paint row (32
  bytes): 1.0 MB of paint rows for 32,000 cached glyphs.
- Nine struct literals of `Frame` gain a line, three of them in two
  test files.

Given up: hardware filtering; images as textures (a pass that works on
textures copies its result into the pool, on a miss only); any
reduction, rotation or fractional placement (the wide item, section
6); video.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 The item's shape | a raster, any shape, cut to the image's footprint | 1 |
| Q2 Exact or to a tolerance | exact: integer arithmetic in the kernel, one rounding | 4 |
| Q3 How `metal` holds images | regions of plain buffers (an image pool) | 3 |
| Q4 When an image is finished | by queue order; the renderer never waits for one | 2 |
| Q5 A texel that breaks R5; the opaque mark | clamped after filtering; the mark forces alpha 255 | 1 |
| Q6 Limits | m ≤ 8; sides ≤ 8192; 2^25 texels an image | 1 |
| Q7 Where a frame's paints travel in Rust | a field of `Frame`, keyed by instance | Steps |
| Q8 The `SPEC.md` text | approved here as step i1's contract | Steps |

## Terms

- **Texel**: one element of an image. **Colour image**: a texel is a
  colour of R5 (four bytes, premultiplied, sRGB-encoded). **Coverage
  image**: a texel is one byte, drawn with a colour.
- **Paint**: what an instance reads its colour from: an image, a
  source rectangle of its texels, an origin, an enlargement.
  **Footprint**: the surface pixels the source rectangle lands on.
- **Narrow item**: this design's, enlarged by S = 2^m only. **Wide
  item**: any position, scale and rotation (D-111).
- **Pool**: `metal`'s buffers holding texels. **Page**: one buffer of
  the pool. **Slot**: one of `metal`'s two sets of frame tables.
- Marks: [R] read in the source named; [C] computed or checked here
  ("Checks"); [I] inferred; [N] not known. "(memory)" is a figure
  recalled, not looked up. VF: `research/spinext-vulkan-feasibility-findings.md`
  by section. SPEC: `spinext/SPEC.md`.

## Context

- Spinext draws one colour an instance (SPEC R12, R38). design/022
  asks the renderer for one thing it lacks: an image drawn as an item
  in z-order, inside groups and clips, at a whole-pixel offset,
  enlarged by 2^m with linear filtering, with an opacity, or as one
  channel with a colour (its section 2, call B).
- `metal`'s composite kernel reads and writes storage buffers only;
  its target is a buffer of 32-bit words [R, `composite.metal`; VF
  3.9]. It is the hottest loop: one thread a pixel, a loop over the
  tile's keys.

## Goals / Non-goals

Goals: sections 1 to 9 and the steps, each settled or said open.
Non-goals: effects and their passes (design/022); gradients (OQ-25,
OQ-52); the wide item's own rule; any measurement off one Apple GPU.

## Design

### 1. What the item is

**Conclusion: a paint on an instance. Everything about where and in
what order it is drawn is already in SPEC; only "the instance colour"
of R38 changes.** The rules as SPEC would state them:

> **R49 (image).** An image is a grid of W_I × H_I texels, 1 ≤ W_I,
> H_I ≤ 8192, W_I·H_I ≤ 2^25, of one kind: *colour* (a texel is a
> colour, R5) or *coverage* (a texel is one byte, 0..255). A colour
> image may be marked *opaque*. A scene (R16) is a set of rasters, a
> set of images and one frame.
>
> **R50 (paint).** A paint is an image; a source rectangle [u0, u1) ×
> [v0, v1) of its texels, not empty and inside the image; an origin
> (ax, ay) of whole pixels, |ax|, |ay| ≤ 2^20; and m, 0 ≤ m ≤ 8, with
> S = 2^m. Its footprint is the surface pixels [ax, ax + S·(u1 − u0))
> × [ay, ay + S·(v1 − v0)). At surface pixel (x, y) let
> nx = 2·(x − ax) + 1 − S, i = ⌊nx / 2S⌋, wx = nx − 2S·i, and ny, j,
> wy likewise from y and ay. With clamp(k, n) = min(max(k, 0), n − 1):
> U0 = u0 + clamp(i, u1 − u0), U1 = u0 + clamp(i + 1, u1 − u0), and
> V0, V1 likewise. For each byte c of a texel t, the paint's value is
>
>     p_c = ⌊((2S − wx)·(2S − wy)·t_c(U0, V0) + wx·(2S − wy)·t_c(U1, V0)
>           + (2S − wx)·wy·t_c(U0, V1) + wx·wy·t_c(U1, V1) + 2S²) / 4S²⌋
>
> For a colour image marked opaque, p_a is then set to 255. For a
> colour image, p_r, p_g and p_b are then each lowered to p_a if
> above it.
>
> **R12, added.** An instance has a colour or a paint. With a paint of
> a coverage image it has both.
> **R37, added.** The coverage of an instance with a paint is 0 at
> every pixel outside the paint's footprint.
> **R38, added.** With a paint of a colour image: s = div255(cov·o),
> src = div255(p_c·s) for each channel. With a paint of a coverage
> image, p its one value: s = div255(div255(cov·p)·o), src =
> div255(c·s) for each channel c of the instance's colour.
> **R41, added.** Stopping below an instance with a paint is allowed
> only where its image is marked opaque (with cov = 255 and o = 255,
> src_a is then 255). No implementation may read a texel to decide it.
> **R44's note, added.** A pixel's value depends on the scene at that
> pixel and on at most four texels of each paint there. Texel (u, v)
> of a source rectangle is read only at pixels x with
> S·(u − u0) − S/2 ≤ x − ax < S·(u − u0) + 3S/2, and y likewise (at
> m = 0: its own pixel), and for a texel on the rectangle's edge out
> to the footprint's edge.

What the text gives, point by point:

- **Geometry (Q1).** The raster's coverage (R37), cut to the
  footprint and the clip rectangle. A rounded photograph is a rounded
  rectangle's raster with the paint; one surface-sized rectangle's
  raster serves every rectangular image (2 entries a row [I, R31]).
- **Offset and enlargement.** The origin is in surface coordinates
  and independent of the raster's offset. wx is the pixel centre's
  distance past texel i's centre in units of 1/2S texel: 0 at m = 0,
  odd otherwise, so no weight is zero and there is never a tie to
  break by position. It is linear filtering with the edge texel
  repeated ("clamp to edge"), rounded to nearest, ties up.
- **The source rectangle** is what makes an atlas safe: neighbours in
  the atlas are never read. An effect's output carries its one-texel
  margin (design/022 section 1, Bounds) inside the rectangle and is
  cut by the instance's clip rectangle.
- **Opacity** is the instance's. **One channel with a colour** is the
  coverage image: its value multiplies the coverage. A coverage image
  of 255 everywhere gives the same bytes as the plain instance [C].
- **z-order, groups, clips, damage:** R13, R15, R40, R43 to R45 and
  R48 as written. The caller damages the pixels
  that read a changed texel (the note above): the texel's own S × S
  pixels grown by S/2, which is design/022 section 5 step 3. The
  renderer cannot see a texel change and does not try.
- **What an opaque image may hide (Q5).** Only a marked image, and
  the mark is part of the meaning: it forces alpha to 255, so a wrong
  mark changes pixels in a defined way and never differently between
  implementations or between a full and a damaged render.
- **A texel with a channel above its alpha (Q5)** cannot be refused
  without reading every texel, some of which only the GPU has seen.
  The clamp makes every image valid input; R39 stays within 255 [C].
- **Limits (Q6).** m ≤ 8 covers a blur of sigma up to 1,023 px
  (design/022's m = ⌊log2(sigma / 2)⌋) and keeps every intermediate
  under 2^27 [C]. 2^25 texels is 128 MiB at four bytes, the least a
  Vulkan driver may allow one binding (VF 3.8). Errors (R7): an
  unknown image; a source rectangle empty or outside the image; m
  above 8; an origin out of range; a coverage paint without a colour
  that passes R5.

**Properties** (each proved in two lines from the formula, and
checked [C]):

- **P7 (texel copy).** At m = 0, inside the footprint, p is the texel
  (after the mark and the clamp). So an image of a render, drawn at
  m = 0 with opacity 255 where its raster's coverage is 255, gives
  src = the render's bytes.
- **P8 (an image is a group's buffer).** Let group g hold a frame's
  instances k..l, its subgroups' included, and let image I hold, at
  each texel, the buffer R40 gives g at that pixel (which is the
  frame of those instances and subgroups alone over the background
  (0, 0, 0, 0)). Replace g
  and its instances by one instance with paint I at m = 0, opacity
  o_g, and g's clip raster as its raster (or a covering rectangle).
  F is the same at every pixel where f_g ≠ 255. Reason: s =
  div255(cov·o) is f_g of R48, and src = div255(p·s) is t′ of R40
  step 4. Where f_g = 255 the group is passed through and a byte may
  differ (example 9.7). This is design/022's Q2 (a) on Spinext itself.
- **P9 (whole-pixel move).** Adding (k, l) to the origin moves the
  paint's values by (k, l): nx depends on x − ax only.

**The abstraction's text** (`crates/render`; no renderer type
crosses it):

- A renderer reports one of three: *none*; *plain* (a colour image,
  one texel a pixel, whole-pixel offset, no opacity or colour
  parameter); *scaled* (plain, and enlargement by 2^m with linear
  filtering, an opacity, coverage images with a colour).
- A scene item may be an image: image, source rectangle, origin, m,
  opacity, an optional colour, an optional shape. Where the renderer
  is plain the scene layer bakes opacity, colour and enlargement into
  a new image first; where it is none, effects fall back (design/022
  section 1).
- Promise of every renderer: the seam's own (design/002): pixels
  inside the damage equal a full render's. Not promised across
  renderers: equal bytes. Spinext alone promises R50's.

### 2. When an image is finished; who owns it

**Conclusion: the renderer owns the memory and the caller the
lifetime. An image holds whatever the commands committed before a
render, on the renderer's queue, left in it. Nothing waits (Q4).**

- **Three ways texels arrive.** An upload from CPU bytes (a new trait
  method). A render whose target is the image (`metal`: the in-place
  render with the image's region as its target buffer; the image is
  then exactly the frame's surface, W × H words, which is how the
  kernel indexes its target today [R, `composite.metal` line 461]).
  A pass outside the renderer, which reaches the region through a
  `metal`-only accessor, as design/022's GPU crate must.
- **O1, order.** A command buffer that writes an image is committed
  before the command buffer of any render that draws it. That is the
  whole rule. Metal runs one queue's command buffers in order and
  tracks buffer hazards [R, `renderer.rs`, `InPlace`'s comment: a
  later render "sees this one's pixels"].
- **O2.** A render may not draw the image it writes: an error.
- **O3, uploads.** Into an image no command buffer in flight names:
  written in place. Otherwise through a staging buffer and a copy in
  the caller's next command buffer, so O1 orders it. Never a wait.
- **Early chains (design/019)** rasterize fills into the raster pool
  and touch no image, so an early flush may land before or after an
  image's writer. T1, T2 and the early sets are per render call, and
  a frame that makes images is a sequence of render calls, each
  closing its own group [I: from design/019's Terms; not run].
- **Two frames in flight.** Frame N + 1 may rewrite, in place, an
  image frame N is still reading: its writer is queued behind N's
  reader. No copy and no second image is needed for that.
- **What does wait today.** Each render takes one of two slots, and a
  third render in flight waits for the oldest [R, `renderer.rs`,
  `SLOTS`, `render_in_place`'s comment]. A frame that makes k images
  by renders issues k + 1. Raising the count or batching renders into
  one slot is not designed here (OQ-57); prediction 6 states what
  holds without.
- **Release.** The id is unknown at once. The bytes are reused when
  every command buffer that named the image has completed, by the
  timeline's values, as a released raster's are (design/014).

### 3. How `metal` finds and reads a frame's images

**Conclusion: plain buffers (Q3). It is the only form that adds
nothing to what a Vulkan port must have, needs no conversion to be
exact, and lets a render write an image with the kernel as it is.**

| | Plain buffers (pick) | One atlas texture a kind | A texture array | An array of textures |
|---|---|---|---|---|
| Finding an image in the kernel | a row: page, base, stride | a rectangle in the atlas | a layer | an index into bound textures |
| Dispatches more a frame | 0 | 0 | 0 | 0 |
| A render writes an image | the target binding at an offset; no copy | a copy from the target buffer, an image a render | the same | the same |
| A pass outside reads or writes it | as a buffer; a pass built on textures copies in and out (OQ-58) | in place | in place | in place |
| Limit | a binding: 128 MiB on a Pixel 11, 2 GiB on a Pixel 9 (VF 3.8) | a side: 4,096 is the least Vulkan requires (memory); packing and eviction inside the renderer | one size for all layers; 256 layers the least (memory) | bound textures a stage: 16 the least without descriptor indexing (memory) |
| Reading bytes | words, as entries and the target are | an integer view of the format, or float and back | the same | the same |
| Filtering | 4 reads, R50's integers | the same; a sampler's weights are not specified to the bit (OQ-25) | the same | the same |
| Asks of Vulkan, Pixel 9 (Mali-G715) | nothing new | sampled images in compute; a view of another format | the same | descriptor indexing, non-uniform: not looked up for this device [N] |
| Asks of Vulkan, Pixel 11 (PowerVR CXTP) | pages under 128 MiB | the same as left | the same | the same [N] |

- **The pool.** A colour texel is one word, bytes r, g, b, a, as R6.
  A coverage texel is a byte, four to a word, rows padded to a word.
  An image row is 16 bytes (page, base word, stride, size); a paint
  row 32 bytes (image row, source rectangle, origin, m and kind, the
  colour of a coverage paint). The instance row keeps its 48 bytes:
  its first reserved word becomes the paint's index plus one, 0 for
  none [R, `spinext-core/src/layout.rs`, `InstanceRow`].
- **`place` and `segment` do not change.** The CPU writes the
  footprint into the row's clip rectangle (R37), and into its colour
  word alpha 255 for a marked image and 0 otherwise, which is the
  word `place`'s solid test already reads [R, `place.metal`,
  `solid_mark`'s comment]. Keys, records and the sort see an instance.
- **Bindings.** `composite` binds 11 buffers [R]; with images, 13:
  the paint and image rows in one, the pool. VF 3.7 counts 13 in a
  kernel today.
- **Safety.** Every texel index is clamped by R50 before the read. An
  index out of range is a wild address on Mali (VF 3.7).
- **Pages.** One buffer on Metal; an image row has bits for a page,
  and paging is built at a port, as design/023's Q6. Six display
  areas (design/022's allowance) are 62 MB at 1080 × 2400 and 185 MB
  at 3456 × 2234: one page and two under 128 MiB [C].
- **PowerVR** reports of wrong compute results where buffer memory is
  reused between dispatches (VF 5.4) bear on a pool rewritten in
  place. Unreproduced; a port tests it first.

### 4. Exactness, colour and premultiplication

**Conclusion: exact, by R50's integers (Q2). No tolerance enters a
conformance check; check 8's "byte-identical to `cpu`" extends to
frames with images.**

- **The formula is the definition**, not an approximation of one: the
  bilinear value at the pixel's centre, as a rational with
  denominator 4S², rounded to nearest with ties up. Checked against
  rational arithmetic at every m [C].
- **Range.** The largest intermediate is 255·4S² + 2S² = 66,977,792
  at m = 8, under 2^27; |nx| < 2^23 within R7. Unsigned 32-bit
  arithmetic suffices, in vectors of four; no 64-bit integer, which
  about half of recent Android reports lack (VF 3.1).
- **Premultiplied in, premultiplied out.** Weights are non-negative
  and the rounding is monotone, so p_c ≤ p_a when every texel read
  has t_c ≤ t_a [C]. No division by alpha anywhere.
- **Colour space.** Texels are R5's bytes: sRGB-encoded,
  premultiplied. Filtering is on those bytes, as every blend of
  section 6 is; there is no conversion to linear light. A render's
  output is an image as it stands. A source with straight alpha is
  premultiplied by whoever uploads it (div255(c·a)).
- **Why not a sampler.** Its weights have a fixed precision the
  vendor chooses and its rounding is not specified, so `metal` could
  differ from `cpu` by a level and from itself across GPUs; R46 and
  the port's oracle (VF 5.1) would both need an exception.

### 5. The cost to frames with no image

**Conclusion: nothing on the GPU, by construction, and the step
shows it two ways.**

- **Two compiled forms of `composite` from one source.** Without the
  macro the preprocessed text is today's. The renderer picks a form a
  render: the plain one when the frame has no paint. Frame tables
  have today's bytes (section 3).
- **Shown by:** a test that the plain form's preprocessed text equals
  the text at the step's base commit; and `compare`, base against
  step, 16 runs alternated, on the move and zoom frames of Paris and
  Tiger at both sizes and a text page: no row established slower.
- **Inside a frame that has images**, a key without a paint meets one
  test of a word already loaded, the same for every thread of its
  tile. The step reports the image form forced onto frames without
  images. If that is above 1.05 of the plain form's composite time,
  tiles are split into two lists and two dispatches, with and
  without a paint among their keys: a constant, not a count that
  grows with items.
- **`cpu`** tests for a paint once an instance, outside its pixel
  loop. **`simd`** fills a row of source colours by R50 in scalar
  code and hands it to the blend it has; instances without a paint
  take today's path.
- **design/023's blend** forms its source colour where `composite`
  does; the paint is the same function there. Rule I changes
  coverage only. The item fits both paths.

### 6. The way to the wide item

**Conclusion: the narrow item is the wide one's special case if five
things hold, and this design holds them.**

1. **The paint is a function of the surface pixel**, evaluated where
   the source colour is formed, and knows nothing of the raster. A
   rotated image is a rotated rectangle's raster with a wide paint.
2. **The origin is the paint's own**, not the instance's offset.
3. **A paint row carries its kind.** A wide row holds six
   fixed-point numbers in place of an origin and m.
4. **One rounding, weights as binary fractions.** A wide rule with F
   fraction bits, F ≥ 9, and the same single rounding gives R50's
   bytes at a scale of 2^m and a whole origin; at F = 12 every
   intermediate stays under 2^32 [C]. So widening changes no pixel
   of a narrow item, and no golden.
5. **Nothing depends on texels lining up with pixels:** the opaque
   mark is the image's, the clamp is the source rectangle's, and the
   capability is ordered (none, plain, scaled, then wide).

Not designed: reduction, which needs smaller copies of an image (R49
has one level); a fractional origin at scale 1, which design/022's
step e7 may ask for, is the wide rule with the identity.

### 7. Other users

| User | Served | How, or why not |
|---|---|---|
| An effect's output; a `ShapeShadow` | yes | what it is for |
| Group opacity and nested clips on a renderer without groups | yes | P8: the group's bytes where f ≠ 255 |
| A bitmap glyph cache (study B) | yes | one coverage atlas, a source rectangle a glyph, m = 0, a cell a phase. A glyph is an instance and a paint row; keys and tiles as a glyph raster's. Whether it beats rasters is design/020's question, not measured here |
| Colour emoji | at cached sizes | a colour atlas at m = 0. From one bitmap strike at any size: no; the client resamples into the cache |
| Photographs | one texel a pixel, or enlarged by 2^m | the client resamples for each scale. A continuous zoom remakes the image every frame: the wide item's case |
| A nine-patch | corners | stretched edges need uneven scale |
| Video | no | per-frame content from a decoder, often YCbCr or protected; display layers (OQ-25) |

### 8. Forma and Vello behind the abstraction

**Conclusion: both unmodified. Forma is plain at best; Vello is plain
and probably scaled, to its own arithmetic.**

- **Forma** (design/022 section 2, read there): `Fill::Texture` reads
  one texel, nearest, with no opacity or colour; images are immutable
  copies in straight alpha and linear light. So: plain, behind a
  conversion in the adapter, with no promise of bytes; enlargement
  and fading are done outside it. Through Carnelian: none.
- **Vello** (`vello_hybrid` at the workspace's revision): an image
  paint by id; images uploaded into its atlas and destroyed
  (`upload_image`, `destroy_image`, `vello_hybrid/src/render/wgpu/mod.rs`);
  nearest and bilinear qualities, bilinear lowered to nearest under
  the identity at a whole-pixel translation
  (`vello_common/src/encode.rs`) [R]. So plain holds. Not read:
  whether an image paint takes an opacity, how the atlas stores
  alpha, a one-channel form. An image is copied into the atlas, so a
  render's output is not drawn in place there.

### 9. Assumed of Metal or of Apple GPUs (D-103)

| Assumption | On Vulkan and tilers |
|---|---|
| A queue's command buffers run in order with hazards tracked (O1) | submission order holds; the port adds a barrier between a writer and a reader of a pool page |
| One buffer of any size | pages (section 3) |
| Memory the CPU shares, for uploads in place | a flush where memory is not coherent (VF 3.6) |
| Four dependent word reads a pixel are cheap | not known on any GPU; row-major texels may cache worse than a texture's layout [N] |

## Checks

On the CPU, in Python, seeded, in a scratch directory; step i1
commits their like. Every assertion held.

- R50 against bilinear filtering in rationals and against a wide rule
  with 12 fraction bits: 692,212 pixels, m = 0 to 8, images of 1 to 5
  by 1 to 4 texels, both kinds, origins −50 to 49, pixels to S + 2
  outside the footprint (sampled above m = 4); premultiplied output;
  P7. Every pair of weights at m ≤ 5, sampled above, texels 0, 255
  and mixed: 29,530 cases; largest intermediate 66,977,792.
- P8's identity for every (cov, o), three random texels and
  destinations each: 196,608 cases. Coverage paints: 400,000 random
  cases within 255, premultiplied; p = 255 equal to the plain
  instance. The clamp: 300,000 invalid texels within 255 after R39.
  P9: 2,700 moves of up to 10^6 pixels.
- The pixels that read a texel, one texel changed from 0 to 255: 117
  cases, m = 0 to 8, widths 1, 2, 3, 7: never outside the note's set,
  equal to it at m ≤ 7 (at m = 8 the farthest weight, 1/512, changes
  no byte).

Not checked: any frame, any kernel, any timing.

## Steps

Tests first (design/003); each step waits for the one before; a
failed must-pass stops for the owner.

| Step | Does | Must pass | Protected files it needs |
|---|---|---|---|
| i1 | The rule text in `SPEC.md`; example 9.11; the prototype and a fixture of frames with images | the prototype gives the example's bytes and these Checks' counts; every existing fixture byte-identical | `spinext/SPEC.md`; the prototype and fixtures under `spinext/spec-check/` |
| i2 | `spinext-core`: image ids, paints, `Frame::paints`, validation, errors, three trait methods that refuse by default; the test kit's check 14 (images) and its fixture loader, tests ignored | every existing test passes, changed only at the nine `Frame` literals; new tests fail at "not implemented" only | `spinext-testkit/src/conformance.rs`, `fixtures.rs`, `scene.rs`; `spinext-metal/tests/gpu_solid.rs` and `spinext-timing/tests/demo_clip.rs` (one line each literal) |
| i3 | `cpu` | check 14 against the fixture; P7 to P9 on generated frames; P8 against real groups; every existing golden unchanged | `spinext-testkit/goldens/goldens.txt` (lines added only) |
| i4 | `simd` | byte-equal to `cpu` on check 14 and generated frames, tile sizes 4, 8, 16 | none |
| i5 | `metal`: pool, rows, the second form of `composite`, uploads, a render into an image | byte-equal to `cpu`; the plain form's text unchanged; section 5's comparison; the counters of predictions 5 and 6 | `composite.metal`, `msl.rs`, `spinext-core/src/layout.rs` and the tests that pin `InstanceRow`'s reserved word, listed by a grep in the step |
| i6 | `crates/render`: the item and the capability; Vello as plain | inside the damage equal to a full render, with images | none |
| i7 | The report: each prediction against its row | fails if a prediction has no row | none |

i5 needs about 15 minutes of GPU time at a timing gate [I].

**Example 9.11, as i1 writes it** [C]. A colour image 2 × 1, texels
(200, 0, 0, 200) and (0, 0, 100, 255); the whole image as source;
origin (0, 0); m = 1; footprint [0, 4) × [0, 2). Row 0 has ny = −1, so
both rows read are row 0. Pixels 0 to 3: (nx, i, wx) = (−1, −1, 3),
(1, 0, 1), (3, 0, 3), (5, 1, 1); p = (200, 0, 0, 200),
(150, 0, 25, 214), (50, 0, 75, 241), (0, 0, 100, 255). Pixel 1 with
coverage 255 and opacity 128 over white: s = 128, src =
(75, 0, 13, 107), F = (223, 148, 161, 255). A coverage paint of value
96 with colour (0, 0, 0, 128), coverage and opacity 255: s = 96, src =
(0, 0, 0, 48).

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | `cpu`, `simd` and `metal` give equal bytes on every frame with images, m = 0 to 8, tile sizes 4, 8, 16, full and damaged | a byte differs |
| 2 | No existing golden, fixture or counter changes | one does |
| 3 | A frame without images: the plain kernel's text is the base's, and no `frame_wall` or composite row is established slower | the text differs, or a row is slower in two comparisons (D-66) |
| 4 | The image form on frames without images: composite within 1.05 of the plain form [I] | above 1.05: the tiles are split as section 5 says |
| 5 | A frame's dispatch count does not depend on how many images or image items it has | a counter shows a dispatch more |
| 6 | A frame that makes one image by a render and draws it, the frame before it complete: 0 waits, 0 reads back | a wait is counted |
| 7 | A group of opacity below 255 without a clip, replaced as P8 says, gives the frame's bytes everywhere | a byte differs |
| 8 | Widening by a rule of section 6's form changes no byte of a narrow item | the wide item's design finds one |

Not predicted, reported by i5: the time of an image pixel; a
full-screen image's composite against a full-screen fill's.

## Testing plan

- **Conformance:** check 14, frames with images against `cpu`, as
  check 8 is; R7's new errors; P7 to P9; the mark and the clamp; an
  atlas with unlike neighbours; footprints off the surface.
- **`metal`:** each write path (upload in place, staged upload,
  render into an image) against `cpu`; two frames in flight rewriting
  one image. New tooling: the prototype's image functions only.

## Portability notes

- **Core-portable:** nothing new; the scene graph learns no image
  type here. **Prototype-only:** enlargement and coverage paints.
- **Forma unmodified** (section 8); no Vello type leaves
  `crates/render`; `spinext-core` gains no graphics dependency.

## Alternatives considered

- **An implicit rectangle as the shape** (Q1 (b)): saves one shared
  raster; a second kind of key in `place` and no rounded image
  without a group.
- **A sampler; images as textures:** sections 4 and 3.
- **Two roundings, one an axis:** half the multiplications; not the
  bilinear value rounded once, and not the wide rule's special case.

## Open questions introduced

- **OQ-57 — Renders in flight when a frame makes images:** more
  slots, or several renders batched into one slot and command buffer.
- **OQ-58 — How a pass outside the renderer works on pool images:**
  compute over buffers, or textures with a copy each way; decided
  with design/022's e1 and e2 figures and the first tiler measurement.

## Questions for the owner

**Q1. The shape.** (a) A raster, cut to the footprint (pick): no new
key, any shape, one shared rectangle for plain images. (b) The
footprint alone: no raster to make; a new key kind in `place`.

**Q2. Exactness.** (a) R50's integers (pick): byte-equal everywhere;
4 reads and 16 multiplications a pixel, time unknown. (b) A hardware
sampler within a tolerance of 1 or 2 levels: cheaper to write;
conformance and R46 gain an exception wherever an image is.

**Q3. `metal`'s images.** (a) Plain buffers (pick). (b) An atlas
texture a kind. (c) A texture array. (d) An array of textures.
Section 3's table.

**Q4. Finished when.** (a) By queue order (pick): no wait; the caller
must commit writers first, and a mistake shows old texels, not a
crash. (b) Complete before use: safe against a caller's mistake; a
wait in every frame that makes an image.

**Q5. Bad texels and the mark.** (a) Clamp after filtering; the mark
forces alpha (pick): every image is valid; one `min` a pixel. (b) An
error: needs every texel read on the CPU, impossible for an image a
pass wrote.

**Q6. Limits.** (a) m ≤ 8, sides ≤ 8192, 2^25 texels (pick). (b)
m ≤ 5, design/022's largest tested sigma: nothing saved. (c) No texel
limit: an image may pass one binding on a Pixel 11.

**Q7. Paints in Rust.** (a) `Frame::paints`, sorted by instance index
(pick): `Instance` and its 72 literals are untouched; nine `Frame`
literals gain a line. (b) A field of `Instance`: 37 files change. (c)
Beside the frame, in a new render method: no literal changes; a frame
no longer says all it draws.

**Q8. The `SPEC.md` text.** (a) Section 1's text is approved as step
i1's contract; i1 stops if the prototype disagrees with it anywhere
(pick). (b) The text returns for its own approval after i1's
prototype exists: one more round, nothing built meanwhile.

## What approval covers

This design with its picks; section 1's text as the amendment to
`SPEC.md`; steps i1 to i7 in order, each on its must-pass, with the
protected files each row names and no other; about 15 minutes of GPU
time at a timing gate. Not covered: the wide item; any pass or effect
of design/022; more slots (OQ-57); a Vulkan port; any change to a
rule of SPEC sections 3 to 5 or 7, to a golden already recorded, or
to `place`, `segment` or the sort.

## Not known

- The time of an image pixel in `composite`, on any GPU; whether
  row-major texels in a buffer read slower than a texture.
- Whether Vello's image paint takes an opacity or a one-channel
  image; Forma's behaviour beyond what design/022 read.
- Texture and descriptor limits on the Pixel 9 and Pixel 11 classes:
  the feasibility findings hold storage-buffer figures only.
- Whether a pass on a tiler should work on buffers or textures
  (OQ-58); how often a frame of effects meets the two-slot wait.
