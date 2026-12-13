# Findings: Spinel's styling model and the tile render kernel

Status: Findings, read from source; not a design · Date: 2026-12-13 ·
Commit: `e6d45db4f47ad782e436af136eeead11dbfa268a` (Fuchsia, last commit
with Spinel) · Related: [spinel-like-renderer.md](spinel-like-renderer.md)
section 1

**Summary.**
1. A styling is a flat array of 32-bit words: two words per layer, six per group, and short command lists (at most 7 words each) that the render kernel interprets per tile.
2. Each tile has fixed registers: one RGBA colour accumulator, three single-channel cover registers (work-in-progress, accumulator, mask) per pixel, one subgroup-wide fill colour, and an integer area buffer in shared memory. There is no stack and no second colour buffer.
3. Layers are composited front to back: the lowest layer id is in front. The colour accumulator's alpha channel holds remaining transmittance, and there are four blend opcodes (over, plus, multiply, knockout).
4. Groups are contiguous layer ranges with enter and leave command lists, which the kernel runs as it walks into and out of the group tree while visiting a tile's layers. The opcodes give masking but no way to composite a group in isolation, so group opacity cannot be expressed exactly.
5. Colour is premultiplied half or single float, depending on the GPU target. One store opcode converts it to 8-bit unorm with no gamma step, and expected test output differs per GPU vendor and device.

**Conventions.** Paths are relative to `src/graphics/lib/compute/spinel/`
unless they start with `src/`. "`render.comp`" means
`platforms/vk/shaders/render.comp`. Line numbers are at the commit above.
As in the earlier note: **[V]** verified in source (the statement is
what the cited lines say); **[R]** this reader's reading of what the code
does when run, traced through the cited lines; **[C]** computed or
inferred, not stated in source.

**Terms.** A *layer* is a numbered slot in a composition onto which
rasters are placed; a *styling* says how each layer is drawn. A *tile* is
the square of pixels one GPU subgroup renders (4×4, 8×8 or 16×16 by
target). A *subgroup* is the set of GPU lanes that execute together. A
*key* (TTCK) is a 64-bit sorted record naming a tile, a layer and a block
of raster data. *Coverage* is the fraction of a pixel a shape covers, 0
to 1. *Transmittance* is the fraction of light from behind that still
shows through, 1 minus alpha.

## 1. The opcodes

The opcode numbers are in `include/spinel/spinel_opcodes.h:22-58`, 27 in
all (0 to 26). The header says they are not public API and may change
(lines 8-16) [V]. The kernel's dispatch is a `switch` in `render.comp`
(lines 2158-2281) with no default case; the default that would trap is
commented out (2279-2280), so an unknown opcode is ignored [V]. Each
opcode acts on every pixel of the tile at once, except where noted [R].

**No operation.** `NOOP` (0) does nothing (2160-2161) [V].

**Cover: computing a layer's coverage.**
- `COVER_NONZERO` (1) reads the current layer's accumulated signed area
  from shared memory, takes its absolute value, clamps it to the full-pixel
  area and scales to 0..1, and writes the result to the work-in-progress
  cover register `cover_wip` (`spn_tile_cover_nonzero`, 1027-1054) [V].
- `COVER_EVENODD` (2) does the same with the even-odd rule: the absolute
  area is taken modulo twice the full-pixel area and folded into a
  triangle wave, then scaled, into `cover_wip` (1056-1086) [V].

**Cover: combining and masking.**
- `COVER_ACCUMULATE` (3) merges `cover_wip` into the cover accumulator
  `cover_acc` as a union: first `cover_wip` becomes `cover_wip × (1 −
  cover_acc)`, then that is added to `cover_acc`. `cover_wip` is left
  holding only the newly added part (1262-1294) [V].
- `COVER_MASK` (4) multiplies `cover_wip` by the mask register
  `cover_msk` (1300-1310) [V].
- `COVER_WIP_MOVE_TO_MASK` (18) and `COVER_ACC_MOVE_TO_MASK` (19) copy
  `cover_wip` or `cover_acc` into `cover_msk`. Despite "move", the source
  register is left unchanged (1236-1256) [V].

**Cover: setting registers.**
- `COVER_WIP_ZERO` (5), `COVER_ACC_ZERO` (6) and `COVER_MASK_ZERO` (7) set
  the named register to 0. `COVER_MASK_ONE` (8) sets `cover_msk` to 1 (1319-1365)
  [V]. A source comment says `cover_wip_zero` "is never going to be used"
  (1316-1318) [V].
