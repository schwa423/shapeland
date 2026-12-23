# Review of design/024 (an image item for the abstraction and for Spinext)

Reviewed: `design/024-image-item.md` at `c9d6d3e` (Status: Draft, 581 lines), against
`spinext/steps/e3-d.md`, D-103, D-111, `design/022-effects.md`, `spinext/SPEC.md`, the crates
and kernels on `spinext`, `crates/render`, `design/023-spinext-per-tile.md` and the Vulkan
findings (VF). CPU only; nothing timed, nothing built. Marks: [R] read at the place cited; [C]
computed here by programs written before the writer's were opened; [I] inferred here.

## (a) Verdict

**Ready after listed fixes: 10 must-fix, 11 smaller.** The arithmetic is right. R50, P7, P8 and
the read set held in my own derivation and under my own tests, and no pick is overturned.

The faults are around it. The upload rule as written can draw old texels. The ownership rule
cannot be carried out for passes outside the renderer. The test for "nothing for a frame without
images" fails on the step's own edits. The `SPEC.md` text up for approval lacks four rules that
the header names. Q3 is decided on portability with no number that would reopen it.

## (b) Must fix

### M1. "Finished by queue order, never by a wait" is true of the image and false of the frame

Evidence. `render_in_place` takes one of two slots and waits when both are busy [R, `renderer.rs`,
`SLOTS`, `free_frame_slot`]. A frame that makes one image issues two renders, so with the frame
before it still running, the second render waits for that frame's. One image is enough to lose the
overlap of CPU and GPU between frames. In a model of the two slots (3 ms of CPU a frame, 4 ms of
GPU for the frame, 0.3 an image) [C, a model, not a measurement]:

| Images made a frame | ms a frame, 2 slots in all | ms a frame, slots for 2 whole frames |
|---|---|---|
| 0 | 4.1 | 4.1 |
| 1 | 5.5 | 4.4 |
| 2 | 6.0 | 4.7 |

Section 2 says part of this and gives it to OQ-57. The first page and Q4's pick ("no wait") do
not. Prediction 6 is stated for "the frame before it complete", the one case with no wait.

Fix. First page: "No wait for an image. But each image a frame renders takes one of two frame
slots, so a stream of such frames waits for the GPU once a frame until OQ-57 is settled." Add a
prediction for the steady stream at k = 1 and 2, `frame_wall` and waits, in i5. Say in Q4 that
OQ-57 must be settled before design/022's `Blur` animates.

### M2. O3 lets an old upload overwrite a new one

Evidence. "Into an image no command buffer in flight names: written in place. Otherwise through a
staging buffer and a copy in the caller's next command buffer." Take image I, drawn by frame N,
still running:
1. upload A into I: staged; its copy waits for the next command buffer;
2. frame N completes;
3. upload B into I: nothing in flight names I, so B is written in place;
4. the next command buffer copies A over B, then draws.

The frame shows A; `cpu` shows B [C, the rule run as written]. The result also depends on when
the GPU finishes, which R46 forbids.

Fix. In place only if no command buffer in flight names the image *and* no copy into it is
pending; otherwise the uploads queue in call order. Test it with a held slot, as design/019's
`hold_early_set` tests a deferral, so the case does not rest on timing.

### M3. The renderer cannot know when a pass outside it has finished with an image

Evidence. Release reuses bytes "when every command buffer that named the image has completed, by
the timeline's values", and O3 asks whether one "in flight names" the image. The timeline holds
only the renderer's own commits [R, `SharedTimeline::commit`]. A blur pass in design/022's crate
has its own command buffer, with no value. After a release its bytes can go to another image while
the pass still reads or writes them. O1 also needs that pass on "the renderer's queue", which is a
private field; the only way to it is a weak reference kept for tests [R, `kernels.rs`,
`queue_weak`]. And there is no "caller's next command buffer":
`render_in_place` makes and commits its own [R].

