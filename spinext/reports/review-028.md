# Review of design/028 (images from outside)

Reviewed: `design/028-images-from-outside.md` as committed at `ea0ebb4` (Status: In review, 576
lines, 5,948 words), against `spinext/steps/r028.md`, `spinext/SPEC.md` (R5, R7, R46, R47, R49, R50,
the note after R45), design/014, 016, 022 (sections 4, 5), 024, 025, 026 (section 5), 029 (in review),
D-129 to D-137, OQ-32, 54, 57 to 71, `plan/background.md`, the FN notes the design quotes, the macOS
SDK's Metal headers, the `ash` source, and `images.rs`, `images.metal`, `composite.metal`,
`kernels.rs`, `msl.rs`, `model/timeline.rs`, `model/image.rs`, `spinext-core`'s `image.rs` and
`error.rs`. The brief `d028.md` does not exist in the tree, so the design was not checked against it.
Reading and small CPU calculations only; nothing built, timed or run on a GPU. Marks: [R] read at the
place cited; [C] computed here; [I] inferred here; (memory) recalled, not looked up. A bare line
number is the design's.

## (a) Verdict

**Not ready as it stands: 6 must-fix, 12 should-fix. It can go to the owner after one revision.** The
central pick (the queue never waits for a producer) is right and well argued, the two forms are the
right two, and on the renderer's side I found no order in which Spinext itself reads a texture after
the value it gave back has completed.

The faults are at the seam with the caller, which is where the owner knows most:

- the rule for several pending contents lets an old content replace a newer one, and loses damage (M1);
- three cases where a release never comes, one of them an ordinary idle screen (M2);
- "late content" is ruled per image where a paint and its content must change together (M3).

M1 to M3 are paragraphs, not rework. M2 also asks for one alternative the design does not list: the
GPU *signals* the release. A signal cannot stall the queue; only a wait can.

## (b) Must fix

### M1. Several pending contents: no order, and what a skipped content leaves behind (195-198, 288-290)

The latch rule is "for each content pending: reached, hand it over; not reached, leave it pending".
Read as written [I]:

- **Old replaces new.** Contents 2 and 3 are pending on different points. At latch A only 3 is
  reached: it is handed over. At latch B 2 is reached: it is handed over, and the picture goes back.
- **Damage is lost.** Contents 2 and 3 are both reached at one latch and the caller takes only the
  newest, the usual choice. The producer said "2 differs from 1 in P" and "3 differs from 2 in Q". The
  design says the rectangles are against "the content last shown through that use" (289-290), which a
  producer cannot know when it hands over. With Q alone, P keeps content 1's pixels; in the copied
  form P keeps content 1's *texels* in the pool image, for every later frame. The producer told the
  truth, so Q6's "a wrong one harms its own image only" does not cover it.
- **The skipped content's release is not said.** It was never copied or borrowed, so it has no done
  value. Without a rule its producer waits for ever.
- **A dead point blocks what follows it**, if order is kept. The pile behind it has no bound stated.

Proposed text, section 2:

> Contents of one image are taken in the order they were handed over. At a latch the caller takes the
> newest content whose point, and every earlier content's point, is reached; the ones between are
> *skipped*. A hand-over's rectangles are relative to the hand-over before it, shown or not; the
> caller keeps the union of the rectangles of every hand-over since the content it last took, and
> copies and damages that union. A skipped content is given back at once: no command buffer named it,
> so its done value is zero. A point that never fires holds only its own image's later contents; the
> layer above bounds how many may be pending.

If the owner would rather let a later content pass an earlier one that is late, say so as a question:
then the earlier one is dropped, never shown late.

### M2. Three cases where a release never comes (229, 303-307, 319-320, 341-342, 384-387)

