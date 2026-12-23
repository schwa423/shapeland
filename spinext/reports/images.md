# Images: the predictions of design/024 against what is known (step i7)

DRAFT, 2026-12-23. Written by reading only, at `71f3bbe`: nothing was
built, run or timed for it.

**Six of the ten predictions held, one was wrong, two were never timed,
and one held in its first half and was never timed in its second.**

- **The pixels are right.** All renderers draw the same bytes, and frames
  without images kept every golden, counter and kernel source.
- **The speed is not known.** Nobody has timed an image drawn by the
  finished renderer, nor checked that other frames did not get slower.
- **Wrong:** a stream of frames that each draw one image first waits for
  the GPU twice a frame, not once, when nothing slows the CPU down.
- **To settle the speed:** three comparisons, about 80 to 90 minutes on a
  quiet machine. One needs no new code, two need a small addition.

## Changed or left out against the design

- **"Opaque" is said at each use of an image, not when it is made**
  (D-130, step op1, merged in `6159e35`). One image can be drawn both ways
  in one frame. No golden changed. Tests: `gpu_opaque_paint.rs` and
  `model_opaque_paint.rs`.
- **Three sentences of `SPEC.md` (R37, R46, R49) were reworded** (D-126).
  No pixel changes. `SPEC.md` is what holds, not the design's Appendix A.
- **The timing that step i5 had to pass was not done.** Its row asks for
  the comparison of frames without images and for predictions 4 and 9;
  its text asks for the time of the second kernel compile at start. None
  is in the repository, and no decision records putting them off: the
  step was merged without them by oversight. The
  choice to split the tiles above 5% (D-134) waits for prediction 4.
- **One slot a frame (design/025)**, the cure for prediction 7's waits:
  only its CPU model is merged. The renderer's part waits until a trace
  or a blur shows the need, and Josh is asked first (D-122).
- **Vello's images are textures of their own.** The design says they are
  copied into Vello's atlas; that atlas is limited, cannot be rewritten in
  place and panics when full. What the renderer promises is unchanged.
- **Shapeland's renderer interface (step i6) is not merged.** It is on
  branch `spinext-i6`. Its [review](review-i6.md) found no wrong pixel, but
  two faults and four gaps in the tests, now being fixed there: memory
  grows while images are written and no frame is submitted; a circle of
  infinite radius never finishes; and wrong code would pass that draws a
  circle as its box, never ends a clip, frees nothing on release, or lets
  a Vello type into the trait. No prediction below rests on i6.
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
| 3 | A frame without images: (a) same kernel source; (b) no row slower | (a) five hashes equal; (b) no comparison was run | **(a) held; (b) not measured yet** |
| 4 | The image form of the drawing kernel, on frames without images, within 1.05 of the plain form | nothing | **not measured yet** |
| 5 | Dispatches do not grow with images, items or uploads, beyond one for uploads and one for a growth copy | plain, plain + 1, plain + 2 | **held** |
| 6 | One image made by a render, nothing in flight: no wait, nothing read back | 0 waits in 5 frames of 5; no pixel read | **held**, with a reading |
| 7 | A steady stream waits once a frame at one image, once or twice at two | back to back at one image: 2 in the median frame, 5 runs of 5 | **wrong** |
| 8 | A group with opacity below 255 and no clip, replaced by an image, gives the same bytes everywhere | no byte differs | **held** |
| 9 | A full-screen opaque image over Paris costs at most 1.5 times a full-screen opaque fill | nothing | **not measured yet** |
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

### 3. Frames without images: source held, speed not measured

- **(a)** `stripped_sources_are_the_stored_ones` (`image_source.rs`): the
  five kernel files, without their image blocks, have the hashes stored
  before the image kernels were written. On the GPU,
  `the_renderer_compiles_the_stored_sources` shows that these are what the
  renderer compiles.
- **(b)** Equal source does not cover the CPU's part of a frame: the
  renderer's Rust code changed in the same step. **To settle it, with no
  new code:** build both sides with `build-rev.sh`, A `e066ee6` (the commit
  before the merge of GPU images), B `1b94dbe` (the merge), then

      spinext-timing compare A B --name i5-plain --runs 16 --blocks bench,render:glyph

  `bench` holds the design's move and zoom frames of Paris and Tiger at
  both sizes; `render:glyph` is the page of text. Read `frame_wall` in
  every block and `composite` in the blocks marked `sampled`. B also turns
  a few debug checks on for good (`adbe1cb`). A slower row counts only if
  a second comparison repeats it (D-66).
- **Length:** about 50 minutes [inferred]. The last five comparisons of the
  four `bench` units with 16 runs a side took 44 to 48 minutes, first start
  to last (`uptime_s` in `data/`: `rl4`, `tl5-bench`, `rl5-bench`,
  `rl5b-bench`, `n1-bench`). The text page adds a few.

### 4. The image form on ordinary frames: not measured