- `COVER_MASK_INVERT` (9) replaces `cover_msk` with `1 − cover_msk`
  (1371-1380) [V].

**Colour: setting the fill colour.**
- `COLOR_FILL_SOLID` (10) is followed by two words holding the colour as
  four half-precision floats (red-green, blue-alpha). It unpacks them into
  the fill colour register `color_wip` and negates the alpha (1092-1118;
  operand fetch at 2199-2204) [V]. The negated alpha is what lets the blend
  opcodes below update transmittance with an add [R].
- `COLOR_FILL_GRADIENT_LINEAR` (11) is disabled; see section 7.
- `COLOR_WIP_ZERO` (12) sets `color_wip` to red, green and blue 0 with
  stored alpha −1, which after the negation convention means opaque black
  (1389-1402). A comment says it "will never be used" (1386-1387) [V].
- `COLOR_ACC_ZERO` (13) sets the colour accumulator `color_acc` to red,
  green and blue 0 and alpha channel 1, which in this kernel means "nothing
  composited yet, fully transparent" (1404-1413) [V/R].

**Blend: combining `color_wip`, weighted by `cover_wip`, into
`color_acc`.** In each formula, *c* is `cover_wip`, *T* is `color_acc.a`
(transmittance), and the fill colour's alpha is stored negated.
- `BLEND_OVER` (14) adds `c × T × color_wip` to `color_acc`, per channel.
  The colour channels gain `c·T·rgb`, and transmittance becomes `T × (1 −
  c·a)` (1124-1142) [V for the expression, R for the reading]. This is
  front-to-back "under" compositing: the new layer lands behind everything
  already accumulated [R].
- `BLEND_PLUS` (15) adds `min(c, T) × color_wip` (1148-1164) [V].
- `BLEND_MULTIPLY` (16) sets `color_acc` to `c × color_wip × color_acc`,
  channel by channel, including the alpha channel. The source comment says
  "This may be incorrect" (1170-1186) [V]. As written, a pixel the layer
  does not cover (c = 0) ends with all four accumulator channels at zero
  [R].
- `BLEND_KNOCKOUT` (17) first does what `COVER_ACCUMULATE` does (reduce
  `cover_wip` to the part not already in `cover_acc`, then add it to
  `cover_acc`), then adds `cover_wip × color_wip` to `color_acc`
  (1192-1230) [V]. Unlike `BLEND_OVER` it does not weight by `color_acc.a`,
  so the weight comes from coverage already claimed in `cover_acc`, not
  from the colour accumulator's transmittance [R].

**Colour: finishing a tile.**
- `COLOR_ACC_OVER_BACKGROUND` (20) is followed by a two-word half-float
  colour. It adds `T × background` to red, green and blue and leaves the
  alpha channel unchanged (1461-1480; operands 2260-2265) [V].
- `COLOR_ACC_TEST_OPACITY` (23) takes the maximum `color_acc.a` over the
  subgroup's pixels. If every value is exactly zero (the tile is fully
  opaque), it sets a per-tile "scatter skip" flag. On targets without
  subgroup vote support it does nothing (1419-1456) [V]. Section 3
  describes what the flag skips.
- `COLOR_ACC_STORE_TO_SURFACE_RGBA8` (21) packs `color_acc` with GLSL
  `packUnorm4x8` and writes one 32-bit word per pixel to the surface
  buffer (1519-1544) [V].
- `COLOR_ACC_STORE_TO_SURFACE_BGRA8` (22) does the same with red and blue
  swapped. The header marks it "Short-term workaround" (opcodes.h:51;
  render.comp 1546-1571) [V].

**Planned and absent.** `COLOR_ILL_ZERO` (24), `COLOR_ILL_COPY_ACC` (25)
and `COLOR_ACC_MULTIPLY_ILL` (26) are defined (opcodes.h:54-56), but
`render.comp` has no case for them and declares no "ill" register [V], so
they behave as no-ops [R]. Their names suggest a third colour register
that could take a copy of the accumulator and be multiplied into it [C].
Nothing in the tree says what "ill" stands for. The Rust binding
`src/graphics/lib/compute/spinel-vk-rs/src/lib.rs:21-37` mirrors the
numbers [V].