1. **An idle screen.** The release is signalled when `completed()` is read, and that is read "where
   it polls its frames; no thread is added. The delay is at most one poll" (386-387). `completed`
   moves only when polled [R, `model/timeline.rs` 233-245]. A producer with one texture (copied form)
   hands over, the copy and the frame are committed, nothing else moves, and the loop goes quiet. No
   poll comes, so the producer never learns that it may draw the content that would wake the loop.
   The acquire side has the same hole: a late content is "taken by the first later frame that finds
   it ready" (42-43), and on an otherwise still screen there is no later frame.
2. **`release_image` of a borrowed image** "gives it back" (341), but it returns `Result<(), Error>`
   [R, design/024 section 2], so the done value is lost and the id is unknown afterwards.
3. **A failed command buffer.** `completed` then never passes it, and the poll panics [R, the same
   lines]. Lines 307-308 say what that does to damage, not to loans.

Proposed:

- Section 6: "While any content is pending or any done value is outstanding, the layer keeps polling,
  though no frame is drawn." Name who does it. The callback refused at 168-171 is one way.
- Section 1 and Alternatives, a new row and a question: **the renderer signals a shared event with its
  value at the end of each command buffer** (`encodeSignalEvent:value:` [R, SDK `MTLCommandBuffer.h`]). For it: release reaches the
  producer with no CPU poll and no idle case; it answers OQ-64's "hands one out for others' GPU work"
  directly; it cannot hold the queue. Against: one event in the renderer, which design/014 left out as
  a non-goal; the CPU poll still drives everything internal. The document argues only against *waits*
  (185-194) and then leaves out signals too, without a reason. The owner will ask.
- The same point on Android (memory): a client there expects a sync file, which comes from a GPU
  submit; an ordinary process cannot signal one from the CPU. So row 410's "signalled from the CPU, or
  named in the submit's signal list" is not a free choice there, and design/026's port needs the
  second.
- `release_image` of a borrowed image: refuse it (`ImageBorrowed`), so that `give_back_image` is the
  only way out of a loan. Or say that the caller must give back first and that the value is otherwise
  lost.
- One sentence in section 2 under "Never": what a failed command buffer does to loans is OQ-71's; today
  the process ends.

### M3. A content and the paint made for it must change together (199-204, 381-383; brief item 5)

Section 2 rules image by image: the frame goes with the last content. Section 6 says "a client's
update that is not ready is not applied". These differ whenever the update changes the paint too:

- **Resize.** Content 2 is larger, in a new texture, and the paint's source rectangle grows with it.
  If the content is late and the paint is not held back, the frame names the old image with a rectangle
  outside it: `PaintSourceOutOfImage`, and by R7 the *whole frame* fails [R, SPEC R7; `image.rs`,
  `validate_paints`]. One late producer then stops everybody, which is what the design promises cannot
  happen.
- **An opaque claim that starts.** Content 1 is translucent; content 2 is opaque and late. The old
  texels are drawn with alpha forced to 255.
- **An opaque claim that stops (D-130).** Section 4 never says what this damages. The changed texels
  are not enough: any texel with alpha below 255 *outside* them was read as 255 and now is not, and what
  lies below it must be drawn. The damage is the whole footprint. (If the claim wrongly stays, the
  picture is defined and nothing below goes stale, since R50 reads 255. Worth one line.)

Proposed: in section 2, "A hand-over carries the paint's fields that belong to the content: source
rectangle, opaque word, m. They take effect with the content and not before. If an update touches
several images, it is applied when all are ready." In section 4: "The changed-texel rule holds only
between two uses that differ in content alone. Where the opaque word, source rectangle, origin or m
differs, the damage is both footprints."

### M4. The copy: a dispatch and a command buffer per image *and per rectangle*, for a reason that is not so (45-47, 229-233, 252-254, 260-265)

- `copy_into_image` takes one rectangle and commits its own command buffer. A hand-over carries a list
  of them (288). So the count is one per changed rectangle, not "one small dispatch for each image that
  changed" (47, 260).
- "Each has a texture of its own, so they cannot share a binding" (263-264) is contradicted by section
  5, whose kernel binds 8 textures at once and chooses by index.
