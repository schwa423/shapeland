# 024 — An image item for the renderer abstraction and for Spinext
Status: Approved (2026-12-22)
Answers: OQ-51. Answers in part OQ-25 (images; gradients stay open)
and OQ-53 (the image word of a renderer's capabilities). Basis: D-111,
design/022 section 2 (call B), step e3. Amends, in its steps: `spinext/SPEC.md` (R7, R8, R12, R14, R16,
R37, R38, R41, the note after R45, R46, R47; new R49, R50, P7 to P9,
example 9.11; all written out in Appendix A) and one sentence of
`spinext/COUNTERS.md`. Raises OQ-57, OQ-58.
Amended by D-130 (2026-12-23): opaque is said by a paint, not by an image.

## Summary

**An image item is an instance whose colour is read from an image
instead of being one colour. Its shape is still a raster, so z-order,
groups, clips and damage are today's rules. The colour at a pixel is
four texels combined with integer weights and rounded once: `cpu`,
`simd` and `metal` agree byte for byte at every enlargement 2^m, m = 0
to 8. At m = 0 the colour is the texel itself. On `metal` images are
regions of a plain buffer read as words by the composite kernel: no
texture, no sampler, no dispatch that grows with images. The rule
fixes the bytes, not the storage, so how `metal` holds images can
change later without a pixel changing; the choice of integers cannot.**

What a user sees, in plain words:
- **A photograph draws at 1, 2, 4, ... pixels a texel and at no other
  size, never rotated, never at a fraction of a pixel.** To fit one
  to a card the client first makes a copy at exactly the card's size.
  During a pinch zoom the client remakes that copy every frame, or
  the picture jumps between sizes. Q9 asks whether that will do.
- **No wait for an image, but a wait for a frame.** Each image a frame
  makes by a render takes one of `metal`'s two frame slots, so a
  stream of such frames waits for the GPU once a frame until OQ-57 is
  settled (Q4). Images made by a pass or an upload take no slot.
- **A frame with no image costs no GPU time more:** it runs kernels
  whose generated source is unchanged. **One image anywhere** puts
  the whole frame on a second form of `composite`, and the step
  accepts up to 5% more composite time on its other pixels before it
  splits the tiles (Q10).
- An image drawn with an opacity gives the bytes of the group it
  replaces wherever the group's factor is below 255. At 255 a byte
  may differ by one level, so a fade can step once as it lands.
- **Speed is not known.** Probe i0 ranks three ways of holding
  texels on one Apple GPU, with the figure that sends Q3 back to the
  owner; it does not say whether images are fast enough. Prediction
  9, in step i5, does: an image pixel at most 1.5 times a fill's.
- A photograph is held at 4 bytes a texel, never compressed.

What changes: `SPEC.md` as the header lists; `spinext-core` gains
three trait methods and a field on `Frame`; `cpu` and `simd` a
function before the blend; `metal` an image pool, an upload kernel, a
second form of `composite` and a seam for passes; `crates/render` an
item kind and a capability. `place`, `segment`, the sort and the keys
do not change. An item is an instance row (48 bytes) and a paint row
(32): 1.0 MB of paint rows for 32,000 cached glyphs [C].

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 The item's shape | a raster, any shape, cut to the image's footprint | 1 |
| Q2 Exact or to a tolerance | exact: integers in the kernel, one rounding | 4 |
| Q3 How `metal` holds images | regions of a plain buffer, subject to probe i0 | 3 |
| Q4 When an image is finished | by queue order; OQ-57 settled before `Blur` animates | 2 |
| Q5 A texel that breaks R5; an opaque paint | clamped after filtering; an opaque paint reads alpha as 255 | 1 |
| Q6 Limits | m ≤ 8; sides ≤ 8192; 2^25 texels an image | 1 |
| Q7 Where a frame's paints travel in Rust | a field of `Frame`, keyed by instance | Steps |
| Q8 The `SPEC.md` text | Appendix A, approved as step i1's contract | Steps |
| Q9 Photographs at powers of two only | accepted for now; the wide item when a client needs it | 6 |
| Q10 A frame with one image | one image form, split at 1.05 | 5 |

## Terms

- **Texel**: one element of an image. **Colour image**: a texel is a
  colour of R5. **Coverage image**: a texel is one byte, drawn with a
  colour. **Paint**: an image, a source rectangle of its texels, an
  origin, an enlargement. **Footprint**: the surface pixels the
  source rectangle lands on.
- **Narrow item**: this design's, enlarged by S = 2^m only. **Wide
  item**: any position, scale and rotation (D-111).
- **Pool**: `metal`'s buffer of texels. **Slot**: one of `metal`'s
  two sets of frame tables. **Plain form, image form**: `composite`
  compiled without and with the image blocks.
- Marks: [R] read in the source named; [C] computed or checked
  (Appendix B); [I] inferred; [N] not known; "(memory)" recalled, not
  looked up. VF: `research/spinext-vulkan-feasibility-findings.md` by
  section. RV: `spinext/reports/review-024.md`, for figures computed
  there. SPEC: `spinext/SPEC.md`.

## Context

Spinext draws one colour an instance (SPEC R12, R38); design/022
asks for an image as an item (its section 2, call B). `metal`'s
composite kernel reads and writes storage buffers only, its target
included [R, `composite.metal`; VF 3.9], and is the hottest loop.

## Goals / Non-goals

Goals: sections 1 to 9 and the steps, each settled or said open.
Non-goals: effects and their passes (design/022); gradients (OQ-25,
OQ-52); the wide item's own rule; any measurement off one Apple GPU.

## Design

### 1. What the item is

**Conclusion: a paint on an instance. Where and in what order it is
drawn is already in SPEC; only "the instance colour" of R38 changes.
The full text is Appendix A; its core is R50:**

> At surface pixel (x, y), with S = 2^m and origin (ax, ay):
> nx = 2·(x − ax) + 1 − S, i = ⌊nx / 2S⌋, wx = nx − 2S·i, and ny, j,
> wy likewise. U0, U1 are i and i + 1 clamped into the source
> rectangle, V0, V1 likewise. For each byte c of a texel t:
>
>     p_c = ⌊((2S − wx)·(2S − wy)·t_c(U0, V0) + wx·(2S − wy)·t_c(U1, V0)
>           + (2S − wx)·wy·t_c(U0, V1) + wx·wy·t_c(U1, V1) + 2S²) / 4S²⌋

- **Geometry (Q1).** The raster's coverage, cut to the footprint and
  the clip rectangle. A rounded photograph is a rounded rectangle's
  raster with the paint; one surface-sized rectangle's raster serves
  every rectangular image.
- **Offset and enlargement.** The origin is in surface coordinates,
  independent of the raster's offset. wx is the pixel centre's
  distance past texel i's centre in units of 1/2S texel: 0 at m = 0,
  odd otherwise. It is linear filtering with the edge texel repeated,
  rounded to nearest, ties up. At m = 0 the three other weights are
  0 and an implementation reads one texel.
- **The source rectangle** makes an atlas safe: its neighbours are
  never read. An effect's output carries its one-texel margin inside
  the rectangle and is cut by the instance's clip rectangle.
- **Opacity** is the instance's. **One channel with a colour** is the
  coverage image: its value multiplies the coverage (R38). Where the
  raster's coverage is 255, s = div255(p·o): a glyph cell drawn so
  gives the glyph raster's bytes [C, RV].
- **z-order, groups, clips, damage:** R13, R15, R40, R43 to R45, R48
  as written. The caller damages the pixels that read a changed
  texel: its own S × S pixels grown by S/2 (design/022 section 5
  step 3). The renderer cannot see a texel change and does not try.
- **What an opaque paint may hide (Q5).** A paint says whether it is
  opaque, that is, whether it reads a colour image's alpha as 255; on
  a coverage image that has no effect. It is said at each use, not at
  the image's creation, since what an image holds can change from
  frame to frame: one paint of an image may be opaque and the next, in
  the same frame, not. It is not trusted but carried out: said of
  texels that are not opaque, it changes pixels the same way on every
  implementation and in a full or a damaged render.
- **A channel above its alpha (Q5)** cannot be refused without
  reading texels only the GPU has seen. The clamp makes every image
  valid input; R39 stays within 255 [C].
- **Limits (Q6).** m ≤ 8 covers sigma up to 1,279 px (design/022's
  m = ⌊log2(sigma / 2.5)⌋). 2^25 texels is 128 MiB at four bytes, the
  least a Vulkan driver may allow one binding (VF 3.8). A surface may
  have 2^26 pixels, so not every render fits in an image.
- **Properties.** P7: at m = 0 the paint is the texel. P8: an image
  that holds a group's buffer, drawn with the group's opacity and
  clip, gives the group's bytes wherever its factor is not 255
  (s of R38 is f_g of R48, src is t′ of R40 step 4); where it is
  255 the group is passed through and 318 of 10,067 random such
  pixels differed, each by one level [C, RV]. P9: a whole-pixel move
  of the origin moves the values. Conditions in Appendix A.

**The abstraction's text** (`crates/render`; no renderer type
crosses it):

