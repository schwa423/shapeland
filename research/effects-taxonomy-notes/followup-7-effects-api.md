# Notes: follow-up 7, Fuchsia Flatland's Effects API

Gatherer area: the closest precedent for our own effects API. Flatland's
Effects API is 16 changes that were **implemented and in review, not landed**,
when the patches were saved (dated 2026-11-26 to 2026-12-04). Read 2026-12-22.
Nothing was built, run or measured. Extends `fuchsia-ca-css.md` section 1.5.

**Three kinds of statement are kept apart:**

- **Code**: read in the patches. This is the default when nothing is said.
- **Stated**: a commit message, code comment or FIDL comment says so.
  **Planned**: the planning notes of 2026-11-01/02 say so; they predate the code.
- **(inference)** and **(arithmetic)**: mine.

**How to read the citations.** `060 effect_output_cache.cc` is step 060's
version of that file. Steps and changes: 010 2008960, 020 2008390, 030 2008392,
040 2009361, 050 2009281, 060 2008825, 070 2009662, 074 2031811, 077 2031812,
080 2009703, 090 2008644, 100 2010640, 110 2010720, 115 2006903, 120 2010800,
130 2025542. `FUCHSIA` files are existing code the patches call. Tests were
mostly skipped, and are named where they settled a question.

**Words.** *Run*: the consecutive layers under an effect's transform.
*Flatten*: composite the run into one image. *Target*: the image the finished
effect is written to. *sigma*: standard deviation, in display pixels. *Session*:
one client connection, which publishes a whole immutable snapshot at a time.

## Summary

| Question | Answer |
|---|---|
| Kept between frames | Two levels. The **finished output**, for each live effect. Below it, the **flattened input and its downsampled levels**, for at most 4 effects |
| Only opacity changes | Nothing redone: opacity is applied when the output is composited. Same condition as the next row |
| Only the radius changes | Flatten and cached halvings skipped; everything after them redone. **Condition: the session that made the change owns no layers in the run** |
| Position or scale changes | Everything redone: outputs are in screen space |
| One layer changes | Everything redone for that effect and every effect around it. No partial re-render |
| Passes for a blur | Gaussian 3 to 13, dual Kawase 5 to 13, growing by about 2 a doubling of sigma |
| Targets | Display-sized whatever the effect's size; 2 for one animating effect |
| Measured cost | **None anywhere.** The plan's milliseconds are a model |

## 1. Retention

### 1a. Level one: the finished output (step 060)

One map per display in the compositor, `060 effect_output_cache.{h,cc}`.

- **Key**: the effect's transform handle, plus an occurrence number, because a
  subtree may be reached more than once through viewports.
- **What an entry records, and compares**:
  - the snapshot pointer of each session owning a layer stack directly in the
    run. The entry holds a reference, so an address cannot be reused;
  - the directly used client images, checked only for having been released;
  - the run's resolved layer stacks (global matrix, clip, opacity), with two
    things normalized away: their position in the whole scene, and the effect's
    group opacity, which is divided out;
  - for each nested effect: its key, image, output revision, geometry, colour
    and blend mode;
  - parameters, per-axis sigma, bounds, clip limit.
- **Compare order** and the reason it reports: `invalid`, `child_effect`,
  `session`, `stacks`, `params`. A trace event carries the reason, so misses
  can be counted by cause.
- **On a hit there is no GPU work.** The same target is shown again. Nested
  effects hit transitively: a child's unchanged revision is a parent's
  unchanged input.
- **Eviction**: an effect absent from the frame is dropped that frame. There
  is no count cap; the output is a pool target, so the cost is one
  display-sized image per live effect (section 2).
- **When no target is free**, the last output is shown, stale; if there is
  none, the run is drawn unfiltered. The effect stays dirty and retries.

### 1b. Level two: the flattened input and pyramid (step 130)

`130 effect_input_cache.{h,cc}`, inside the renderer. Not in the plan.

- **Key**: display and the same effect key.
- **Contents**: one image a level (full display extent divided by 2^k), the
  area that is valid, a mask of valid levels, and which kernel made the
  downsampled ones (box halving for the Gaussian, or dual Kawase).
- **Reused only if all hold**: level one reported that *only* parameters
  changed; the cached area contains the area now needed; the level the flatten
  wants (full or half resolution) is there.