- design/024's approved prediction 5 says a frame's dispatches do not depend on how many images or
  uploaded rectangles it has, beyond one for uploads and one for growth. Line 8 says "amends nothing
  approved".
- The cost of many small command buffers on a phone GPU is not known (design/025, "Not known").

Proposed: `copy_into_images(&mut self, copies: &[ImageCopy]) -> Result<TimelineValue, Error>`, one
command buffer and one done value, ⌈textures / 8⌉ dispatches, a thread a destination word over all
rectangles as the upload kernel has a thread a staged word. Destination rectangles of one image must
not overlap within a call. Then say plainly that ⌈textures / 8⌉ remains and is an exception to
prediction 5 for the owner to accept.

### M5. "No rule of `SPEC.md` changes" is nearly right but not shown (8, 266-270, 332-334, 446)

R46's text does cover *how* texels were written and *where* an image is stored; the quotations are
exact [R]. Two other rules are not covered by it:

- **R7 lists the errors of a frame.** A frame naming an image that is held but not borrowed breaks none
  of them, yet is refused; so are `write_image` and a render into a held outside image.
- **R49: "Every texel of a new image is zero"**, tested by R47 item 12. An imported image is not zero.

Both close with a definition, no edit to the spec: "In SPEC's terms an outside image is *held* (R7) only
while borrowed; `borrow_image` makes it, with its texels already written by 'other means' (R46), and
`give_back_image` releases it. Its id outlives the loan; that is this API's convenience. Writes to it
are refused by the Metal API, above SPEC." Say also that a producer that breaks its promise (209-216)
leaves SPEC's domain, since the scene no longer has one value. Without this text the claim should be
"one sentence in R7", which the owner must approve.

### M6. design/029 is being shown at the same time and the two disagree (343-352, 279-287, 291-300)

design/028 never names design/029.

- **029 asks 028 for something 028 declines.** 029 section 5 asks that the content version "can say
  *where* an image changed, so that an upload of one ramp does not change every other ramp of the
  atlas". Section 4 and Q5 here give one count an image. Either keep, beside the count, the rectangles
  of the last few versions, or say that ramps rely on 029's rule that a row in use is never rewritten
  and that a glyph atlas under OQ-69's comparison does not benefit.
- **Two "third forms" of `composite`.** 029's ladder is plain, image, paints, "the lowest form that
  covers" a frame. An outside image under a map (a window at a fraction or a scale, the most
  Flatland-like use) needs both sets of blocks. Say which: outside blocks on top of the paints form (4
  forms), or one top form with both. The marker functions need a second pair of markers either way:
  images blocks cannot nest [R, `msl.rs` 782], and *two* hashes must hold, plain and image, as 029
  states. Line 345 names only the plain form's.
- **`Paint::pixels_reading` is right for R50's paints only.** For a paint with a map it must answer with
  the instance's box (029, section 4, "the instance's box is always enough"), or live on another type.

## (c) Should fix

- **S1 (63).** The 4.65 us of an empty dispatch: the document cited says of it "no committed table or
  report was found to hold that figure on checking. Read it as unconfirmed" [R,
  `research/spinext-overlap.md` 189-191]. Drop it, or mark it so.
- **S2 (45-46, 252-254).** "Its texture back within about a frame": the queue is serial, so the copy
  runs after everything in flight, up to two frames' GPU work. Say that. It is the copied form's real
  hold time.
- **S3 (258-259, 438-440).** The memory comparison is one-sided. Copied: one producer texture plus the
  pool image. In place: "two textures at least", three never to wait. For a full screen of 10.4 MB that
  is 20.8 against 20.8 or 31.2 [C]. In place saves memory only against a producer that keeps two or
  more textures anyway. o5's gate, "whose second copy of texels is refused by a memory budget", should
  say so.
- **S4 (366-368, 458).** The 1.05 compounds: outside over image, on top of image over plain, allows
  1.10 over plain. D-134 let the owner expect a split above 5% of the drawing step. State the bound
  against the plain form, or tell him. Also "a frame *with borrowed images*" should be "a frame that
  *names* one", else a loan not on screen puts every frame on the larger kernel.
