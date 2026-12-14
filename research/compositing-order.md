# Findings: compositing order and occlusion in Spinel, Forma and Vello

Status: Findings, read from source; not a design · Date: 2026-12-14 ·
For: OQ-30 (with OQ-28) ·
Brief: `spinext/steps/compositing-order.md` ·
Related: [spinel-styling.md](spinel-styling.md), which this note
relies on for Spinel's opcodes and registers and does not repeat.

**Sources read.**
- Spinel: the Fuchsia checkout at `/Users/josh/fuchsia`, commit
  `e6d45db4f47ad782e436af136eeead11dbfa268a`, the parent of
  `a5fc72a2b31` ("Remove spinel and C compute", the last commit that
  touches `src/graphics/lib/compute/spinel`). Read with `git show`;
  nothing checked out. Paths below are relative to
  `src/graphics/lib/compute/spinel/`; `render.comp` means
  `platforms/vk/shaders/render.comp`.
- Forma: this repository's copy, `third_party/fuchsia/forma/` and
  `third_party/fuchsia/surpass/` (Fuchsia revision `e96bde933af`, per
  `third_party/fuchsia/README.md`). Paths below are relative to
  `third_party/fuchsia/`.
- Vello: `~/.cargo/git/checkouts/vello-348d5f1672e79ca5/9f56470/`,
  the revision `Cargo.lock` names
  (`9f56470c01302ce90d8a1392cf609c2f8b65442c`). Paths below are
  relative to that directory.

**Marks.** **[V]** verified: the cited lines say it. **[R]** read: this
reader's trace of what the cited code does when run. **[C]** computed
or inferred, not stated in any source. Computations marked [C] that
quote numbers come from a short Python model of SPEC's arithmetic run
for this note (not part of the repository; no Spinext code was run).

## Summary: the answer to Josh's question

1. **Spinel composites front to back. That part is right.** Layer 0 is
   the front-most layer. The colour accumulator's alpha channel holds
   transmittance, starting at 1, and `BLEND_OVER` adds each layer
   weighted by the transmittance left, which is the "under" operator
   [V/R]. Every blend opcode is written for that direction; the
   background is added last, behind everything [V].
2. **It does not stop early in the sense of ending the tile.** The
   only occlusion mechanism is the `COLOR_ACC_TEST_OPACITY` opcode:
   a subgroup vote that sets a per-tile flag when every pixel's
   transmittance is exactly zero. The flag skips only the scattering
   of later layers' raster data into the area buffer. The kernel
   still walks every remaining key, clears the area buffer per layer
   and runs every layer's and group's command list [V/R]. The test
   runs only where a styling puts the opcode; the one in-tree
   producer, svg2spinel, has it compiled out, and devices without
   subgroup vote ignore it [V].
3. **Spinel does not trade bit-exactness for the early-out.** Its skip
   is exact with respect to its own arithmetic: it fires only at
   transmittance exactly 0, where every later contribution is
   multiplied by 0 [C]. What is inexact is everything else: blending
   is fp16 or fp32 by target, and the tests keep separate expected
   checksums per GPU vendor (see spinel-styling.md 10(f)) [V]. There
   is no painter's-order path in Spinel to be different from, and no
   statement in the source that the difference was weighed [V, by
   absence]. "Chooses its blend modes for it" is true in the sense
   that the opcodes are formulated front to back with transmittance;
   the multiply opcode carries "This may be incorrect" (render.comp
   1170-1186), which is what one would expect, since multiply needs
   the backdrop and front to back does not have it yet [V/C].
4. **Forma** composites back to front in f32 linear light and has an
   exact per-tile shortcut: it finds the topmost layer that is solid,
   opaque, unclipped, source-over and covers the whole tile, and
   starts the tile there [V]. **Vello** composites back to front
   everywhere. Its GPU compute renderer has no opaque occlusion at
   this revision, only a skip of clipped layers whose clip is empty
   in a tile [V]. Its sparse-strip renderers (`vello_cpu`,
   `vello_hybrid`) use a depth test: opaque solid spans at the root
   level are drawn front to back with depth write, then everything
   else back to front with depth test, which is exact because an
   opaque source-over replaces what is beneath [V/R].