## 2. The registers

The kernel declares its tile registers as shader globals (render.comp
184-258) [V]:

- **`color_acc`**: the colour accumulator, four channels (red, green,
  blue, and an alpha channel holding transmittance) per pixel [V/R].
- **`color_wip`**: the fill colour, four channels. Unless
  `SPN_RENDER_TILE_COLOR_WIP_ENABLED` is defined it is one value for the
  whole subgroup, not one per pixel (214-229) [V]. That macro is defined
  nowhere in Spinel (`git grep` finds it only in render.comp) [V]. So on
  every shipped target the fill colour is one uniform colour per tile
  [R].
- **`cover_wip`, `cover_acc`, `cover_msk`**: one channel each per pixel:
  the current layer's coverage, an accumulated coverage, and a mask
  (237-258) [V].
- **Shared-memory area buffer** (`smem.area`): one 32-bit signed integer
  per pixel plus one guard column, `(tile width + 1) × tile height` words
  per subgroup (268-295) [V]. Raster segment data is added into it with
  atomic adds (`spn_tile_scatter_ttsb`, 820-864; prefix values via
  `spn_tile_scatter_ttpb`, 773-803), and the cover opcodes read it [V].
  It is cleared at the start of every layer (1801; `spn_tile_smem_zero`
  740-766) [V].
- **Per-tile traversal state**: the "LGF" words (current layer's command
  pointer and parent; current group's depth, parents pointer, layer range,
  enter and leave pointers), plus a group id and flags (317-436) [V].

**Precision.** Colour and cover channels are `float` (32-bit) when the
target defines `SPN_DEVICE_RENDER_TILE_CHANNEL_IS_FLOAT32` and `float16_t`
when it defines `..._FLOAT16` (render.comp 51-91) [V]. By target config
(`platforms/vk/targets/vendors/*/config.h`) [V]:
- fp32: AMD GCN3 (line 147), NVIDIA sm35 (151), Mesa lavapipe (153).
- fp16: ARM Bifrost-4 (153), ARM Bifrost-8 (159), Intel Gen8 (153),
  NVIDIA sm75 (151).

The area buffer is integer in all cases [V]. Colours in the styling
buffer are always stored as half floats, whatever the target
(`styling.c:301-330`, `375-387`) [V].

**Size.** Each lane of the subgroup holds one row of the tile, or part of
a row when the subgroup is wider than the tile is tall. The per-pixel
registers are unrolled across the columns that lane owns
(`SPN_RENDER_SUBTILE_WIDTH`, 109-113; mapping to surface coordinates
1482-1495) [V/R]. A kernel comment counts 11 channels per pixel. It
assumes a per-pixel `color_wip` (4 + 4 + 3) and tabulates 11 to 2816
channels per lane, depending on tile size and subgroup size (184-206) [V]. With the
shipped uniform `color_wip` the per-pixel count is 7 (4 colour plus 3
cover) [C].

**Initialization.** The kernel itself zeroes only the area buffer (per
layer) and the traversal state and flags (per tile, `spn_lgf_init`,
385-436; called at 1787) [V]. It does not initialize `color_acc`,
`color_wip` or the cover registers [V]. They hold whatever the styling's
commands put there, so a styling must initialize them in its root group's
enter list [R]. Both in-tree callers put only `COLOR_ACC_ZERO` there
(`ext/svg2spinel/svg2spinel.c:664-670`;
`platforms/vk/tests/spinel_vk_tests/spinel_vk_simple_unittests.cc:102-107`)
[V].

## 3. Order of work in a tile

**One subgroup per tile.** After sorting, `ttcks_segment.comp` records
one offset each time the tile coordinates change between consecutive
keys (`platforms/vk/shaders/ttcks_segment.comp:226-277`) [V]. Each render
subgroup takes one offset (render.comp 1627-1654) and walks keys until
the tile coordinates change (1931-1945), so one subgroup sees all of a
tile's keys [R]. Within a tile, keys are in ascending layer order,
because the layer field sits below X and Y in the 64-bit sort key
(`core.h:647-655`, `672-694`) [V for the layout; R for the order].

**Coarse clip first.** Before any work, a tile outside the submit's
tile-granular render clip exits (1752-1780) [V].