- A renderer reports one of three: *none*; *plain* (a colour image,
  one texel a pixel, whole-pixel offset, no opacity or colour
  parameter); *scaled* (plain, and enlargement by 2^m with linear
  filtering, an opacity, coverage images with a colour). Only Vello
  is behind that trait today and it reports plain; scaled waits for
  a Spinext adapter.
- A scene item may be an image: image, source rectangle, origin, m,
  opacity, an optional colour, an optional shape. Where the renderer
  is plain the scene layer bakes opacity, colour and enlargement
  into a new image; where none, effects fall back (design/022).
- Promised by every renderer: pixels inside the damage equal a full
  render's (design/002). Not promised across renderers: equal bytes.

### 2. When an image is finished; who owns it

**Conclusion: the renderer owns the memory and every command buffer
that touches an image; the caller owns the lifetime. An image holds
what the command buffers committed before a render left in it. No
call waits for an image (Q4).**

In `spinext-core`, on `Renderer`:

    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error>;
    fn write_image(&mut self, image: ImageId, rect: TexelRect,
                   bytes: &[u8]) -> Result<(), Error>;
    fn release_image(&mut self, image: ImageId) -> Result<(), Error>;

`ImageDesc` is width, height and kind; `Paint` has `opaque`. `bytes` is
the rectangle's rows: four bytes a colour texel as R6, one a coverage
texel. Ids are never reused. Errors are R7's (Appendix A). The
defaults refuse: `create_image` returns `Error::NoImages`, the other
two `Error::UnknownImage`, and a frame with a paint fails validation
with `UnknownImage`. `validate_frame` and `validate_render` keep
their signatures and treat every image as unknown; a sibling of
each, `..._with_images`, takes a second closure from an id to the
image's size and kind.

On `MetalRenderer` only:

    pub fn render_to_image(&mut self, frame: &Frame, tile: TileSize,
        damage: &[Rect], image: ImageId) -> Result<ImageRender, Error>;
    pub fn image_pass(&mut self, reads: &[ImageId],
        writes: &[ImageId]) -> Result<ImagePass<'_>, Error>;
    impl ImagePass<'_> {
        pub fn command_buffer(&self) -> &CommandBuffer;
        pub fn region(&self, image: ImageId) -> Option<ImageRegion>;
        pub fn commit(self) -> TimelineValue;
    }

`ImageRender` has `value`, `is_complete` and `wait` and no `pixels`:
`InPlace` reads the renderer's one target from byte 0 [R], which an
image is not. `ImageRegion` is the buffer, a byte offset, the row's
bytes and the size, valid until `commit`. The pass borrows the
renderer, so no render is issued while it is open. `image_pass`
fails with `UnknownImage` for an id not held; an image may be under
both `reads` and `writes`, as a blur in place wants. A pass dropped
without `commit` commits nothing, and the uploads it would have
copied stay pending. The caller must not commit the command buffer
itself, leave an encoder open, or write outside the regions under
`writes`; the type prevents none of the three.

