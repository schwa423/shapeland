# Notes: follow-up 8, measured GPU times on a Pixel 9 and a Pixel 10 Pro

Read 2026-12-22 from four local, unpublished documents, quoted with the owner's
permission. All timings were taken on 2026-09-14. Neither phone can be measured
again, so this file is as exact as the sources allow. Nothing was built or run.

**The workload.** A small compositor renderer draws 1 to 128 image rectangles
into one 1920x1080 offscreen image, in one render pass a frame that clears and
stores every pixel. Every scene covers every pixel.

**What it never ran:** a blur, a layer rendered offscreen and then sampled, a
shader read of the destination, a second render pass in a frame, a LOAD, MSAA, a
compute dispatch. The nearest thing to a destination read is fixed-function
blending. (That there is one pass a frame is inferred from the descriptions of
the frame and of the probe; no source says it in those words, and none
mentions a second pass.)

**The three headline answers:**

1. **An extra pass within a frame was never measured, on either phone.** The
   fixed cost of a whole frame was: about 50 us on the Pixel 9 and about 94 us
   on the Pixel 10 Pro, scaled to top clock. Neither is a bound on an extra pass
   (section 2c).
2. A full-surface layer that is shaded costs about 100 us on the Pixel 9 and
   about 125 us on the Pixel 10 Pro. A hidden one costs 2 to 3 us and 11 us.
3. Blended layers defeat hidden-surface removal on both. Eight stacked
   full-surface layers cost 5.8 times as much blended as unblended on the Pixel 9
   (single-source, otherwise the same shader).

**Sources**, cited as [letter, "section"]:

- [R] "Results", sections "Pixel 10 Pro" and "Pixel 9"
- [M] "What GPU timestamps measure on Mali"
- [P] "Where the GPU time goes on PowerVR"
- [C] "Compositor techniques for a handful of large layers on mobile tilers".
  It measured nothing itself; its own numbers come from [R], [M] and an
  earlier state of the shaders

**Marks:** *measured* = stated in a source as a measurement. *derived* = computed
here, arithmetic shown, unless a source is named. *vendor* = quoted from a vendor
or Khronos through [C]. "(inference)" is mine unless a source is named.
1920x1080 is 2.0736 million pixels (Mpx). **All times are GPU microseconds scaled
to the top GPU clock unless marked raw.**

## 1. Conditions

| | Pixel 9 | Pixel 10 Pro |
|---|---|---|
| GPU | Mali-G715 (Tensor G4) | PowerVR DXT-48-1536 (Tensor G5) |
| Driver | Arm proprietary r54p3 | 25.3 |
| Vulkan reported | 1.4.343 | 1.4.317 (note 1) |
| Android | 17 | 17 |
| Surface | 1920x1080 offscreen; `demo` scene 512x384 | same |
| Top clock, the one scaled to | 940 MHz | 1094 MHz |
| Clock in the runs | **Not locked.** 723 MHz for 42 of 96 rows, 807 for 29, 649 to 940 for the rest | **Not locked.** 396 MHz for 90 of 96 rows; some `fill8` rows 396 to 1094 |
| Raw time against scaled | 1.3 times at 723 MHz | 2.8 times at 396 MHz |
| Frames in flight | 1 (the probe in [M] also ran 2) | 1 |
| Runs | 300 frames after 30 of warm-up, three runs, middle value of the three medians | same |
| Agreement of the three runs | within 10 us on 88 of 96 GPU medians; the other 8 within 17 to 30 | within 10 us on 93 of 96 |
| Thermal | status 0, battery 24.4 to 26.8 C | status 0, battery 26.1 to 28.4 C (24.2 to 24.9 in [P]) |

From [R, "Pixel 9", "Pixel 10 Pro"], [P, "Runs"], [M, introduction].