**Per layer, in ascending layer id** (main loop 1798-2288) [V]:
1. Clear the area buffer (1801).
2. Load the layer's two styling words (1806).
3. Add all of this layer's raster blocks in this tile into the area
   buffer, unless the scatter-skip flag is set (1808-1947).
4. Run the group-traversal loop, described in section 4, which ends by
   running this layer's command list (2054-2285).

**Front to back.** `COLOR_ACC_ZERO` starts transmittance at 1, and
`BLEND_OVER` weights each new layer by the transmittance left
(1124-1142, 1404-1413) [V]. So each layer processed later lands behind
those already processed. Layer 0 is the front-most layer, and a lower
layer id is on top [R]. The opacity-test comment says "front-to-back
currently has alpha at 0.0f", meaning a fully opaque pixel has
accumulator alpha 0 (1427-1429) [V]. svg2spinel reverses SVG paint order
to match ("this demo renders front to back", `svg2spinel.c:549-552`)
[V]. The background is composited last, behind everything, by
`COLOR_ACC_OVER_BACKGROUND` in the root group's leave list
(`svg2spinel.c:675-687`) [V].

**At a layer boundary**, nothing is reset except the area buffer. The
colour and cover registers carry across layers [R].

**Early exit.** There is none in the sense of stopping. The scatter-skip
flag set by `COLOR_ACC_TEST_OPACITY` only stops step 3, the adding of
raster data, for later layers (1810, 1829) [V]. The key walk continues,
and every later layer's command list and every group's enter and leave
lists still run, with an all-zero area buffer [R]. The flag is never
cleared within a tile (only `spn_lgf_init` resets flags) [V]. A comment
says this test is meant to become "much more programmable" because of
back-to-front compositing and group blend rules that ignore opacity
(300-308) [V]. svg2spinel has the test compiled out
(`SPINEL_SVG2SPINEL_DISABLE_OPACITY`, `svg2spinel.c:569-585`) [V].

**Tiles with no keys** are not visited, so the render writes nothing to
them [R]. The submit can fill the whole surface buffer with one 32-bit
value first (`vkCmdFillBuffer`, `platforms/vk/swapchain_impl.c:235-243`).
The test fixture fills with `0xFFFFFFFF`
(`platforms/vk/tests/spinel_vk_tests/fxt_spinel_vk_render.cc:228-235`)
[V].

## 4. Groups

**Representation.** A group is six words in the styling buffer, and its
id is the word offset of that record (`styling.c:91-108`) [V]. The six
words are (`core.h:981-1052`) [V]:
- parents depth: the number of ancestors;
- parents base: the word offset of a list of ancestor ids;
- range lo and range hi: an inclusive layer-id range;
- enter and leave: command-list pointers.

A layer is two words, its command-list pointer and its parent group id
(`core.h:973-979`; `styling.c:266-294`) [V]. A group therefore owns one
contiguous range of layer ids, and a child's range must lie inside its
parent's [C]. Ranges are set separately from layer parents
(`spinel_styling_group_range_lo/hi`, `spinel.h:289-297`), and no host
code checks that they agree [R].

**Order of the parents list.** The public header says the list runs "from
the top of hierarchy to the parent" (`spinel.h:277-280`) [V]. The kernel
reads it the other way: entry 0 is taken as the immediate parent when
leaving a group (`spn_lgf_load_parent_group`, render.comp 669-686). When
descending, it indexes by the depth difference minus one
(`spn_lgf_load_child_group`, 644-667) [V]. Traced through, this is only
correct if the list is ordered nearest ancestor first [R]. The in-tree
callers never use depth greater than 1 (`svg2spinel.c:696-727`), so the
difference is not exercised [V].

**Traversal.** Per layer, the kernel loops (2057-2285) [V], one step per
iteration:
- If the layer's parent is the current group, run the layer's commands.
- Otherwise, if the layer id is inside the current group's range, step one
  level down: load the ancestor of the layer's parent at depth current+1,
  make it current, and run its **enter** list.
- Otherwise, run the current group's **leave** list and step up to its
  parent.

The plan for this loop is in a comment (2030-2052) [V]. At the start of
each tile the current group is a placeholder whose range is all layer ids
and whose depth is the all-ones value, so the first step always enters
the root (init at 385-436; depth arithmetic at 650-656) [R]. When the
tile's last layer has run, an "unwind" flag makes the loop leave every
open group, innermost first, through the root. Leaving the root (depth 0)
ends the tile (2066-2092, 489-495, 669-686) [V/R]. So per tile:
- a group's enter list runs when the walk first reaches one of its
  layers that has keys in this tile;