5. **For Spinext:** nobody among the three does what Josh recalls in
   its strong form (front-to-back accumulation stopping early and
   accepting different bytes). The two renderers that cull, Forma
   and Vello, cull exactly. The shortcut SPEC R41 already allows,
   taken per tile and per pixel, gives the same skips as Forma's and
   Vello's without changing a byte. Front-to-back accumulation at 8
   bits is a bad trade: it differs from SPEC on about half the pixels
   of translucent stacks, by up to 4 or 5 levels, and is further from
   the exact value than SPEC is [C]. With wider accumulators (OQ-28's
   B or C) the order becomes nearly free, so front to back belongs to
   the OQ-28 decision, not before it. Recommendation in section 5.

## 1. Spinel

### Order

**Caller's terms.** A composition places rasters on numbered layers;
a styling gives each layer a command list. Within a tile, keys are in
ascending layer id, because the layer field sits below the tile
coordinates in the sorted 64-bit key (`core.h:647-655`, `672-694`, as
spinel-styling.md section 3 records) [V for the layout, R for the
order]. With the front-to-back blend below, **the lowest layer id is
on top** [R]. svg2spinel, which receives SVG paint order (last painted
on top), reverses it: "this demo renders front to back", and the
layer id is `layer_base + svg_layer_count(svg) - 1` minus the SVG layer index
(`ext/svg2spinel/svg2spinel.c:549-552`) [V].

**Kernel's terms.** One subgroup renders one tile and walks its keys
layer by layer: clear the shared-memory area buffer (render.comp
1801), load the layer's styling words, scatter its raster blocks into
the area buffer (1808-1947), then run the group traversal and the
layer's command list (2054-2285) [V].

### What accumulates and how

Registers are per pixel, `float16_t` or `float` by target (render.comp
51-91; per-vendor `config.h`: fp32 on AMD GCN3, NVIDIA sm35, lavapipe;
fp16 on ARM Bifrost, Intel Gen8, NVIDIA sm75; spinel-styling.md
section 2) [V]. Styling colours are always stored as half floats
[V, spinel-styling.md].

- `COLOR_ACC_ZERO` sets `color_acc` to (0, 0, 0, 1): no colour,
  transmittance T = 1 (render.comp 1405-1413) [V]. svg2spinel puts it
  in the root group's enter list (`svg2spinel.c:669`) [V].
- `COLOR_FILL_SOLID` loads the fill colour, premultiplied by the
  caller, and **negates its alpha** (1092-1118) [V].
- `BLEND_OVER` (render.comp 1125-1142): per channel,
  `acc += (cover × acc.a) × wip` [V]. With the negated alpha this is
  rgb ← rgb + c·T·src_rgb and T ← T − c·T·src_a = T·(1 − c·src_a),
  where c is the layer's coverage at the pixel [R]. That is the
  front-to-back "under" operator. In exact arithmetic it gives the
  same result as back-to-front source-over, since source-over is
  associative [C].
- `COLOR_ACC_OVER_BACKGROUND` adds T × background to rgb, leaving the
  alpha channel as T (1462-1480) [V]; svg2spinel runs it in the root
  leave list, then stores (`svg2spinel.c:684-686`) [V].
