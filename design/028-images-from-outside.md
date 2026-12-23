# 028 — Images from outside: texels somebody else writes
Status: In review
Answers: OQ-64; OQ-65 parts (2) and (3). Supplies what OQ-69 asks of
images (a content version, and where content changed). Bears on OQ-32
(the cross-session form of a timeline), OQ-1 (the toy kernel's
objects), OQ-68, OQ-70, OQ-71. Basis: D-130, D-131; design/024
(sections 2, 3, 5 and its rule O1 to O3); design/025; design/014.
Amends nothing approved. No rule of `spinext/SPEC.md` changes.

## Summary

**An image from outside is one whose texels a producer other than
Spinext renders, again and again: another renderer, a decoder, another
process. This design gives it two forms behind one protocol. *Copied*:
the producer's texture is copied into an ordinary image of Spinext's
pool, and the producer has its texture back as soon as the copy has
run. *In place*: Spinext's drawing kernel reads the producer's texture
directly, with no copy, and keeps it for as long as it is on screen.
In both, Spinext never waits on the GPU for a producer: the caller
asks, on the CPU, whether new content is ready, and a frame whose new
content is late is drawn with the content before it.**

The protocol, in the order things happen (Spinext's words, each with
the Flatland fence it serves):

1. **Import**, once: the texture and its size and kind.
2. **Hand over**, each time the producer has rendered: "this content
   is complete at this *point*" (the acquire side). A point is a
   counter and a value; a fence that fires once is a counter at value
   1. The caller polls the point, or waits for it with a time limit,
   before it builds the frame. The renderer's queue holds no wait.
3. **Use**: frames name the image in a paint, as any image (D-130:
   opaque is said there).
4. **Give back**: Spinext answers with a value of its own timeline
   (design/014). Once the renderer's completed value reaches it,
   Spinext reads the texture no more (the release side). The layer
   above turns that value into whatever its client waits on.

What is new and what is not:

- **Late content does not stop a frame.** The frame goes with the last
  content handed over; the new content is taken by the first later
  frame that finds it ready. A fence that never fires costs its own
  producer its updates and nobody else anything.
- **Copied needs no kernel change** and gives the producer its texture
  back within about a frame; it costs one small dispatch for each
  image that changed and a second copy of the texels. **In place**
  costs neither, adds a third form of the drawing kernel, and holds
  the texture until it is replaced, so its producer needs two textures
  at least.
- **A frame with no image from outside pays nothing**: the same
  kernels, byte for byte in their source, as design/024 section 5
  shows for images.
- **Damage**: a hand-over may say which texels changed. A new helper
  turns that into the pixels that read them (checked below). The
  *version* of an image's content, which OQ-69's comparison needs, is
  a count of the calls that wrote it; every such call is the caller's
  own, so the renderer keeps none.

| | |
|---|---|
| **Measured** (one Apple GPU, `spinext/reports/image-probe.md`) | Reading R50's texels from a texture costs the same as from the pool: within 1.5% on six frames. Copying a full-screen image from the pool to a private texture: 12 us at 1280 × 800, 38 us at 2048 × 2048 |
| **Reasoned** | The copy the other way costs about the same [I]. A nearly empty dispatch costs 4.65 us (`research/spinext-overlap.md`), so a changed image costs tens of microseconds, not hundreds [I] |
| **Computed** | The pixel rectangle of a changed texel rectangle: 20,000 random cases, never too small, tight in all [C] |
| **Not known** | Anything on Vulkan or a tile-based GPU. Whether a texture's 8-bit values come back exactly through a kernel's read (probe o0). How many textures a kernel may bind on Metal (not looked up) |