- **S5 (364-365).** Compiling at the first import moves a compile of `composite` onto a running
  screen, the hitch design/024 avoided on purpose ("no hitch at the first image"), and
  `make_pipeline` *panics* if the form cannot run 256 threads a group [R, `kernels.rs` 510-521]. One
  client's import could then stop everybody. Compile at start when the caller declares that it will
  import, or in an explicit call; make failure an error that leaves *copied* available.
- **S6 (322-331).** One texture imported under two ids gives two loans; giving back one returns a value
  that says nothing of frames naming the other, so the producer writes what the GPU still reads. Refuse
  the second import, or state "one id a texture; a loan is the id's".
- **S7 (322, 255-258, 332-334).** The checks are incomplete. Import and copy: 2D, one sample, usage
  includes shader read, same device, and which level. Copy: rectangle not empty; for coverage, u0 and
  u1 on multiples of 4 or at the edge, which `validate_write` already requires and a kernel of whole
  words needs [R, `image.rs`]; `image` itself not an outside image. `image_pass`: an outside image has
  no pool region, so `reads` must refuse it too; and an effect over an outside image then needs a
  render into a pool image first. Say so.
- **S8 (292-299).** Cut the changed rectangle to the *source* first. As written, a rectangle that ends
  at u0 (a neighbour in an atlas) still claims S/2 pixels: of 20,000 random cases with rectangles not
  limited to the source, never too small, but 636 too large; with the cut, exact in all [C]. For
  rectangles inside the source the text's formula is exact in all 20,000 [C], as claimed.
- **S9 (482-485, 559-560).** "`spinext-core` gains one pure function" is not so: `OutsideFormat`,
  `ImageNotBorrowed`, `TooManyBorrowed` are variants of its public `Error` [R, `error.rs` 64]. "Not
  covered: ... the `Renderer` trait": there are two; o4 must change `crates/render`'s [R,
  `crates/render/src/renderer.rs` 33]. Name which.
- **S10 (62-64, 86).** The probe's textures were integer format, private, and one was bound. An outside
  texture is `Unorm`, often from an IOSurface, one of 8 chosen by index. "Costs the same" is measured
  for the first and inferred for the second. Section 5's o0 covers it; the Summary should not claim it.
- **S11 (411, 359-363).** The index differs from pixel to pixel, so on Vulkan it is *non-uniform*
  indexing, an optional feature even at the 1.3 floor of D-135 (memory). A switch over 8 constant
  bindings avoids it; say that is the fallback. Slots not in use should hold a dummy texture: Vulkan
  requires a valid one without a further feature, and Metal's API validation may object (memory).
- **S12 (456, 428).** Prediction 2 cannot fail: the renderer is never given the event. And nothing in
  o1 or o2 tests the rules most likely to be wrong, M1 to M3, since they are the caller's. Make the
  latch a small pure type (pending contents in, "take, skip, damage, give back" out), in o2, tested
  with scripted points; its false-if is "an older content after a newer", "a pixel outside the damage
  differs from a full render", "a content never given back".

## (d) Notes

- **The step order needs D-130.** On this tree `opaque` is still on `ImageDesc` [R, `image.rs`]; the
  change is on branch `spinext-opaque`, not merged. Name it as a prerequisite of o2.
- **A growth copy** raises the busy-until of *every* held image [R, `images.rs` 333-336]. An outside
  image is not in the pool and must be left out, or its give-back comes later than needed (never too
  early). The same for its range at release.
- **The ninth loan.** A producer that swaps needs room for the new texture beside the old: give back
  first, then borrow, in that order. One line.
- **339 against 48:** "held while it is on screen" and "until it is replaced" differ for an item
  scrolled off. The second is the rule.
- **196-198:** the SDK call waits for one event. "All pending points at once" is one deadline shared
  over successive calls. Fine, but say so.