- its leave list runs when the walk reaches a layer outside its range, or
  at tile end;
- a group none of whose layers has keys in the tile runs neither list
  [R].

If a layer is outside the root's range, the root is left and that layer's
commands never run [R].

**The area buffer during enter and leave.** The traversal loop runs after
the area buffer has been filled for the *incoming* layer (1801-1947 come
before 2057). An enter list therefore sees the coverage of the first
layer it encloses. A leave list sees the coverage of the next layer
outside the group, or zero area at the end of the tile [R].

**What a group can express.** Enter and leave lists have no geometry of
their own. They can only run the opcodes of section 1 on the fixed
registers [V]. That allows:
- **Masking.** A layer's commands can compute coverage and copy it to
  `cover_msk` (`COVER_WIP_MOVE_TO_MASK`). Later layers apply it with
  `COVER_MASK` before blending, and enter or leave lists can set the mask
  to 1 or 0 or invert it [C from the opcode semantics]. No in-tree caller
  uses any mask opcode: `git grep` finds them only in the opcode header,
  the kernel and the Rust constant list [V].
- **Coverage union and knockout.** `COVER_ACC_ZERO` in an enter list,
  then `COVER_ACCUMULATE` or `BLEND_KNOCKOUT` in the layers, lets the front-most
  coverage within the group claim each pixel [C].
- **Initialization and finishing.** The root's enter list initializes
  registers, and its leave list adds the background and stores (section 2,
  section 5) [V].

**What it cannot express.** There is no opcode that saves a register,
restores one, or composites a register into another under a constant
opacity [V, from the full opcode list]. There is one colour accumulator
and one mask. The comments about "saving and initializing regs" on group
entry and "restoring regs" on exit (2044, 2050) describe intent; no code
does it [V]. So a group cannot be composited as an isolated unit and then
faded, at any depth. A nested group's mask overwrites its parent's mask
unless the two are combined by hand in layer commands [R]. The `ILL`
opcodes look like a start on a second colour register but are not
implemented (section 1) [V/C].

**How a caller would approximate group opacity** [C]:
- Multiply the group opacity into every layer's colour inside the group
  on the host. This is exact where the group's layers do not overlap
  within a pixel. Where they overlap, the result shows the lower layers
  through the upper ones, unlike an isolated group.
- Render the group to its own surface. This does not help on its own,
  because no paint opcode samples an image (section 7) and Spinel has no
  path to composite a surface back in.

## 5. Blending and colour

**Blend modes.** Over, plus, multiply and knockout (section 1) [V].
Multiply carries the author's "may be incorrect" note [V].

**Premultiplied.** The kernel adds `c·T·rgb` without multiplying by the
fill colour's alpha, so it expects premultiplied colour (1124-1142) [R].
Callers premultiply on the host with `color_premultiply_rgba_f32`
(`ext/color/color.c:38-45`; `svg2spinel.c:565`;
`spinel_vk_simple_unittests.cc:140`) [V].

**Floating point.** Blending is in fp32 or fp16 by target (section 2)
[V].

**Conversion to the surface.** Only at a store opcode: `packUnorm4x8`
clamps each channel to 0..1 and rounds it to 8 bits (1540, 1567) [V].
There is no conversion between linear and sRGB anywhere in the kernel
[V]. svg2spinel can convert input colours from sRGB to linear on the host
when `is_srgb` is set (`svg2spinel.c:560-563`; `color.c:62-74`) [V]. The
output is then stored without re-encoding [R].
`SPN_DEVICE_RENDER_SURFACE_TYPE` is defined as `rgba8` in each target
config, but nothing reads it [V].

**The stored alpha byte** is `color_acc.a`, which is transmittance, so a
fully opaque pixel stores alpha 0 [R]. `COLOR_ACC_OVER_BACKGROUND` does
not change it (1475-1476) [V]. The test checksum ignores the alpha byte
(`fxt_spinel_vk_render.cc:370`) [V].