Fix. State the seam. For example, the renderer hands out a command buffer for a named list of
images read and written, and commits it with a value; the pass encodes into it. Then O1, O3,
release and the error check (design/014 Q4) hold by construction. List it among i5's interfaces.

### M4. What an image holds before its first write, after a refused render, and when the pool grows

Evidence. None of the three is in the text; "grow", "zero" and "compact" do not occur.
- **Fresh memory.** R49 gives every image texels. A region reused from a released image holds that
  image's. An effect drawn before its pass, or at pixels its pass did not write, shows another
  session's pixels. That is a leak in a compositor, and a byte difference from `cpu`.
- **A refused render.** R7 leaves its target unchanged, so the image keeps the old picture and the
  next frame draws it without an error. Say whose job that is.
- **Growth.** The renderer's buffers grow by being replaced, and one with contents to keep, such
  as the raster pool, needs a GPU copy [R, `batch.rs`, `GpuPool`]. If the image pool does the same, a
  region given out through the accessor is in the old buffer, and an upload written in place into
  the new one before the copy has run is overwritten by it [I].
- **Part of an image.** "An upload from CPU bytes (a new trait method)" has no rectangle. The
  glyph atlas of section 7 needs one: without it a new glyph uploads the atlas. A glyph atlas is
  named by every frame in flight, so each upload is staged. Coverage texels are four to a word, so
  GPU copies of two neighbouring glyphs write one word. The number of copies must not grow with
  the number of glyphs, which prediction 5 does not cover: it counts drawn images only.

Fix. A new image is zero (or drawing it before a write is an error; zero is simpler and equal on
all three). Give the signatures of the three trait methods, their errors, and what the refusing
default returns: `Error` holds only errors that `SPEC.md` defines [R, `error.rs`]. Uploads take a
rectangle; one dispatch or copy list a frame takes them all; coverage columns are aligned to a
word or merged. State growth, and that an outside pass asks for the region again each time.

### M5. The plain kernel's text does change, by this step's own edits

Evidence. Section 5: "Without the macro the preprocessed text is today's", with a test that it
equals the base's. Every kernel's source starts with a header generated from
`spinext_core::layout::STRUCTS` and the crate's kernel structs [R, `msl.rs`, `header`,
`kernel_source`]. i5 adds a paint row and an image row, and turns `InstanceRow::reserved0` into the
paint's index. If the rows go into `STRUCTS` or the field is renamed, the text of `composite`,
`place`, `segment` and every rasterize kernel changes. i5 then fails its must-pass, or the test is
loosened to pass. Nothing says how the text is preprocessed in a test either: the renderer compiles
from source at run time and Metal does not return preprocessed text.

What the claim leaves out: `Kernels::new` compiles from source at start [R]. A second form is a
second compile (of `segment` too, which is in the same file) at start, or a hitch at the first
image. A pipeline that cannot run 256 threads a group panics there [R, `make_pipeline`]; the image
form has more live values over the same 33-level stack.

Fix. Declare the new rows in a block that only the image form's source includes (as
`batch_declarations` is for rasterize) and keep the name `reserved0`, or say the field's name is
excepted. Define the test on the generated source with the image blocks stripped, against a stored
hash. Say when the second form is compiled and report its time. First page: "no GPU time", not
"nothing on the GPU".

The claim itself is sound. The rows are byte-equal, `place` and `segment` read nothing new, and
the comparison in section 5 could show it false.

### M6. Q3 has no number that would overturn it, and is measured only after four steps are built

Evidence. The bar is the state of the art among GPU renderers. The pick gives up textures, and:
- **What is given up is not all said.** Texture compression does not occur in the document: a
  photograph's ASTC or ETC2 form, or a driver's own lossless one, both open to textures only. A
  photograph is held at 4 bytes a texel. "Row-major texels may cache worse" is in section 9 and
  "Not known", not beside the pick.
- **The strongest case for it is missing.** Vello's compute renderer also filters by hand, four
  loads and its own weights, but from a *texture* (`fine.wgsl`, `textureLoad`) [R]. Integer
  weights with texel loads are ordinary; plain buffers for the texels are the unusual part.
