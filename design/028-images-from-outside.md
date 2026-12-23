# 028 — Images from outside: texels somebody else writes
Status: In review
Answers: OQ-64; OQ-65 parts (2) and (3). Supplies what OQ-69 and
design/029 ask of images (a content version that says where). Bears on
OQ-32, OQ-1, OQ-71. Basis: D-130, D-131; design/024 (sections 2, 3, 5;
rules O1 to O3); design/014; design/029. Brief: part C of
`spinext/steps/day-1223.md`. Amends: design/024's prediction 5, by one
exception (section 3). No text of `spinext/SPEC.md` changes (section 5).

## Summary

**An image from outside is one whose texels a producer other than
Spinext renders, again and again. It has two forms behind one
protocol. *Copied*: the producer's texture is copied into an ordinary
pool image, and the producer has it back when the copy has run. *In
place*: the drawing kernel reads the producer's texture, with no copy,
until another content replaces it. Spinext's queue never waits for a
producer. Its releases are signalled by the GPU, so they arrive
whether or not anybody is drawing.**

One image, three contents; content 2 is late. A *latch* is the moment
a frame's content is fixed. A, B, C are the producer's textures.

| Latch | Ready points reached | Drawn | Copied form | In place | Released to the producer |
|---|---|---|---|---|---|
| 1 | 1 | 1 | copy of 1 committed | A borrowed | copied: A, when the copy has run |
| 2 | 1 | 1 | nothing | A still borrowed | nothing |
| 3 | 1, 3 (2 not) | 1 | nothing: 3 waits behind 2 | the same | nothing |
| 4 | 1, 2, 3 | 3 | one copy from C, of what 2 and 3 changed together | C borrowed, then A given back | B at once (skipped, never read); copied: C when the copy has run; in place: A when the last frame that named it has run |

**Asked for now: steps o1 and o2 only, which use no GPU.** The rest
waits for a producer in this repository.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 Who waits for a ready point | the caller, on the CPU, before the latch; the queue never | 2 |
| Q2 Late content | order kept; the newest ready content is taken, those between skipped; a content and its paint fields change together | 2 |
| Q3 How a release is signalled | by the GPU, on one shared event that carries the renderer's values | 1 |
| Q4 The forms, and when | both designed; copied built first, in place on a gate | 3, 5, Steps |

Choices made, open to the owner's word:

- The fence at the renderer's boundary is a *point*, a counter and a
  value; a fence that fires once is a counter at value 1 (section 1).
- The content version is counted by the layer that makes the writing
  calls, with the rectangles of its last 8° versions (section 4).
- A producer's "changed" rectangles are trusted; a wrong one shows old
  pixels inside its own image only (section 4).
- At most 8° textures are borrowed at one time; a ninth is copied
  (section 5).

Measured, on one Apple GPU (`spinext/reports/image-probe.md`): R50
read from a private integer texture costs what the pool costs, within
1.5%; a full-screen copy, pool to private texture, takes 12 us at
1280 × 800 and 38 us at 2048 × 2048. The copy the other way and
everything on Vulkan or a tile-based GPU are not measured.

## Terms

- **Producer**: whoever writes an outside image's texels, on a queue
  that is not the renderer's. **Content**: the texels after one round
  of its work. **Hand-over**: its statement that a content is
  complete at a point.
- **Point**: a counter that only rises, and a value; *reached* when
  the counter is at or past the value. **Ready point**: a content's.
  **Done value**: a value of the renderer's timeline (design/014);
  once reached, Spinext reads the texture no more.
- **Borrowed**: an in-place image between `borrow_image` and
  `give_back_image`. **Update**: the contents and paint fields the
  layer above applies together.
- Marks: [R] read in the source named; [M] measured; [C] computed
  here; [I] inferred; [N] not known; "(memory)" recalled; ° a
  threshold set here. SDK: the Metal headers of the macOS SDK on the
  development machine. ASH: the `ash` binding in the local crate
  cache, for names only. FN:
  `research/effects-taxonomy-notes/fuchsia-ca-css.md`.

## Context

The toy platform is a plan, not code: no crate holds a kernel, an
event or a fence [R, `crates/`, `spinext/crates/`]. FN records
`pass_acquire_fences` as an option of `TrustedFlatlandFactory` and
Flatland2's release fence for each binding; nothing more of either
API is assumed.

## Goals / Non-goals

Goals: the protocol for both forms; no frame stopped or failed by a
producer; a release that always comes; nothing paid by frames without
such images. Non-goals: rendering into a texture somebody else owns
(OQ-73); video and protected content (OQ-25); formats beyond 8 bits a
channel (OQ-70); the toy kernel's object and the session protocol;
OQ-69's comparison (parked, D-133); recovery from a failed command
buffer (OQ-71).