**From buffer to image.** The kernel writes into Spinel's own surface
buffer, declared write-only (render.comp 43), so it never reads what is
already there [V]. A later graphics step can clear the target image. It
then copies the whole buffer into the image with `vkCmdCopyBufferToImage`
(`swapchain_impl.c:513-588`) [V]. That copy moves bytes without format
conversion [C, from Vulkan's definition of buffer-to-image copies, not
from Spinel source]. Pixels are stored transposed and reflected back at
store time (render.comp 1497-1528) [V].

## 6. Fill rules and coverage

The fill rule is chosen per layer by which cover opcode its command list
runs, `COVER_NONZERO` or `COVER_EVENODD`. svg2spinel puts the layer's
rule in command word 0 (`svg2spinel.c:576`, `603-607`) [V]. Nothing stops
a list from running both, or a group list from running one [R].

Raster segments add signed trapezoid areas into the area buffer with
integer atomics (820-864) [V]. The cover opcode then runs a prefix sum
across the tile's columns (Surveyor's algorithm, per the comment at
805-807), giving each pixel's accumulated signed area [V/R]. The full
pixel area is `2 × subpixel_x × subpixel_y`, which is 2048 at 5-bit
subpixel precision (`core.h:919-926`) [V/C]. A comment notes 2048 is
exact in fp16 [V].
- Non-zero coverage is `min(|area|, full) / full` (1041-1045) [V].
- Even-odd coverage folds `|area|` modulo `2 × full` into a triangle
  wave, so that 0 and even multiples of a full pixel give 0 and odd
  multiples give 1 (1071-1076) [V/R].

## 7. Gradients and other paints

A linear-gradient opcode (11) is defined. In the kernel it is
commented as disabled ("disable gradients for now"), and it does not
paint (2206-2226) [V]. The case adds a gradient length to a local
pointer, `cmd_next`, that the command loop does not read again, so the
words that follow the opcode would be read as further opcodes [R]. The
encoder `spinel_styling_layer_fill_gradient_encoder` is declared only
under `SPN_DISABLE_UNTIL_INTEGRATED` (`spinel.h:320-332`) and has no
definition in `styling.c` [V]. The gradient structures in `core.h` sit
under `#if 0` (1075 onward) [V]. The gradient size formulas
(`core.h:1171-1175`) exceed the 7-word command-list limit for any
gradient with one stop or more [C]. A kernel comment says shared memory
was also meant as "a scratch buffer for gradients" (268-271) [V]. Solid
colour is the only working paint; there are no image or pattern paints
[V].

## 8. Encoding and limits

**Layout.** A styling is created with a layer count and a command-word
budget. Its buffer is `2 × layer_count + cmd_count` words, with the layer
records first (`platforms/vk/styling_impl.c:321-327`) [V]. Groups,
parents lists and command lists are appended from a single bump pointer
(`styling.c:91-294`) [V]. `spinel_styling_reset` rewinds that pointer to
just after the layer records (`styling.c:68-81`) [V]. The host buffer is
mapped device memory. On a GPU without host-visible device-local memory,
sealing copies the used words to a device buffer (`styling_impl.c:89-199`)
[V]. Layer records are not cleared at creation, so a layer that has keys
but was never given commands reads whatever was in the buffer
(`styling_impl.c:337-375`) [R].

**Command-list pointer.** One word holds the start offset in the low 29
bits and the word count in the top 3 (`core.h:1058-1073`) [V]. So:
- each layer's, enter and leave list holds at most **7 words**, asserted
  on the host (`styling.c:18-25`) and noted in the kernel (2097-2100)
  [V];
- a fill or background colour takes 3 words, so a typical layer list
  (cover, fill, blend) is 5 [V].

**Size limits.** The styling can be up to 2²⁹ − 1 words [C]. Layer ids
are 18 bits in the sort key (`core.h:672`), and placement rejects larger
ids only in debug builds (`platforms/vk/composition_impl.c:968-985`) [V].
No render-time check compares layer ids with the styling's layer count
[R, no such check found]. Group depth has no limit beyond the 32-bit
depth word [C].

**Changing a styling between renders.** A styling and a composition are
separate objects, both passed to `spinel_swapchain_submit`
(`include/spinel/spinel_types.h:182-187`) [V]. Any styling edit first
unseals it. Unsealing waits for in-flight renders that hold it
(`styling_impl.c:204-240`), and the next submit reseals it, copying all
used words with no partial update ("Only flush what has changed" is a
TODO, `styling_impl.c:134-137`; `swapchain_impl.c:807-823`) [V].
Nothing about the composition changes. So colours, blend modes, masks
and group lists can change between renders of the same sealed
composition without re-sorting [R]. A change to which layer a raster
sits on is a composition change and needs a re-sort [C].