- `COLOR_ACC_STORE_TO_SURFACE_RGBA8` packs with `packUnorm4x8`
  (render.comp 1540) [V]: clamp, scale by 255, round, once per pixel
  at the end [V for the call; the rounding is GLSL's definition].

### The early-out

- **Opcode and test.** `COLOR_ACC_TEST_OPACITY` (opcode 23,
  `include/spinel/spinel_opcodes.h:52`) takes, per lane, the maximum
  of `color_acc.a` over the pixels the lane owns, and if
  `subgroupAll(a == 0)` sets the per-tile `SCATTER_SKIP` flag
  (render.comp 1420-1456, the test at 1445; `IS_ZERO` is `== 0` at 62
  and 80) [V]. So "opaque" means **transmittance exactly zero at every
  pixel of the tile**, decided **per tile** (per subgroup, which is
  one tile) [V/R]. A comment notes "front-to-back currently has alpha
  at 0.0f" (1427-1429) [V].
- **When it is tested.** Only where a command list contains the
  opcode. svg2spinel would append it to every layer's list after the
  blend, but `#define SPINEL_SVG2SPINEL_DISABLE_OPACITY` compiles that
  out (`svg2spinel.c:569-585`) [V]. On targets defining
  `SPN_DEVICE_RENDER_NO_VOTE` it does nothing ("for now, do nothing
  on basic-only devices", 1448-1453) [V].
- **What it skips.** Each layer reads the flag
  (`is_scatter`, render.comp 1810) and, when set, does not scatter
  that layer's TTSB/TTPB blocks into the area buffer (1829 on the
  shuffle path, 1977 on the shared-memory path) [V]. The keys are
  still read and walked, the area buffer is still cleared per layer
  (1801), and every layer's cover, fill and blend commands and every
  group's enter and leave lists still run, on zero area [R]. The flag
  is never cleared within a tile [V, spinel-styling.md section 3].
  The tile is not ended early, and there is no per-pixel or per-lane
  skip [V, by absence].
- **Intent.** A FIXME says the test "is on its way to becoming a much
  more programmable option because sometimes we may be
  compositing/blending from back-to-front and/or be using group blend
  rules that ignore opacity" (render.comp 301-308) [V]. So the author
  anticipated back-to-front use too.
- **Exactness of the skip.** Once T is exactly 0 at every pixel,
  `BLEND_OVER` adds c·0·wip = 0, `BLEND_PLUS` adds min(c, 0)·wip = 0,
  and the background adds 0 [C]. `BLEND_KNOCKOUT` does not weight by
  T, but with the area buffer zero its coverage is 0, so it adds 0
  too [C]. So the skip changes no value Spinel would otherwise
  compute, barring NaN or infinity in the registers [C]. In fp16, T
  can also reach 0 by underflow under a stack of translucent layers
  (fp16's smallest subnormal is about 6·10⁻⁸), at which point the
  true remaining transmittance is far below one 8-bit level [C].

### Groups, clips and masks

Spinel has no isolated groups: there is no opcode that saves,
restores or composites a register under a constant opacity, and one
colour accumulator (spinel-styling.md section 4) [V]. Group enter and
leave lists run around a group's contiguous layer range [V], and
masking is through the single `cover_msk` register [V]. Because
nothing is isolated, front to back costs Spinel nothing for groups:
there is no group buffer whose own transmittance would need keeping
[C]. The opacity flag is per tile and ignores groups: a set flag
skips scattering for all later layers whatever group they are in
[R]. Group opacity is approximated by the caller multiplying it into
each layer's colour (spinel-styling.md section 4) [C]. Clips at
render time are the per-submit tile rectangle (render.comp
1752-1780) and the cover mask; the styling has no clip opcode [V].

### Front to back versus painter's order

Spinel never computes painter's order, so there is nothing to compare
against in its source [V, by absence]. In exact arithmetic the two
orders give the same colour [C]. In floating point they round
differently: each blend in either order has a relative rounding error
of about 2⁻²⁴ in fp32 and 2⁻¹¹ in fp16 per operation, so after one
final rounding to 8 bits the orders would agree except near a rounding
boundary in fp32, and could differ by a level occasionally in fp16
over deep stacks [C; not measured]. Spinel's own cross-device
variation (vendor-keyed checksums) is of that kind and larger [V for
the checksums, C for the attribution].

## 2. Forma

**Order.** Back to front, painter's order: a tile's layer ids are
sorted ascending (`surpass/src/painter/layer_workbench/mod.rs:246`)
and painted in that order after a clear to the clear colour
(`mod.rs:270-272`) [V]. A layer id is the caller's `Order` value
(`forma/src/renderer/cpu.rs:94`), so **a higher order is on top** [R].

**Precision and arithmetic.** Per pixel f32 accumulators for r, g, b,
a (`surpass/src/painter/mod.rs:250`, 353-356) [V]. `blend_at`
(`painter/mod.rs:391-432`): src_a = fill alpha × coverage (× clip mask
if clipped), then dst ← dst·(1 − src_a) + the W3C blend term [V]; for
`Over` this is dst·(1 − src_a) + src·src_a, with the fill colour not
premultiplied and the accumulator premultiplied [R]. Blending is in
linear light, converted to sRGB 8-bit once per pixel at the end
(`compute_srgb`, 447-462) [V].

**Occlusion, per tile, exact.** Three optimizer passes run before a
tile is painted (`layer_workbench/mod.rs:208-218`) [V]:
- `tile_unchanged_pass`: skip the tile when no layer in it changed
  since the last frame (a damage mechanism, not occlusion)
  (`passes/tile_unchanged.rs`) [V].
- `skip_trivial_clips_pass`: drop a clip that is full in the tile and
  clip nothing for its layers; drop layers outside any clip; drop
  unused clips (`passes/skip_trivial_clips.rs:23-74`) [V].
- `skip_fully_covered_layers_pass`
  (`passes/skip_fully_covered_layers.rs`):
  walks the tile's layers **from the top down** (`.rev()`, line 26)
  and stops at the first layer that is unclipped, covers every pixel
  of the tile (no segments in the tile and a full cover carried in
  from the left, `layer_is_full`, `layer_workbench/mod.rs:148-157`),
  has a solid fill of alpha exactly 1.0 and blend mode `Over`
  (lines 38-58) [V]. Everything below it is skipped
  (`skip_until`, line 55) [V]. If every layer above it is also a
  full-tile solid fill, the tile's colour is computed once and the
  tile written as one solid colour (lines 62-90) [V]. Layers above
  that are not full do not stop the search (comment, 41-42) [V].

This is exactly SPEC R41's "stopping below an instance whose src_a is
255" applied per tile [C]. It is exact in f32 too: with src_a = 1,
dst·(1 − 1) = 0 and the result is the source [C]. Forma has no per
pixel occlusion; a column of 8 pixels with zero coverage is skipped
(`painter/mod.rs:314`), which is the zero-coverage shortcut, not
occlusion [V].

**Groups and clips.** No group opacity. A clip is a layer
(`Func::Clip(n)`) whose coverage becomes a mask for the next n layer
ids that are marked clipped; one clip is active at a time
(`painter/mod.rs:298-302`, 408-413, `clip_at`) [V/R]. Clipped layers
never count as opaque for the shortcut (`is_clipped`, pass line 33)
[V].

**GPU path.** Forma's GPU renderer depends on a `renderer` crate that
is in neither this copy nor the Fuchsia tree
(`third_party/fuchsia/README.md`), so its shaders were not read.

## 3. Vello

### GPU compute renderer (`vello`, `vello_encoding`, `vello_shaders`)

**Order.** Back to front. `coarse.wgsl` writes each tile's commands
in draw order and `fine.wgsl` interprets them in that order [V].
Later draws are on top [R].

**Arithmetic.** Per pixel `vec4<f32>` premultiplied, initialised to
the base colour; a colour fill does
`rgba = rgba × (1 − fg.a) + fg` with fg = colour × area
(`vello_shaders/shader/fine.wgsl:1078-1082`, 1111-1118) [V]. At the
end it un-premultiplies and `textureStore`s (1388-1396) [V].

**Layers (groups).** `BEGIN_CLIP` pushes the current colour onto a
blend stack **packed to 8 bits** with `pack4x8unorm`, and clears the
working colour; `END_CLIP` unpacks the backdrop, multiplies the layer
by the clip's area and the layer's alpha, and composes with the
layer's blend mode (`fine.wgsl:1120-1170`) [V]. The first four levels
live in thread memory, deeper ones spill to a buffer
(`BLEND_STACK_SPLIT = 4`, `shared/config.wgsl:59`) [V]. So Vello's
f32 pipeline rounds a layer's backdrop to 8 bits at every push [R].

**Occlusion.** None for opaque content at this revision: `coarse.wgsl`
never discards earlier commands when an opaque solid tile arrives
(the command offset is set only at allocation and at tile start,
lines 83 and 193) [V, by absence; earlier Vello and piet-gpu versions
had such a reset, from this reader's memory, not verified]. The only
culling is per tile for clips: a `BEGIN_CLIP` whose clip path has no
segments and zero backdrop in the tile enters a "clip zero" state
that suppresses every draw until the matching `END_CLIP`
(`coarse.wgsl:413-449`) [V]. That is R41's "skipping a group whose
clip coverage is 0 throughout the tile" [C].

### Sparse-strip CPU renderer (`vello_cpu`, `vello_common`)

Both under `sparse_strips/`.

**Order.** Back to front for the main pass; front to back for opaque
fills under a depth buffer (below).

**Precision.** Two pipelines: `RenderMode::OptimizeSpeed` (the
default) uses u8 storage with u16 intermediates, and
`OptimizeQuality` uses f32 (`vello_cpu/src/render.rs:120-143`) [V].
The u8 path's division by 255 is `(v + 255) >> 8`, which the
comment says is the ceiling of v / 256, at most one above v / 255
(`vello_cpu/src/util.rs:28-39`; SIMD form
`vello_common/src/util.rs:45-51`) [V]. That differs from SPEC's
round-to-nearest div255 (SPEC R4) [C].

**Occlusion: a coarse depth buffer, exact.** `coarse/depth.rs`
(module comment, lines 4-35) [V]:
- At coarse time, a fill qualifies when no layer is active, the blend
  mode is the default, there is no mask and the paint cannot have
  transparency (`coarse/bucketer.rs:600-608`; also only at
  `layer_depth == 0`, 719) [V]. Its tile-aligned solid spans are
  split into depth buckets 128 pixels wide by one tile row (4
  pixels) high, and the aligned middle becomes a depth command
  (`depth.rs:43`, `split_opaque_span` 80-112; `bucketer.rs:730-737`)
  [V]. Antialiased edges and unaligned ends stay ordinary commands
  [V].
- At fine time, per row: depth commands run **front to back**
  (`row.depth_cmds.iter().rev()`), each painting only buckets not
  yet written and then writing its draw id
  (`fine/mod.rs:470-478`) [V]. Uncovered buckets are then
  initialised (481), and the ordinary commands run **back to front**,
  each painting only the buckets whose stored draw id is not higher
  than its own (`for_each_visible_run`, 484-486, 640-650; layer fills
  likewise, 686-694) [V].
- An opaque source-over writes its colour whatever was beneath, so
  this produces the same pixels as painting everything back to front
  [C]. A solid opaque fill with no per-pixel alpha is a copy
  (`fine/mod.rs:447-448`) [V].

### Sparse-strip hybrid renderer (`sparse_strips/vello_hybrid`)

The same idea on GPU raster hardware: `RenderSettings::use_depth_buffer`
defaults to true (`vello_hybrid/src/scene.rs:114-117`, 201) [V].
Opaque solid strips (no per-pixel alpha, opaque paint) at the root
target are collected separately (`draw.rs:115-122`, 201-206),
reversed so they draw front to back (`schedule/mod.rs:346-347`), and
drawn with depth write, no blending and `LessEqual`; alpha strips are
then drawn with premultiplied blending and depth test without write
(`render/wgpu/mod.rs:1384-1410`) [V]. Opaque culling is limited to
the user surface (`target.rs:27-30`) [V]. Intermediate layer textures
are `Rgba8Unorm` with fixed-function premultiplied blending
(`render/wgpu/mod.rs:1392-1396`), so precision is the target's, 8 bits
for the usual formats [V/R].

### In short

- Spinel: front to back; fp16 or fp32; per tile, at transmittance
  exactly 0, skips raster scatter only; off in svg2spinel.
- Forma CPU: back to front; f32 in linear light; per tile, starts at
  the topmost full-tile opaque solid layer; exact.
- Vello GPU: back to front; f32, with layer backdrops packed to 8
  bits; no opacity culling, only empty clips per tile.
- vello_cpu: opaque spans front to back under a depth buffer, the rest
  back to front; u8 (default) or f32; 128×4 pixel buckets, root level
  only; exact.
- vello_hybrid: the same with a hardware depth test, root target
  only; precision of the render target, usually 8 bits; exact.

## 4. What it would mean for Spinext

SPEC's model is taken as given: 8-bit premultiplied levels, R39's
source-over with div255 after every step, groups as a stack of levels
with factor f_g (R40, R48), clips on groups, and R41's list of exact
shortcuts. design/006 composites one tile per threadgroup, one thread
per pixel, walking the tile's sorted keys bottom to top.

### (a) R41's exact shortcut

**Per tile.** Start a tile's key range at the topmost key k such that
instance k, at every pixel of the tile, has src_a = 255 (coverage 255
inside its clip rectangle, which covers the tile, opacity 255, colour
alpha 255) and composites onto the root level (every group in C_k is
passed through, f_g = 255, at every pixel of the tile).

- *Bytes:* identical to SPEC [C]. At k every open group is passed
  through, so the stack is the single root level; R39 with src_a =
  255 gives out = src whatever lies beneath (R41's second example).
  Starting with the stack holding src_k and the open groups equal to
  C_k's passed-through prefix is the state R40 would have after k.
  Groups opened beneath k and not passed through were closed before
  k (R40 step 2a), so nothing beneath can reach the output.
- *Needs:* a per-key fact "full and opaque over this tile, root
  level", and the start index per tile. Full coverage is visible in
  the record design/006 already stores: every row has n = 0 entries
  inside the tile and a carry whose winding gives coverage 255 under
  the fill rule [R, design/006 "Stage 1"]. The colour and opacity
  are per instance. The root-level condition is per instance only for
  chains of unclipped groups of opacity 255 (which P6 says are no
  groups at all); for a chain with a clipped group it needs that
  clip's coverage to be 255 over the whole tile, a fact about the
  clip key's record in the same tile [C]. The start index can come
  from a backwards scan of the tile's range (in segment, or at the
  start of composite), or from a flag set at place and a per-tile
  maximum. This is Forma's pass and vello_cpu's depth commands at
  tile granularity [C].
- *Groups not passed through and clips:* a key inside a group that
  is not passed through at some pixel of the tile does not qualify.
  A clipped group whose clip is partial in the tile therefore blocks
  the shortcut for its contents but not for keys above it [C].

**Per pixel.** Each pixel finds its own topmost instance with src_a =
255 on the root level and starts there; the tile can skip every key
below the minimum of those over its pixels.

- *Bytes:* identical to SPEC, by the same argument per pixel [C].
  This is what R41's second example already allows.
- *Needs:* the start is only known after looking at keys from the
  top. A front-to-back search pass that evaluates, for each key from
  the top, only the test "src_a = 255 and root level at this pixel"
  finds it; keys whose opacity or colour alpha is below 255 fail the
  test without computing coverage, so the search computes coverage
  only for opaque-coloured keys above the start [C]. A threadgroup
  minimum then gives the tile's start. This catches what the per-tile
  form misses: a tile covered by the union of several opaque shapes,
  for example where two opaque surfaces meet inside a tile [C].
- *Cost on the GPU:* within a SIMD-group every thread walks the same
  keys; per-pixel starts above the SIMD-group's minimum save only
  arithmetic for some lanes, not time, unless the whole SIMD-group or
  threadgroup can skip [C]. So on Metal the gain is the per-tile
  minimum; on `cpu` and `simd` a per-pixel start saves work directly
  [C].

This is "front to back to decide, back to front to compute": it gets
the occlusion Josh remembers from Spinel without changing a byte.

### (b) Front-to-back accumulation at 8 bits, with an early-out

Accumulate from the top: C ← C + div255(T·src_c),
T ← div255(T·(255 − src_a)), starting at C = 0, T = 255, stopping when
T = 0 and finally adding div255(T·background).

- *Bytes:* not identical to SPEC. Rounding is applied to different
  products: painter's order rounds dst·(255 − a) at each level, this
  rounds T at each level and each layer's contribution separately
  [C]. On random stacks of n translucent premultiplied layers over an
  opaque background, the colour differs from SPEC's on about 29% of
  pixels at n = 2 and about 55% from n = 8, by up to 2 levels at
  n = 2, 4 at n = 8 and 5 at n = 32 [C, Python model of both
  procedures, 20000 stacks per n]. It is also further from the exact
  value than SPEC is: up to 4 levels against SPEC's 2 [C, same
  model]. The reason is that T is a multiplier held at 8 bits, so its
  relative error is large exactly when T is small [C].
- *The early-out:* T reaches 0 exactly at an opaque full-coverage
  instance (as in (a), and exactly where (a) would start), or by
  rounding: div255(T·(255 − a)) is 0 when T·(255 − a) < 128, for
  example T = 1 under any layer with a ≥ 128 [C]. The second case
  stops on content whose true transmittance is not zero; the error
  is bounded by what the remaining layers could contribute through
  T < 1/255 of a level each, but it is a difference from SPEC [C].
- *Groups not passed through:* front to back, a group's contents
  are met top first, so it needs its own level (C_g, T_g) pushed at
  its topmost instance and, at its bottommost, scaled by f_g and
  composited under the enclosing level [C]. Same stack depth as
  today [C]. An early-out inside a group (T_g = 0) skips only the
  rest of that group; the enclosing level reaches 0 only if f_g = 255
  and the group is opaque there [C].
- *Clips:* f_g is needed when the group is entered (to decide pass
  through) and when it is closed (to scale). Today a clip key sorts
  just before its group's first instance, which front to back is
  reached last, after the group's contents [R, design/006 "Clips,
  groups and the tile stack"]. Either the clip key moves to sort
  after the group's last instance, or every clipped group pushes a
  level whatever its factor, which also changes bytes, since SPEC
  forbids isolating at f_g = 255 (example 9.7) [C].
- *Verdict:* this changes SPEC's bytes and gets nothing (a) does not
  get exactly, except early-outs by rounding [C].

### (c) The same with wider accumulators (OQ-28)

- *(B) 16 bits per channel, rounded to 8 once at the end.* Front to
  back at 16 bits is within one level of the exact value on the same
  random stacks, and so is painter's order at 16 bits [C, model for
  front to back; painter's at 16 bits not modelled]. Both differ from
  SPEC's 8-bit painter's order on roughly 15 to 19% of translucent
  stack pixels, by up to 2 levels [C, model]. So once SPEC moves to
  (B), bytes change anyway, and the order becomes a choice SPEC must
  fix (the three implementations must still agree), not a trade
  against accuracy [C]. The early-out at T = 0 is exact for opaque
  content; T underflows to 0 at 16 bits only when true transmittance
  is below about 1/65535, far below one output level [C].
- *(C) linear light:* the same, and it needs (B)'s width at least
  (OQ-29) [C].
- *(D) floating point with a tolerance:* the order is free, as in
  Spinel, and implementations need not agree on it [C].
- *Memory:* front to back needs T per level besides the colour; at
  16 bits that is 10 bytes per level instead of 4 if T is kept apart
  from the alpha channel, or 8 if alpha is derived as 1 − T as Spinel
  does. design/006's 33 levels per pixel in thread memory would grow
  in proportion [C].
- *Groups and clips:* as in (b).

### What would show whether it is worth it

design/006's report item 8 counts the keys of D_T beneath an instance
key that is opaque over its whole tile on the root level. That is the
saving of (a) per tile, and also the saving of (b) and (c) for opaque
content [C]. Three more counts, from the model, would separate the
options [C]:
1. Keys beneath the per-pixel opaque start's tile minimum (the union
   case of (a) per pixel), beside item 8.
2. Keys beneath the point where the exact accumulated alpha of a
   pixel first exceeds 254.5/255 without any single opaque instance:
   what only (b) and (c) can add.
3. The share of composite time those keys represent, which item 8's
   key share does not give if per-key cost varies (keys with many
   entries per row cost more).
If (1) is close to item 8 and (2) is near zero, front-to-back
accumulation has nothing to offer Spinext beyond (a).

## 5. Recommendation

- Keep painter's order and design/006's composite for S4, as planned.
- After S4, read item 8. If keys beneath opaque full-tile content are
  a significant share on the test scenes (UI scenes with stacked
  opaque surfaces are where it should show), add (a) per tile first:
  it is exact, keeps every golden and every equality test, and needs
  only a per-key flag and a per-tile start [C]. Then measure the
  per-pixel union form, which is also exact.
- Do not take (b). Revisit front-to-back accumulation only as part of
  OQ-28: if SPEC widens to (B) or (C), choose the order then, with
  the early-out as one input to that choice.

## What this note could not establish

- How much Spinel's opacity skip saved in practice: it is disabled in
  the only in-tree producer and no test or benchmark in the tree
  enables it [V, by absence]. Whether Spinel's Fuchsia clients (for
  example Carnelian) emitted the opcode was not checked: their code
  is outside `src/graphics/lib/compute/`.
- Whether Spinel's authors measured or discussed the difference
  between front-to-back and back-to-front results: nothing in the
  source or the README says [V, by absence]. Any such reasoning would
  be in design docs or reviews outside the allowed reading.
- Forma's GPU renderer: its shader crate is in neither tree.
- Whether Vello once had an opaque-tile reset in its compute coarse
  stage that was later removed, and why; only this revision was read.
- The figures in section 4 come from random translucent stacks, not
  from Spinext's scenes, and painter's order at 16 bits was not
  modelled. Real UI content is mostly opaque, where every option
  agrees; the differences live where translucency stacks.
