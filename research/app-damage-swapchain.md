# Findings: the damage swapchain, read again after Spinext

Status: Findings (2026-12-21), for the owner's review; nothing here is approved
Charter: [spinext-applications.md](spinext-applications.md), study A (D-94) ·
Feeds: OQ-6, OQ-17, OQ-23, OQ-24, OQ-42 and the held decision D-37 items 3 and 4 ·
Nothing was built or timed; every figure is quoted from this repository.

## Summary

Spinext keeps **rasters** (a path's coverage, made once, kept on the GPU,
placed at whole-pixel offsets) and already draws only **damaged tiles** (16 ×
16 pixels) onto a target whose other pixels it keeps. Rated highest:

1. **A: produce inherited damage, do not copy it.** What the last frame
   damaged has all its rasters, so compositing it again is the cheapest frame
   there is, and in a steady animation this frame damages the same tiles.
   Subtract this frame's damage; re-composite a small rest; copy a large one.
2. **D: a damage-driven compositor lives at the GPU's lowest clock.** Light
   frames at a display's pace cost about 3 times what they cost run without
   pause; the frame at risk is the first heavy one, and no block measures it.
3. **B, C: damage as a bit per tile, kept in one frame log** under a rising
   counter, as Spinext orders its GPU work; OQ-6 and OQ-17 fall away here.

Beneath all three: retention took most of what damage was meant to save. On
UI-like scenes a whole-surface frame from kept rasters is 1.0 ms and a
keystroke 0.45 to 0.6 ms, so exact damage is worth about 0.5 ms (section 1).

## Conventions and terms

[M] measured (file, table or row); [I] inferred (basis given); [R] read (file,
section or line). Pairs are 1280 × 800 then 2048 × 2048; machine M1 Max.
**Back to back** (b2b): frames with no pause, the judged metric (D-44);
**paced**: one frame a display period. Reports are under `spinext/reports/`;
"findings" is [spinext-gpu-scaling-findings.md](spinext-gpu-scaling-findings.md).

- **Instance**: one use of a raster in a frame. **Key**: an (instance, tile)
  pair the frame composites; a **candidate** is one not yet known to be a key.
  **Depth**: keys a tile holds.
- **Stages** on the GPU: **rasterize** (new rasters only; the **flush**),
  **place** (writes the keys of damaged tiles), **sort**, **segment** (each
  tile's run of keys), **composite** (one threadgroup a damaged tile, which
  writes the tile whole and never reads the target).
- **Frame kinds**: *retained* (no raster new), *move* (whole-pixel offsets
  change), *typing step* (a few rasters new), *zoom* (every raster new).
  **Scenes**: multi-app (three windows of generated UI, 194 to 2,223
  instances), Tiger (182 fills), Paris (50,620 fills).
- **Inherited damage**: what frames changed since a swapchain image was last
  drawn (design/001's blit-forward region). **Leftover**: inherited less this
  frame's own. **Heal**: update an image by compositing tiles again, as against
  **copy-forward** from the newer image.

## 1. What a damage restriction cuts when rasters are kept

| part of a frame | follows | cut by damage | Tiger / Paris move, µs [M] |
|---|---|---|---|
| rasterize flush | pieces of new rasters | no: a raster is made whole | 0 (a Paris zoom: 7,300) |
| CPU frame tables | instances | no | 41 / 1,273 (`frame_cpu`) |
| place | candidates in damaged tiles | yes | 150 / 712 |
| key sort, segment | nearly flat | hardly | 185 / 306 |
| composite | damaged tiles × depth | yes | 321 / 2,025 |

[M: findings section 1, move frames at 1280 × 800; `dm5.md` "Result".] A
whole-pixel move already skips the flush. What is left is 0.54 and 2.9 ms of
GPU, 87% and 95% of it place and composite, so damage saves the share of the
surface it leaves out, and nothing when the whole view pans.

- **Per tile**, place and composite: 0.10 to 0.12 µs on Tiger and 0.39 to 0.68
  on Paris [I, the rows above and their 2048² counterparts over 4,000 and
  16,384 tiles]; 0.26 to 0.28 on multi-app [I from M, `s4-timing.md` section 1:
  command buffer 1,275 to 1,346 µs whole against 504 to 518 for a quarter,
  2,934 tiles apart; an older build]. Depth: 6 to 9 candidates a tile on
  Tiger, 39 to 46 on Paris, about 4 keys on multi-app [I, counts over tiles].
- **The floor.** One damaged tile is 0.27 to 0.30 ms of GPU [M,
  `s4-metal-performance.md` "The measurement of small frames", two runs of
  three]. Typing steps are 0.45 to 0.59 ms `frame_wall`, a quarter surface
  0.74 to 0.77 [M, `sort-passes.md` sp1]; retained frames 0.70 to 0.75 ms for a
  quarter and 0.98 to 1.12 ms whole [M, `s4-metal-performance.md` goal 2].
- **Keys against time.** Whole surface to typing step, Glyph: keys fall 346
  times (16,971 to 49), the command buffer 2.4 times (1,346 to 557 µs) [M,
  `s4-timing.md` section 1].
- **Not cut:** the flush, and the frame tables at 25 ns an instance [I, 1,273
  µs over 50,620]. The survey's "no renderer gives cost strictly proportional
  to damaged area" ([renderer-damage-findings.md](renderer-damage-findings.md)) holds.

The tile is this renderer's damage unit, built and byte-tested (SPEC R43, R44;
R47 item 9).

