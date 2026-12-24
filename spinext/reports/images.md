# Images: the predictions of design/024 against what is known (step i7)

DRAFT, 2026-12-23. Its timings are from quiet run 6 of the same day.

**Eight of the ten predictions held, one was wrong, and one holds on every
median, with four rows to be timed again.**

- **The pixels are right.** All renderers draw the same bytes, and frames
  without images kept every golden, counter and kernel source.
- **Images cost ordinary frames nothing that shows.** No whole frame, CPU
  or drawing row without an image became slower.
- **An image over the whole screen is 15 to 17% dearer to draw than a plain
  colour**, 3 to 5% of a panning frame of Paris. The limit was 50%.
- **Wrong:** a stream of frames that each draw one image first waits for
  the GPU twice a frame, not once, when nothing slows the CPU down.
- **The larger form of the drawing kernel costs little on ordinary
  frames:** the drawing step is at most 3.4% slower (Paris) and up to 4.5%
  faster (Tiger); the limit was 5%. The intervals of four Paris rows reach
  or pass 5%, so those rows are timed again.

## Changed or left out against the design

- **"Opaque" is said at each use of an image, not when it is made**
  (D-130, step op1, merged in `6159e35`). One image can be drawn both ways
  in one frame. No golden changed. Tests: `gpu_opaque_paint.rs` and
  `model_opaque_paint.rs`.
- **Three sentences of `SPEC.md` (R37, R46, R49) were reworded** (D-126).
  No pixel changes. `SPEC.md` is what holds, not the design's Appendix A.
- **The timing that step i5 had to pass came after its merge**, not
  before: the step was merged without it by oversight. The time of the
  second kernel compile at start, which its text asks for, is still not
  recorded. Splitting the tiles, the choice above 5% (D-134), is not
  needed on these figures.
- **One slot a frame (design/025)**, the cure for prediction 7's waits:
  only its CPU model is merged. The renderer's part waits until a trace
  or a blur shows the need, and Josh is asked first (D-122).
- **Vello's images are textures of their own.** The design says they are
  copied into Vello's atlas; that atlas is limited, cannot be rewritten in
  place and panics when full. What the renderer promises is unchanged.
- **Shapeland's renderer interface (step i6) is merged** (`cafb013`). Its
  [review](review-i6.md) had found no wrong pixel, but two faults and four
  gaps in the tests, all fixed before the merge: memory grew while images
  were written and no frame was submitted; a circle of infinite radius
  never finished; and wrong code would have passed that draws a circle as
  its box, never ends a clip, frees nothing on release, or lets a Vello
  type into the trait. No prediction below rests on i6.
- **Open for Josh from i6** (`plan/walkthrough.md`): images are written
  whole; an empty source draws nothing where Spinext reports an error;
  Vello ignores a false "opaque", where Spinext reads alpha as 255.
- **Kept as designed:** texels in a plain buffer. Probe i0 found no
  texture form faster by more than 1.5%, against a line of 25%
  ([image-probe.md](image-probe.md); D-131). The other picks stand too
  (D-116, D-133, D-134).

## The predictions

Tests are in `spinext/crates/`. "Check 15" is the test kit's check of
frames with images. The last full check of the merged code, on `6159e35`'s
crates, passed 3,794 tests and failed one, a timing test that compares a
program with itself (`spinext/PROGRESS.md`, 12:33).

| # | Predicted | Known | Verdict |
|---|---|---|---|
| 1 | `cpu`, `simd`, `metal` and its model give equal bytes, at every enlargement and tile size, full and damaged | no byte differs | **held** |
| 2 | No golden, fixture or counter of today changes | none did | **held** |
| 3 | A frame without images: (a) same kernel source; (b) no row slower | (a) five hashes equal; (b) no whole-frame, CPU or drawing row slower; one gap between GPU work is | **held** |
| 4 | The image form of the drawing kernel, on frames without images, within 1.05 of the plain form | 0.955 to 1.034 on every drawing row judged | **held on the medians, twice**; some intervals reach past 1.05 |
| 5 | Dispatches do not grow with images, items or uploads, beyond one for uploads and one for a growth copy | plain, plain + 1, plain + 2 | **held** |
| 6 | One image made by a render, nothing in flight: no wait, nothing read back | 0 waits in 5 frames of 5; no pixel read | **held**, with a reading |
| 7 | A steady stream waits once a frame at one image, once or twice at two | back to back at one image: 2 in the median frame, 5 runs of 5 | **wrong** |
| 8 | A group with opacity below 255 and no clip, replaced by an image, gives the same bytes everywhere | no byte differs | **held** |
| 9 | A full-screen opaque image over Paris costs at most 1.5 times a full-screen opaque fill | 1.145 and 1.174 of the drawing kernel's time | **held** |
| 10 | Widening the rule to any scale changes no byte of today's item | no byte differs, in Python; the wide item is not built | **held so far, on paper** |

### 1. Equal bytes: held