- **Partial reuse**: missing deeper levels are added to the existing ones.
  Changing algorithm keeps the flattened level and drops the downsampled ones.
- **Caps**: 4 entries, least recently used goes first, of which 1 protected.
  Unused for 120 frames (stated: about 2 s) is dropped. **The cap is a count,
  not bytes.** A recycled entry gives its images to the new one if they fit.
- **A level-one hit does not refresh level two.** A blur that stops moving
  loses its pyramid after 120 frames and keeps only its output. The first
  parameter change after that pays the full cost.
- **Radius passing through 0** touches the entry if the input is unchanged, so
  a 0 to 20 to 0 animation keeps its input.
- **Known weakness (stated, a TODO)**: a blur smaller than the screen needs a
  larger area as its radius grows, so *growing* misses each time the area
  outgrows the cached one. Shrinking, and full-screen, hit. It suggests
  growing the cached area geometrically.
- **Shared, not kept per effect**: two scratch images for ping-pong passes, and
  a depth image per flatten size, freed after the same idle time.

### 1c. What is redone

| What changed | Redone | Miss reason |
|---|---|---|
| Nothing in the run; something elsewhere on screen | Nothing | hit |
| Opacity at or above the effect, set by a session with no layers in the run | Nothing (test `GroupOpacityFadeReusesEffectOutput`) | hit |
| Radius, set by a session with **no** layers in the run | Passes after the pyramid: 2 to 7 instead of 3 to 13 (section 3) | `params` |
| Radius **or opacity**, set by a session that **also owns layers** in the run | **Everything** (radius: test `SameSessionStackAndEffectReturnsSessionMiss`) | `session` |
| Radius, blur growing, smaller than the screen | Everything, on each frame that outgrows the cached area | `params`, then level two misses |
| Position or scale, of the effect or an ancestor | Everything | `stacks` |
| Clip | Everything | `stacks` |
| One layer in the run | Everything for this effect and each effect around it; sibling and untouched nested effects keep their outputs | `session`, then `child_effect` |
| Any present by a session owning layers in the run, even with no visible change | Same as above | `session` |

- **The fourth row (radius or opacity, same session) is the one to learn from.** The change test is snapshot
  identity: the compositor cannot tell which part of a session changed. The
  design therefore works for a window manager that blurs *other* programs'
  windows, and not for a program that blurs its own content.
- The planning notes chose this knowingly, as the simplest scheme that is
  never wrong, with a per-image binding generation as the later upgrade
  (planning notes: change detection and caching). The same note leaves open
  whether to filter in effect space, so that a drag could reuse the output,
  and whether to re-filter only a damaged part.
- The FIDL comment promises less precision than a client might assume: it
  speaks of image bindings, while the code invalidates on any new snapshot. It
  also allows stale content where a first-generation session changes pixels
  without presenting (`070 effects.fidl`).
- Parameter changes do not rebuild the transform stage; attaching and
  detaching do (070).

## 2. Target memory

### 2a. The target pool (step 040, extended by 074)

- One pool per display, on the CPU side of the compositor
  (`040 effect_target_pool.{h,cc}`).
- **Every target is display-sized, however small the effect.** The display
  controller takes part in the allocation, so a finished effect can be scanned
  out as a display layer without another GPU pass.
- Format: `R8G8B8A8Srgb` or `B8G8R8A8Srgb` (`FUCHSIA` `vk_renderer.cc`,
  `kSupportedRenderTargetImageFormats`). 8 bits, one sample, filtered in linear
  light because the format decodes on sampling.
- Usage is colour attachment plus sampled. A comment gives the reason for
  asking for no more: other usages would rule out framebuffer compression.
- **How many**: each live effect holds one, nested ones included. A re-render
  needs a second, because the display may still be reading the first; the old
  one is free one frame later. So n static effects settle at n + 1 and n
  animating ones at 2n (arithmetic from the demand rule).
- Growth has **no hard cap**; it stops after three failed allocations in a
  row. Shrinking frees one spare for each 120 frames of surplus. Allocation is
  asynchronous, never inside a frame.
- 074 makes a session's first present with a new effect wait for its targets
  (at most 8 warmed), to avoid one unfiltered frame. Not in the plan.