1. [C, "8. Descriptor cost"] gives the two versions as a pair without naming
   which is which. The Pixel 9's is confirmed by a public device report
   (`../spinext-vulkan-feasibility-notes/target-support.md`, "One device in
   detail"); the Pixel 10 Pro's follows by elimination.

- **How times were scaled:** each frame's time multiplied by its sampled clock
  over the top clock ([M, "Frequency normalization"]; [R]). Real durations at the
  clocks the governor chose were longer: see the raw column in section 2.
- **The scaling was checked on Mali only**, from 150 to 940 MHz (section 5). For
  PowerVR none of the four sources tests it, and almost all its rows sat at one
  clock, 36% of the top. If part of the time follows memory speed and not the GPU
  clock, the scaled figure understates it (inference). **Treat the PowerVR
  absolute values as less certain than its differences between rows at 396 MHz.**
- **Two generations of shader.** [R] and [P] use the final shaders. The probe in
  [M] used an earlier version, over runs of 2000 or 3000 frames after 2000 or more
  of warm-up. The plain baseline renderer gives 123 to 126 us in [M] and 128 to 129
  in [R] for the same scene, so the two sets can be compared to about 5 us.
- In the baseline, a rectangle marked opaque is drawn with blending off. The two
  other renderers use the dual-source blend state in painter's order and turn it
  off for opaque rectangles when they use a depth attachment.

## 2. The fixed cost of a frame

### 2a. Pixel 9 (Mali-G715)

Isolated by a probe build that timed command buffers containing nothing, an empty
clearing render pass, or binds without a draw [M, "Fixed cost and resolution"].
All *measured*, raw at 940 MHz.

| What the command buffer held | Min | Median |
|---|---|---|
| Timestamps only, no render pass, one frame in flight | 12 | 35 |
| Same, two in flight | 11 | 55 |
| One empty pass, clear and store, 1920x1080, one in flight | 17 | **51** |
| Same, two in flight | 27 | 50 |
| All binds, no draw | 46 | 58 |
| Empty pass at 192x108 | 42 | 53 |
| One rectangle at 192x108, three renderers | 35 to 44 | 55 to 58 |

- [M] puts the fixed cost at 40 to 55 us a frame, independent of output size and
  renderer.
- **Most of it is not the render pass.** With one frame in flight, the pass adds
  51 - 35 = 16 us at the median and 17 - 12 = 5 at the minimum (*derived*). With
  two in flight the median difference is 50 - 55 = -5, so the pass itself is not
  resolved from the noise.
- One draw into a 192x108 target adds nothing visible over the empty pass:
  55 to 58 against 53 (*measured*).
- **The empty pass costs the same at 192x108 as at 1920x1080**, a hundred times
  the pixels. So the clear and store of an untouched surface did not show
  up as time. That does not price a store of real content: the content was one
  constant colour, and compression or transaction elimination could remove it
  (inference; [C, section 6] raises the same doubt for static scenes).

### 2b. Pixel 10 Pro (PowerVR DXT-48-1536)

**No empty pass was timed.** The fixed cost is a line fitted through one
full-surface rectangle at 1920x1080 and at 192x108; 960x540 falls within 2 us of
each line [P, "Runs"]. Six rows, middle of three runs, spread 1 to 8 us:

| | 1920x1080 | 960x540 | 192x108 | Per Mpx | At zero pixels |
|---|---|---|---|---|---|
| Blending off, no depth (baseline) | 219 | 127 | 95 | 60 | 94 |
| All six rows | 219 to 294 | 125 to 144 | 94 to 98 | 60 to 97 | **92 to 96** |

- The first three columns are *measured*, the last two *derived* by [P].
- Raw, at the 396 MHz the phone actually ran: 94 x 1094 / 396 = about 260 us
  (*derived*).
- It includes one render pass, one draw, binds and the timestamps. How it splits
  was not measured. A timestamps-only frame was not tried, and on the Pixel 9
  that was the larger part.
- Minimums at 192x108 split between about 63 and 90 us from run to run with the
  medians unmoved, unexplained [P, "Runs"].

### 2c. What this says about an extra pass

- **Never measured.** Only a frame with one pass, or with none, was timed.
- The fixed cost is a clue to the part of a small frame that does not shrink
  with its area. **It is not a bound, in either direction** (inference):
  - it may overstate, because a frame's fixed cost includes starting the command
    buffer and the marks, which a second pass in the same submit may not repeat;
  - it may understate, because an effect's extra pass is sampled by the next one.
    That adds a store of real content, a wait for the first pass's fragment work,
    a layout transition and possibly a LOAD of the parent. None was in any run.
- If a pass did repeat the whole fixed cost, it would equal the shading of about
  1.6 Mpx on the Pixel 10 Pro (94 / 60, *derived*), three quarters of the
  surface. So whether it does decides whether a blur made of many small
  passes is cheap there. This is the first thing a later measurement should settle.

## 3. The cost of a layer and of a draw

Scenes: `fullscreen` and `rects1` are one opaque output-sized rectangle; `fill8` is
eight of them stacked; `overlap32` is 32 overlapping rectangles (sizes not
given in the sections read).

| | Pixel 9 | Pixel 10 Pro |
|---|---|---|
| One layer, blending off, whole frame, *measured* [R] | 128 to 129 | 220 to 222 |
| Eight stacked, blending off: no depth / depth, *measured* [R] | 149 / 139 | 299 / 298 |
| Each **hidden** layer, *derived* | (149 - 128) / 7 = 3.0; (139 - 128) / 7 = 1.6 | (299 - 220) / 7 = 11.3; (298 - 221) / 7 = 11.0 |
| Eight stacked, dual-source blended, *measured* [R] | 1623 | 1177 (note 1) |
| Each **visible** blended layer, dual-source, *derived* | (1623 - 233) / 7 = 199 | (1177 - 294) / 7 = 126 |
| Eight stacked, single-source blended, *measured* [M] | 862 to 866 | not measured |
| Each visible blended layer, single-source, *derived* | (864 - 127) / 7 = **105** | not measured |
| 32 overlapping, blending off, *measured* [R] | 148 (143 with depth) | 242 (240 with depth) |

1. The governor raised the clock on this scene (raw median 1492), unlike the
   one-layer row, so this difference leans on the unchecked PowerVR scaling.

**The first layer.** On the Pixel 10 Pro the pixel part is 60 us/Mpx, so
60 x 2.0736 = about 124 us for 1080p, clear and store included (*derived* from [P]).
On the Pixel 9, [C, "Where the time is"] gives roughly 75 us (125 to 129 less the
fixed 40 to 55). **I think that is too low; about 100 us fits the data better:**

- By slope: (125 - 52) / (2.0736 - 0.5184) = 47 us/Mpx between 960x540 and
  1920x1080, so 97 us at 1080p (*derived* from [M, "Fragment work is inside"]).
- By stacking: 105 us for each further shaded layer, above. The earlier
  dual-source shader agrees with itself too: (260 - 84) / 1.5552 x 2.0736 = 235 by
  slope, (1883 - 260) / 7 = 232 by stacking.
- The line then meets zero at 25 to 28 us, not at the 50 to 55 measured for tiny
  frames. **So the Pixel 9's time is not a fixed cost plus pixels.** Small frames
  hit a floor of about 50, part of which larger frames absorb (inference; the
  mechanism is unknown). The 27 is the figure made the same way as PowerVR's 94.

**Hidden layers are not free** on PowerVR: 11 us each, though blending is off and
the result is the same with and without depth. The 11 includes the layer's draw;
[C, section 3] lists the draw's cost as extra, which looks like double counting.

**Per draw.** [R] gives the growth of the baseline from 1 to 128 rectangles,
all scenes covering the surface: (372 - 128) / 127 = 1.9 us a rectangle on the
Pixel 9, (693 - 220) / 127 = 3.7 on the Pixel 10 Pro. **This is not a clean cost of
a draw call:**

| Growth per added rectangle, *derived* from [R] | 1 to 8 | 1 to 32 | 1 to 128 | `overlap32`, 1 to 32 |
|---|---|---|---|---|
| Pixel 9 | 6.9 | 3.0 | 1.9 | 0.6 |
| Pixel 10 Pro | 3.1 | 5.3 | 3.7 | 0.7 |

- The same number of draws costs from 0.7 to 5.3 us each on one phone, so the
  scene's content matters more than the call. Texture count, edges and
  tile coverage are candidates; none was isolated (inference).
- On the Pixel 9, one draw at 192x108 cost nothing visible over an empty pass
  (section 2a), and indirect draws and descriptor indexing cost the GPU nothing
  measurable [M, "The blend path"].
- A depth attachment (16-bit, cleared, not stored, transient where offered) cost
  the baseline nothing beyond 5 us of noise on either phone, and **saved** 10 us on
  the Pixel 9's `fill8` [R, "Does `depth` cost or save GPU time"], except on one
  scene of video images on the Pixel 10 Pro.
- That scene is a warning. 32 YUV images cost the baseline 7.8 ms on the
  Pixel 10 Pro against 0.39 ms for 32 RGBA images, and 0.32 ms in renderers
  that do not switch pipelines per rectangle. **The cause was not measured**;
  [C, section 5] guesses at pipeline switches with fixed YUV samplers. On the
  Pixel 9 the same baseline scene costs 0.37 ms.

## 4. Blending

### 4a. Pixel 9: isolated by the probe

[M, "Where the cost is", "The blend path on `flatrgb`"], one frame in flight, two
interleaved rounds. Same shader throughout, only the blend changes. *Measured*.

| Blend state | One full-surface layer | Eight stacked |
|---|---|---|
| Off | 127 | 147 to 151 |
| Single-source (One, OneMinusSrcAlpha) | 126 to 127 | 862 to 866 |
| Dual-source, second output a literal 1 | 119 to 121 | not run |
| Dual-source, second output varies or is not a compile-time constant | 250 to 253 | not run with this shader (1882 to 1884 with a heavier one) |

- **Single-source blending costs nothing itself on one layer.** Its cost is that
  what lies beneath must be shaded: 864 / 149 = 5.8 times at eight layers.
- **Dual-source costs about 124 us a full-surface layer**, 124 / 2.0736 =
  60 us/Mpx (*derived*), doubling the frame. A value computed in the vertex shader
  does not avoid it. Whether the path is a blend shader was not verified.
- Costs do not add up from shader to shader: on the renderer's full shader the same
  switch from dual- to single-source saved 42 us, not 124.
- One oddity stands: a shader without a texture cost 17 us *more* with single-source
  than with dual-source blending [M]. The source explains only part of it.
- With final shaders and a different shader in each, dual-source against blending
  off is +100 to +105 us on one layer and +1469 to +1475 on eight [R].
- **It also changes pixels.** Mali rounds the dual-source result differently when
  storing to sRGB: up to 1 code off the baseline on opaque copies [R, "Pixel 9"].

### 4b. Pixel 10 Pro: a premium, not isolated

- Dual-source in painter's order against blending off, one layer: +71 to +74 us
  [R, *measured*]. By slope, 95 to 97 against 60 to 61 us/Mpx: 35 to 37 more, and no
  fixed part [P, *derived* there].
- Both documents call the cause **inferred, not isolated**: the blend being on, the
  second output, or its not being constant were not separated on this phone. The
  shader's branches are excluded, since with blending off the same shader matches
  the baseline within 3 us.
- Eight stacked: +876 to +879 us, almost 4 times [R, *measured*], so blending
  defeats its culling as well. **Single-source blending on stacked layers was not
  measured here.**
- The premium does not repeat per layer: 74 us on the first, while each further
  layer adds 126 in all, about what the *first unblended* layer costs in pixels. One
  reading is that clear and store take 201 - 126 = 75 us, plain shading about 50 and
  dual-source shading 126 (inference: two unknowns fitted to two numbers, at different
  clocks). It is worth testing, since it would make the store dearer than the shading.

### 4c. Blended rectangles that do not hide much

In `translucent32` the baseline blends 24 of 32 rectangles. It costs the same as
`rects32`, which blends none: 221 against 220 on the Pixel 9, 385 against 385 on
the Pixel 10 Pro (*measured* [R]). How far the rectangles overlap is not stated.

## 5. What GPU timestamps measure here: a method note

Almost all of this is from the Pixel 9 [M]. **No equivalent study exists for the
Pixel 10 Pro**; its method was carried over.

- **What the interval contains:** from the start of the frame's command stream to
  the end of its fragment work. It holds all fragment shading, plus the fixed cost. It
  leaves out waking the GPU, and CPU work does not move it.
- **Vertex or binning work was never separated from fragment work.** The marks
  bracket the whole frame. The driver's per-stage trace was not available on that
  phone, so the interval was checked against fence times, clock and pixel count
  instead. Nothing here says what a mark placed *between* two passes would mean.
- **Overlap inflates it.** With two frames in flight, the next frame's first mark
  came before this frame's last in 89% of the baseline's frames and 99.6% of a
  heavier renderer's, whose median rose 1.67 times (raw). [M] infers that the next
  frame's front end starts while the previous fragment work still runs. **Two passes
  in one frame may overlap the same way, so per-pass times could sum to more than
  the frame** (inference; not tested).
- **Time goes as 1 / clock** on the Pixel 9: 804 us raw at 150 MHz against 130 to 146
  at 723 to 890 MHz, both 123 to 128 when scaled.
- **The governor picks a different clock for each workload**: 850 to 940 MHz for the
  light renderer, 580 to 807 for the heavy ones. The clock alone moved one renderer's
  raw minimum by 1.5 times. A raw comparison of two effects compares their clocks too.
- **GPU wake-up is outside the interval.** Paced one frame every 20 ms the GPU
  dropped to 150 MHz and took 1.1 to 1.2 ms from submit to the first mark. A UI that
  draws rarely pays that, and no figure here includes it.

For a later phone measurement (from [M, "Conclusions"] and [R], except the last three
items, which are inferences from the gaps above):

1. One frame in flight for the GPU column.
2. Lock the clock if possible (it needs root there); else sample it each frame, scale,
   and drop frames where it changed. Report raw times and clocks as well.
3. Keep the CPU load, core placement, thermal state and foreground app fixed; check
   that nothing else used the GPU. Repeat runs, interleave variants, give the spread.
4. Time an empty frame and an empty pass as controls, and several surface sizes.
5. Price an extra pass as a difference of whole frames: with N and N + 1 passes, each
   sampling the one before, for several N, at full and at small areas.
6. Change the content every frame, so transaction elimination cannot hide the store.
7. On PowerVR, test the clock scaling before using it.

## 6. Compute, layouts, compression, bandwidth

**Nothing was measured on any of them, on either phone.**

- **Compute:** no dispatch in any run. The shader-side hints are fragment ones: on the
  Pixel 9, fetching each rectangle's record from a storage buffer in the fragment
  shader and not the vertex shader cost 57 us a full-surface layer ([M]: 218 against 161,
  *measured*). An untaken `switch` over YUV samplers cost about another 31.
- **Layouts:** the output rests in COLOR_ATTACHMENT_OPTIMAL, chosen so that drivers
  keep framebuffer compression. The choice was not timed against GENERAL [C, section 6].
- **Compression:** nobody checked that either phone compresses the output [C, section 6].
  *Vendor*: the Khronos sample for Arm's compression reports write bandwidth falling
  from 788 to 529 MiB/s (device not given in [C]).
- **Bandwidth:** no counter was read. What time includes the store is inside the
  per-pixel figures of section 3, never apart.
- **CLEAR against DONT_CARE:** not measured; [C, section 7] expects a few us at most.

## 7. What this fills in `followup-2-vulkan-tilers.md`

Its "Looked for and not found" list, then the minimum it asks for under "Leads".

| Item | Verdict | By what, or why not |
|---|---|---|
| Milliseconds for a saveLayer, blur or backdrop pass in the four UI renderers on Vulkan | **Not touched** | Different renderer, and no such pass |
| A paired measurement of the four ways to read the destination | **Not touched** | No shader read. Adjacent only: fixed-function blending, section 4 |
| An extra pass on an Adreno phone | **Not touched** | No Adreno device |
| Any number at all for PowerVR | **Filled**, narrowly | Fixed frame cost, per-pixel cost, hidden and blended layers. No pass split, MSAA, bandwidth or compute |
| Device for Ganesh's 50-60%; Impeller's reason; Graphite's barrier per read; the Arm and Qualcomm documents | **Not touched** | Outside these sources |
| Added full-screen pass with load and store | **Partly**, Mali and PowerVR | One pass alone, clear and store. No second pass, no LOAD |
| The same limited to a small render area | **Partly** | A small *surface* (192x108, 960x540), not a small area of a large one |
| One blur at sigma 10; one destination read; one split of the parent | **Not touched** | |
| Clocks locked | **Not met** | Scaled by sampled clock; validated on Mali only |

Also bearing on its text:

- Its cached-layer argument ("five passes become one textured draw") can now price
  the *draw*: about 100 us of shading on the Pixel 9 and 125 on the Pixel 10 Pro for a
  full-surface layer. The passes saved remain unpriced.
- The advice to split a panel into an opaque centre and blended edges (its Arm
  section 3) has a measured size here: 105 us a hidden full-surface layer on the
  Pixel 9 if blending is on, 2 to 3 if it is off.

## Retention

- Reusing a recorded command buffer changed GPU time by no more than 5 us on either
  phone, two noisy video rows aside; it saves CPU time, 4 to 14 us a frame on the Pixel 9 and
  10 to 17 on the Pixel 10 Pro [R, "Does `reuse` beat `rerecord` on CPU"].
- Nothing was retained as pixels, so nothing here compares a cached effect with a
  recomputed one. Damage and buffer age were planned and not measured [R].

## Looked for and not found

- Any second pass, LOAD, resolve, readback, blur, compute dispatch or barrier timing.
- An empty-pass or timestamps-only time on the Pixel 10 Pro.
- Single-source blending over stacked layers on the Pixel 10 Pro.
- A test of the clock scaling on PowerVR.
- Power or energy. Rectangle sizes and overlap in the 8-, 32- and 128-rectangle scenes.
- Sustained or thermally throttled behaviour: all runs were short and cool.

## Contradictions between sources

- [C]'s 75 us for a layer on the Pixel 9 against about 100 by slope and by stacking
  (section 3). [M]'s own data support 100.
- [C] suggests that an empty-pass probe would bound PowerVR's per-pixel gains; [P] later
  answered with a fit over sizes, not a probe. The Pixel 9 shows the two methods can
  disagree by half: about 50 by probe, about 27 by fit.
- [C] reports larger premiums for the non-baseline renderers than [R]. Not a conflict:
  [C] predates the final shaders and says so.

## Leads for other areas

- Any blur design whose cost is many small passes depends on the one number missing
  here. Until it exists, keep "fixed cost of a frame" and "cost of a pass" apart.
- Group opacity or a non-separable blend through a dual-source state is a costly path on
  the Pixel 9 and probably on the Pixel 10 Pro.
- An effect that turns an opaque layer into a blended one costs more than itself: it
  uncovers what lies beneath. A fade over opaque content is the common case (inference).