- Its pixels are right: `e_composite_plain` (`gpu_image_kernels.rs`) and
  `the_image_form_draws_plain_frames_as_the_plain_form` (`model_images.rs`).
  Its time is in no table. The renderer has the switch for it,
  `ImageHooks::force_image_form`, which nothing calls.
- **No existing group covers it**: `run` has no option that turns the
  switch on. **To add:** an option `--image-form` in `run.rs`, written into
  the run's `params`, that calls the hook where `bench` and `stages` make
  their renderers. The blocks' own pixel check then covers the forced form.
  Also let `--bench-only` keep the block with markers when asked: today it
  drops it, and only that block has the row `composite`.
- **The comparison,** one binary on both sides, B alone forced:

      spinext-timing compare BIN BIN --name image-form --runs 16 \
          --blocks bench,render:glyph --b-arg --image-form

  Read `composite` in the `sampled` blocks, move and zoom first.
  *Proposed reading:* held if a row's whole interval is at or under 1.05,
  wrong if it is wholly above, else run again.
- **Length:** about 50 minutes as it stands, about 20 for move and zoom
  alone [inferred: one kind of frame on the four units took 9 to 11 minutes
  in `pt0a-bench` and `dm5-zoom-rerun`].
- `game` cannot decide it. It has no `composite` row, only times of whole
  frames (`frame_wall`, `gpu_frame`), and needs a build with
  `--features app-blocks`. With the option, `game:meadow-1920x1080` would
  show what the larger form costs a whole frame.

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

### 7. Waits in a steady stream: wrong at one image, back to back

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
- **Not covered:** two images back to back. The prediction says at most 2,
  the test allows 3, and the figure seen is not recorded. Also missing is
  the report the prediction asks for: `waits_made` and `frame_wall` beside
  the same stream with images made by a pass.
- **To close it:** the test prints each frame's waits; record them at
  k = 2 without validation. The times need the "image stream", a workload
  that design/025's step f3 describes and nobody has built; it says about
  10 minutes. It should gain a side whose images come from a pass.

### 8. A group replaced by an image: held

- Check 15's P8 frames, on all four renderers: without a clip at opacity
  128 and 1, under three kinds of parent, at each tile size. The factor is
  below 255 everywhere, so every pixel is compared.
- The goldens `image/p8-plain-group` and `image/p8-plain-image` are the
  same number, `05c14c7dcb57d39f`.
- In Python: 196,608 cases of the identity, and 105,842 pixels of whole
  frames, all equal (`spinext/spec-check/result.txt`).

### 9. A full-screen image against a fill: not measured

- What there is does not answer it. Probe i0 timed a full-screen opaque
  image at m = 0 from the plain buffer: 330.9 us at 1280 × 800 and 1,501.6
  at 2048 × 2048. It timed no fill, and drew nothing beneath.
- **No existing group covers it:** neither `bench` nor `game` draws an
  image. **To add:** a group `image-cover` with units `paris-1280x800` and
  `paris-2048x2048`, and an option `--cover fill|image`, `fill` by default.
  Each frame is `bench`'s move frame of Paris plus one last instance: a
  raster that covers the surface, opacity 255, with an opaque colour, or
  with an opaque paint of a surface-sized image at m = 0. With stage
  markers; checked against `simd` before timing, as `bench` does for Paris.
- **The comparison:**

      spinext-timing compare BIN BIN --name image-cover --runs 16 \
          --blocks image-cover --b-arg --cover --b-arg image

  Read `composite`, B over A. Above 1.5 stops for the owner, with i0's
  figures. The group should record `candidates` and `keys_skipped`, as the
  meadow's blocks do; they must be equal on both sides, or the two do not
  hide the same things.
- **A gap in the prediction's reasoning.** It says the difference is the
  paint's alone. But the fill's frame runs the plain form and the image's
  the image form, so the ratio also holds prediction 4's cost. A second
  comparison, fill against fill with `--image-form`, takes that out.
- **Length:** under 10 minutes each [inferred from `pt0a-bench`: four units
  of one kind, 9 minutes].

### 10. The wide rule contains today's: held so far, on paper

- The prototype compares today's rule with a wide rule of 12 fraction bits
  on 692,212 pixels at every m: no difference (`result.txt`).
- design/029, the wide item's design, gives a map that yields today's bytes
  on 48,000 pixels at every m, by calculation. It is in review and nothing
  of it is built. Its predictions 1 and 2 would make this a test on every
  renderer.

## What to run, in order

| Comparison | Settles | New code | Time |
|---|---|---|---|
| `i5-plain` | 3 (b) | none | about 50 min |
| `image-form`, move and zoom | 4, and whether tiles are split | an option, and markers with `--bench-only` | about 20 min |
| `image-cover`, twice | 9 | a small group and an option | under 20 min |

All times are inferred from earlier runs; the design allowed step i5 about
15 minutes. All need mains power and no other work on the machine, and
speak for one Apple GPU only.

**Step i7's own rule**, that every prediction has a row, is met. That is
not the same as every prediction being settled: 3 (b), 4 and 9 are open.