- Check 15 on all four: `check_15_images` (`spinext-cpu`, `spinext-simd`
  at 1 and 4 threads, `model_conformance.rs`), `conformance_15_images`
  (`gpu_render.rs`). It holds the 38 cases of `frame-image.json`, written
  by the Python prototype, and 48 generated scenes compared with `cpu`,
  each at tile sizes 4, 8 and 16, whole and damaged.
- 40 image goldens (`goldens-images.txt`), one at each m from 0 to 8 among
  them, on all four. On the GPU also `enlargements`, `write_paths` and
  `random` (`gpu_image_pool.rs`).
- Not covered: large frames. The generated scenes are 37 × 29 pixels.

### 2. Nothing of today changed: held

- `goldens.txt` was last changed on 12-14 and `goldens-flat.txt` on 12-19,
  before the first image step. The one fixture file touched is the new one.
- The counter tests of `spinext-cpu` were not edited since, and pass. A new
  one, `counters_cut_a_clip_to_the_footprint`, checks the one sentence that
  `COUNTERS.md` gained, which speaks of painted instances only.
- On the GPU, `a_frame_without_paints_encodes_what_it_did` compares three
  frames' dispatches with a stored list, and `plain_frames` compares a
  renderer that holds images with one that does not.

### 3. Frames without images: held

- **(a)** `stripped_sources_are_the_stored_ones` (`image_source.rs`): the
  five kernel files, without their image blocks, have the hashes stored
  before the image kernels were written. On the GPU,
  `the_renderer_compiles_the_stored_sources` shows that these are what the
  renderer compiles.
- **(b)** Equal source does not cover the CPU's part of a frame, so the
  renderer before the merge of GPU images (`e066ee6`) was compared with the
  merge (`1b94dbe`): `i5-plain`, 16 runs a side of `bench` and the page of
  text, 2026-12-23, ended 17:36:48 PST.
  - **No row of a whole frame, of the CPU's share or of the drawing kernel
    is established slower.** One part is: `gpu_gap` in Paris's zoom at
    1280 x 800, 802 to 955 us, interval 1.006 to 1.591, a time between two
    pieces of GPU work that the frame's own rows do not show.
  - Some CPU rows of Paris came out 3 to 4% faster. Nothing in the step
    aims at that, so no gain is claimed.
  - Data: `data/i5-plain`.

### 4. The image form on ordinary frames: within the limit

- One binary (`7327b3a`) on both sides, B with every frame drawn by the
  image form; 16 runs a side, ended 19:39:36 PST on 2026-12-23, mains power,
  power mode 2. Data: `data/image-form`.

| `composite`, sampled blocks | B over A | Interval's ends |
|---|---|---|
| Tiger, both sizes | 0.955 to 0.978 | 0.934, 0.996 |
| Paris 1280 × 800, `move` | 1.022 | 1.019, 1.024 |
| Paris 1280 × 800, `rotate` | 1.031 | 0.997, 1.075 |
| Paris 2048 × 2048, `move` | 1.033 | 1.033, 1.034 |
| Paris 2048 × 2048, `zoom` | 1.023 | 0.977, 1.050 |
| Paris 2048 × 2048, `rotate` | 1.034 | 1.013, 1.061 |
| Paris 2048 × 2048, `fracpan` | 1.032 | 1.011, 1.070 |
| Paris, `deep-move` and `deep-zoom` | 0.993 to 1.008 | 0.960, 1.041 |
| Glyph pages and single tiles | 0.939 to 1.010 | 0.928, 1.029 |

- Paris 1280 × 800's `zoom` (1.002) read "drift" and is not judged; so did
  the repeat (1.023).
- **On the whole frame** one row is established slower: Paris 2048 × 2048,
  `move`, 1.021. Only a frame that holds an image pays this.
- **The four rows whose interval reached 1.05 were timed again**
  (`data/image-form-2`, Paris at both sizes, 16 runs a side, ended 03:17:11
  PST on 2026-12-24): Paris 1280 × 800 `rotate` 1.014 (0.985 to 1.039);
  Paris 2048 × 2048 `zoom` 1.021 (0.994 to 1.050), `rotate` 1.022 (0.994 to
  1.060), and `fracpan` 1.039 (0.983 to 1.075), which read "drift". No median
  of either run passes 1.039, so the kernels are not split by tile (D-134).
  The noise of these three rows is wider than the distance to the limit.
- `move` repeats: 1.023 and 1.033 on `composite`, 1.021 on the whole frame at
  2048 × 2048 (7.64 to 7.80 ms), established both times.
- A program of the system kept several cores busy during the last two runs of
  each side; without them no median moves by more than 0.007.
- Its pixels are right: `e_composite_plain` (`gpu_image_kernels.rs`) and
  `the_image_form_draws_plain_frames_as_the_plain_form` (`model_images.rs`).

### 5. Dispatches: held

- `prediction_5_dispatches` (`gpu_image_pool.rs`): with 0, 1 and 9 images,
  up to 63 painted instances and 54 written rectangles, a frame has the
  plain frame's count, one more with uploads, two more with a growth copy.