## Design

### 1. Points, and how a release is signalled

**Conclusion: every fence is a point. The renderer signals one shared
event with each command buffer's value, on the GPU (Q3). A release is
a point on that event.**

| Platform object | As a point |
|---|---|
| Metal shared event | `signaledValue` against a value [R, SDK `MTLEvent.h`] |
| Vulkan timeline semaphore | its counter against a value (memory) |
| A fence that fires once (Zircon event, Android sync file) | a counter of its own, value 1 |

- **Reading a point** is done on the CPU: *is it reached*, and *wait
  until reached or a time limit* (`waitUntilSignaledValue:timeoutMS:`
  [R]). Several points share one deadline, call after call.
- **The renderer's event.** Every command buffer that gets a value
  ends with `encodeSignalEvent:value:` on one shared event, with that
  value [R, SDK `MTLCommandBuffer.h`]. A signal cannot hold the queue;
  only a wait can. A done value v is the point (event, v), which a
  producer, in another process too, reads or waits for itself: no
  poll of Spinext's, no frame, no thread.
- **Inside the renderer nothing changes:** `completed` is still
  learned by polling command buffer status. The event is one object
  more, which design/014 left out as not needed then.
- **The alternative, a poll** by the layer above. `completed` moves
  only when polled [R, `model/timeline.rs`], so on an idle screen the
  layer must keep polling while a done value is outstanding, or a
  producer with one texture never draws the content that would wake
  the screen. On Android a client expects a sync file, which comes
  from a GPU submit (memory), so a port needs the GPU's signal anyway.