- **A form is missing.** On Metal a texture can be a view of a buffer's bytes (memory). It keeps
  "a render writes an image, no copy" and gives texel reads through the texture unit. The table's
  "a copy from the target buffer, an image a render" is not true of it. Vulkan's nearest are texel
  buffers (memory).
- **No threshold.** "Not predicted, reported by i5: the time of an image pixel." No result of i5
  changes anything. By then i1 to i4 are built and the pool with them.

Fix. Say on the first page what makes the pick safe: **R50 fixes the bytes, not the storage, so
Q3 can change later inside `metal` without a pixel changing; Q2 cannot.** Add a probe before i2, on
a branch never merged, as design/022's e1 is: the same integer rule from a buffer, a
buffer-backed texture and a private texture, over a full-screen image at m = 0 and m = 3 and a
page of 32,000 glyph cells. Give the number, for example: "if either texture form is 1.25 times
faster in composite on two of the three, Q3 returns to the owner". Give a second one for i5: a
full-screen image against a full-screen fill. State that a tiler may reverse the result and that
the first Pixel run repeats the probe.

### M7. The `SPEC.md` text put up for approval is not complete

Evidence. Q8 asks for approval of "Section 1's text". The header says it amends R7, R14, R46 and
R47. **None of the four has text.** R7's limits stand in a bullet ("Limits (Q6)"). Also:
- **R8** says section 6 "needs only values ≤ 65025 + 255". R50 needs 66,977,792.
- **"R44's note"** stands after R45 and is about group clips. The new text replaces its
  statement that a pixel depends "on the scene at that pixel only"; say so.
- **R41, added** contradicts R41. The rule allows "any way that gives the same bytes" and names
  "an instance whose src_a is 255". The new text forbids that for an unmarked image whose texel
  has alpha 255, and for a coverage paint of value 255. No test can see the difference in bytes.
  "No implementation may read a texel to decide it" is a rule for `metal`'s design, not for pixels.
- **R12, added:** an instance with a colour image has no colour, but `Instance::color` is a
  required field and `validate_frame` checks it [R]. Is an invalid value there an error?
- **R46** needs: how an image was written, where it is stored, whether two paints name one image
  or equal ones, whether it was kept or made again. That is what makes an atlas legal.
- **R47** needs an item 12. **R7** needs rows for the image, m and the origin, and the order of
  the new checks. Say too that a surface may have 2^26 pixels and an image 2^25 texels, so not
  every render fits in an image.
- **P8** needs three conditions: the image is unmarked, the instance's clip rectangle holds the
  surface, and the footprint covers wherever g's factor is not 0.

Fix. Write all of them out. Make R41's addition an *example* ("marked opaque, so no texel is
read"), and move the ban to section 3.

### M8. The steps collide with the test kit, and the protected files are not all named

Evidence, all [R]:
- **Check 14 exists.** It is "Frames with group clips" (`conformance.rs`, `Check::ClippedFrames`).
  Images are check 15.
- **i2 cannot pass.** `run_all` runs `Check::ALL`, and the whole-suite tests of `cpu`, `simd`,
  `metal` and the staged model assert that every check is clean. A new check that fails at "not
  implemented" breaks four existing tests, against "every existing test passes". Keep it out of
  `run_all` until i5, or say which tests are ignored meanwhile.
- **The staged model is not mentioned.** `metal` has a CPU model of every stage, `composite`
  included (`spinext-metal/src/model/`), run through the same suite (`model_conformance.rs`).
  Either it learns paints in i5 or it is excused by name.
- **Test files a new check touches, not listed:** `tests/conformance.rs` in `spinext-cpu`,
  `spinext-simd` and `spinext-testkit`; `tests/gpu_render.rs` and `tests/model_conformance.rs` in
  `spinext-metal`; `goldens.rs` and `generate.rs` in the kit, for i3's new golden lines and
  generated frames. i4 says "none".