### 2b. Working images

| Image | Size | Life |
|---|---|---|
| Flattened input | full, or half in each axis | cached entry |
| Downsampled levels | 1/2^k in each axis | cached entry |
| Two scratch images | one level each | shared by all effects |
| Depth for the flatten | same as the flattened input | shared per size |

All take the target's format and are ordinary GPU images. The whole level is
allocated even if the effect covers a corner of it.

**At 1080x2400, 4 bytes a pixel (arithmetic; compression ignored):**

- one target 10.4 MB; one animating effect 20.7 MB of targets;
- a cached pyramid flattened at half resolution up to 3.5 MB, at full up to
  13.8 MB; four of the latter, 55 MB, are within the cap;
- plus scratch, at most 2.6 MB for each of the two at half resolution, one
  full-size for a blur that is not downsampled; plus the depth image.

## 3. Blur

### 3a. The Gaussian (step 090, changed by 130)

`130 blur_operator.cc`, `080 fullscreen_pass.cc`. Work on a level goes through
separate images, not mip levels of one.

- sigma = the client's radius times the transform's scale, per axis. **The
  radius is sigma**, as in CSS. Below 0.3 px it counts as no blur.
- **Level**: d is the largest power of two not above sigma / 1.5, so the blur
  at the chosen level always has sigma between 1.5 and 3 texels, about 10
  bilinear taps an axis. Cost per pixel at that level is therefore constant.
- **Flatten** at min(d, 2). Half resolution is used only if every layer lands
  on even coordinates with an even size and is not already being shrunk. A
  quarter is refused: one tap would skip source texels and moving text would
  shimmer (stated).
- Then: box halvings down to d; horizontal and vertical passes at 1/d;
  bilinear doublings up to 1/4; a last resample into the target.
- **The target holds the result at 1/min(d, 4)** in a corner. Whoever
  composites it does the last enlargement, at most 4 times, limited because a
  larger one shows banding (stated).

**Passes.** Each is one Vulkan render pass. L = log2 d. "Miss" includes the
flatten at half resolution; add one if it had to be full. "Hit" is a
parameter-only change with a valid input cache.

| sigma, px | Blur runs at | Miss | Hit |
|---|---|---|---|
| under 3 | 1/1 | 3 | 2 |
| 3 to 6 | 1/2 | 4 | 3 |
| 6 to 12 | 1/4 | 5 | 3 |
| 12 to 24 | 1/8 | 7 | 4 |
| 24 to 48 | 1/16 | 9 | 5 |
| 48 to 96 | 1/32 | 11 | 6 |
| 96 to 192 | 1/64 | 13 | 7 |

- (arithmetic, from the code's pass sequence: for L ≥ 1, one flatten, L - 1
  halvings, 2, max(0, L - 2) doublings, 1 resample.)
- **Area is not the same story as passes.** At sigma 20, a miss writes about
  0.48 of the area's pixels in 7 passes, a hit about 0.16 in 4; the flatten
  alone is 0.25 (arithmetic). Late passes are tiny, so what they cost is
  mostly the fixed cost of a pass.

### 3b. Dual Kawase (step 110)

- 5 taps down, 8 up, one pass a level, starting from the half-resolution
  flatten and always ending at 1/4.
- **Depth**: the smallest L whose own blur reaches sigma. The steps are 6.4,
  13.8, 28.1, 56.4 and 112.9 px for L = 3 to 7.
- **Continuity**: the tap offset stays 1. Between steps, the deepest level is
  mixed with the one above it in the shader, by variance.
- **Passes**: 2L - 1 on a miss, so 5, 7, 9, 11, 13; L - 1 on a hit.
- **Falls back to the Gaussian** below about 6.4 px, when the axes differ by
  more than 10%, when a target side is under 16 px, or past the deepest level.

| sigma, px | Gaussian, miss / hit | Dual Kawase, miss / hit |
|---|---|---|
| 10 | 5 / 3 | 7 / 3 |
| 20 | 7 / 4 | 9 / 4 |
| 50 | 11 / 6 | 11 / 5 |
| 100 | 13 / 7 | 13 / 6 |

