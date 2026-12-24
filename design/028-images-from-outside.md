# 028 — Images from outside: texels somebody else writes
Status: Approved (2026-12-24)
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
producer. A release is a value the renderer publishes only when
every earlier command buffer has completed.**

One image, three contents; content 2 is late. A *latch* is the moment
a frame's content is fixed. A, B, C are the producer's textures.

| Latch | Ready points reached | Drawn | Copied form | In place | Released to the producer |
|---|---|---|---|---|---|
| 1 | 1 | 1 | copy of 1 committed | A borrowed | copied: A, when the copy has run |
| 2 | 1 | 1 | nothing | A still borrowed | nothing |
| 3 | 1, 3 (2 not) | 1 | nothing: 3 waits behind 2 | the same | nothing |
| 4 | 1, 2, 3 | 3 | one copy from C, of what 2 and 3 changed together | A given back, then C borrowed | B at once (skipped, never read); copied: C when the copy has run; in place: A when the last frame that named it has run |

**Asked for now: steps o1 and o2 only, which use no GPU.** The rest
waits for a producer in this repository.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 Who waits for a ready point | the caller, on the CPU, before the latch; the queue never | 2 |
| Q2 Late content | updates keep their order; the newest ready content is taken, those between skipped; a content and its paint fields change together | 2 |
| Q3 How a release is published | the renderer writes its completed value to one shared event; the GPU's signal only wakes | 1 |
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

### 1. Points, and how a release is published

**Conclusion: every fence is a point. A release is a point on one
shared event whose value the renderer writes, from the CPU, as its
completed value. A signal the GPU makes only wakes the one who
writes it (Q3).**

| Platform object | As a point |
|---|---|
| Metal shared event | `signaledValue` against a value [R, SDK `MTLEvent.h`] |
| Vulkan timeline semaphore | its counter against a value (memory) |
| A fence that fires once (Zircon event, Android sync file) | a counter of its own, value 1 |

- **Reading a point** is done on the CPU: *is it reached*, and *wait
  until reached or a time limit* (`waitUntilSignaledValue:timeoutMS:`
  [R]). Several points share one deadline, call after call.
- **The rule a release must keep:** it is never seen before every
  command buffer that reads the content has completed, in whatever
  order the GPU finishes or signals. Metal's headers promise no order
  between a queue's command buffers' signals [R, SDK
  `MTLCommandBuffer.h`], and whether two ever overlap here is not
  established (`research/spinext-overlap.md`).
- **The pick: the published value is `Timeline`'s.** `completed`
  rises only over a prefix of finished command buffers, whatever
  order their statuses arrive in (design/014, "The counter"). A call
  `publish()` polls and writes that value to the *public* event
  (`signaledValue` is writable [R]). A done value v is the point
  (public event, v), which a producer, in another process too, reads
  or waits for. Its safety is the prefix rule's and nothing else's.
- **The wake.** Every command buffer that gets a value ends with
  `encodeSignalEvent:value:` on a second, *private* event. A signal
  cannot hold the queue; only a wait can. The loop that owns the
  renderer waits on it, with a limit and beside the ready points it
  watches, for the oldest value in flight, then calls `publish()`.
  If a later command buffer signalled first, the prefix has not
  moved and the loop falls back to `wait_until`. A wake that is
  early, late or lost costs time, never safety.
- **The loop does not sleep on an idle screen** while a value is in
  flight that somebody waits for: it waits on the wake.
- **Inside the renderer** one thing changes: a command buffer's value
  is known before its commit (issued + 1, on the one thread), so the
  signal can be encoded; every commit site reserves it there.
- **Weighed and not taken.** *The GPU's signal as the published
  value*: the release arrives with nobody running, but it is safe
  only if signals never pass each other. *One event a frame slot,
  the reader taking the least*: uploads, copies and passes take no
  slot, and a reader in another process cannot read several events
  at one instant. *A wait at the head of each command buffer for the
  one before*: a prefix by construction, but it forbids any overlap
  and hangs behind a failed command buffer.
- **What each asks of Vulkan** (memory): the pick asks nothing new,
  since design/026's one timeline semaphore is already the completed
  value and its signals are ordered by submission; a sync file for
  an Android client is made by the submit that carries the value,
  where the queue's order is the prefix. The slot form would ask a
  semaphore a slot; the head wait a wait in every submit.
- **OQ-64's other half:** an outside reader of Spinext's output waits
  for the point (public event, the render's value).
- **A failed command buffer** is OQ-71's. Today the thread that owns
  the renderer panics, and a producer elsewhere would wait for ever:
  a producer waits with a limit, or watches its session's end.
  Whatever OQ-71 designs must write the public event past every
  outstanding done value before it goes on.
- **A renderer that is closed.** The caller gives back every loan
  first. Dropping the renderer waits for all it issued and publishes
  the last value, so every done value ever given out is reached.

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
- **Order is an update's, within a session.** At a latch the caller
  applies the longest run of updates, from the oldest, whose contents
  are all ready. Of each image it takes the newest content in that
  run; the others are *skipped*; paint fields end at their last value
  in the run.
- **A skipped content** is given back at once: nothing read it, so
  its done value is zero, already reached. So is a content whose
  copy or import is refused.
- **Two unions of rectangles are kept.** A hand-over's changed
  rectangles are relative to the hand-over before it, shown or not.
  What is *copied* is the union since the content last copied. What
  is *damaged* is the union since the content in the last frame
  committed to that target: a frame refused or abandoned clears
  nothing. The first content into an image is copied whole.
- **What belongs to a content travels with it:** the source rectangle
  and the opaque word of the paints that show it take effect with the
  content and not before. So a larger content that is late leaves the
  old texture with the old rectangle, and no frame is refused for a
  rectangle outside its image; an opaque claim never meets texels it
  was not made for.
- **Late:** the frame draws the content before. Copied: the pool
  holds it. In place: its texture is still borrowed.
- **Never.** A point that never fires holds back its own session's
  later updates and no other session's; closing the session gives
  its pending contents back at zero. The layer above bounds how many
  may be pending.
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
  bytes taken as stored (design/024 section 4). Else an error that
  names the copy's index (`OutsideFormat` is new, in `spinext-core`'s
  `Error`), so the caller drops that one, gives its content back at
  zero, and calls again with the rest.