- **A new image is zero** on all three. Its bytes are idle when
  given out, so `metal` zeroes them on the CPU; while a growth copy
  is pending the zeroing is staged as an upload, so it is ordered
  after the copy. A released image's texels never show in another.
- **O1, order.** Every writer of an image is a command buffer the
  renderer commits, on its one queue, with a timeline value: a
  render into it, an upload's copy, or a pass that named it under
  `writes`. A render that draws it is committed after. Metal runs a
  queue's command buffers in order and tracks a buffer's hazards [R,
  `renderer.rs`, `InPlace`'s comment]. A pass outside the renderer
  has no queue and no command buffer of its own.
- **O2.** A render may not draw the image it writes: an error.
- **O3, uploads keep call order.** An upload is written in place
  only if no command buffer in flight names the image *and* no
  upload to it is pending. Otherwise it is staged behind the pending
  ones. Pending uploads are copied at the head of the next command
  buffer that names the image. So the result never depends on when
  the GPU finishes (R46).
- **One dispatch for a command buffer's uploads**, whatever the
  number of rectangles: a thread a staged word, each word carrying
  its destination. A coverage rectangle begins on a multiple of four
  texels and ends on one or at the image's edge, so neighbouring
  uploads share no word; a glyph atlas pads its cells. When an
  upload is staged, the CPU drops the parts of earlier pending
  uploads to that image that it covers, so a destination word
  appears once and the dispatch never writes a texel twice. The
  kernel's parameters are declared in the image blocks (section 5).
- **A refused render** (R7) leaves its image as it was: the old
  picture, with no mark on it. The caller sees the error and must
  not record the image as made; design/022 section 4's rule, which
  records what a level read, is where that lives.
- **Growth.** The pool grows by replacement and a GPU copy, as the
  raster pool does [R, `batch.rs`, `GpuPool`], but the copy covers
  only the ranges live images held when growth was decided, from a
  table, in one dispatch. It is a writer of every image under O1:
  while it is pending every upload is staged, and a range freed
  meanwhile is not given out until it completes. A region is good
  for one pass, which is why `region` is asked each time. Freed ranges are reused first fit; the pool is
  not compacted here.
- **Release.** The id is unknown at once. The bytes are reused when
  every command buffer that named the image has completed, by the
  timeline's values (design/014). A pass's value counts, so its
  reads and writes cannot land in another image. Uploads pending to
  a released image are dropped.
- **Early chains (design/019)** touch no image, so an early flush
  may land on either side of an image's writer. T1, T2 and the early
  sets are per render call [I, from design/019's Terms; not run].
- **Two frames in flight.** Frame N + 1 may rewrite in place an
  image frame N is reading: its writer is queued behind N's reader.
- **The wait that remains, and OQ-57.** Each render takes one of two
  slots and a third in flight waits for the oldest [R, `renderer.rs`,
  `SLOTS`]. A frame that makes k images by renders issues k + 1, so
  in a steady stream the frame's own render waits for the frame
  before. A model of the two slots (3 ms of CPU a frame, 4 ms of GPU,
  0.3 an image) gives 5.5 and 6.0 ms a frame at k = 1 and 2 against
  4.1 with no image, and 4.4 and 4.7 with slots counted by frames
  [C, RV; a model, not a measurement]. **Proposed for OQ-57, as
  design/025:** a slot belongs to a frame, not a render. The renders
  a frame issues between a `begin_frame` and its own render write
  their tables one after another into one slot and are committed in
  order; two frames are in flight as now. It is written and approved
  before design/022's step e6 (`Blur`) animates. Uploads and passes
  take no slot, so step e5 (`ShapeShadow` in closed form) does not
  wait for it.

### 3. How `metal` finds and reads a frame's images

**Conclusion: a plain buffer (Q3), held open by probe i0. It adds
nothing to what a Vulkan port must have, needs no conversion to be
exact, and lets a render write an image with the kernel as it is.
What it gives up is below, and nothing here has been timed.**

| | Plain buffer (pick) | A texture over the buffer's bytes | Private textures: an atlas, an array, or many |
|---|---|---|---|
| Finding an image in the kernel | a row: base, stride | a bound texture a page | a rectangle, a layer or an index |
| A render writes an image | the target bound at an offset; no copy | the same | a copy from the target buffer |
| A pass outside reads or writes it | as a buffer; a pass built on textures copies each way (OQ-58) | either | in place |
| Reading bytes | words | an integer format, or float and back | the same |
| Filtering | R50's integers after 4 loads (1 at m = 0) | the same | the same; a sampler's weights are not specified to the bit |
| Compression | none: 4 bytes a colour texel | none | a driver's lossless form; ASTC or ETC2 for photographs |
| Limit | a binding: 128 MiB on a Pixel 11, 2 GiB on a Pixel 9 (VF 3.8) | as left | a side of 4,096, 256 layers, 16 textures a stage are the least Vulkan requires (memory) |
| Asks of Vulkan, Pixel 9 and 11 | nothing new; pages on the 11 | texel buffers (memory); not looked up for either [N] | sampled images in compute; for many, descriptor indexing [N] |

- **What a texture over a buffer allows, from the SDK's headers on
  the development machine.** `MTLBuffer.h`: a buffer can "Create a
  2D texture or texture buffer that shares storage with this
  buffer", from an offset and a row's bytes. `MTLDevice.h`: the
  offset and row bytes must meet a minimum alignment for the pixel
  format, and depth, stencil and compressed formats are refused.
  `MTLTexture.h`: lossy compression cannot be combined with a
  texture buffer and needs private storage. From memory, not found
  in the headers: which storage modes and usages such a texture may
  have, that it has one level, and whether its texels are laid out
  for the texture unit or stay row by row.
- **Ordinary and unusual.** Vello's compute renderer also filters by
  hand, with its own weights after `textureLoad` from an atlas [R,
  `vello_shaders/shader/fine.wgsl`]. Integer weights after texel
  loads are ordinary; a plain buffer under them is the unusual part.
  Row-by-row words may cache worse than a texture's layout [N].
- **The pool.** A colour texel is one word, bytes r, g, b, a, as R6.
  A coverage texel is a byte, four to a word, rows padded to a word.
  An image row is 16 bytes, a paint row 32. `InstanceRow` keeps its
  48 bytes and its field names: `reserved0` holds the paint's index
  plus one, 0 for none [R, `spinext-core/src/layout.rs`].
- **`place` and `segment` do not change.** The CPU writes the
  footprint into the row's clip rectangle, and into its colour word
  alpha 255 for an opaque paint of a colour image and 0 otherwise,
  which is the word `place`'s solid test reads [R, `place.metal`,
  `solid_mark`]. No
  kernel reads a texel to decide what an image hides. Image frames
  therefore place by the cut rectangle, which `COUNTERS.md`'s placed
  tiles gain one sentence for.
- **Bindings.** `composite` binds 11 buffers [R]; the image form 13
  (the rows, the pool). A region bound as a target starts on the
  device's offset alignment, so the pool aligns colour images to it.
- **Safety.** Every texel index is clamped before the read. An index
  out of range is a wild address on Mali (VF 3.7).
- **One buffer has a price.** Metal's tracking is a buffer's, so a
  pass that writes one image is ordered after every running frame
  that reads any image. Correct, and a cost not measured.
- **Pages.** One buffer on Metal; an image row has bits for a page.
  Six display areas are 62 MB at 1080 × 2400 and 185 MB at 3456 ×
  2234 [C]: one page and two on a Pixel 11. Choosing a binding by
  index in the kernel has no established cost (VF 3.8). PowerVR
  reports of wrong compute results where buffer memory is reused
  between dispatches (VF 5.4) bear on a pool rewritten in place.

### 4. Exactness, colour and premultiplication

**Conclusion: exact, by R50's integers (Q2). No tolerance enters a
conformance check.**

- **The formula is the definition:** the bilinear value at the
  pixel's centre, a rational with denominator 4S², rounded to
  nearest, ties up. Checked against rationals at every m [C].
- **Range.** The largest intermediate is 255·4S² + 2S² = 66,977,792
  at m = 8; |nx| < 2^23. Unsigned 32-bit arithmetic suffices: 4
  multiplications for the weights and 16 for the channels, in
  vectors of four. No 64-bit integer, which about half of recent
  Android reports lack (VF 3.1).
- **Premultiplied in, premultiplied out,** and opaque in, opaque
  out: weights are non-negative, sum to 4S², and the rounding is
  monotone [C]. No division by alpha.
- **Colour space.** Texels are R5's bytes, sRGB-encoded and
  premultiplied; filtering is on those bytes, as every blend of SPEC
  section 6 is. A render's output is an image as it stands. A source
  with straight alpha is premultiplied by whoever uploads it.
- **Why not a sampler.** Its weights have a precision the vendor
  chooses and its rounding is not specified, so `metal` could differ
  from `cpu` by a level and from itself across GPUs; R46 and the
  port's oracle (VF 5.1) would need an exception wherever an image
  is. Storage can change later; this cannot.

### 5. The cost to frames with no image

**Conclusion: no GPU time, shown on the generated source and by a
comparison. A frame with one image is another matter (Q10).**

- **Two forms from one source.** The image form's source is the
  plain form's plus blocks between markers: the paint and image
  rows and the upload kernel's parameters, declared in a block of their own as the rasterize structs
  are [R, `msl.rs`, `batch_declarations`], and the paint's code.
  `layout::STRUCTS`, `KERNEL_STRUCTS`, `KERNEL_CONSTANTS` and every
  field name stay, so the header every
  kernel starts with [R, `msl.rs`, `header`] is unchanged.
- **Shown by** a test that hashes the generated source of every
  kernel file, with the marked blocks stripped, against a hash
  stored before the step's first edit; and by `compare`, base
  against step, 16 runs alternated, on the move and zoom frames of
  Paris and Tiger at both sizes and a text page: no row slower.
- **Compiled when.** Both forms at start, in `Kernels::new`, where
  the kernels compile from source today [R]: no hitch at the first
  image, a second compile of `composite.metal` at every start. i5
  reports its time. A pipeline that cannot run 256 threads a group
  panics there [R, `make_pipeline`]; if the image form cannot, the
  step stops for the owner.
- **Inside a frame that has images (Q10)** every tile runs the image
  form. A key without a paint meets one test of a word already
  loaded, and the kernel is larger, with more live values over the
  same stack. i5 times the image form forced onto frames without
  images, which measures both. Above 1.05 of the plain form's
  composite time, tiles are split into two lists and two dispatches;
  the CPU decides which tiles from the items' boxes, since after
  `place` only the GPU knows the keys.
- **`cpu`** tests for a paint once an instance. **`simd`** fills a
  row of source colours by R50 in scalar code for the blend it has.
- **design/023's blend** forms its source colour where `composite`
  does; rule I changes coverage only. The item fits both paths.

### 6. The way to the wide item

**Conclusion: the narrow item is the wide one's special case, on one
condition: the wide item filters by integers in the kernel too. A
wide item on a sampler would be a second rule beside this one.**

1. **The paint is a function of the surface pixel**, evaluated where
   the source colour is formed; it knows nothing of the raster.
2. **The origin is the paint's own**, not the instance's offset.
3. **A paint row carries its kind.** A wide row does not fit 32
   bytes (image, source rectangle, six numbers, kind and colour are
   at least 44): it is a second table, a layout and not a pixel.
4. **One rounding, weights as binary fractions.** A wide rule with 9
   to 12 fraction bits and the same rounding gives R50's bytes at a
   scale of 2^m and a whole origin, within 32 bits; at 13 bits it
   passes them [C]. Widening changes no pixel and no golden.
5. **The cut to the footprint is the narrow kind's alone**, and R50
   says so. A rotated rectangle's edge pixels are partly covered and
   the raster's coverage there is the anti-aliasing: of 150 such
   pixels of a 40 × 24 rectangle at 30°, a footprint taken at pixel
   centres would blank 75 [C, RV]. A wide paint has no footprint:
   its raster alone bounds it and texels are clamped beyond the
   edge. The clip rectangle trick of section 3 and the read set of
   the note after R45 are the narrow kind's too.

**Reduction.** OQ-25 proposed bilinear filtering within a factor of
two from a cached smaller copy. It is not taken here: it needs a
fractional scale, which is the wide rule, and someone to make the
copies; no effect of design/022 reduces. R49 has one level and may
gain more. A fractional origin at scale 1, which design/022's step
e7 may ask for, is the wide rule with the identity.

### 7. Other users

| User | Served | How, or why not |
|---|---|---|
| An effect's output; a `ShapeShadow` | yes | what it is for |
| Group opacity and nested clips on a renderer without groups | yes | P8 |
| A bitmap glyph cache (study B) | yes | one coverage atlas, a rectangle a glyph, m = 0, one read a pixel, a cell a phase; the glyph raster's bytes. An image has a key in every tile of its cell, a glyph raster none in a tile it leaves empty. New glyphs are rectangle uploads, one dispatch a frame. Whether it beats rasters is design/020's question; i0 times the page |
| Colour emoji | at cached sizes | a colour atlas at m = 0; from one bitmap strike at any size the client resamples |
| Photographs | at 1, 2, 4, ... pixels a texel | the Summary's first point; 4 bytes a texel, uncompressed |
| A nine-patch | corners | stretched edges need uneven scale |
| Video | no | a decoder's frames, often YCbCr or protected; display layers (OQ-25) |

### 8. Forma and Vello behind the abstraction

**Conclusion: both unmodified. Forma is plain at best; Vello is
plain, and lacks an opacity for scaled.**

- **Forma** (design/022 section 2, read there): `Fill::Texture` reads
  one texel, nearest, with no opacity or colour; images are immutable
  copies in straight alpha and linear light. Plain, behind a
  conversion in the adapter, with no promise of bytes. Through
  Carnelian: none.
- **Vello** (`vello_hybrid` at the workspace's revision) [R]: an
  image paint by id, uploaded into an atlas and destroyed
  (`vello_hybrid/src/render/wgpu/mod.rs`); nearest and bilinear,
  bilinear lowered to nearest under the identity at a whole-pixel
  translation; an opacity other than 1 on an image is
  `unimplemented!` and panics (`vello_common/src/encode.rs`); a tint
  with an alpha-mask mode is a one-channel form with a colour
  (`vello_common/src/paint.rs`). An image is copied into the atlas,
  so a render's output is not drawn in place.

### 9. Assumed of Metal or of Apple GPUs (D-103)

| Assumption | On Vulkan and tilers |
|---|---|
| A queue's command buffers run in order with hazards tracked (O1) | submission order holds; the port adds a barrier between a writer and a reader of a page |
| One buffer of any size; any offset for a target | pages; the device's offset alignment |
| Memory the CPU shares, for uploads in place | a flush where memory is not coherent (VF 3.6) |
| Word loads from a buffer are as fast as texel loads | i0 tests it on one Apple GPU; a tiler may reverse the result, and the first Pixel run repeats i0 |

## Steps

Tests first (design/003); each step waits for the one before; a
failed must-pass stops for the owner. i0 is a probe on a branch off
`spinext`, never merged (D-92's terms).

| Step | Does | Must pass |
|---|---|---|
| i0 | Probe: R50 in a copy of `composite` reading texels three ways: the plain buffer; a texture over the buffer's bytes; a private texture with the driver's lossless compression left on. Textures are `RGBA8Uint` for colour and `R8Uint` for coverage; four texels may be fetched by one gather a channel where that gives the same bytes. Three frames at 1280 × 800 and 2048 × 2048: a full-screen opaque image at m = 0; one at m = 3; a page of 32,000 glyph cells from one coverage atlas. The colour image is a photograph-like picture from a seeded program (smooth gradients under fine detail; neither one colour nor noise); the cells hold real glyph coverage. Composite GPU time, 16 runs a form, alternated; beside it, the private form's copy of an image a render made | the three forms give equal bytes, equal to a Python reference of R50; each ratio reported with its interval |
| i1 | Appendix A in `SPEC.md`; the prototype; a fixture of frames with images | the prototype gives example 9.11 and Appendix B's counts; every existing fixture byte-identical |
| i2 | `spinext-core`: ids, paints, `Frame::paints`, both validators, errors, the three methods with refusing defaults. The test kit's check 15 (images) with its own entry point, outside `Check::ALL` and `run_all`, as check 13 is. Its fixture and scenes are a type and a list of their own, not in `fixtures::frame_cases()`, which check 8 and the goldens walk | every existing test passes unchanged but for the six `Frame` literals; check 15 fails on every renderer at `NoImages` only |
| i3 | `cpu`, and its counters' clip (`counters.rs`, `visible_clip`) after `COUNTERS.md`'s sentence | check 15 clean; P7 to P9 on generated frames; P8 against real groups; every existing golden unchanged |
| i4 | `simd` | check 15 clean and byte-equal to `cpu` on generated frames, tile sizes 4, 8, 16 |
| i5 | `metal` and its staged model (`spinext-metal/src/model/`): the pool, rows, the image form, the upload kernel, `render_to_image`, `image_pass`. Check 15 joins `Check::ALL` and `run_all`; goldens of image scenes are recorded, in a file and list of their own, for all four | check 15 and the image goldens clean on `cpu`, `simd`, `metal` and the model; the source hash of section 5; its comparison; uploads staged behind a held slot, two of them overlapping, give `cpu`'s bytes; predictions 4 to 7 and 9 |
| i6 | `crates/render`: the item and the capability; Vello as plain | inside the damage equal to a full render, with images |
| i7 | The report: each prediction against its row | fails if a prediction has no row |

GPU time at a timing gate [I]: i0 about 15 minutes, i5 about 15.

**What i0 decides.** Q3 returns to the owner before i5, with the
figures, if either texture form is at least 1.25 times faster than
the plain buffer in composite (the near end of the ratio's interval)
on the full-screen image at m = 0 or on the glyph page, at either
size. The m = 3 frame is reported and decides nothing: a tile reads
a handful of texels there and the forms should tie. Otherwise i5
builds the pick. i0 ranks storage on one Apple GPU; whether an image
pixel is fast enough is prediction 9's, in i5.

**Protected files and existing tests that change, each with why:**
Appendix C. No other protected file changes.

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | `cpu`, `simd`, `metal` and the model give equal bytes on every frame with images, m = 0 to 8, tile sizes 4, 8, 16, full and damaged | a byte differs |
| 2 | No existing golden or fixture changes; no counter changes on a frame without images | one does |
| 3 | A frame without images: the stripped source hash is the base's, and no `frame_wall` or composite row is established slower | the hash differs, or a row is slower in two comparisons (D-66) |
| 4 | The image form on frames without images: composite within 1.05 of the plain form [I] | above 1.05: tiles are split (section 5) |
| 5 | Beyond one dispatch for a command buffer's uploads and one for a growth copy, a frame's dispatch count does not depend on how many images, image items or uploaded rectangles it has | a counter shows a dispatch more |
| 6 | A frame that makes one image by a render, the frame before it complete: `FrameLog::waits` (waits that blocked) is 0, and 0 reads back | a wait is counted |
| 7 | A steady stream of frames that each make k images by renders, on two slots: `FrameLog::waits` a frame is 1 at k = 1, and 1 or 2 at k = 2 (2 when issuing an image's render takes the CPU less time than the GPU needs to run it) [I; C, RV, a model]; `waits_made` and `frame_wall` reported beside the same stream with images made by a pass | 0 waits (section 2's reasoning is wrong), more than 1 at k = 1, or more than 2 at k = 2 |
| 8 | A group of opacity below 255 without a clip, replaced as P8 says, gives the frame's bytes everywhere | a byte differs |
| 9 | Over Paris, a full-screen colour image under an opaque paint, at m = 0 and opacity 255, costs at most 1.5 times the composite time of a full-screen opaque fill at opacity 255. Both are solid in every tile and hide the same keys, so the difference is the paint's alone [I, no measurement behind the 1.5] | above 1.5: stops for the owner with i0's figures |
| 10 | Widening by a rule of section 6's form changes no byte of a narrow item | the wide item's design finds one |

## Testing plan

- **Conformance:** check 15, frames with images against `cpu`, as
  check 8 is; R7's new errors in their order; P7 to P9; opaque
  paints and the clamp; a new image reads zero; an atlas with unlike
  neighbours; footprints off the surface.
- **`metal`:** each write path (upload in place, staged upload,
  render into an image, a pass) against `cpu`; the order of uploads
  with a slot held, as design/019's `hold_early_set` tests a
  deferral, two of them overlapping; growth between two uploads and
  before a new image; release under a running pass and with uploads
  pending; a pass dropped uncommitted; two frames in flight
  rewriting one image.

## Portability notes

Core-portable: nothing new. Prototype-only: enlargement and coverage
paints. Forma unmodified (section 8); no Vello type leaves
`crates/render`; `spinext-core` gains no graphics dependency.

## Alternatives considered

- **An implicit rectangle as the shape** (Q1 (b)): saves one shared
  raster; a second kind of key in `place`, no rounded image without
  a group.
- **A sampler; textures:** sections 4 and 3.
- **An accessor to the pool's buffer for passes with their own
  command buffers:** the renderer could not tell when such a pass
  had finished, so release and uploads could not be made safe.
- **Two roundings, one an axis:** half the multiplications; not the
  bilinear value rounded once, and not the wide rule's special case.

## Open questions introduced

- **OQ-57 — Slots when a frame issues several renders:** section 2's
  proposal, a slot a frame, as design/025.
- **OQ-58 — How a pass outside the renderer works on pool images:**
  compute over the buffer, or textures with a copy each way; decided
  with i0's figures, design/022's e1 and e2, and the first tiler run.

## Questions for the owner

**Q1. The shape.** (a) A raster, cut to the footprint (pick): no new
key, any shape, one shared rectangle for plain images. (b) The
footprint alone: no raster to make; a new key kind in `place`.

**Q2. Exactness.** (a) R50's integers (pick): byte-equal everywhere;
time unknown. (b) A hardware sampler within 1 or 2 levels: cheaper to
write; conformance, R46 and a port's oracle gain an exception
wherever an image is, and it cannot be undone without changing
pixels.

**Q3. `metal`'s images.** (a) A plain buffer, unless i0's figure
sends the question back (pick). (b) A texture over the buffer's
bytes. (c) Private textures. Section 3's table; it can change later
with no pixel changing.

**Q4. Finished when.** (a) By queue order, every writer committed by
the renderer (pick): no wait for an image; a frame that makes images
by renders waits once a frame until design/025, which comes before
`Blur` animates. (b) Complete before use: a wait in every frame that
makes an image, by any means.

**Q5. Bad texels and opaque paints.** (a) Clamp after filtering; an
opaque paint reads alpha as 255 (pick). (b) An error: needs every
texel read on the CPU, impossible for an image a pass wrote.

**Q6. Limits.** (a) m ≤ 8, sides ≤ 8192, 2^25 texels (pick). (b) No
texel limit: an image may pass one binding on a Pixel 11.

**Q7. Paints in Rust.** (a) `Frame::paints`, sorted by instance
index (pick): `Instance` and its 72 literals are untouched; six
`Frame` literals gain a line. (b) A field of `Instance`: 37 files
change. (c) Beside the frame, in a new render method: a frame no
longer says all it draws.

**Q8. The `SPEC.md` text.** (a) Appendix A is approved as step i1's
contract; i1 stops if the prototype disagrees with it anywhere
(pick). (b) The text returns for approval after i1's prototype.

**Q9. Photographs.** (a) Powers of two only for now; the wide item
is designed when a client that shows photographs, or design/022's
step e7, asks for it (pick): effects need nothing more, and waiting
costs no pixel (prediction 10). (b) The wide item's design follows
this one directly, before i5: one more rule and a second paint table
in the first build of the kernel; no client yet to judge it by.

**Q10. A frame with one image.** (a) The whole frame on the image
form, split into two tile lists only above 1.05 (pick): the simplest
build; up to 5% of composite on a page of text with one emoji. (b)
Always split: nothing paid by other tiles; a second dispatch and a
CPU pass over the items' boxes in every image frame.

## What approval covers

This design with its picks; Appendix A as the amendment to `SPEC.md`
and the one sentence of `COUNTERS.md`; probe i0 and steps i1 to i7
in order, each on its must-pass, with the files of Appendix C and
no other; about 30 minutes of GPU time at timing gates; the writing
of design/025. Not covered: design/025's content; the wide item; any
pass or effect of design/022; a Vulkan port; any change to a rule of
SPEC sections 3 to 5 or 7, to a golden already recorded, or to
`place`, `segment` or the sort.

## Not known

- The time of an image pixel on any GPU, in any of the three forms.
- What a texture over a buffer may be used for beyond what the
  headers say (section 3); texture and descriptor limits on the
  Pixel 9 and 11, where the findings hold storage-buffer figures.
- The cost of one tracked buffer for every image; of choosing a
  page by index; of the image form's second compile.
- Whether a pass on a tiler should work on buffers or textures.
- Forma's behaviour beyond what design/022 read.

## Appendix A. The `SPEC.md` text

**R7, rows added.**

| Quantity | Limit |
|---|---|
| image width W_I and height H_I | 1 ≤ W_I, H_I ≤ 8192 |
| image texels | W_I·H_I ≤ 2^25 |
| paint enlargement m | 0..8 |
| paint origin (pixels) | \|ax\|, \|ay\| ≤ 2^20 |
| paints per frame | ≤ the frame's instances |

**R7, text added.** "A surface may have 2^26 pixels and an image
2^25 texels, so not every render fits in an image. Making an image
beyond a limit is an error and makes none. A renderer may hold no
images; making one is then an error. Writing to or releasing an
image that is not held, writing a rectangle that is empty or not
inside the image, or bytes that are not the rectangle's size, or a
rectangle of a coverage image whose u0 is not a multiple of 4 or
whose u1 is neither a multiple of 4 nor W_I (chosen so that every
implementation may store four coverage texels a word), is an error
and changes nothing. A frame's paints are checked last, after its
instances, groups, R15's contiguity and its damage rectangles, in
list order, each in this order: its instance exists and
is above the previous paint's; its image is held; its source
rectangle is not empty and lies inside the image; m; the origin. A
render into an image must have that image's size as its surface, the
image must be a colour image, and no paint of the frame may name it."

**R8, last sentence replaced.** "Section 6, including the factor of
R48, needs only values ≤ 65025 + 255, except R50, whose largest
intermediate is 255·4S² + 2S² = 66,977,792 at m = 8 and whose |nx|,
|ny| are below 2^23: unsigned and signed 32 bits."

**R12, added.** "An instance may have a paint (R50). Its colour is
then still required and must pass R5; it is used only when the
paint's image is a coverage image."

**R14, added.** "and a list of paints, each naming one instance, in
increasing instance order, at most one an instance."

**R16, replaced.** "A scene is a set of rasters, a set of images and
one frame whose instances, group clips and paints refer to them."

**R37, added.** "For an instance with a paint, the coverage is also
0 at every pixel outside the paint's footprint (R50)."

**R38, added.** "For an instance with a paint, p its value at the
pixel (R50). Colour image: s = div255(cov·o) and src =
(div255(p_r·s), div255(p_g·s), div255(p_b·s), div255(p_a·s)).
Coverage image, p its one byte: s = div255(div255(cov·p)·o), and src
as above from the instance's colour."

**R41, example added.** "Stopping the search downward, within the
same stack level, below an instance with an opaque paint of a colour
image, where cov = 255 and o = 255: src_a is 255 by R50, with no
texel read."

**The note after R45, first sentence replaced.** "Group clips (R48)
and paints (R50) need no rule here: a pixel's value depends on the
scene at that pixel and, for each paint there, on at most four of
its image's texels, so R43 to R45 hold as written. For m ≥ 1, texel
(u, v) of a paint's source rectangle has a weight above 0 only at
pixels (x, y) with 2S·(u − u0) − S ≤ 2·(x − ax) < 2S·(u − u0) + 3S
and the same in y; at m = 0 only at x − ax = u − u0, y − ay =
v − v0."

**R46, added to the list.** "how an image's texels were written (an
upload, several uploads, a render, any other means) and when; where
and how an image is stored; whether two paints name one image or
images with equal texels in their source rectangles, for colour both
paints opaque or neither; whether an image was kept from an earlier
frame or made again."

**R47, item 12.** "R49, R50, R38, P7 to P9: frames with paints
of colour and of coverage images, opaque paints and others,
byte-identical to `cpu`, at every m, with texels that break R5,
source rectangles inside an atlas and footprints partly off the
surface; a new image reads zero; every error of R7's image rows and
text; and items 9 and 10 on such frames."

**R49 (image).** "An image is a grid of W_I × H_I texels (limits in
R7) of one kind: *colour*, a texel being four bytes r, g, b, a read
as a colour of R5, or *coverage*, a texel being one byte 0..255.
Texel (u, v) has 0 ≤ u < W_I and 0 ≤ v < H_I. Every texel of a new
image is zero. A texel's bytes need not satisfy R5; R50 says what is
drawn."

**R50 (paint).** "A paint is: an instance of the frame; an image; a
source rectangle [u0, u1) × [v0, v1) of its texels, not empty and
inside the image; an origin (ax, ay) of whole pixels in surface
coordinates; an enlargement m, with S = 2^m; and whether the paint is
*opaque*, that is, whether it reads every texel of a colour image as
having alpha 255. Opaque belongs to the paint and not to the image: of
two paints of one image, in one frame too, one may be opaque and the
other not. On a coverage image it has no effect. This rule defines
the paint of an enlargement by 2^m at a whole-pixel origin. Its
*footprint* is the surface pixels [ax, ax + S·(u1 − u0)) × [ay, ay +
S·(v1 − v0)); the cut of R37 belongs to this kind of paint. At
surface pixel (x, y): nx = 2·(x − ax) + 1 − S, i = ⌊nx / 2S⌋, wx =
nx − 2S·i; ny = 2·(y − ay) + 1 − S, j = ⌊ny / 2S⌋, wy = ny − 2S·j.
With clamp(k, n) = min(max(k, 0), n − 1): U0 = u0 + clamp(i,
u1 − u0), U1 = u0 + clamp(i + 1, u1 − u0), V0 = v0 + clamp(j,
v1 − v0), V1 = v0 + clamp(j + 1, v1 − v0). For each byte c of a
texel t, the paint's value is

    p_c = ⌊((2S − wx)·(2S − wy)·t_c(U0, V0) + wx·(2S − wy)·t_c(U1, V0)
          + (2S − wx)·wy·t_c(U0, V1) + wx·wy·t_c(U1, V1) + 2S²) / 4S²⌋

computed exactly. For an opaque paint of a colour image, p_a is then
set to 255. For a colour image, p_r, p_g and p_b are then each replaced
by min(p_c, p_a). At m = 0, wx = wy = 0 and p is t(U0, V0) before
those two steps."

**P7 (texel copy).** "At m = 0, at a pixel of the footprint, the
paint's value is the texel's bytes after R50's last two steps.
Reason: wx = wy = 0, so p_c = ⌊(4·t_c + 2) / 4⌋ = t_c."

**P8 (an image is a group's buffer).** "Let group g hold instances
k..l, its subgroups' included, and nothing else. Let a colour image
I hold at each texel the colour R40 has on top of the stack when it
closes g at the pixel that texel lands on, under a paint at m = 0
that is not opaque and whose footprint contains every surface pixel
where f_g ≠ 0; its texels at pixels where f_g = 255, where R40
gives g no buffer, may be anything. Replace g, its subgroups and
those instances by one
instance in p(g) with that paint, opacity o_g, a clip rectangle that
holds the surface, and as its raster g's clip raster at the clip's
offset, or with no clip a raster of coverage 255 on the footprint.
Then F is unchanged at every pixel where f_g ≠ 255. Reason: there
the instance's s = div255(cov·o) is f_g (R48), its src is t′ of R40
step 4, and both are composited onto the same level. Where f_g = 255
the group is passed through and F may differ (example 9.7)."

**P9 (whole-pixel move).** "Adding (k, l) to a paint's origin gives
new p(x + k, y + l) = old p(x, y): nx and ny depend on x − ax and
y − ay only."

**Example 9.11** [C]. "A colour image 2 × 1, texels (200, 0, 0, 200)
and (0, 0, 100, 255); the whole image as source; origin (0, 0);
m = 1; footprint [0, 4) × [0, 2). In row 0, ny = −1, j = −1, wy = 3,
and V0 = V1 = 0. Pixels 0 to 3: (nx, i, wx) = (−1, −1, 3), (1, 0,
1), (3, 0, 3), (5, 1, 1); p = (200, 0, 0, 200), (150, 0, 25, 214),
(50, 0, 75, 241), (0, 0, 100, 255). For pixel 1, alpha is
(3·200 + 255)·4 / 16 = 213.75, so 214. Pixel 1 with coverage 255 and
opacity 128 over white: s = 128, src = (75, 0, 13, 107), F = (223,
148, 161, 255). A coverage paint of value 96 with colour (0, 0, 0,
128), coverage and opacity 255: s = 96, src = (0, 0, 0, 48)."

## Appendix B. Checks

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
  cases, m = 0 to 8, widths 1, 2, 3, 7: never outside the note's
  set, equal to it at m ≤ 7 (at m = 8 the farthest weight, 1/512,
  changes no byte).
- Computed independently, RV section (d): R50 against tent weights
  on 48,000 pixels with inner source rectangles and origins at
  ±2^20; P8 on 79,974 whole compositions of nested groups.

Not checked: any frame, any kernel, any timing.

## Appendix C. Protected files and existing tests that change

| Step | File | Change |
|---|---|---|
| i1 | `spinext/SPEC.md`; the prototype and fixtures under `spinext/spec-check/` | Appendix A; a new fixture, none altered |
| i2 | `spinext-testkit/src/conformance.rs` | `Check::Images`, numbered 15, and its entry point; `ALL` untouched |
| i2 | `spinext-testkit/src/fixtures.rs`, `generate.rs` | load the image fixture; generate frames with paints |
| i2 | `spinext-testkit/src/scene.rs`, `spinext-timing/tests/demo_clip.rs` | one line each: a `Frame` literal gains `paints` (four more literals are in `spinext-timing`'s sources; the two in `gpu_solid.rs` end in `..clone()` and need none). `FrameDesc` and `SceneDesc` do not change: scenes with images are a type of their own in a new module, so `tests/measure.rs`, `tests/workload.rs` and `tests/play.rs` are untouched |
| i3 | `spinext-cpu/tests/conformance.rs`, `spinext-testkit/tests/conformance.rs` | a test that runs check 15 |
| i3 | `spinext/COUNTERS.md` | placed tiles: "for an instance with a paint, C is its clip rectangle cut to the paint's footprint" |
| i4 | `spinext-simd/tests/conformance.rs` | a test that runs check 15 |
| i5 | `spinext-metal/tests/gpu_render.rs`, `tests/model_conformance.rs` | check 15 on `metal` and on the model |
| i5 | `spinext-testkit/src/goldens.rs`; a new `goldens/goldens-images.txt` | a second list, of image scenes, and its entry point, recorded once all four can draw them. `goldens.txt` and `goldens-flat.txt` are not touched: `check_goldens` and `check_goldens_flat` walk the builtin scenes, which gain none |
| i5 | `tests/goldens.rs` in `spinext-cpu` and `spinext-simd`; `spinext-metal/tests/gpu_render.rs`, `tests/model_goldens.rs` | a test that runs the image goldens |
| i5 | `spinext-testkit/src/conformance.rs` | `ALL` gains check 15 (14 entries), so the whole-suite tests of all four run it |

No test names `InstanceRow`'s reserved word; none changes for it.