## 9. Clips at render time

There are two clips [V]:
- the per-submit render clip, a pixel rectangle rounded out to whole
  tiles on the host (`swapchain_impl.c:262-300`) and tested per tile in
  the kernel (render.comp 1752-1780);
- the composition clip, which the earlier note describes.

The styling has no clip opcode [V]. The only per-pixel clipping
available at render time is the cover mask: a layer's coverage copied
into `cover_msk` and multiplied into later layers' coverage [C].

## 10. The six claims

- **(a) Fixed registers, not a stack: cover WIP, accumulator and mask;
  colour WIP and accumulator.** Supported (render.comp 184-258; no
  push or pop opcode in `spinel_opcodes.h`). Two refinements: on every
  shipped target the colour WIP is one colour per tile, not per pixel
  (214-229); and the tile also has an integer area buffer in shared
  memory (268-295). [V]
- **(b) Groups are command scopes whose enter and leave commands run
  around their layers, which is how masking is done.** First half
  supported (render.comp 2057-2092; `core.h:981-1052`). Second half not
  settled: masking is expressible, but the mask shape must come from a
  layer's coverage, since enter and leave lists have no geometry, and no
  in-tree caller uses a mask opcode. [V/R]
- **(c) No arbitrarily nested isolated group opacity; no register to
  push.** Supported. There is no save or restore opcode and one colour
  accumulator; the "saving/restoring regs" comments (2044, 2050) have no
  code behind them; the `ILL` opcodes that might have helped are not
  implemented. [V/R]
- **(d) Each tile starts from zero and is written to the surface once;
  tile memory is never written to an image part-way.** Partly supported.
  The kernel never reads the surface (write-only, render.comp 43). But it
  does not zero the colour or cover registers: the styling's root enter
  list does so by convention (`svg2spinel.c:664-670`). The write happens
  wherever a store opcode runs. In-tree callers store once, in the root
  leave list at the end of each tile (`svg2spinel.c:675-687`), but the
  kernel does not enforce one store. "Surface" here is Spinel's buffer;
  the image receives a copy of the whole buffer afterwards
  (`swapchain_impl.c:545-588`), including tiles the render did not touch.
  [V/R]
- **(e) Colour accumulates in floating point within the tile and is
  converted on store.** Supported, with a precision caveat: half
  precision on ARM Bifrost, Intel Gen8 and NVIDIA sm75, single on AMD,
  NVIDIA sm35 and lavapipe (target `config.h` files). Styling colours are
  always half precision. Conversion is `packUnorm4x8` at the store opcode
  (render.comp 1540, 1567). [V]
- **(f) No promise of identical bytes across GPUs.** Supported, as
  evidence rather than a stated policy. The render tests key expected
  checksums by vendor and device, and these differ: `rational_cubics` lists
  seven checksums for AMD, two Mali parts, Intel, two NVIDIA ranges and
  Mesa
  (`platforms/vk/tests/spinel_vk_tests/spinel_vk_svg_unittests.cc:393-424`;
  mechanism in `fxt_spinel_vk_render.h:83-97`). Those checksums sum RGB
  only, so they also say nothing about alpha. [V]

## Observations

- A Spinel-style kernel could get nested isolated group opacity by
  replacing the fixed colour accumulator with a small per-tile stack:
  group enter pushes, and group leave pops and composites under the
  group's opacity. The cost is registers or shared memory per level, so
  the depth would need a cap. The unimplemented `ILL` opcodes read like
  a one-level version of this.
- Front-to-back order with transmittance in the alpha channel helps the
  opacity skip but complicates isolated groups. Isolating a group needs
  the group's own transmittance, kept separately from the tile's.
- Because the area buffer holds the incoming layer's coverage during
  enter and leave lists, group commands that compute coverage behave in
  ways that are easy to get wrong. A rewrite might give groups their own
  mask geometry instead.
- The parents-list order disagreement (section 4) and the gradient case
  that advances an unused pointer (section 7) are latent bugs worth
  knowing about if Spinel's encoding is reused.