- **OQ-64's other half:** an outside reader of Spinext's output waits
  for the point (event, the render's value).
- **A failed command buffer** ends the process today (design/014
  picks a panic), and every loan with it. Whatever OQ-71 designs must
  set the event past every outstanding done value before it goes on;
  `signaledValue` can be written from the CPU [R].

### 2. Hand-over, order, and late content

**Conclusion: the caller reads ready points before the latch and
tells the renderer only of content that is complete (Q1). Contents
keep their order; an update is applied whole or not at all (Q2).**

- **Why the queue never waits.** Metal can encode a wait
  (`encodeWaitForEvent:value:`, with no time limit [R]). On one
  serial queue it holds every later command buffer: one producer
  could stop every session. Forcing the event frees the queue and
  makes the frame read half-written texels, pixels that depend on
  timing (R46).
- **Order.** Contents of one image are taken in the order they were
  handed over. At a latch the caller takes the newest content whose
  point, and every earlier content's point, is reached; those between
  are *skipped*.
- **A skipped content** is given back at once: nothing read it, so
  its done value is zero, already reached.
- **Its rectangles are kept.** A hand-over's changed rectangles are
  relative to the hand-over before it, shown or not. The caller keeps
  the union of the rectangles of every hand-over since the content it
  last took, and copies and damages that union.
- **What belongs to a content travels with it:** the source rectangle
  and the opaque word of the paints that show it take effect with the
  content and not before. So a larger content that is late leaves the
  old texture with the old rectangle, and no frame is refused for a
  rectangle outside its image; an opaque claim never meets texels it
  was not made for. An update of several images is applied when all
  its contents are ready.
- **Late:** the frame draws the content before. Copied: the pool
  holds it. In place: its texture is still borrowed.
- **Never.** A point that never fires holds back only its own image's
  later contents; the layer above bounds how many may be pending.
  Nothing times out: nothing is held that a timeout would free.
- **An idle screen.** While a content is pending the layer above
  keeps watching its point though no frame is drawn; a content that
  becomes ready is damage and starts a frame.
- **The producer's part.** From its ready point until the done value
  is reached it does not write the texture. If it does, pixels inside
  that image's footprint are not defined; none outside, since every
  read is clamped to the source rectangle (design/024 section 3). The
  scene then has no one value, and SPEC says nothing of it.

### 3. Copied

**Conclusion: one call copies any number of rectangles from any
number of textures, in one command buffer committed at once, and
returns one done value.**

    pub fn copy_into_images(&mut self, copies: &[ImageCopy])
        -> Result<TimelineValue, Error>;
    // ImageCopy: image, rect (its texels), from (a texture), origin

- **Checks**, before anything is committed: each image held, a pool
  image; each rectangle not empty, inside its image, with `origin`
  inside the texture; for a coverage image, u0 and u1 as
  `validate_write` asks; destination rectangles of one image disjoint
  within the call; the texture two-dimensional, one sample, level 0,
  readable by a shader, on the renderer's device; its format
  `RGBA8Unorm` or `BGRA8Unorm` for colour, `R8Unorm` for coverage,
  bytes taken as stored (design/024 section 4). Else an error
  (`OutsideFormat` is new, in `spinext-core`'s `Error`).
- **Kernel.** A thread a destination word over all rectangles, as the
  upload kernel has a thread a staged word; 8 textures bound a
  dispatch, so ⌈textures / 8⌉ dispatches. **This is an exception to
  design/024's prediction 5**, which lets a frame's dispatches grow
  with nothing but uploads and growth; the owner accepts it with this
  design or the copied form is not built.
- **Order.** The copy is a writer under O1 and an upload under O3:
  pending uploads to its images, and a pending growth copy, go at
  its head.
- **How long the texture is held.** The queue is serial, so the copy
  runs after everything in flight: up to two frames' GPU work.
- **Memory.** One producer texture and the pool image: 20.8 MB for
  1080 × 2400 [C]. In place needs two producer textures, the same,
  or three never to wait.
- **`cpu` and `simd`** need nothing: there a producer writes with
  `write_image`.

### 4. Version and damage

**Conclusion: the renderer does not see a texel change. Every writer
is a call the caller makes, so the caller keeps the version and
derives the damage.**

- **Version.** A count an image, raised by `write_image`,
  `render_to_image`, a pass that wrote it, a copy, a borrow. With
  each of the last 8° versions the caller keeps the rectangles that
  made it. Two uses at versions a and b differ only where the
  rectangles of the versions after a, up to b, meet the source
  rectangle; past the record, everywhere. That is what design/029
  section 5 asks: an upload of one ramp leaves the other ramps of an
  atlas equal. It lives in `crates/render`'s image record.
- **From texels to pixels**, a pure function in `spinext-core`,
  `Paint::pixels_reading(TexelRect) -> Option<Rect>`, for R50's
  paints. The changed rectangle is first cut to the source. On one
  axis, [c0, c1) under source [u0, u1), origin a, S = 2^m, is read by
  pixels [a + S·(c0 − u0) − S/2, a + S·(c1 − u0) + S/2) for m ≥ 1 and
  [a + (c0 − u0), a + (c1 − u0)) at m = 0, cut to the footprint.
  Against R50's weights, rectangles anywhere in the image, m = 0 to
  8: 20,000 cases, exact in all [C].
- **Only between uses that differ in content alone.** Where the
  opaque word, source rectangle, origin or m differs, the damage is
  both footprints. An opaque claim that stops is such a case: texels
  outside the changed ones were read with alpha 255 and no longer
  are.
- **The seam with design/029.** This design owns the mapping for
  whole-number scales, above. Under a map the mapping is design/029's
  (the instance's box is always enough, its section 4);
  `pixels_reading` is not defined for such a paint.
- **Trust.** A rectangle that is too small leaves old pixels inside
  that image's footprint, or old texels in its pool image, and
  nowhere else. A caller that does not trust a producer passes none,
  meaning all.

### 5. In place

**Conclusion: four calls and the outside blocks of `composite`.**

    pub fn enable_outside_images(&mut self) -> Result<(), Error>;
    pub fn import_image(&mut self, desc: ImageDesc, texture: &Texture)
        -> Result<ImageId, Error>;
    pub fn borrow_image(&mut self, image: ImageId) -> Result<(), Error>;
    pub fn give_back_image(&mut self, image: ImageId)
        -> Result<TimelineValue, Error>;

- **Enable** compiles the outside form when the caller chooses, never
  inside a frame. If the form cannot be built it returns an error and
  the copied form still works.
- **Import** makes section 3's checks on the texture, its size equal
  to `desc`, and retains it. One id a texture: a second import of the
  same texture is refused, so a loan is the id's. Across processes on
  macOS the caller makes the texture from an IOSurface [R, SDK
  `MTLDevice.h`]; the renderer names none.
- **Borrow** states that the content is complete and will not be
  written. **Give back** returns the value of the last command buffer
  that named the image, zero if none did; a frame naming it afterwards
  is refused, so nothing reads the texture past that value. A growth
  copy of the pool does not raise it.
- **In SPEC's terms** an outside image is *held* (R7) only while
  borrowed: `borrow_image` makes it, with texels written by "other
  means" (R46), and `give_back_image` releases it. So a frame naming
  one that is not borrowed fails as R7's unknown image does, R49's "a
  new image is zero" is not said of it, and no rule changes. That the
  id outlives the loan is this API's convenience.
- **Refused:** `write_image`, a render into it, and `image_pass`
  naming it (it has no pool region; an effect over it first renders
  it into a pool image); `release_image` while borrowed
  (`ImageBorrowed`), so that a give-back, with its value, is the only
  way out of a loan; a ninth borrow (`TooManyBorrowed`). A producer
  that swaps gives back, then borrows.
- **Held until replaced**, not only while seen: a frame that redraws
  its damage may read the image in any later frame.
- **The kernel.** The outside blocks sit between markers of their
  own: an array of 8 textures, unused slots holding a dummy; in an
  image's row a kind bit and a texture slot (its page word is free on
  Metal [R, `msl.rs`]); a load by whole coordinates that turns each
  channel into its byte. An 8-bit value read as v/255, through a 16
  or 32 bit float, gives v back for all 256 [C]. R50's integers
  follow unchanged.
- **Forms, with design/029.** One source; a frame runs the lowest
  form that covers it: plain, image, paints (design/029's), outside.
  The outside form holds every block, so an outside image under a map
  needs nothing more: the map gives the coordinates, these blocks the
  loads. design/029 owns the map blocks and their form; this design
  owns the outside blocks and theirs. Until design/029 is built the
  outside form is the image form plus these blocks. Each lower form's
  source, stripped of the higher blocks, keeps its stored hash.
- **What other pixels pay.** A frame that *names* a borrowed image
  runs the outside form on every tile. The bound is 1.05 of the form
  below, so with design/024's own 1.05 a pixel of plain content may
  pay up to 1.10; above, tiles are split as design/024 Q10.

### 6. The layer above, and the toy kernel

- **Acquire.** The session layer holds its clients' fences, reads
  them on the CPU, and applies an update when all of it is ready.
  **Release.** It gives the client the point of section 1, or signals
  the client's own object when that point is reached.
- One done value belongs to one loan of one image. A fence for each
  binding or a list for each present can both be served from it;
  which the toy protocol has is the session layer's design.
- **Asked of the toy kernel** (roadmap M2, OQ-1): an object that
  fires once, cannot be forged, can be handed to another component,
  read without blocking and waited for with a limit.
- **`crates/render`:** a renderer reports *none*, *copied* or *in
  place*; its trait gains the hand-over (step o4). Spinext's
  `Renderer` trait gains nothing.

### 7. What is Metal's, what is Vulkan's (D-103)

Vulkan names are read in ASH; what they do is from memory. The rest
is OQ-74.

| | Metal | Vulkan |
|---|---|---|
| Taking and returning a texture | nothing encoded | a transfer of ownership from and to `QUEUE_FAMILY_EXTERNAL` or `QUEUE_FAMILY_FOREIGN_EXT`, in Spinext's command buffers: give-back is a small submit, which is why it returns a value |
| The release object | the shared event of section 1 | design/026's one timeline semaphore in a process; for a client, a sync file or a Zircon event named in the submit's signal list |
| One of 8 textures by index | an array of textures | indexing that differs by pixel is an optional feature (memory); the fallback is a switch over 8 fixed bindings |

## Steps

Tests first; each waits for the one before; a failed must-pass stops
for the owner. o2 needs branch `spinext-opaque` (D-130) merged.

| Step | Does | Must pass |
|---|---|---|
| o1 | `spinext-core`: `Paint::pixels_reading`; the new error variants | equal to a count from R50's weights on generated paints, m = 0 to 8 |
| o2 | Pure types, no GPU. In `spinext-core`, the *latch*: pending contents and points in; take, skip, damage and give-back out. In `spinext-metal`'s model: a copy as an upload with a source; borrowed and given back; done values | predictions 2 to 4 with scripted points and completions; a copy keeps order with uploads on both sides and a growth pending; the model's existing tests unchanged |
| o0 | Probe, never merged: the copy's time; `composite` reading from 1 and 8 normalized textures, one from an IOSurface, against the pool; the cost of the signal a command buffer | each ratio with its interval |
| o3 | `metal`: the shared event; `copy_into_images`; a test producer on a second queue whose event the test sets | bytes equal `cpu`'s for each format, all 256 values a channel; predictions 1, 5, 6 |
| o4 | `crates/render`: capability, hand-over, version record, damage (needs step i6) | inside the damage equal to a full render after a partial change, m = 0 and 3 |
| o5 | In place: the four calls, the outside form | check 15's frames with every image borrowed give `cpu`'s bytes; the hashes; prediction 7 |

**When.** o1 and o2 follow approval. o0, o3, o4 start when a producer
exists here: the toy session layer (roadmap M4) or a demo of another
renderer's output. **o5's gate:** a producer that keeps two textures
or more and whose copy takes 2%° or more of a frame's GPU time; or
the first run on a tile-based GPU. GPU time at timing gates [I]:
about 40 minutes in all.

**Tests.** Scripted without a GPU (o2). On `metal`: ready before the
latch, after it, never; an idle renderer after the commit; a copy
during growth; a producer that writes while borrowed. An outside
image's reference is an ordinary image on `cpu` with the same texels.

**Existing tests and protected files.** None changes in o1 to o4;
`SPEC.md` and `COUNTERS.md` are untouched. o5 adds blocks to
`composite.metal` and the source generator. A step that finds a test
it must change stops and names it.

## Predictions

| # | Prediction | False if |
|---|---|---|
| 1 | Frames with copied or in-place images give `cpu`'s bytes for the same texels | a byte differs |
| 2 | Under any order of ready points, no older content is drawn after a newer one | one is |
| 3 | Every content handed over is given back: taken, skipped or released | one is not |
| 4 | With contents skipped, pixels inside the damage equal a full render's and none outside differs | either fails |
| 5 | A release reaches a producer with no call made on the renderer after the commit | the test's wait on the point times out |
| 6 | A frame with no outside image: the stripped hashes are the stored ones, and no `frame_wall` or composite row is established slower, the signal included | a hash differs, or a row is slower in two comparisons (D-66) |
| 7 | The outside form on frames of pool images only: composite within 1.05 of the image form [I] | above: tiles are split |

## Portability notes

Core-portable: the protocol, points, the latch, section 4's helper.
Prototype-only: the two Metal forms. Forma is untouched and reports
*none*. `spinext-core` gains two pure items and three error variants.

## Alternatives considered

Those of Q1 to Q4 are argued there. Also: a new import for each
content (an id and an object a frame); the version kept in the
renderer (every writer's signature changes for a number the caller
can count); a fence that fires once as the boundary's type (Metal's
and Vulkan's own objects are counters).

## Open questions introduced

- **OQ-72 — A wait on the GPU for trusted producers:** who may have
  it, as FN lists `pass_acquire_fences`, and what bounds it.
- **OQ-73 — Spinext as a producer:** rendering into a texture
  somebody else owns, where today's target is a buffer.
- **OQ-74 — Outside images on Vulkan:** which import a port takes
  first (`KHR_external_memory_fd`,
  `ANDROID_external_memory_android_hardware_buffer`,
  `FUCHSIA_buffer_collection` [R, ASH names]), and whether the layer
  on this machine can test it.

## Questions for the owner

**Q1. Who waits for a ready point.** (a) The caller, on the CPU,
before the latch (pick): no producer can stop a frame; content is one
latch later than it could be. (b) The GPU, by an encoded wait: no
delay; one producer can stop all. (c) (a) now and (b) later for
trusted producers (OQ-72).

**Q2. Late content.** (a) Order kept; the newest ready content with
all before it ready is taken, those between skipped and given back; a
content, its source rectangle and its opaque word change together
(pick). (b) A later content may pass a late one, which is then
dropped: less delay; a client's order is no longer the screen's. (c)
The frame is held until its content is ready.

**Q3. How a release is signalled.** (a) By the GPU, on one shared
event carrying the renderer's values (pick): it comes with nobody
polling, cannot hold the queue, and answers OQ-64; one object more in
the renderer. (b) By the layer above polling `completed()`: no event;
a loop that must run on an idle screen.

**Q4. The forms, and when.** (a) Both designed; o1 and o2 now, copied
when a producer exists, in place on its gate (pick), with the
exception to design/024's prediction 5. (b) In place first: D-131's
direction, no copy; the protocol waits for the kernel work. (c)
Copied only: no outside form; dispatches that grow with textures for
ever.

## What approval covers

This design with its picks and the Summary's four choices; the
exception to design/024's prediction 5; steps o1 and o2 at once; o0,
o3 and o4 when a producer exists and o5 on its gate, each on its
must-pass; OQ-72 to OQ-74 entered. Not covered: any change to
`SPEC.md`, `COUNTERS.md`, Spinext's `Renderer` trait or an existing
test; the toy kernel's object and the session protocol; a wait on the
GPU; a Vulkan port.

## Not known

- The copy's own time, and every time on any other GPU.
- Whether a signal encoded in a command buffer that fails is still
  made; whether Metal orders two queues' use of one texture. The
  design rests on neither.
- How Flatland's two APIs define the moment each fence fires, beyond
  what FN records; section 6 does not depend on it.