Cost to build: copied, about 250 lines and one kernel [I]; in place,
about 300 more and a third compile of `composite` [I]. Nothing is
built before approval, and most of it not until a producer exists.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 Who waits for the ready point | the caller, on the CPU; the queue never | 2 |
| Q2 Copied, in place, or both | both designed; copied built first, in place on a gate | 3, 5 |
| Q3 A frame whose content is late | goes with the last content; nothing times out | 2 |
| Q4 The fence at the renderer's boundary | a point: counter and value | 1 |
| Q5 Where a content version lives | with the caller; the renderer keeps none | 4 |
| Q6 Are "changed" rectangles trusted | yes; a wrong one harms its own image only | 4 |
| Q7 The toy protocol's release fence | one for each use of an image, as Flatland2's binding | 6 |
| Q8 Textures in place at one time | 8°; past that the caller copies | 5 |
| Q9 When to build | o1 and o2 now (no GPU); the rest with a producer | Steps |

## Terms

- **Producer**: whoever writes an outside image's texels. It is not
  on the renderer's queue; a pass of the caller's on that queue is
  design/024's `image_pass`, not this.
- **Outside image**: an image whose texels a producer writes.
  **Copied**, **in place**: the two forms above.
- **Content**: what the texels hold after one round of the producer's
  work. **Version**: a count of an image's contents.
- **Point**: a counter that only rises, and a value of it. *Reached*
  when the counter is at or past the value. **Ready point**: reached
  when a content is complete. **Done value**: a value of the
  renderer's timeline; when completed reaches it, Spinext has
  stopped reading.
- **Borrowed**: an in-place image between hand-over and give-back.
- **Latch**: the moment a frame's content is fixed by its caller.
- Value, completed, busy-until, in flight: design/014's. Pool, image
  form, footprint, O1 to O3: design/024's.
- Marks: [R] read in the source named; [M] measured; [C] computed
  here; [I] inferred; [N] not known; "(memory)" recalled, not looked
  up; ° a threshold this design sets. SDK: the Metal headers of the
  macOS SDK on the development machine. ASH: the `ash` binding's
  source in the local crate cache (names only; what the names mean is
  from memory wherever it is said). FN:
  `research/effects-taxonomy-notes/fuchsia-ca-css.md`.

## Context

- design/024 gives Spinext images whose every writer is a command
  buffer the renderer commits (O1). D-131 keeps them in a plain buffer
  and expects "a second form of the drawing kernel that reads
  textures" for images from outside.
- OQ-65 asks for the two fences; OQ-64 for the mechanism: a frame can
  today neither name an outside value to wait for nor hand one out.
- The repository's toy platform is a plan and not yet code:
  `plan/background.md` names `Kernel::new_eventpair()` and channels;
  no crate holds a kernel, an event or a fence [R, `crates/`,
  `spinext/crates/`]. So this design fixes what the renderer offers
  and asks, and leaves the toy object to the toy platform's design
  (roadmap M2), with one request of it (section 6).
- FN records, of Flatland: `pass_acquire_fences` among
  `TrustedFlatlandFactory`'s scheduling options, and Flatland2's
  release fence for each binding, which "lets an image be swapped
  every frame". Nothing more about either API is assumed here.
- Fences that never fire have a history: FN's sibling notes record
  Android restricting a cache because some drivers waited on one,
  "causing ANRs system-wide" [R,
  `research/effects-taxonomy-notes/followup-3-removed-caches.md`].

## Goals / Non-goals

Goals: import, hand-over, use and give-back for both forms; a frame
that never waits for a producer; what a late or absent signal does;
the version and the changed texels; the kernel's form that reads
textures; what is Metal's and what Vulkan's; nothing paid by frames
without such images.

Non-goals: Spinext rendering *into* a texture somebody else owns
(its target is a buffer [R, design/024 Context]; OQ-73); video,
YCbCr and protected content (display layers, OQ-25); formats beyond
8 bits a channel (OQ-70); a blend that replaces (OQ-68); the wide
item (design/024 section 6); the toy kernel's object itself; OQ-69's
comparison, which stays parked (D-133).

## Design

### 1. The fence at the renderer's boundary

**Conclusion: a point, counter and value (Q4). It is the one shape
that every platform's object fits, and Spinext's own timeline is
already one.**