- **353-358:** v/255 comes back exactly even through a 16-bit float: all 256 values, 16 and 32 bit
  [C]. The round trip can be a test in o3; it need not head a probe.
- **T = 8 and Metal's limit (359-363, 570).** A kernel may bind at least 31 textures on every Apple
  family and 128 on this machine's (memory). 8 is well inside, as is Vulkan's 16.
- **Prediction 5** compares 38 us measured on a *private* destination with a copy into the shared pool.
  100 us leaves room.

## (e) Checked and found sound

- **Races inside the renderer.** Taken in every order I could make: copy before or after uploads, with
  a growth pending, behind one or two frames in flight, in a begun frame, with a pass dropped
  uncommitted; loan, frames, give back, loan again. The value a give-back returns is at or after every
  command buffer that named the image, because each naming raises it at commit and a frame after the
  give-back is refused [R, `images.rs` 333-345]. In-flight copies and frames keep their textures
  alive: command buffers retain what they use [R, `kernels.rs` 646-652]. Refused renders commit
  nothing.
- **The case against a wait on the GPU** (185-194): one queue, a wait holds all later work, no time
  limit in the header, `signaledValue` writable [R, `MTLEvent.h`, `MTLCommandBuffer.h`].
- **What holds the previous content**: the pool image (copied) or the loan (in place). Both hold with
  the content late or never ready. Only the cost is misjudged (S3).
- **The plain kernels stay as they are**: the blocks go where the image form's are, and the paint's
  value is made in one function whose integers follow four loads [R, `images.metal`, `composite.metal`
  466-480]. The row has room: `ImageRow.page` is 0 on Metal.
- **The damage formula** against R50 and the note after R45, m = 0 to 8 (S8 aside) [C].
- **design/025 and 019:** a copy takes no slot, as uploads and passes; early chains touch no image.
  **design/016:** two pure functions on fills; no contact. **design/014:** no change needed unless M2's
  signal is taken, which adds an event and changes no rule. **design/026 section 5:** its one timeline
  semaphore is the done value's object.
- **D-131, D-134:** the third form is what D-131 foresaw (S4 for D-134). **`plan/background.md`:** the
  request made of the toy kernel fits `new_eventpair` and unforgeable objects and prejudges nothing.
- **Quotations and names:** FN's three, OQ-64 and 65, the SDK's names and versions, and all the Vulkan
  names in `ash`. 10.4 and 30.9 MB [C].
- **`cpu` and `simd` need nothing**; Forma is not touched; the give-back that returns a value because
  Vulkan needs a submit there is a good catch.

## (f) Can the owner review it in one sitting?

Not at 5,948 words and nine questions; design/025 took 4,500 with seven. He knows acquire and release
fences, so the document can lean on that. Proposed, to about 3,500 words:

1. **Open with a timeline, not prose**: one image, three contents, one late; for each latch the content
   drawn, what is copied or on loan, and when each release fires, in the two forms. It replaces most of
   lines 23-58 and would have shown M1 and M2.
2. **Four questions**: who waits (Q1); what late means, with M1's skipping and M3's "together" (Q3);
   how a release is signalled, by poll or by the GPU (new); both forms and when each is built (Q2 with
   Q9). State Q4, Q5, Q6 and Q8 as choices made, one line each. Drop Q7: the design says itself that it
   is not decided here.
3. **Cut** the second listing of the questions (509-552) to those four; section 7's table to the rows
   that shaped the design (give-back is a submit; the release object; indexing), the rest into OQ-74;
   "Not known" where it repeats the Summary; o6.
4. **Say early that o1 and o2 alone are asked for now**, and that they use no GPU.

After the revision only M1 to M3 need a second reading. Nothing found overturns a pick of the design.

---

# Second reading (design/028 at `2fe06f9`, 449 lines, 4,247 words)

Read: the revised design whole, against M1 to M6 above and design/029 as revised. Reading and one small
CPU model; same marks. A bare line number is now the revised design's.