(arithmetic.) **Kawase never has fewer passes on a miss.** It goes deeper for
the same sigma. Its gain is taps per pass, not pass count. This contradicts the
planning notes' expectation that one pass a level would win if passes prove
expensive. A TODO suggests fusing its last doubling into the final pass.

### 3c. Swirl (step 115)

Two passes: flatten at full resolution, then one shader. One on a hit. Its
output stays inside the input's box, so it needs no kernel margin.

### 3d. How quality is kept

- **Grid alignment**: the area is widened to multiples of d counted from the
  *display's* origin, not the effect's. A given screen texel belongs to the
  same coarse texel as content moves, so nothing shimmers.
- **Edges**: every tap is clamped to the valid area, and each pass writes one
  extra ring of texels for the next pass's bilinear reads. Content that ends
  inside the display fades out into transparency; content that reaches the
  display's edge is clamped there, so the edge does not darken.
- **Exact variance**: the Gaussian's kernel is narrowed by what the box
  halvings already blurred, (d² - 1) / 12. The doublings are not compensated.
- **Premultiplied alpha** from flatten to output.
- 130 adds tighter clamps for halving a cached area that is only partly
  valid. Its tests compare cached against uncached results bit for bit.

## 4. Bounded work

`030 effect_passes.cc` and the operator's own `Plan()`.

- **Input box**: the bounding box of the run's layer rectangles.
- **Bounds**: the input box grown by ceil(3.25 sigma) a side for a blur, not at
  all for a swirl, cut at the display.
- **Limit**: the effect's clip within the display. The output is bounds ∩
  limit; if empty, there is no pass.
- The blur's input deliberately runs *past* the clip by its kernel's reach, and
  no further: a blurred object cut by a clip still blurs as if whole.
- **Culling within a run**: an opaque replace-mode layer covering the input box
  drops everything before it in the run, nested effects included. After
  splitting, culling on the outer list can drop an effect, which drops its
  whole nested subtree. Fully transparent effects are skipped.
- **Bypass**: an effect that does nothing (radius under 0.3) takes no pass if
  drawing the layers straight gives the same picture. That is true of one
  layer at any opacity, or of several at group opacity 1 with ordinary
  blending above the bottom one. Otherwise the offscreen pass stays, so an
  animation ending at 0 does not jump. The pool keeps one spare target warm.
- **No bypass of the flatten for one layer.** A blur of a single image could
  sample that image directly; the plan has a row for it, the code does not.

## 5. On a tile-based GPU

### 5a. Passes, load and store

- **Filter passes**: one colour attachment, no depth, load DONT_CARE, store
  STORE, no blending, one oversized triangle, render area limited to the part
  needed.
- **Flatten**: the ordinary rectangle compositor. Clears to transparent;
  depth is cleared and *not* stored (`FUCHSIA` `render_pass_info.cc`: the
  store flag is not set). The depth image is still ordinary memory, not
  transient, so it costs an allocation but no write.
- **Every pass's input is a stored image.** The planning notes say why
  subpasses do not help: a blur reads neighbours, and a subpass input only the
  same pixel (planning notes: GPU blur techniques). So each pass in section 3
  is a store and a tile flush.
- Nothing merges the flatten with the first halving, and nothing uses compute;
  the notes rule compute out because storage usage conflicts with framebuffer
  compression and the renderer cannot bind storage images.

### 5b. Barriers and queues

- Two layout transitions a pass for each working image: to attachment, then to
  shader-read. Stages are narrowed to colour output and fragment shader, never
  "all commands". Images whose contents are dead start from undefined.
- The target stays in general layout, owned by the foreign queue family, with
  an ownership transfer around each use.
- **Each effect is its own submission.** Nested effects are chained by events
  waited on before the fragment stage. Comments name batching them into one
  submission with barriers as future work.
- Pipelines are created at start-up; creating one in a frame is not allowed in
  production. The Kawase mix is done in the shader so that no blend state
  multiplies pipelines (stated).

### 5c. Vendor-specific code

**None found.** No branch on GPU vendor and no tile-size logic. Compression is
mentioned only when choosing usage flags and skipping one test. Power-of-two
alignment is for shimmer, not for tiles.

**A useful side effect**: because the output is an ordinary layer that the
display can scan out, an effect does not force the rest of the frame onto the
GPU. If the display refuses, the whole frame falls back to GPU composition.