| Platform object | As a point |
|---|---|
| Metal shared event | its `signaledValue` against a value [R, SDK `MTLEvent.h`] |
| Vulkan timeline semaphore | its counter against a value (memory) |
| A fence that fires once (a Zircon event, an Android sync file) | a counter of its own, value 1 |
| Spinext's timeline | `completed()` against a `TimelineValue` [R, design/014] |

- **`spinext-core` gains no platform type.** A point is given to the
  renderer's crate as that backend's object; `spinext-core` and the
  trait see only `TimelineValue`, which exists.
- **Reading a point** is two operations, neither on the GPU: *is it
  reached* (never blocks) and *wait until reached or until a time
  limit*. On Metal both are in the SDK: the property, and
  `waitUntilSignaledValue:timeoutMS:` (macOS 12) [R, SDK]. A callback
  form exists (`notifyListener:atValue:block:`) and is not used: it
  needs a binding feature the crate does not enable and a thread of
  Metal's choosing (design/014, "The counter").
- **Handing a point out** (OQ-64's other half): every render already
  returns its value (`InPlace::value`, `ImageRender::value`,
  `ImagePass::commit`). An outside reader of Spinext's output waits
  for `completed() ≥ value`. Turning that into an object another
  process holds is the layer above's work, on the CPU (section 6).

### 2. Hand-over, waiting, and content that is late

**Conclusion: the caller reads the ready point before the latch (Q1).
The renderer is told only of content that is complete, and its queue
never holds a wait on anything outside it. A frame whose content is
late goes with the last content (Q3).**

- **Why not a wait on the GPU.** Metal can encode one
  (`encodeWaitForEvent:value:` "pauses execution of this command
  buffer until the specified event reaches a given value" [R, SDK
  `MTLCommandBuffer.h`]; no time limit is offered there). Spinext has
  one serial queue and two frames in flight, so a command buffer that
  waits holds every later one: all sessions' frames, uploads, flushes,
  and every `wait_until`. One producer could stop the display. The
  event can be forced from the CPU (`signaledValue` is writable [R]),
  which frees the queue but makes the frame read half-written texels:
  pixels that depend on timing, which R46 forbids.
- **What the caller does** at each latch, for each content pending:
  reached, hand it over; not reached, leave it pending. It may first
  wait with a limit, for all pending points at once, if its schedule
  has slack; that is its policy, not the renderer's.
- **Late.** *Copied*: no copy is issued; the pool holds the content
  before, and the frame draws that. *In place*: the image borrowed
  before is still borrowed, because nothing has replaced it, and the
  frame names it. A producer with one in-place texture and nothing
  borrowed has nothing to show: its item is left out, or a
  placeholder drawn, as the layer above decides.