## Verdict

**Not yet ready for the owner: three points remain, each a paragraph.** The structure, the length and
the four questions are right. M4 and M5 are closed. M1 to M3 are closed for one image in frames that
all get drawn; the walk below finds what is left with several images, a refused frame, and the new
event. M6 is nearly closed. No pick is overturned.

## What remains

### R1. A producer may write what the GPU still reads: the event has no prefix rule (113-118, 119-121)

A done value v is now "the point (event, v)". That holds only if the event cannot reach v while an
earlier command buffer still runs. Command buffer v (a frame reading texture A) and v + 1 (an upload, a
flush, a copy, anything sharing no tracked write with v): if v + 1's signal lands first, the event
reads v + 1, the point v is "reached", and A's producer writes under frame v.

- `Timeline` guards against exactly this: completed advances only over a prefix [R, design/014, "The
  counter"; `model/timeline.rs` 233-245]. design/019 section 3 states that nothing "needs command buffers
  to complete in commit order". The event would be the first thing that does.
- Whether two command buffers of one queue ever overlap on this GPU is listed as not established [R,
  `research/spinext-overlap.md` 199]. `MTLCommandBuffer.h` says nothing of other command buffers. Only
  Metal 4's queue-level `signalEvent` promises "after all GPU work prior to this point" [R,
  `MTL4CommandQueue.h` 261]. A Vulkan timeline semaphore's signal does cover all earlier submissions
  (memory).
- I do not say it happens. I say the safety of every release now rests on it, and "Not known" (445-447)
  does not list it.

Proposed: state the assumption in section 1 and "Not known". Close it in one of two ways: a source for
Metal's order; or a guard, for instance a chain of `MTLFence`s, or a wait at the head of a command
buffer on this same event at the value before its own. That wait is on the renderer's own work, not on a
producer; but it ends any overlap and hangs behind a failed command buffer, so it has a price. o0 tests
for it: a long command buffer, then a short one that shares nothing, the event read from the CPU. A test
that finds none is evidence, not proof; say so.

Also, `Timeline::commit` gives the value *after* `commit()` [R, `images.rs`, `ImagePass::commit`]; the
signal must be encoded before it. The value has to be reserved first, at every commit site. "Inside the
renderer nothing changes" (119) should say that.

### R2. A refused or dropped frame loses damage (153-156)

The caller keeps the rectangles "since the content it last *took*, and copies and damages that union".
Taken is not drawn. Latch 5 takes content 3 (copied, or C borrowed); the frame is refused, perhaps for
another session's error; latch 6 finds nothing new, or content 4 changed elsewhere. Content 3's
rectangles are gone and the old pixels stay. The first draft's sentence on a frame that failed or was
dropped is no longer in the text.

A model of one image, random contents and refusals (12 steps, 1 frame in 4 refused): wrong pixels in
13,220 of 20,000 sequences by the text's rule, 0 when the damage is kept since the content last *drawn*
[C]. Proposed: "Two unions are kept. What is *copied* is the union since the content last copied. What
is *damaged* is the union since the content that was in the last frame committed to that target; a frame
refused or abandoned clears nothing." Add a refused frame to prediction 4 and to the latch in o2.

### R3. Order is ruled per image, but updates are applied whole (147-150, 162-163, 166-167)

Update 1 holds contents X1 and Y1; update 2 holds X2. X1 and X2 are ready, Y1 is late or dead.

- By 147-150 the caller takes X2 and skips X1. When Y1 becomes ready, update 1 applies: X1 is already
  given back, and update 1's paint fields for X come back after update 2's.
- By 162-163 X1 waits for Y1, so a dead point *does* hold another image, against 166-167.

Proposed: "Order is an update's, within a session. At a latch the caller applies the longest run of
updates, from the oldest, whose contents are all ready. Of each image it takes the newest content in
that run and skips the rest; paint fields end at their last value in the run. A point that never fires
holds its own session's later updates, and no other session's." The latch type of o2 should take updates,
not contents.