## 6. API: code against plan

**As implemented** (`070` and `110 effects.fidl`): four methods, all inside a
session and gated by a configuration flag. `CreateEffect`,
`SetEffectParameters`, `SetTransformEffect`, `ReleaseEffect`. At most one
effect a transform and one transform an effect. Parameters are a union of blur
(radius, algorithm hint) and swirl. Setting merges: unnamed fields keep
their values.

- **Scope**: the transform and all its descendants, other programs' content
  included. Hit testing is unchanged. An effect may render as its unmodified
  input, and captures may omit it. Both are part of the contract.
- **Group opacity**: the input is drawn without the opacity inherited at the
  effect's transform, which is applied once to the output. Inside a nested
  effect, opacity is relative to the effect around it.
- **Clips** at or above the transform bound input and output; blur does not
  spill past them.

| | Plan | Code | Reason |
|---|---|---|---|
| Nesting | Left out: an inner effect is ignored. The owner's review accepted one effect for a proof of concept and expected nesting to be needed later (paraphrase) | Works to depth 8, across sessions | For the cap: bounds memory. For not raising an error: the chain spans sessions, so none is at fault. **For doing it now: none found** |
| Second effect | Page curl | Swirl; no page curl | None found |
| Output key | Compares opacity as part of the stacks | Divides group opacity out, so fades reuse | Stated in 060 |
| Retained input | One set of level images for all effects, carrying nothing between passes | Per-effect pyramids (130) | Stated: parameter-only frames |
| Gaussian's end | The last level is composited directly | One more pass copies it into the target, so 1 more than planned at every downsampled radius | (inference) the target must be display-allocated; working images are not |
| Dual Kawase | Offset varies from 1 to 2.4; Gaussian under 3 px; shallow chains end at 1/2 | Offset fixed at 1, levels mixed; Gaussian under 6.4 px; always ends at 1/4 | Stated: keeps the response single-peaked; avoids the costly last doubling and a visible step |
| Choice of algorithm | By configuration; Kawase the default once calibrated | A hint per effect; default is the Gaussian | Not found |
| Bypass | One layer | Also several, when equivalent | Stated in 030 |
| Parameter union | Strict | Flexible, but an unknown member still closes the channel | Not found |
| Readiness wait | Absent | 074 | Stated: avoids one unfiltered frame |

The plan made the Kawase step conditional on step 100's measurements. The code
exists; no record of those measurements was found.

## 7. What carries over to vector content

**This whole section is inference.**

**Carries over**

- **Two retained levels, with one test that says which is stale.** Splitting
  "inputs changed" from "only parameters changed" is the whole of 130, and it
  removes the flatten.
- **Keep opacity out of the key.** Normalizing out what the final composite
  applies is cheap, and it makes fades free.
- An output revision per nested effect, so an ancestor need not look inside.
- Fixed coarse grid; working area bounded by kernel reach; blurring past a
  clip; bypass only where the picture is identical; an unfiltered fallback.
- Reporting the miss reason.

**Assumes image layers or this compositor**

| Assumption | For us |
|---|---|
| Content is axis-aligned rectangles; only quarter turns are decoded | Paths under any transform need real bounds, and sigma becomes a 2x2 matrix, not one number an axis |
| The compositor sees only a snapshot pointer | Our scene graph knows which node changed. The false invalidation when one program owns both effect and content is avoidable |
| Outputs are in screen space, so moving redoes everything | Keep the output in the effect's own space, with a fixed grid there; a whole-texel move then costs one composite. A fractional move needs a resample or a redraw, and must not shimmer. This is the note's own open question |
| Flattening at half needs even alignment and stops at 1/2 | Those limits come from sampling finished pixels. Vector content can be **rasterized directly at the blur's level**, with proper coverage, which removes the full or half-resolution flatten and all halvings. Images and small text inside the subtree still need filtering |
| Occlusion tests need a covering rectangle | We would need a known opaque interior |
| Targets are display-sized, for scan-out | Ours need not be; small effects can share an atlas |

- **Pass count, if rasterized at the blur's level**: one raster, two blur
  passes, then at most the doublings and the composite. At sigma 20 that is
  about 4 or 5 against 7. **Not tested by anyone here**, and thin strokes at
  1/8 scale depend wholly on coverage quality.