- **`COUNTERS.md` is protected and not named.** Its placed tiles use the instance's clip rectangle.
  i5 puts the footprint in `metal`'s, so on an image frame `metal` places fewer keys than the
  definition gives, and `model_counts.rs` compares the two. Say that image frames are not counted,
  or ask for one sentence there.
- **"The tests that pin `InstanceRow`'s reserved word, listed by a grep in the step"** is an open
  permission. Grepping now finds none: no file under any `tests/` directory names `InstanceRow`,
  and `reserved0` there belongs to other structs. Drop it.
- **"Nine struct literals of `Frame`, three of them in two test files" (first page) is wrong.** Six
  need a line, beside `Frame::new` itself. The two in `gpu_solid.rs` end in `..clone()` and need
  none, so that file needs no approval. The one in the `spinext-timing` binary is another `Frame`.
  The one test file is `demo_clip.rs`; `scene.rs` is in the kit.
- `validate_frame` takes a closure from a raster id to a bool and cannot look up an image's size
  and kind. Its signature, or a second function, belongs in the text: test files call it.

### M9. One thing in the narrow form must not carry over to the wide item

Evidence. "R37, added" sets the coverage to 0 outside the footprint. For whole-pixel footprints
that is exact. A rotated rectangle has edge pixels whose centre is outside it, and the raster's
partial coverage there *is* the anti-aliasing. A 40 × 24 rectangle at 30° has 150 partly covered
pixels; a footprint taken at pixel centres sets 75 of them to 0, the largest at 48% coverage [C].
Section 6 lists five things that hold and says widening adds a kind. It does not say that the cut,
the footprint in the row's clip rectangle, and the note's read set are the narrow kind's only.

Fix. Put the cut inside R50, as a property of an enlargement by 2^m, or write R37's line "with a
paint whose footprint is defined". Add to section 6: a wide paint has no footprint, its raster
alone bounds it, and texels are clamped beyond the edge. Say also that a wide row does not fit in
32 bytes: image, source rectangle, six numbers, kind and colour are at least 44. That is a table's
layout, not a pixel. The rest holds: at F = 9 to 12 bits one rounding gives R50's bytes and 32
bits suffice; at 13 they do not [C].

The price of the open door is also unsaid. "Widening changes no pixel" holds only if the wide item
filters by integers in the kernel too. A wide item that uses a sampler would be a second rule
beside this one.

### M10. What a user sees is not on the first page

Evidence. "Given up: any reduction, rotation or fractional placement" is a list of terms. In
effect: **a photograph can be drawn at 1, 2, 4, ... pixels a texel and at no other size.** Fitted
to a card, it must first be made again at exactly that size by the client. During a pinch zoom it
is remade every frame or jumps between sizes. Section 7 says so in a table cell; the owner may
stop before it. OQ-25 proposed a split for reduction (bilinear within a factor of two, from a
cached smaller copy); the design drops it without naming it.

Also missing there: **one image anywhere puts the whole frame on the second kernel.** The step
accepts up to 5% more composite time on every other pixel (prediction 4) for one emoji on a page
of text. That is a choice for the owner, not a footnote in section 5.

Fix. Both sentences on the first page, and in section 6 why OQ-25's split was not taken.

## (c) Smaller items

- **S1.** "Exactly a group whose buffer was computed earlier" lacks its exception on the first
  page: where the factor is 255 a byte may differ. That is every interior pixel of a clipped group
  at opacity 255. In 10,067 random pixels of that kind 318 differed, by one level [C]. A fade that
  ends at 255 can step by one level as it lands. No harm, but not "exactly".
- **S2.** At m = 0, the case of glyphs, emoji and an effect at full size, one read is enough. R50
  as costed does four, three with weight 0. Say whether the kernel branches; it decides the glyph
  page's cost.
