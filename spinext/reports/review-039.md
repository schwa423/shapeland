# Review of design/039 (Spinext puts its own picture in the window)

At `cc9a1920`; bare line numbers are the draft's; [C]: computed from raw samples.

**Verdict:** the kept target with one pass (p1, p2) holds after M1 to M3 and M6. The direct form
(p3) is not ready.

**The 73 µs stands as a time, not as a ratio.** It is GPU time, end minus start of the pass's own
command buffer (`workloads/host.rs:433`). The drawable is taken before (380), so no wait is in it.
Runs: 66, 66, 73, 81; all frames pooled, 68 [C].

## Must fix

**M1. `Presenter` cannot carry design/038's s2 and s3** (91-97). s2 adds path items, s3 reads both
pictures back. *Add `put_path`, `drop_path`, `support()` and a read-back; share scene translation,
clipper and layer with `SpinextRenderer`.*

**M2. A hidden window stops the main thread** (79-82, 161). wgpu reads the window's occlusion state
first, against a 1-second hang in `nextDrawable` (wgpu-hal 29.0.4, `metal/surface.rs:126-151`); the
harness redraws without pause. *Do the same; `Skipped` if hidden.*

**M3. Two bad frames, not one** (30, 153). N + 1 and its pass can be committed before N's failure is
seen. *Say two; and if `recover()` itself fails (after 2 s, `renderer.rs:1908-1914`), `draw` returns
`Lost` and tries again next time.*

**M4. The ratios mix two clocks** (185, 198, 200-202). 73 µs is from a window at a low GPU clock (a
fixed probe reads 845 µs there, 255 at full clock); 2.11 and 4.32 ms are command-line rows of
another build. In its own runs the frame is 5.11 ms: **1.4%**, not 1.7 or 3.5. A return costs about
**70 passes, not 29**; the share is 0.986, not 0.965 [C]. With 32, a scene alternating 33 whole
frames and one small loses up to 2 passes a frame. *Set the threshold at the measured break-even:
the loss stays under one.*

**M5. Probe d0 cannot decide** (204-211). It looks for 36 µs. Display-paced, the four run medians
span 4.52 to 5.14 ms, and the difference of neighbouring frames has a standard error of 54 to 86 µs
a run [C]. D-44: paced rows are not judged. A result between the two limits has no outcome. *Judge
back to back, off screen, K and D alternating frame by frame in one run (error about 10 µs a run
[C]); GPU time is the union of both command buffers' spans; in the middle, stop and ask. K′ in the
window, reported.*

**M6. Existing tests would break** (32, 169-172, 263). A define inside `composite.metal` changes its
stored hash (`tests/image_sources/mod.rs:18`, checked by `image_source.rs`); design/034 (175, 361)
needs that hash too. Any new source compiled through the crate's `compile` in `MetalRenderer::new`
fails `images/sources` (`gpu_image_plain.rs`), p1's present shader included. The binding differs
too, in two forms (plain, images). *Compile both on first use; make the direct form by a checked
text substitution in Rust.*

## Should fix

- **`late` has no source** (104, 163): no display link, so no deadline. Drop.
- **The blit check** (104) reads the target, which a direct frame does not write.
- **Damage after an error**: say who holds it after `Refused`, and who forces the full frame after
  `Lost`.
- **Resize**: with no wait, never rewrite the size uniform; use `setFragmentBytes`.
- **Line 83-86**: a plain sleep gave 91.2%, so the link was better.
- **4K "at 120 Hz"** (60, 185) ran at 17.0 ms (`spinext-paced-frames.md`, section 1).
- **Per-tile**: its last kernel is the blend (design/034 t3, t7; so far a probe's, on
  `spinext-pt0`), and needs its own direct form: p3 after that choice.

## May

- Age known: `blit_damage(age)` leaves out the frame's own damage: record, then ask with age + 1.
- Android (memory): its loader reports storage use generally.

## Right

- One target, two frames: buffers are hazard-tracked, command buffers retain them, one queue. The
  pass of N cannot see N + 1's writes; a resize or release in between is safe.
- Skipped damage is neither lost nor drawn twice.

## Smallest approval

Picks 1 to 7, steps p1 and p2, macOS, with M1 to M3 and M6's lazy compile. Then d0, corrected; picks
8 to 10, p3 and moving `spinext-timing` wait for it.