## Every order walked again

| Order | Producer writes under a read? | Release never comes? |
|---|---|---|
| Copied: hand over, copy, frames in flight | no, but for R1 | no: the point is on the event |
| In place: borrow, frames, replaced, give back | no, but for R1: later frames naming it are refused, and v is the last that did | no |
| Skipped content, done value zero | no: nothing named it. If its texture is also on an earlier loan, that loan's own value still binds the producer (172-173) | no |
| Late, then ready out of order | no | no; R3 for several images |
| Never ready | no | later contents of the session wait; closing it gives them back at zero |
| Frame refused, or `abandon_frame` after an image render | no: a refused render commits nothing; a committed image render raised the value | no; the picture is wrong (R2) |
| Idle screen | no | no for a release. The acquire side still needs a loop (169-171) |
| Failed command buffer | no more reads | **yes, until OQ-71**: see below |
| Copy or import *refused* (format, size) | no | **yes as written**: the content is neither taken nor skipped. Say: given back at zero |
| Renderer closed while images are lent | no | **yes as written**: nobody gives the value. Say: give back all loans first |

**Does refusing `release_image` while lent leave a caller stuck? No.** `give_back_image` cannot fail for a
borrowed image, and needs no wait; `release_image` then succeeds at once, though frames still read the
texture, because command buffers retain it. One line is worth adding: `release_image` is on
`spinext-core`'s trait and `give_back_image` on `MetalRenderer` only, so code that holds images through
the trait must leave outside images to whoever lent them.

**The failed command buffer (130-133).** "Ends the process today, and every loan with it" is not so for a
producer in another process, which goes on waiting for an event nobody will signal; and a Rust panic ends
a thread, where the toy platform gives each component its own (`plan/background.md`). Say that a producer
waits with a limit or watches the session's end. Leaving the rest to OQ-71 is right, and the condition
set on it is the right one.

## The six items

| Item | State |
|---|---|
| M1 order, skipping | closed for one image; R2, R3 |
| M2 releases | closed for the idle screen and for `release_image`; R1 opened by the fix |
| M3 content and paint together | closed (157-163, 236-240) |
| M4 the copy | closed: one command buffer, ⌈textures / 8⌉ |
| M5 SPEC | closed: 274-279 is enough; no rule changes |
| M6 design/029 | version and damage closed. Forms differ still: 4 here (outside holds every block, compiled by `enable_outside_images`), "up to five", compiled "at first use", in 029 section 4 |

## The exception to design/024's prediction 5

**Stated plainly in section 3 (199-202) and named in the header, but not where the owner decides.** Q4 (a)
and "What approval covers" give it by number only, and the Summary's table leaves it out. Put the meaning
into Q4 (a): "a frame gets one more dispatch for every 8 outside textures that changed, or part of 8,
where design/024 promised that dispatches do not grow with images".

## Smaller points

- **A resize must copy everything.** Content 3 larger than content 2 needs a new pool image, which is
  zero; the union alone would leave the rest black. Say: the first content into an image is copied whole.
- **"One id a texture" (265-266)** does not see a second texture object over the same IOSurface, or a
  view. Compare those too, or make it the caller's duty in words. Otherwise the double loan of S6 is open.
- **Row 4 of the table** (29) has C borrowed, then A given back; 284-285 says give back, then borrow.
  Pick the second. It is the caller that swaps, not the producer.
- **One call copies for many producers**, and any bad copy refuses all of them (188-196): the error must
  name the copy's index, so that the caller drops one and not all.
- **1.10 (303-306)** counts two steps. With design/029 built there are three below the outside form or a
  fifth form: up to 1.16 [C]. Give one bound against the plain form.
- **Q3 (b)** counts "a loop that must run on an idle screen" against polling. Under (a) one still runs
  while a content is pending (169-171). Say so; (a) stands without it.
- The version (220-226) is "a count an image", but a producer in place alternates two ids: say it counts
  the contents of the image as `crates/render` knows it.