- **S3.** "16 multiplications" leaves out the four that form the weights.
- **S4.** Glyphs: "keys and tiles as a glyph raster's" is not quite so. A glyph raster has no key
  in a tile it leaves empty; the image has one in every tile of its cell. (The surface-sized
  shared raster is safe: items are cut to the clip rectangle before tiles are counted [R].)
- **S5.** Vello, "not read: whether an image paint takes an opacity": the file cited answers it a
  few lines above the cited rule. An opacity other than 1 is `unimplemented!`, so it panics. A tint
  exists, with an alpha-mask mode, which is a one-channel form with a colour (`paint.rs`) [R].
- **S6.** Nothing in `crates/render` can report *scaled*: only Vello is behind that trait, and i6
  makes it *plain*. Say that the third value waits for a Spinext adapter.
- **S7.** One buffer for the pool means Metal's tracking, which is a buffer's, orders a pass that
  writes one image after every running frame that reads any other. Correct, but a cost.
- **S8.** Section 3's Pixel 11 row says "pages under 128 MiB" and no more. VF 3.8 says that
  choosing a binding by index has no established cost, and that the raster pool is already at the
  limit by capacity. A region bound as a render's target also needs the device's offset alignment.
- **S9.** "One test of a word already loaded" is the cost of the branch, not of a larger kernel's
  registers. Prediction 4 measures both, which is right; the sentence should say both.
- **S10.** Splitting tiles into two dispatches needs to know which tiles hold a paint. After
  `place` only the GPU knows. Say that the CPU decides from the items' boxes.
- **S11.** The read-set sentence's last clause (texels on the rectangle's edge) is not needed: the
  inequality already reaches the footprint's edge [C].

## (d) Checked and found right

- **R50** is the bilinear value at the pixel's centre with the edge texel repeated, rounded once,
  ties up. Derived from the texel grid, then checked against a separate definition (tent weights in
  rationals that sum to 1): 48,000 pixels, m = 0 to 8, images to 7 × 6 with inner source
  rectangles, origins at ±2^20, footprint edges [C]. Largest intermediate 255·4S² + 2S² =
  66,977,792 at m = 8; unsigned 32 bits suffice at every m.
- **Premultiplied stays premultiplied**, and an opaque image stays opaque without the mark:
  weights are non-negative and sum to 4S², and one rounding is monotone [C]. The mark and then the
  clamp is the right order.
- **P8**, on whole compositions: random trees of groups to depth 4, with clips, partial coverage,
  opacities at their extremes and invisible groups, one group replaced by its image. Equal in all
  79,974 cases with factor below 255 [C]. The reason given (R48's factor is R38's s) is the proof;
  nested and passed-through subgroups change nothing, since both sides run R40 on the same list.
- **The read set and damage note** are exact at every m from 0 to 8 [C].
- **A coverage image gives a glyph raster's bytes** where the raster's coverage is 255: s =
  div255(p·o) for every p and o [C]. The text could claim this; it is what makes a glyph cache
  invisible.
- **Example 9.11**, every number [C]. The writer's program ran here and gave its stated counts.
- **`place` needs no change.** The footprint in the clip rectangle and alpha 255 or 0 in the colour
  word give `solid_mark` what it reads, partly covered tiles included [R].
- **Two frames in flight, GPU writes:** a writer queued behind the reader is safe, and early chains
  touch no image. Both hold given M3.
- `composite` binds 11 buffers; the pool figures (62 and 185 MB); line 461; VF as cited.

## (e) What a reader deciding from the first page would get wrong

1. **That frames which make images never wait.** They wait once a frame in a steady stream (M1).
2. That photographs work (M10).
3. That "nothing on the GPU" describes any frame but one with no image at all (M5, M10).
4. That speed has been weighed. It is unknown, and nothing says what result would matter (M6).
5. That Q8 covers the whole amendment. Four of the rules it names are not written (M7).

On the picks: **Q1, Q2, Q5, Q6, Q7: yes.** Q3: yes, with M6's probe and number. Q4: yes, with M1
to M3. **Q8: not yet;** (a) once M7 is done.