- The recording lists a sort as one entry, so its own dispatches are not
  compared. They do not depend on images by design; no test says so.
- design/028 (images from outside, in review) asks for an exception: one
  more dispatch for every eight outside images copied in a frame.

### 6. No wait after a finished frame: held, with a reading

- `prediction_6_no_wait`: 0 blocked waits in each of 5 frames.
- "0 reads back" is read as "no pixel". From the second frame on up to 8
  bytes are read: the 4-byte error word of each earlier render whose slot
  is taken again, as before images. Ruled so in `steps/i5.md`.

### 7. Waits in a steady stream: wrong back to back

- **Measured:** with one image a frame, issued as fast as the CPU can, the
  median frame waited twice in 5 runs of 5, without validation, on battery
  (`spinext/PROGRESS.md`, 08:06; the note in `streams`,
  `gpu_image_pool.rs`).
- **Why:** the design took the image's own slot to be free by then. It is
  free only if the GPU has already run the last frame's image; here the
  CPU came back sooner, so it waited for that slot too.
- **What holds:** when the CPU issues a frame only after the GPU has run
  the last one's images, the median is at least 1 and at most k, at k = 1
  and k = 2. `prediction_7_streams` now asserts this, and k + 1 for the
  stream issued back to back.
- **Two images back to back** (`prediction_7_streams`, 5 runs of 40 frames
  a build, without validation, mains power, 2026-12-24): optimized, the
  median frame waited twice in 4 runs and three times in 1; with debug
  checks, once in 5 of 5. So the prediction's "at most 2" does not hold
  every time, and the test's bound of k + 1 is the right one.
- **Beside the same stream with images made by a pass**
  (`prediction_7_passes`, optimized, 5 runs, medians of a frame's wall time):

  | Images a frame | issued | by renders: waits, time | by passes: waits, time |
  |---|---|---|---|
  | 1 | after the last frame's images | 1, 20.1 to 21.8 ms | 0, 0.64 to 0.67 ms |
  | 1 | back to back | 2, 20.6 to 21.9 ms | 1, 19.3 to 21.1 ms |
  | 2 | after the last frame's images | 1, 12.1 to 13.0 ms | 0, 0.71 to 0.76 ms |
  | 2 | back to back | 2, 12.5 ms | 1, 11.3 to 11.4 ms |

  When the program keeps to a pace, an image made by a render still blocks
  the CPU once a frame, for nearly the whole of the GPU's work, and one made
  by a pass does not block. The stream's frames are made heavy on purpose,
  so the times show the wait, not a real frame's cost. Slots for more than
  one frame in flight (design/025) are the cure; its step f2 waits for Josh
  (D-122), and this is evidence for it.

### 8. A group replaced by an image: held

- Check 15's P8 frames, on all four renderers: without a clip at opacity
  128 and 1, under three kinds of parent, at each tile size. The factor is
  below 255 everywhere, so every pixel is compared.
- The goldens `image/p8-plain-group` and `image/p8-plain-image` are the
  same number, `05c14c7dcb57d39f`.
- In Python: 196,608 cases of the identity, and 105,842 pixels of whole
  frames, all equal (`spinext/spec-check/result.txt`).

### 9. A full-screen image against a fill: held

Paris's move frame under one last instance that covers the surface: an
opaque colour (A) against an opaque image of the surface's size at m = 0
(B). `image-cover` and `image-cover-form`, 16 runs a side, 2026-12-23, ended
17:40:44 and 17:44:39 PST.

| Row, B over A | 1280 x 800 | 2048 x 2048 |
|---|---|---|
| `composite`, image against fill | 428.8 to 490.9 us: **1.145** (1.128 to 1.174) | 1,545.7 to 1,814.4 us: **1.174** (1.151 to 1.218) |
| `frame_wall`, image against fill | 1.027 (1.023 to 1.030) | 1.051 (1.043 to 1.062) |
| `composite`, fill in the image form against fill | 1.009 (0.982 to 1.023) | 0.995 (0.973 to 1.028) |

- **Held, far inside the limit of 1.5.** Both sides hide the same things:
  `candidates` and `keys_skipped` are equal.
- The third row takes out what the larger form of the kernel costs by
  itself: nothing that shows. So the 15 to 17% is the reading of texels.
- One image at m = 0 only: enlarged, translucent or many images are not
  timed here.
- Data: `data/image-cover`, `data/image-cover-form`.

### 10. The wide rule contains today's: held so far, on paper

- The prototype compares today's rule with a wide rule of 12 fraction bits
  on 692,212 pixels at every m: no difference (`result.txt`).
- design/029, the wide item's design, gives a map that yields today's bytes
  on 48,000 pixels at every m, by calculation. It is in review and nothing
  of it is built. Its predictions 1 and 2 would make this a test on every
  renderer.

## What is left

The second timing of four Paris rows (prediction 4), and the time of the
second kernel compile at start. All timings here speak for one Apple GPU only.