- **A drop shadow is a cheaper case than this API covers.** It is a blur of
  coverage alone, so one channel would do, and its output is still valid when
  the colour above it changes. The API has no shadow, no backdrop blur and no
  single-channel path.
- **Damage**: a change to one layer re-runs the full area. Ours could redo
  only the damage grown by the kernel's reach at each level. Nothing here
  tests that.

## 8. Costs

**No measured time for this implementation exists in the patches or the
planning notes.** The code adds trace events to measure with.

### 8a. MODELLED, not measured

Planning notes: GPU blur techniques. 1080x2400, one input layer, whole
screen, milliseconds:

| Radius given | Full-resolution Gaussian | Downsampled Gaussian | Dual Kawase | Android's dual filter |
|---|---|---|---|---|
| 10 | 2.65 modelled | 0.87 modelled | 0.74 modelled | 1.23 modelled |
| 30 | 5.98 modelled | 0.80 modelled | 0.79 modelled | 1.31 modelled |
| 100 | 17.96 modelled | 0.91 modelled | 0.91 modelled | 1.31 modelled |

**Four warnings before repeating any of them:**

1. **The model is bandwidth and fetches.** It assumes 30 GB/s, 52.8 G fetches a
   second, no compression, and **0.03 ms fixed per pass, called a pure
   assumption** by its author, who names it the first thing to measure. That
   figure decides Gaussian against Kawase.
2. **Its radius is Android's**, where sigma = 0.577 radius. The API's radius
   *is* sigma, so "30" there means 17.3 here.
3. **It does not describe the code as written.** The Gaussian gained a pass and
   Kawase ends elsewhere (section 6).
4. The flatten at half resolution is 0.46 ms of each downsampled figure
   (modelled): over half. This is the case for 130, and for section 7's
   rasterizing at the blur's level.

### 8b. Measured, but on something else

- A separate compositor renderer's shaders, quoted in the planning notes:
  landscape: one output-sized fill about 220 us on a PowerVR phone, about
  125 us on a Mali one. Not effects, and not this code.
- ARM's published figures, cited there: at 1080p on a Mali-T760 MP8, dual
  filter 2.8 ms against 41.9 ms for a full-resolution Gaussian.

### 8c. The notes' own list of unknowns

Fixed cost of a dependent pass on PowerVR and Adreno; flatten cost at 1/1, 1/2
and 1/4; whether level changes are visible; whether the display accepts a
target enlarged 4 times; whether compression applies to targets; bilinear
precision (planning notes: landscape; GPU blur techniques). The first is what
`followup-2-vulkan-tilers.md` also found no published number for.

## Sources

- The 16 patches listed at the top; mainly `effect_output_cache`,
  `effect_input_cache`, `effect_target_pool`, `effect_passes`,
  `blur_operator`, `fullscreen_pass`, `global_resolved_effects`,
  `display_compositor_effects`, `effects.fidl` and the shaders.
- Planning notes: plan; landscape; steps 030 to 120; change detection and
  caching; GPU blur techniques; API precedent and FIDL shape; engine hook
  points. The original prompt is paraphrased once (section 6).
- `FUCHSIA`: `vk_renderer.cc`, `rectangle_compositor.cc`,
  `render_pass_info.cc`, `render_pass.cc`.

## Looked for and not found

- **Any measured time or memory** for these effects, on any device; the
  measurement record the plan asked for at step 100.
- A stated reason for bringing nesting forward, for a swirl instead of the
  page curl, or for the default staying Gaussian.
- A planning document for steps 074, 077, 115 or 130.
- A cap in bytes on the input cache, or any hard cap on the target pool.
- Partial re-render from damage, or reuse of an output under a moved
  transform. The second is only an open question in the notes.
- Code specific to a GPU vendor or tile size; subpass merging or transient
  attachments in the effect passes; compute.
- Backdrop blur, drop shadow, masks, blend modes on the output, or a filter
  chain on one transform. A chain is written as nested transforms, and pays
  one display-sized target for each.
- Whether effect targets are ever protected. Working images can be; no such
  request was seen in the pool, and the plan leaves protected targets out.
- What reviewers said, or whether any change landed later: the saved patches
  hold no review comments, and the network was not used.