## 2. Idea A: inherited damage is produced, not copied

**The idea.** design/001 updates a stale image by copying the inherited
damage from the newer image, then renders the frame's own. In Spinext every
tile of the inherited damage has its rasters, so the same render can write
those tiles too, and no pixel is read from another image. The leftover is
empty in a steady animation, so: subtract; heal a small leftover; copy a large
one.

**Evidence.**
- The entry exists: `render_in_place(frame, tile, damage)` takes the damage
  to render apart from the frame's own [R, `spinext-metal/src/renderer.rs`
  1351-1356]; R44 writes exactly those tiles and keeps every other byte (R47
  items 9 and 10 test it). D-37 item 4 kept the parameter because a buffer's
  damage is "the union of the damage since that buffer was last drawn", and
  holds it for "Shapeland's overall damage design"
  ([decisions.md](../plan/decisions.md) 496-503, 543-546); design/012 line 530
  assumes it. design/002 made blit-forward one replaceable stage ("seam, not
  mode") for Forma, which heals each image itself: this is a third stage.
- **A healed tile** costs 0.1 to 0.7 µs (section 1). **A copied tile** is
  1,024 bytes: 2.7 ns at the copy bound of 370 to 385 GB/s [I; bound M,
  `sort.md` "Findings"], 7 to 9 ns at the 0.3 to 0.4 of it the kernels reach [I].
  A copy adds a pass, 3.4 µs and 1.5 µs a dispatch [M,
  [spinext-metal-cost-audit.md](spinext-metal-cost-audit.md) section 3], so
  the two break even at a leftover of 7 to 50 tiles [I].
- **The leftover is small in the recorded interactions** [I, their
  definitions in `s4-timing.md` "Terms"; not counted]: a scroll damages the
  same window each step, typing the same line, a drag moves 3 and 2 pixels.
  design/001 defers this subtraction ("Blit refinement") because rectangles
  do not subtract; tile masks do (idea B).
- **Frames become independent on the GPU.** Frame N+1 writes the other image
  and reads nothing frame N wrote; copy-forward reads the image N is still
  writing. Spinext encodes a frame while the last one runs (`SLOTS` = 2,
  `renderer.rs` 154).

**What breaks or costs.**
- Spinext has one target. Healing needs one per swapchain image (D-37 item
  3's open alternative), 4.1 and 16.8 MB each [I]. Where a compute kernel
  cannot write the image, the fallback is the store-out Spinel planned and
  never built (renderer-damage-findings, "Aspirational-comment trap"): one
  private target, and a copy to each image of the tiles damaged since it was
  drawn. Same bookkeeping, one more surface.
- On macOS nothing is gained: drawables have no usable age and each frame
  ends in a whole-surface pass (design/002 "Image strategy"; design/009 "The
  window"); M1's damage touched about 2.5% of the pixels that copy does [M,
  [roadmap.md](../plan/roadmap.md) M1].
- **A large leftover after a pause** (a scroll ends, a caret blinks later) is
  a large composite at idea D's slow clock: 2.3 to 3.4 ms on multi-app [M,
  paced rows in section 5], about 9.5 ms at Paris depth [I]. Hence the size
  rule; or heal the stale image once, unshown, while the GPU is still fast.
- The frame's sort covers the bits of the damage's bounding box in tiles
  (design/007 "Keys packed", amended by sp1), so a far-off leftover can add a
  radix pass, about 66 µs [I, `sort-passes.md`: 132 to 136 µs for two].
  `PixelsMatch(current, one_ago)` has no moment to hold; the check becomes
  equality with a fresh full render (R47 items 9 and 10).
- Not for Vello, where the inherited region costs scene preparation again
  (3.1 ms for a culled quarter [M, gpu-2d-state-of-the-art section 0]).

**Test.** (1) A CPU counter over the S2 recordings: leftover and own-damage
tiles per step, for two and three images. (2) A harness block alternating two
targets on the typing, scroll and drag recordings, in three variants (one
target as today; widened damage; leftover copied). (3) The copy's time per
tile, which no table has.

## 3. Idea B: damage as a tile mask

**The idea.** Make the canonical damage one bit a tile and derive rectangles
for consumers that want them, the reverse of design/001. For Spinext the mask
is the native input, any shape costs the same, and adding tiles never lowers
the cost: no full-render threshold to tune, no list to coalesce.

**Evidence.**
- The renderer builds a damage bitmask and a damaged-tile list from its
  rectangles every render ([R] design/006 lines 142, 197-198; `model/place.rs`
  `Damage::of`) and accepts 65,536 of them (`spinext-core/src/limits.rs` 48).
  spinel-like-renderer.md section 4 proposed the mask as the interface.
- **Rectangle count costs nothing on the GPU:** drag steps with 4, 14 and 28
  rectangles take 0.69 to 0.95, 0.85 to 0.91 and 0.85 to 1.11 ms of command
  buffer [M, `s4-timing.md` "Recording steps", drag]. M1's blit is one copy a
  disjoint rectangle [R, `crates/render/src/engine.rs` `blit_forward`]; a
  copy kernel over a tile list is one dispatch.
- OQ-6 exists because fixup blits overlap and work repeats per rectangle;
  with a mask the cost is monotone in the set and `Full` is every bit [I].
  OQ-17's 15-rectangle list over-covers 1.3 times on average, 1.8 at worst
  [M, [open-questions.md](../plan/open-questions.md) OQ-17]: 0.08 to 0.56 ms
  on a 1,000-tile damage [I], nothing at UI depth, real at Paris depth.
- 500 bytes at 1280 × 800, 2 KB at 2048² [I]. Union is OR, the leftover
  AND-NOT. Forma's tile is 16 × 16 too, and practice moved to tile grids
  ([region-representations.md](region-representations.md)); `shapeland-damage`
  already has the bitmask as its oracle and disjoint view (roadmap M1).

**What breaks or costs.** The `Copy`, fixed-size type becomes a function of
the surface. Vello's region render repeats draws per rectangle and wants few
(OQ-17, 2026-12-12), and a display's damage hint is a rectangle list: the
greedy rectangle view stays. A 16-pixel mask is conservative for T = 4 and 8
(R45). At UI depth the gain is policy removed, not time.

**Test.** design/001's model tests with the mask as representation and the
list as view; `Damage::of`'s CPU time against a mask passed in.

## 4. Idea C: one frame log for damage history and the timeline

**The idea.** design/001 gives each image an *age* and keeps a ring of
per-frame damage. Spinext's timeline (design/014) gives each committed command
buffer a rising **value**, and each buffer a **ready-at** (its last writer's
value) and a **busy-until** (its last reader's). An age is the number of frames
issued since an image's ready-at, so one log of (frame value, mask), each image
carrying the value it holds, states both, and adds what ages lack: whether the
writer has completed, and until when an image is in use.

**Evidence.**
- design/012 line 656: the timeline's bookkeeping is "pure logic, like
  design/001's buffer age"; Fuchsia's fences are its counterpart (OQ-32).
- The rules match [R, design/001 "Frame damage history"; design/014
  "Per-buffer state"; design/012 topic 4]: the union of the last a − 1
  entries is the OR of entries above the value an image holds; a > K is a
  held value older than the log; "write only when completed ≥ busy-until" is
  the rule for an image the display still shows; a failed command buffer,
  whose later handles are lost, is `Full`.
- The retention layer retires a raster under "the value of the last frame
  issued that could name it" (design/015 "Terms"); the log can drop an entry
  once every image holds a later value, so K need not be fixed [I]. Ages
  cover dropped frames and three images, but not a frame encoded while its
  predecessor runs.

**What breaks or costs.** design/001 is approved and built; this restates it.
Spinext's values are per renderer and stay below the renderer abstraction
(D-53), so the log needs its own counter above it. A backend that finishes
inside the call has completed equal to issued (design/014 "The public surface").

**Test.** A model test: the value-keyed log reproduces `shapeland-damage`'s
history for two and three images and dropped frames, and handles the cases
ages cannot state (a frame in flight, a failed frame).

## 5. Idea D: the compositor's frames run at the lowest clock

**The idea.** The GPU's speed follows how busy it has been. The frames a
damage design aims for are light, so the governor times them, not the work;
the frame that matters is the first heavy one after a run of them. Judge
damage policy in work, and give that frame a block of its own.

**Evidence.**
- The harness's fixed GPU job has six levels, the GPU's six frequencies: 256
  µs at 1,296 MHz to 849 µs at 389 MHz (3.3 times). At a 120 Hz pace a light
  job is at 389 MHz in 95% to 100% of probes after about 10 frames, whatever
  ran before; the top lasts 13 to 25 ms of idle with the thread asleep; a 35
  ms burst from the bottom reaches the top in 22% of trials [M,
  `gpu-levels.md` Part A].
- Paced at 16.7 ms a retained frame is 2.86 to 3.40 ms whole and 2.28 to 2.57
  for a quarter, against 0.98 to 1.12 and 0.70 to 0.75 b2b [M,
  `s4-metal-performance.md` goal 2]; "about three times ... on both the CPU
  and the GPU", in a frontmost window too (D-44).
- A preliminary run on a busy machine: the same staged flush takes 7.1 ms
  b2b and 14.9 to 17.9 after 5 ms or more of sleep on Paris, 1.5 to 1.7
  against 3.7 to 4.5 on Tiger at 2048² [M, `spinext-gpu-scaling-probe/data/flush-scenes-3`].
  A waited command buffer is about 200 µs warm, 740 µs after 20 ms idle [M,
  cost audit section 3].

**What follows** [I].
- A light frame is far inside its period at either clock, so tighter damage
  buys no latency. It buys GPU work, presumably energy (an assumption: no
  power figure exists here).
- Surface to quarter saves 0.3 to 0.4 ms b2b and 0.6 to 0.9 ms paced, a
  similar share: the clock does not change which policy wins, it changes what
  fits. At 389 MHz a Paris move's 2.9 ms of GPU is about 9.5 ms, past a 120
  Hz period.
- The better damage keeps frames light, the more surely the heavy frame (a
  scroll's first, a zoom's first, a large heal) starts cold. No block shows
  it: paced rows are not judged (D-44), and a probe after a block shows the
  state its last frame leaves, not the one its frames start in.

**What breaks or costs.** A keep-alive load (design/019's OQ-45) spends what
damage saves. OQ-35 is open. One machine, one governor (OQ-37).

**Test.** A paced block: N typing steps at 120 Hz, then one whole-surface move
or retained frame, its `gpu_cb` beside its b2b value, N from 1 to 30; the same
with a large heal as the heavy frame.

## 6. Idea E: which level of caching content belongs to

**The idea.** Three levels: the pixels of a subtree (cached images composed
Flatland-style, OQ-23 candidate 3; the swapchain image is this level for the
root), the rasters of a path, nothing. Two things decide: whether the change
is a whole-pixel translation, and the content's depth. At UI depth the raster
level does what scroll blits and subtree images are for.

| change | cached pixels | kept rasters [M] | nothing kept [M] |
|---|---|---|---|
| whole-pixel move | copy at an offset, where nothing else contributes | Tiger 0.82, Paris 4.4 ms; multi-app scroll 1.4 to 1.7 ms | Paris 63.3 ms |
| fractional move, scale, rotation | resampled, inexact | invalid (P2); kept flattened paths: Tiger 1.93, Paris 33.4 ms | Tiger 2.70, Paris 63.3 ms |
| colour, opacity | invalid | a retained frame, 0.7 to 1.1 ms | |
| text edit | invalid where damaged | typing step 0.45 to 0.59 ms | |

[M: `dm5.md`; `vello-scenes.md`; `s4-timing.md` "Recording steps", scroll (an
older build); `sort-passes.md`.]

**Evidence.** A cached image is one key a tile, so it saves at most
composite's share of a frame: 0.38 to 0.51 of a whole-surface command buffer
of 0.69 to 0.78 ms on multi-app, 0.4 ms at most, where composite already
starts at a tile's topmost opaque key (the opaque skip, SPEC R41) and 0.45 to
0.72 of keys lie under one [M, `s4-timing.md` sections 2 and 8;
`s4-metal-performance.md` "Goals table"]; about 1.9 of 2.0 ms on Paris [I].
Whole-pixel reuse is exact (P2; R47 item 4). So background.md's thesis, no
pixels but the final ones, costs under half a millisecond a frame at UI depth
here. Cached pixels pay for deep content that moves rigidly or sits under
frequent damage, for content that is not vector (video, client images), and
for a continuous zoom of dense content, if inexact pixels are accepted then.

**What breaks or costs.** A subtree image needs image paint (OQ-25) and an
intermediate target. A scroll blit is void under a translucent overlay, and
is of no use with Forma, which derives its own damage per buffer and would
repaint the moved layer [I, renderer-damage-findings, Forma].

**Test.** A depth counter (keys a tile after the opaque skip, per window) on
the multi-app recordings and on M3/M4's demo content; a subtree cache is
worth a design only where depth passes about 10 [I, between 4 and 39].

## 7. The renderer boundary

| idea | asks of a renderer | Spinext | Vello | Forma |
|---|---|---|---|---|
| A | a region render that keeps the rest; a target per image | cheap | works, costs scene preparation: keep the copy | heals itself |
| B | nothing; rectangle views for others | native | few merged rectangles | one crop rectangle |
| C | at most "has value v completed" | its timeline | at return | at return |
| E | image paint | OQ-25 | external textures (PR #1824, per the survey) | not in this repository's notes |

None puts a raster handle, a tile or a timeline value into the abstraction:
the retention layer is Spinext's adapter below it (D-53), and the frame loop's
seam picks copy, widen or nothing per backend. What the abstraction must
carry is **stable identity for paths** across frames ("an edit is a new path",
design/012's identity table): the layer keys rasters by (path, rule, 2×2 part,
phase), and Forma's retained layers want the same [I, renderer-damage-findings,
Forma]. The snapping policy (subgraph-reuse.md section 3) stays the scene's.

## 8. Proposals, ranked

1. **Count first (A, B):** leftover and own-damage tiles per step on the S2
   recordings, and the copy's time per tile. Decides the heal-or-copy rule.
2. **Design OQ-24's target half** with D-37 items 3 and 4: a target per
   swapchain image (or one and a store-out), the seam's three stages, the
   mask as the damage handed down; idea A's block is its test.
3. **A paced "first heavy frame" block (D)**; M5's and OQ-6's criteria stated
   in tiles, keys and pieces beside times.
4. **design/001's history restated as a frame log (C)**, in the design of 2,
   model-tested against the built history.
5. **A depth counter (E)** before any design of subtree pixel caches.

## 9. What the reading confirmed in the existing design

- **Damage is the scene's job; the renderer consumes it** (background.md,
  design/002): Spinext takes rectangles (R14) and derives none.
- **Integer device pixels, grown outward** (design/001) is R43; "damage-only
  equals the full render inside and leaves the rest" is R44 and R47 item 9,
  the counterpart of the blit-identity invariant, in three implementations.
- **design/002's seam** is the right cut; **overlap handled in the damage
  crate** (design/001) is right, and the mask is where it leads. **A copy is
  far cheaper than a render** (design/001's worked example): 3 to 9 ns a tile
  against 100 to 700 [I]. **Whole-pixel snapping** (subgraph-reuse.md section
  3) is exact (P2).
- **Reuse saves only on unchanged geometry that touches the damage**
  (subgraph-reuse.md section 1): instances at rest hold 0.68 to 1.00 of
  damaged keys [M, `s2-measurements.md` 1g].
- **Damage helps least where most is needed** (spinel-like-renderer.md
  section 3): against a full rebuild, scroll and drag place 1.7 to 2.0 times
  fewer keys, typing 36 to 59 times [M, `s2-measurements.md` 1b].
- **Not confirmed:** that cost concentrates on the damaged area
  ([renderer-damage.md](renderer-damage.md) "Why"): only above a floor of 0.3
  ms of GPU and 25 ns an instance.

## 10. Not determined

- A GPU copy's time per tile, and the present pass's: in no table. Idea A's
  break-even rests on the copy bound.
- Whether a compute kernel may write a swapchain image on Fuchsia, and how
  its display returns images; how Flatland composes or caches images. No
  outside source was read, and this repository's notes do not say.
- The leftover's size, and depth, on real content: the multi-app scenes are
  generated and have no nested views.
- Small-damage frames on Tiger and Paris (`tile-sizes.md` "Not measured");
  paced typing steps; the paced figures' split between CPU and GPU clocks
  under D-35's thread profile. The idle-gap rows are one preliminary run.
- Energy ("less work at a lower clock costs less" is assumed), and another
  GPU (OQ-37): a weaker one may raise a tile's price against the floor and
  restore the value of exact damage.