- **Never.** Content whose point is never reached stays pending until
  its image is released. There is no timeout that kills: nothing is
  held that a timeout would free. The layer above may count late
  latches a session (OQ-54's question again).
- **What a producer must keep to.** After its ready point is reached
  it does not write the texture until the done value has completed.
  If it does, the pixels inside that image's footprint are not
  defined, in that frame and in later ones that redraw them. Nothing
  outside the footprint is touched: reads are clamped to the source
  rectangle before the load, as every read is (design/024 section 3,
  "Safety"). This is the one place where Spinext's bytes rest on
  somebody else's conduct.
- **Trusted producers, later.** A wait on the GPU saves the producer
  a latch of delay and is safe where the producer cannot fail to
  signal (a decoder in the same process). It reads as this
  repository's notes list `pass_acquire_fences`: an option a trusted
  factory grants. It is not designed here (OQ-72).

### 3. Copied

**Conclusion: a copy is an upload whose bytes come from a texture. It
obeys design/024's upload rules, commits at once, and returns the
done value.**

On `MetalRenderer` only:

    pub fn copy_into_image(&mut self, image: ImageId, rect: TexelRect,
        from: &Texture, origin: (u32, u32))
        -> Result<TimelineValue, Error>;

- `image` is an ordinary image, made by `create_image`. `rect` is the
  part of it written; `origin` is where that part begins in `from`.
  A producer that says what changed gets a copy of that part only.
- **Formats.** `RGBA8Unorm` and `BGRA8Unorm` for a colour image,
  `R8Unorm` for a coverage image; the bytes are taken as stored, with
  no conversion from sRGB, as R5's bytes are (design/024 section 4).
  Anything else is refused. A texel whose colour exceeds its alpha is
  valid, as any texel is (R50's clamp).
- **One kernel, one dispatch a copy:** a thread a destination word,
  reading the texture by whole coordinates. A blit would do for
  `RGBA8Unorm` (the SDK has texture to buffer [R,
  `MTLBlitCommandEncoder.h`]) but not for the other byte order or
  for coverage's four texels a word; one path is kept.
- **Order.** The copy is a writer under O1 and an upload under O3:
  uploads pending to the image go at the head of its command buffer,
  so call order holds. While a growth copy of the pool is pending,
  that goes first in the same command buffer.
- **Committed at once**, in a command buffer of its own, so that the
  done value is early: the producer has its texture back when the
  copy has run, not when a frame has.
- **Errors**, before anything is committed: `UnknownImage`; the
  rectangle not inside the image, or `origin` and the rectangle not
  inside the texture (`TexelRectOutOfImage`); a format refused (a new
  error, `OutsideFormat`).
- **Cost.** Time: Summary. Memory: the texels twice, 10.4 MB for
  1080 × 2400 and 30.9 MB for 3456 × 2234 [C]. Dispatches: one for
  each image that changed in a frame. That grows with changed outside
  images, against the rule that a frame's dispatches do not grow
  with its items (design/024, prediction 5); each has a texture of
  its own, so they cannot share a binding. It is the price
  of this form and the reason for the other.
- **`cpu` and `simd`** need nothing: there a producer writes with
  `write_image`. R46 already says pixels do not depend on "how an
  image's texels were written ... any other means" nor on "where and
  how an image is stored", so no rule changes and the references are
  today's.

### 4. Version and damage

**Conclusion: the renderer still does not see a texel change. The
caller knows every change, because every writer is a call it makes;
it keeps the version (Q5) and derives the damage from the changed
texels a hand-over states (Q6).**

- **Version.** One count an image, raised by each call that writes
  it: `write_image`, `render_to_image`, a pass that named it under
  `writes`, `copy_into_image`, `borrow_image`. It is kept beside the
  image's id by the layer that makes those calls (`crates/render`'s
  image record once i6 is merged). OQ-69's comparison, when it is
  built, compares a paint by image, version, source rectangle,
  origin, m and the opaque word. An in-place producer that alternates
  two textures presents two ids; whether its new content equals what
  was shown is then the producer's statement below, not a version's.
- **Changed texels.** A hand-over carries a list of texel rectangles,
  or none, meaning all. They say where the new content differs from
  the content last shown through that use.
- **From texels to pixels**, a pure function in `spinext-core`
  (`Paint::pixels_reading(TexelRect) -> Option<Rect>`), from the note
  after R45: a changed rectangle [c0, c1) on one axis, under a paint
  with source [u0, u1), origin a and S = 2^m, is read by pixels
  [a + S·(c0 − u0) − S/2, a + S·(c1 − u0) + S/2) for m ≥ 1, and by
  [a + (c0 − u0), a + (c1 − u0)) at m = 0, cut to the footprint.
  Checked against R50's weights on 20,000 random cases, m = 0 to 8:
  never a reader outside, and the bound met at both ends in every
  case [C]. The caller adds the result, cut by the instance's clip,
  to the frame's damage, for each paint that names the image.
- **Trust (Q6).** A rectangle that is too small leaves old pixels on
  screen inside that image's footprint and nowhere else; in the
  copied form, old texels in its own pool image. FN notes of
  Flatland's hints that wrong ones "can leave stale pixels" and that
  no engine code reads them yet. A caller that does not trust a
  producer passes none.
- **After a frame that failed or was dropped** every image counts as
  changed everywhere (OQ-71).

### 5. In place

**Conclusion: three calls and a third form of `composite`. The image
keeps one id for its life; what changes is whether Spinext holds
it.**

    pub fn import_image(&mut self, desc: ImageDesc, texture: &Texture)
        -> Result<ImageId, Error>;
    pub fn borrow_image(&mut self, image: ImageId) -> Result<(), Error>;
    pub fn give_back_image(&mut self, image: ImageId)
        -> Result<TimelineValue, Error>;

- **Import** checks size and format (section 3's list) and retains
  the texture. The image is not borrowed. Across processes on macOS
  the texture is made from an IOSurface by the caller
  (`newTextureWithDescriptor:iosurface:plane:` [R, SDK]); the
  renderer never names an IOSurface.
- **Borrow** is the caller's statement that the content is complete
  and will not be written. **Give back** ends it and returns the
  image's busy-until: the value of the last command buffer that named
  it, which the pool already keeps for every image [R,
  `spinext-metal/src/images.rs`, `Held`]. Zero if none did.
- **A frame that names an image not borrowed is refused**
  (`ImageNotBorrowed`), as R7's errors are: by the calls made, never
  by timing. So is `write_image` or a render into an outside image.
- **How long it is held.** A frame that redraws only its damage reads
  an image in every later frame whose damage reaches it, not just in
  the frame where it changed. So an in-place image is held while it
  is on screen and given back when another has replaced it. A
  producer needs two textures, and three never to wait with two
  frames in flight [I].
- **`release_image`** of a borrowed image gives it back; the texture
  is let go when its done value has completed.
- **The kernel: the outside form.** `composite` gains a third form
  beside the plain and image forms, built as design/024 section 5
  builds the second: blocks between markers, the plain form's source
  unchanged outside them, shown by the same hash test. The blocks: an
  array of T textures; in an image's row, a kind bit and a texture
  slot where the pool's base and page are; a load that reads four
  texels (one at m = 0) by whole coordinates and turns each channel
  into its byte. From there R50's integers are untouched, so the
  bytes are the pool's bytes. The opaque word forces alpha as now, so
  a texture with no meaningful alpha is drawn rightly when marked.
- **Exactness of the load** rests on an 8-bit value v coming back as
  v/255 and ⌊v/255 · 255 + 0.5⌋ being v [I]; probe o0 checks all 256
  values of each channel in both byte orders. If it fails, the load
  goes through an integer view of the texture, as probe i0's
  textures were read [R, `spinext/reports/image-probe.md`]; whether
  such a view may be made of an IOSurface's texture is not known [N].
- **T = 8° borrowed at one time (Q8).** A ninth `borrow_image` fails
  (`TooManyBorrowed`) and the caller copies that one instead. Vulkan
  requires 16 sampled images a stage at least (memory, as
  design/024); Metal's limit was not looked up [N]. Choosing among
  bound textures by index in the kernel has no measured cost.
- **Compiled** at the first import, not at start: a start with no
  outside image pays no third compile.
- **A frame with borrowed images** runs the outside form on all its
  tiles, as a frame with images runs the image form (design/024 Q10),
  under the same 1.05 rule.
- **design/025.** A copy and a give-back take no slot. The per-tile
  path (design/023) forms its source colour where `composite` does;
  the blocks fit both.

**The abstraction** (`crates/render`): a renderer reports, of outside
images, *none*, *copied* or *in place*. A hand-over there is: image,
content (a texture of the backend's, behind an opaque handle), the
changed rectangles; it answers with something that says when the
producer may write again. Vello is *none* until someone asks.

### 6. What the layer above does, and what is asked of the toy kernel

- **Acquire.** The session layer holds its clients' fences, reads
  them on the CPU at the latch, and hands over what is ready. A
  client's update that is not ready is not applied.
- **Release.** For each use that ends, the layer holds the done
  value; when `completed()` reaches it, it signals the client's
  object. It polls where it polls its frames; no thread is added.
  The delay is at most one poll.
- **Per use (Q7).** One done value belongs to one image's one loan,
  so the natural object is one fence for each use of an image, as FN
  records of Flatland2's binding. A list for each present can be
  signalled from the same values. Which the toy protocol has is the
  owner's to say, in the toy platform's or the session's design.
- **Asked of the toy kernel** (roadmap M2, OQ-1): an object that
  fires once, cannot be forged, can be given to another component,
  and can be read without blocking and waited for with a limit. As a
  point it is a counter at value 1. Whether the kernel also offers a
  counter with values across sessions is OQ-32's last open part; this
  design works with either.

### 7. What is Metal's, what is Vulkan's (D-103)

Names under Vulkan are read in ASH; what they do is from memory and
none of it has been run.

| | Metal (this design, built) | Vulkan (a port) |
|---|---|---|
| The texels | a texture; from an IOSurface across processes; a shared texture handle also exists [R, SDK] | an image on imported memory: `KHR_external_memory_fd`, `EXT_external_memory_dma_buf`, `ANDROID_external_memory_android_hardware_buffer`, `FUCHSIA_external_memory` with `FUCHSIA_buffer_collection` |
| Taking and returning it | nothing is encoded; the protocol orders it | a transfer of ownership from and to `QUEUE_FAMILY_EXTERNAL` or `QUEUE_FAMILY_FOREIGN_EXT`, with a layout change, in Spinext's own command buffers. So give-back is a small submit there, and the done value is that submit's. This is why `give_back_image` returns a value and is not a query |
| The ready point | a shared event's value, read on the CPU [R] | a timeline semaphore's counter inside one process; across processes a fence that fires once: a sync file (`KHR_external_semaphore_fd`, `SYNC_FD`) on Android, a Zircon event (`FUCHSIA_external_semaphore`, `ZIRCON_EVENT_FUCHSIA`) on Fuchsia. A timeline semaphore cannot be exported as a sync file (memory) |
| The done value | the renderer's timeline, polled from command buffer status [R, design/014] | the port's one timeline semaphore (design/026 section 5); a fence for a client is signalled from the CPU, or named in the submit's signal list |
| Reading in the kernel | texel loads from a bound texture | sampled images in compute; an array chosen by index needs a device feature (memory); T ≤ 16 without more |
| The copy | cheap where the CPU and GPU share memory [M, one direction] | on a tile-based GPU not known; bandwidth is dearer there, which favours in place |
| Ordering between queues | not relied on: whether hazard tracking orders two queues' use of one texture is not known [N] | not relied on |

`EXT_metal_objects` names an import of an IOSurface and of a shared
event [R, ASH]; whether the Vulkan layer of design/026 offers it is
not known, so a test of the Vulkan side on this machine is not
promised.

## Steps

Tests first; each waits for the one before; a failed must-pass stops
for the owner. o0 is a probe on a branch, never merged.

| Step | Does | Must pass |
|---|---|---|
| o1 | `spinext-core`: `Paint::pixels_reading`, with tests in a new file | equal to a brute-force count from R50's weights on generated paints, m = 0 to 8; no existing test changes |
| o2 | The model (`spinext-metal/src/model/`, on the CPU): a copy as an upload with a source; borrowed and given back; done values; tests in a new file, completions delivered by the test | a copy keeps call order with uploads before and after it and with a growth pending; a frame naming an image not borrowed is refused; a give-back's value is the last reader's, with two frames in flight; `tests/timeline_model.rs` and the image model's tests pass unchanged |
| o0 | Probe: the 8-bit round trip of section 5; the copy kernel's time at 1280 × 800 and 2048 × 2048, whole and a 256 × 256 part; `composite` reading R50 from 1 and 8 bound textures against the pool; a texture made from an IOSurface read by a kernel | the round trip exact, or the integer view shown to work; each ratio with its interval |
| o3 | `metal`: `copy_into_image`, its kernel, the two point operations; a test producer on a second queue of the same device, its event set by the test | bytes equal `cpu`'s for every accepted format; content not ready at the latch leaves the frame's bytes those of the content before; the done value is not complete while the copy is held and complete after; frames without outside images: the stripped source hash is the base's |
| o4 | `crates/render`: the capability, the hand-over, the version, damage from changed rectangles (needs i6 merged) | inside the damage equal to a full render after a partial change, at m = 0 and m = 3 |
| o5 | In place: the three calls, the outside form | check 15's frames with every image borrowed give `cpu`'s bytes; the hash; a ninth borrow refused; prediction 4 |
| o6 | The report: each prediction against its row | fails if a prediction has no row |

**When (Q9).** o1 and o2 follow approval; they use no GPU. o0, o3 and
o4 start when a producer exists in this repository: the toy session
layer (roadmap M4), or a demo that shows another renderer's output.
**o5's gate:** a producer for which the copy takes 2%° or more of a
frame's GPU time, or whose second copy of texels is refused by a
memory budget the owner sets, or the first run on a tile-based GPU.

GPU time at a timing gate [I]: o0 about 10 minutes; o3 and o5 about
15 each, for the comparisons of frames without outside images.

**Existing tests and protected files.** None changes in o1 to o4.
`spinext/SPEC.md` and `spinext/COUNTERS.md` are not touched. o5 adds
blocks to `composite.metal` and to the source generator, as step i5
did; if any step finds a test that must change, it stops and names
it.

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | A frame with copied or in-place images gives `cpu`'s bytes for the same texels | a byte differs |
| 2 | No render call blocks on a producer: with a producer's event never set, `FrameLog::waits` of every frame equals that of the same frames with no pending content | a wait is counted |
| 3 | A frame with no outside image: the stripped source hash is the base's and no `frame_wall` or composite row is established slower | the hash differs, or a row is slower in two comparisons (D-66) |
| 4 | The outside form on frames of pool images only: composite within 1.05 of the image form [I] | above 1.05: tiles are split, as design/024 Q10 |
| 5 | A copy of a full-screen image costs at most 100 us° of GPU time at 2048 × 2048 on the development machine [I, from 38 us measured the other way] | more: stops for the owner before o4 |
| 6 | Damage from changed rectangles: pixels inside equal a full render's, and no pixel outside differs from one | either fails |

## Testing plan

- **Without a GPU:** o1's property against brute force; o2's model
  with scripted completions, so that "late", "never" and "given
  back" are facts of the test and not of a GPU's speed.
- **`metal`:** a producer that is a second command queue writing a
  texture, with a shared event the test sets from the CPU (the
  property is writable [R, SDK]). Cases: ready before the latch, after
  it, never; a copy with uploads on both sides; a copy during growth;
  a producer that writes while borrowed (only that the frame
  completes and no pixel outside the footprint differs); release
  while borrowed. No new tooling.
- **Conformance** stays `cpu`'s: an outside image's reference is an
  ordinary image with the same texels.

## Portability notes

Core-portable: the protocol's four steps, the point, the done value,
the helper of section 4; they are what a Flatland-like session layer
needs of any renderer. Prototype-only: the two Metal forms. Forma is
not touched: behind the abstraction it reports *none*, or *copied*
through its own image upload, with no promise of bytes (design/024
section 8). No Vello or Metal type leaves its crate; `spinext-core`
gains one pure function and no dependency.

## Alternatives considered

| Alternative | For it | Against it |
|---|---|---|
| **A wait encoded on the GPU for every producer** | no latch of delay; the caller does nothing | one producer that does not signal stops every session's frames; a forced signal gives pixels that depend on timing |
| **A frame that waits, with a limit, inside the renderer** | fewer late contents | a blocking call in the render path, which design/014 removed; the same wait is the caller's to make before the latch if it wants it |
| **Copied only** | no third kernel form, no borrowed state | the texels twice and a dispatch a changed image for ever; D-131 expects the other |
| **In place only** | no copy; the natural form for a compositor | a producer with one texture cannot be served; the whole protocol waits for the kernel work |
| **Re-import for each content** in place of borrow and give back | two calls fewer | an id and a texture object each frame for each producer; on Vulkan an import each frame |
| **The version kept in the renderer**, returned by every writer | one definition | every writer's signature changes, the trait's included, for a number the caller can count |
| **A fence that fires once as the boundary's type** | exactly Flatland's object | Metal's and Vulkan's own objects are counters; one more object for each content |

## Open questions introduced

- **OQ-72 — A wait on the GPU for trusted producers:** who may be
  granted it, and what bounds it. Section 2.
- **OQ-73 — Spinext as a producer:** rendering into a texture
  somebody else owns, where today's target is a buffer; a copy out,
  or a target form of the kernel.
- **OQ-74 — Outside images on Vulkan:** which import a port takes
  first, and whether the layer on this machine can test it.

## Questions for the owner

**Q1. Who waits for the ready point.** (a) The caller, on the CPU,
before the latch; the queue never waits (pick): no producer can stop
a frame; content is one latch later than it could be. (b) The GPU,
by a wait encoded in the command buffer: no delay; one producer can
stop all. (c) (a) now, and (b) later for producers that are trusted
(OQ-72).

**Q2. Copied, in place, or both.** (a) Both designed here; copied
built first, in place on o5's gate (pick): the whole protocol is
tested with no kernel change; the copy's cost is small on this GPU
[M, I]. (b) In place first: D-131's direction and no copy; the
protocol waits for the kernel's third form. (c) Copied only.

**Q3. A frame whose content is late.** (a) It goes with the last
content; nothing times out (pick). (b) The renderer waits up to a
limit, then goes: fewer late contents, a blocking render. (c) The
frame is held until the content is ready.

**Q4. The fence at the boundary.** (a) A point, counter and value;
a fence that fires once is value 1 (pick). (b) Fire-once only.

**Q5. The version.** (a) Counted by the layer that makes the writing
calls (pick). (b) Kept by the renderer and returned by every writer:
the trait changes.

**Q6. Changed rectangles.** (a) Trusted; a wrong one shows old pixels
inside its own image (pick). (b) Never taken: every hand-over damages
the whole footprint.

**Q7. The toy protocol's release fence.** (a) One for each use of an
image (pick, to be settled in the session layer's design). (b) A list
for each present. Only the owner knows which the prototype should
show; the renderer serves both.

**Q8. Textures in place at one time.** (a) 8°, then the caller copies
(pick). (b) As many as the device binds, by a table of textures:
more to build, a limit that differs by device.

**Q9. When to build.** (a) o1 and o2 now, the rest when a producer
exists (pick): the rules are settled and checked in a model at no
GPU cost. (b) Everything through o4 now, with a test producer only.
(c) Nothing until the session layer is designed.

## What approval covers

This design with its picks; steps o1 and o2 at once; o0, o3 and o4
when Q9's condition is met, and o5 on its gate, each on its
must-pass, with about 40 minutes of GPU time in all at timing gates;
OQ-72 to OQ-74 entered. Not covered: any change to `SPEC.md`,
`COUNTERS.md`, the `Renderer` trait or an existing test; the toy
kernel's object and the session protocol; a wait on the GPU; a
Vulkan port; rendering into an outside texture.

## Not known

- Every time on any GPU but one, and the copy's own time on that one
  (measured in the other direction only).
- Whether a kernel's read of an 8-bit texture is exact; whether an
  integer view of an IOSurface's texture can be made.
- Metal's limit on textures bound to a kernel; the cost of choosing
  one of 8 by index.
- Whether Metal's hazard tracking orders two queues' use of one
  texture; the design does not rest on it.
- All of section 7's Vulkan column beyond the names.
- How Flatland's two APIs define the moment each fence fires, beyond
  what FN records; section 6 is written so as not to depend on it.