- **Kernel.** A thread a destination word over all rectangles, as the
  upload kernel has a thread a staged word; 8 textures bound a
  dispatch, so ⌈textures / 8⌉ dispatches. **This is an exception to
  design/024's prediction 5:** a frame gets one more dispatch for
  every 8 outside textures that changed, or part of 8, where
  design/024 promised that dispatches do not grow with images. The
  owner accepts it with this design or the copied form is not built.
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

- **Version.** A count of the contents of an image as `crates/render`
  knows it (an in-place producer's two textures are one image
  there), raised by `write_image`,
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
  same texture is refused, so a loan is the id's; a second texture
  object over the same memory is the caller's to prevent. A refused
  import holds nothing. Across processes on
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
  way out of a loan; a ninth borrow (`TooManyBorrowed`). A caller
  that swaps gives back, then borrows. Code that holds images through
  `spinext-core`'s trait leaves outside images to whoever lent them.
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
  owns the outside blocks and theirs. Four forms, in both designs.
  Until design/029 is built the outside form is the image form plus
  these blocks. Each lower form's source, stripped of the higher
  blocks, keeps its stored hash.
- **What other pixels pay.** A frame that *names* a borrowed image
  runs the outside form on every tile. One bound, the same as
  design/029's: above 1.05 of the plain form's composite time on its
  other pixels, tiles are split as design/024 Q10.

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
| The release object | the public event of section 1 | design/026's one timeline semaphore in a process; for a client, a sync file or a Zircon event named in the submit's signal list |
| One of 8 textures by index | an array of textures | indexing that differs by pixel is an optional feature (memory); the fallback is a switch over 8 fixed bindings |

## Steps

Tests first; each waits for the one before; a failed must-pass stops
for the owner. o2 needs branch `spinext-opaque` (D-130) merged.

| Step | Does | Must pass |
|---|---|---|
| o1 | `spinext-core`: `Paint::pixels_reading`; the new error variants | equal to a count from R50's weights on generated paints, m = 0 to 8 |
| o2 | Pure types, no GPU. In `spinext-core`, the *latch*: pending updates, points and refused frames in; take, skip, copy, damage and give-back out. In `spinext-metal`'s model: a copy as an upload with a source; borrowed and given back; done values | predictions 2 to 4 with scripted points and completions; a copy keeps order with uploads on both sides and a growth pending; the model's existing tests unchanged |
| o0 | Probe, never merged: the copy's time; `composite` reading from 1 and 8 normalized textures, one from an IOSurface, against the pool; the cost of the signal a command buffer; a long command buffer then a short one that shares nothing, the private event read from the CPU (evidence of the order, not proof) | each ratio with its interval |
| o3 | `metal`: the two events and `publish`; `copy_into_images`; a test producer on a second queue whose event the test sets | bytes equal `cpu`'s for each format, all 256 values a channel; predictions 1, 5, 6 |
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
| 4 | With contents skipped and frames refused, pixels inside the damage equal a full render's and none outside differs | either fails |
| 5 | The public event never reaches a value while a command buffer at or below it runs, with completions delivered in any order (the model); on `metal`, a release reaches a waiting producer with the loop idle | either fails |
| 6 | A frame with no outside image: the stripped hashes are the stored ones, and no `frame_wall` or composite row is established slower, the signal included | a hash differs, or a row is slower in two comparisons (D-66) |
| 7 | The outside form on frames with no outside image: composite within 1.05 of the plain form [I] | above: tiles are split |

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

**Q3. How a release is published.** (a) The renderer writes its
completed value, a prefix by design/014's rule, to a public event;
the GPU's signal on a private event only wakes the loop (pick): safe
whatever order the GPU signals in; the loop must be awake to publish,
as it is anyway while a content is pending. (b) The GPU's signal is
the release: no loop needed; safe only if Metal never lets a later
signal pass an earlier command buffer, which no header says. (c) The
layer above polls `completed()` and signals its clients: no event;
nothing wakes it.

**Q4. The forms, and when.** (a) Both designed; o1 and o2 now, copied
when a producer exists, in place on its gate (pick). With it comes
the exception to design/024's prediction 5: one more dispatch a frame
for every 8 outside textures that changed, or part of 8, where
design/024 promised that dispatches do not grow with images. (b) In place first: D-131's
direction, no copy; the protocol waits for the kernel work. (c)
Copied only: no outside form; dispatches that grow with textures for
ever.

## What approval covers

This design with its picks and the Summary's four choices; the
exception to design/024's prediction 5 (a dispatch more for every 8
changed outside textures, where none was to grow with images); steps
o1 and o2 at once; o0,
o3 and o4 when a producer exists and o5 on its gate, each on its
must-pass; OQ-72 to OQ-74 entered. Not covered: any change to
`SPEC.md`, `COUNTERS.md`, Spinext's `Renderer` trait or an existing
test; the toy kernel's object and the session protocol; a wait on the
GPU; a Vulkan port.

## Not known

- The copy's own time, and every time on any other GPU.
- In what order a queue's command buffers signal, whether a failed
  one still signals, and whether Metal orders two queues' use of one
  texture. The design rests on none of the three.
- How Flatland's two APIs define the moment each fence fires, beyond
  what FN records; section 6 does not depend on it.
