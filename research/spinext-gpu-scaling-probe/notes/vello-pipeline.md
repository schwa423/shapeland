# Compute Vello pipeline at 9f56470, read for the GPU-scaling puzzle

Paths are relative to the checkout
`~/.cargo/git/checkouts/vello-348d5f1672e79ca5/9f56470/` unless they start
with `spinext/` or `research/` (the tree `.claude/worktrees/spinext`).
`S/` = `vello_shaders/shader/`. `R` = `vello/src/render.rs`,
`C` = `vello_encoding/src/config.rs`. Source was read only; nothing was run.
Marks: [V] read in source, [I] my inference, [?] not settled.

Surface constants: a tile is 16 x 16 px (C:12-13, S/shared/config.wgsl:46-47);
a "bin" is 16 x 16 tiles = 256 x 256 px (S/shared/config.wgsl:49-51);
width/height are rounded up to tiles (C:169-172). So the bin grid is
5 x 4 = 20 bins at 1280 x 800 and 8 x 8 = 64 at 2048 x 2048 [I from the
formulas; C:251-252, 269]. The tile grid is 80 x 50 = 4000 tiles vs
128 x 128 = 16384 tiles.

## 1. Stages in order (R:render_encoding_coarse, lines 135-558; fine 560-615)

The harness calls `render_to_texture`, which is `render_full` ->
`render_encoding_full`: one recording of coarse then fine, no bump-buffer
read-back, `robust = false` (R:84-112, vello/src/lib.rs:474-500).
Dispatch sizes come from `WorkgroupCounts::new` (C:230-275).

"Scene-sized" below means it depends on the encoding (path tags, paths,
draw objects, clips), not on the surface. A scene "fitted to the surface"
changes its device-space geometry with the surface, see section 8.

| # | stage (R line) | shader | one invocation = | dispatch (C line) | reads -> writes | surface dependence |
|---|---|---|---|---|---|---|
| 1 | pathtag_reduce (R:250) | pathtag_reduce.wgsl | one thread per path tag byte (4 per word, 256 thr/wg) | ceil(n_path_tags/1024) wgs (C:237-240,257) | scene tags -> reduced monoids | none |
| 1b | pathtag_reduce2, pathtag_scan1 (R:263,272) | pathtag_reduce2/scan1 | run only if path_tag_wgs > 256, i.e. over ~262k tags (C:241) | 256 / ... | none |
| 2 | pathtag_scan (R:290) | pathtag_scan.wgsl | path tag | path_tag_wgs (C:258) | tags, reduced -> tag monoids (path_ix, trans_ix, style_ix, pathseg_offset) | none |
| 3 | bbox_clear (R:304) | bbox_clear.wgsl | one path bbox (init to +/- max) (S/bbox_clear.wgsl:19) | ceil(n_draw_objects/256) (C:244,257) | -> path_bboxes | none |
| (clear) | `clear_all(bump_buf)` (R:313) | a buffer clear | 32 bytes (8 x u32, C:24-34) | | | none |
| 4 | **flatten** (R:317) | flatten.wgsl | one path tag, i.e. one path segment (line/quad/cubic) (S/flatten.wgsl:831-840,853-858) | ceil(n_path_tags/256) (C:247,260) | tags, tag monoids, scene -> LineSoup `lines`, atomic bump.lines, atomic path_bboxes | none in launch size. Work follows device-space curve length and curvature (section 2) |
| 5 | draw_reduce (R:333) | draw_reduce.wgsl | draw tag | min(ceil(n_draw/256),256) wgs (C:244-245,262) | -> draw_reduced | none |
| 6 | draw_leaf (R:346) | draw_leaf.wgsl | draw object (decodes info, clip inputs) | same | -> draw monoids, info_bin_data, clip_inp | none |
| 7 | clip_reduce (R:369) | clip_reduce.wgsl | clip element | (n_clips-1)/256 wgs, skipped if 0 (C:248, R:368) | -> clip_bic, clip_el | none |
| 8 | clip_leaf (R:380) | clip_leaf.wgsl | clip element | ceil(n_clips/256), skipped if n_clips = 0 (C:250, R:379) | -> clip_bbox, patches draw monoids | none |
| 9 | binning (R:405) | binning.wgsl | one draw object (a thread per object; loops over the bins it covers) (S/binning.wgsl:78-143) | ceil(n_draw/256) wgs (C:265) | draw monoids, path bboxes (atomic ints from flatten), clip bboxes -> bin_header[wg * aligned_n_bins + bin], bin_data, draw_bboxes, atomic bump.binning | per-object loop over covered bins: grows with bin count of each object; bin_headers buffer is n_wgs x aligned_n_bins (C:392-396) |
| 10 | tile_alloc (R:425) | tile_alloc.wgsl | one draw object (S/tile_alloc.wgsl:56-82) | ceil(n_paths/256) (C:266) | draw_bboxes (clamped to the surface tile grid, S/tile_alloc.wgsl:77-80) -> `paths[]` (tile bbox + base), `tiles[]`, atomic bump.tile; then **zeroes every tile it allocated** (S/tile_alloc.wgsl:118-122) | **area**: tile count = path bbox clamped to the surface; zeroing is a write of the whole allocation |
| 11 | path_count_setup (R:443) | path_count_setup.wgsl | 1 thread | (1,1,1) (C:267) | bump.lines -> indirect size = ceil(lines/256) (S/path_count_setup.wgsl:17-27); 0 if bump.failed | none |
| 12 | **path_count** (R:452, indirect) | path_count.wgsl | one line of the line soup (S/path_count.wgsl:51-67) | ceil(bump.lines/256) | lines, paths -> tile backdrop deltas (atomic), per-tile segment counts (atomic), `seg_counts[]`, atomic bump.seg_counts | follows lines x tiles crossed (perimeter in tiles), see 3 |
| 13 | backdrop (R:465) | **backdrop_dyn.wgsl** (vello/src/shaders.rs:176-179) | one tile *row* of one path; serial loop along the row (S/backdrop_dyn.wgsl:61-80) | ceil(n_paths/256) (C:268) | -> tiles[].backdrop prefix-summed along x | sum of rows of path tile bboxes (clamped to surface); each row loop is as long as the path's tile width (up to the surface width in tiles) |
| 14 | **coarse** (R:470) | coarse.wgsl | one workgroup per *bin*, 256 threads = the bin's 256 tiles (S/coarse.wgsl:177-192, C:251-252,269) | (bins_x, bins_y) = 20 or 64 wgs | bin headers, bin data, paths, tiles -> per-tile command list (ptcl), tile segment allocation, atomic bump.ptcl, bump.segments, bump.blend | wg count = bin count (area/65536); work per wg = the draw objects in that bin, run serially in rounds of 256 (S/coarse.wgsl:213-262,355-455) |
| 15 | path_tiling_setup (R:485) | path_tiling_setup.wgsl | 1 thread | (1,1,1) | bump.seg_counts -> indirect size; if failed, sets ptcl[0] = ~0 so fine skips (S/path_tiling_setup.wgsl:20-30) | none |
| 16 | **path_tiling** (R:490, indirect) | path_tiling.wgsl | one (line, tile) pair, i.e. one `seg_counts` entry (S/path_tiling.wgsl:37-44) | ceil(bump.seg_counts/256) | seg_counts, lines, paths, tiles -> `segments[]` (tile-local clipped segment) | follows the number of (line, tile) pairs |
| 17 | **fine** (R:565, area AA; harness uses `AaConfig::Area`, spinext/.../baselines.rs:741) | fine.wgsl | one 4-pixel strip: workgroup 4 x 16 threads = one 16 x 16 tile, PIXELS_PER_THREAD = 4 (S/fine.wgsl:995,1064; 4 x 16 x 4 = 16 x 16 px) | (width_in_tiles, height_in_tiles) wgs (C:271) | ptcl, segments, gradients -> writes the output storage texture | **area**: one workgroup per tile of the surface, whether or not anything draws there |

Total: 15 always-on dispatches plus the optional ones; the one-per-surface
buffer sizes are only bin_headers (C:396) and the ptcl head
(`width_in_tiles * height_in_tiles * 64` words, S/coarse.wgsl:72,
S/shared/ptcl.wgsl:6). Every other buffer has a fixed size (section 2).

What depends on the surface, and how:
- **Not at all**: stages 1-8, 11, 15 and the launch size of 4 (but see 2).
- **Area (tile count)**: 10 (tile alloc and zeroing), 17 (fine launch, and fine's
  per-tile work), the `ptcl` head, parts of 14 (every tile of a bin has a command list that ends with CMD_END, S/coarse.wgsl:459-471).
- **Bin count (area / 256 x 256)**: 14 (workgroups); 9 (the per-object loop over bins and the bin_headers size).
- **Content in device space**: 4, 12, 16 (and 13): each follows how many lines the scene yields
  and how many tiles they cross; a scene fitted to the surface scales with the surface's edge
  length (section 8).
- Surface culling happens late: flatten flattens every path whole (S/flatten.wgsl:443 has a TODO "aggressively cull to viewport"),
  path_count discards lines outside the path's surface-clamped tile bbox (S/path_count.wgsl:95-102), tile_alloc clamps to the tile grid (S/tile_alloc.wgsl:77-80), binning clamps to the bin grid (S/binning.wgsl:119-122).
- A warning is logged when the bin count exceeds 256 (R:206-217, "HACK").

## 2. Flatten in detail (S/flatten.wgsl; CPU twin vello_shaders/src/cpu/flatten.rs)

**Input.** The packed scene buffer (tags, path data, transform and style streams), the tag monoids from stage 2, `config`. One
invocation = one path tag, `ix = global_id.x` (S/flatten.wgsl:836). It rebuilds its monoid from the tag word plus a
partial reduce of the earlier tag bytes in the word (compute_tag_monoid, 687-701), reads the style flags, and
for a segment reads 2-4 points (read_path_segment, 710-766: f32 or packed i16 points; lines and quads are degree-raised to cubics, 754-763).
Non-segment tags (path, transform, style markers) do nothing but write `draw_flags`/`trans_ix` to path_bboxes (849-852).

**Where the transform is applied.** On the GPU, here. The encoding keeps path points in *local* coordinates plus a transform stream: `Scene::fill`
calls `encode_transform` (vello/src/scene.rs:325) and `Encoding::append` with a transform only rewrites the transform stream (`transform * x` per
transform, vello_encoding/src/encoding.rs:164-171), not the points. In `flatten_euler` with `offset == 0` (fills) the four
control points are mapped with `transform_apply` before subdivision (S/flatten.wgsl:344-353), so the
tolerance is in device pixels. For strokes the curve stays in local space and the scale is the larger singular value
of the 2x2 (354-368), lines are mapped when written (776-780). So a changed view costs a new transform stream only; every
flatten invocation redoes its subdivision under the new scale. [V]

**Subdivision and tolerance.** `tol = 0.25` device px (376; same in the CPU twin at cpu/flatten.rs:251). This revision flattens
by **Euler spirals**: the cubic is split adaptively (386-480): try the whole span (dt = 1); fit an Euler spiral to end
points and tangents (`cubic_from_points_derivs`, 94-133, uses atan2/sin/cos); if its error times scale is within
tol (or dt <= 1/65536, 85, 405) accept it, else halve dt (476-479, binary-subdivision walk via an integer `t0_u`
and `countTrailingZeros`, 472-475). For an accepted piece, the number of lines is computed in closed form from
the spiral's integral of sqrt-curvature (`n_frac * scale_multiplier`, 412-440) and clamped to 1..100 (444, "avoids hangs when the scale is huge"), then each
line endpoint is placed by inverting the integral (`espc_int_inv_approx`, 264-278; 445-463). A line segment costs 1 line.
Lines per curve grow roughly like the square root of the device scale [I from the n = f(scale * chord) formula at 412].
Zero-length lines are dropped (372-374). Arcs for round caps/joins use `theta = 2 acos(1 - tol/r)` (494-521).

**Output allocation.** One global counter, `bump.lines`, advanced with `atomicAdd` (783, one line at a time for each
output line of `flatten_euler`; per-arc/join/cap it reserves 1-3 lines at once, 512, 536, 595, 605). The slot is
`line_ix`; the LineSoup `{path_ix, p0, p1}` is written at `lines[line_ix]` only if `line_ix < config.lines_size` (769-774).
Each thread's path bbox is reduced in a private variable and folded into the path's bbox with 4 atomicMin/atomicMax (914-921).

**Order.** Not deterministic and not grouped: the atomic counter hands out slots in whatever order invocations reach it, so lines of different
paths interleave ("line soup"; research/gpu-2d-state-of-the-art.md:157 says the same). Nothing later depends on the order: every line
carries its `path_ix`; path_count assigns each (line, tile) crossing a slot within the tile with another atomic
(`seg_within_slice = atomicAdd(&tile[..].segment_count_or_ix, 1)`, S/path_count.wgsl:189) and a global slot in `seg_counts`
from `atomicAdd(&bump.seg_counts, n)` (173); path_tiling writes each segment to `seg_start + seg_within_slice` (S/path_tiling.wgsl:171). Draw (paint) order comes from the
draw-object order carried by binning/coarse, not from line order. Since the order within a tile is a race, the result is not
byte-deterministic across runs (summing in fine is area accumulation, so only float rounding differs) [I].
The CPU twin allocates with a plain counter in a serial loop over tags (cpu/flatten.rs:666-676, `let mut line_ix = 0`) [V], so the
CPU twin orders lines by tag.

**Overflow of an output buffer at this revision.**
- Sizes are fixed constants, not derived from the scene: `lines`, `tiles`, `seg_counts`, `segments` each 2^21 entries,
  `bin_data` 2^18 u32, `blend_spill` 2^20 u32, `ptcl` 2^23 u32 (C:398-408). The comment says they were "hand picked" for the test scenes and
  Paris-30k (C:398-400). [V] Paris here has about 50k paths, so these limits are close enough to be worth checking. [?]
- Flatten itself never reports failure: it only skips the write when `line_ix >= lines_size` but still advances the counter (769-774, 783).
- The failure is noticed later: binning tests `bump.lines > config.lines_size`, sets `STAGE_FLATTEN` and returns (S/binning.wgsl:64-75);
  tile_alloc, coarse and the setup stages then skip (S/tile_alloc.wgsl:43-50, S/coarse.wgsl:164-178, S/path_count_setup.wgsl:19-21,
  S/path_tiling_setup.wgsl:22-26, S/backdrop_dyn.wgsl:41-46); path_tiling_setup writes ptcl[0] = ~0 and fine returns without drawing (S/fine.wgsl:1070-1073).
  The frame is therefore an **unwritten or stale output texture**, not an error.
- **No rerun and no report to the caller** on the path the harness uses: `render_full` documents that it "does not implement robust dynamic memory" (R:94-98),
  the bump buffer is only downloaded when `robust` is set (R:528-530), and `render_to_texture_async_internal` carries a
  `TODO: apply logic to determine whether we need to rerun coarse` (vello/src/lib.rs:755-760); even that path only returns the `BumpAllocators`
  (vello/src/lib.rs:650,790). So at this pin, buffer sizes are not grown and frames are not retried. The harness's pixel check against
  `cpu` (baselines.rs:929-948) would catch a blank frame at view A, but not an overflow at a later view. [I]

**Strokes** are expanded in flatten, not before: for a stroke tag the invocation reads the next segment's tag
(`read_neighboring_segment`, 810-822), flattens the curve offset by +/- half the width (898-899) and emits joins (549-631) and caps (523-547) as extra lines.
The harness draws fills only, so this is not exercised [V: baselines.rs:673-703 encodes `fill` and layers only].

## 3. From lines to tiles

- **path_count** (S/path_count.wgsl:51-201): per line, orient downward, scale to tile units (TILE_SCALE = 1/16), count the tiles
  the line touches as `count = (span_x - 1) + span_y` (65-66), a DDA-like walk where each y step is one tile row cell and x steps are
  extra cells. It clips to the path's tile bbox (95-102, 104-167), adds winding deltas to the `backdrop` of tiles to the right/below
  (168-171, 185-188, atomic), reserves `imax - imin` consecutive entries in `seg_counts` with one atomicAdd (173), and for each touched tile does
  an atomicAdd on the tile's `segment_count_or_ix` to learn its rank in the tile (189). Output: a `SegmentCount {line_ix, counts = (rank_in_tile << 16) | step_in_line}` (191-195)
  guarded by `seg_ix < seg_counts_size`. One thread loops serially over the tiles its line crosses.
- **tile_alloc** (see table): one thread per draw object, workgroup prefix sum (S/tile_alloc.wgsl:83-91), one atomicAdd per *workgroup* on `bump.tile` for the whole group's tiles (94),
  tile count = clamped tile-bbox area (81). If `offset + count > tiles_size` it sets STAGE_TILE_ALLOC (95-98).
- **backdrop_dyn**: per (path, tile row) a serial running sum over x (S/backdrop_dyn.wgsl:61-80), so winding from the left edge flows right.
- **binning** (S/binning.wgsl): one thread per draw object; marks a 256-bit-per-bin bitmap in workgroup memory for each bin its bbox
  (bbox ∩ clip bbox) overlaps (137-144), counts with popcount, then `atomicAdd(&bump.binning, element_count)` once per bin per workgroup
  (160-164, overflow -> STAGE_BINNING), and writes object ids into `bin_data` in object order within a workgroup (173-191). The bin loop `for block_start < n_bins` runs in
  blocks of 256 bins (135-200): 1 block at both of our sizes. Per-bin header = (count, chunk offset) per binning workgroup (167-169).
- **coarse** (S/coarse.wgsl:177-471), one workgroup per bin: it merges the per-workgroup bin lists in order (partition prefix sum over 256 partitions at a time, 218-262),
  takes the next up-to-256 draw objects in the bin (`sh_drawobj_ix`), computes each object's tile range inside the bin (about 265-292), prefix-sums tile counts (293-300), and
  walks all (object, tile) pairs with a binary search (305-350), marking in `sh_bitmaps` which of the 256 objects touch which tile (341-348).
  Then every thread (= tile) walks its set bits in object order and appends commands to its tile's list (355-455):
  FILL (with segment count, offset, backdrop), SOLID, COLOR, BEGIN_CLIP, END_CLIP (S/coarse.wgsl:88-136).
  The tile's `segment_count_or_ix` is turned into a segment-slot index with `atomicAdd(&bump.segments, n_segs)` per (tile, object) (94-95, "~seg_ix" encoding).
- **PTCL layout**: each tile owns a fixed 64-word head at `tile_ix * 64` (S/coarse.wgsl:196-200, S/shared/ptcl.wgsl:6). When a list
  would exceed it, coarse takes a 256-word chunk from `bump.ptcl` (`atomicAdd`, 73) and links with CMD_JUMP (81-84); overflow -> STAGE_COARSE (74-79).
  Blend scratch for layers deeper than 4 comes from `bump.blend` (S/coarse.wgsl:462-467, BLEND_STACK_SPLIT = 4, S/shared/config.wgsl:59).
- **path_tiling**: per (line, tile) pair, recompute the same DDA arithmetic, clip the line to the tile, apply robustness nudges, and write the
  tile-local `Segment{p0,p1,y_edge}` at the slot coarse reserved (S/path_tiling.wgsl:43-171).
- Which tiles get a command: a tile gets one if it has segments, or the object's winding (backdrop) says it is covered (S/coarse.wgsl:341-348). So a large opaque fill produces a SOLID per tile
  it covers (and the harness's background rectangle covers the whole surface: baselines.rs:750-758).

## 4. Fine (S/fine.wgsl)

- Launch: one workgroup per tile of the surface (C:271), 64 threads = 4 x 16, each thread 4 adjacent pixels (S/fine.wgsl:995,1064-1066).
  Early exit only if an earlier stage failed (1070-1073). It then interprets the tile's command list until CMD_END (1091-1100).
- For each FILL command (`fill_path`, S/fine.wgsl:1005-1060, the area-AA variant the harness uses): the thread loops over *all*
  segments of that fill in the tile (1013) and accumulates analytic area into 4 pixel accumulators; the work per thread
  is `n_segs` per FILL x 4 pixels. The MSAA variants batch segments in groups of 64 through workgroup memory (S/fine.wgsl:154-215) but are not used here.
- COLOR commands blend 4 pixels (1111-1119) at ALU cost per command; SOLID sets area = 1.
- Cost per tile = (commands in its list), where each pixel pays for **every** FILL/SOLID+COLOR pair covering it: it follows
  **area x overdraw**, plus segments touching the tile. No early-out when a pixel is already opaque (no front-to-back termination) [I from the loop at 1091 interpreting every command].
  So a tile fully under a background rect and then 5 translucent or opaque paths is 6 command pairs.
- Output is one `textureStore` per pixel after the loop (1395) [?].
- The output texture is `Rgba8Unorm` straight colour (spinext/.../baselines.rs:68-72).

## 5. Layers and clips

- A `push_layer` with a clip rect encodes a BEGIN_CLIP draw object (the clip path) and `pop_layer` an END_CLIP object (vello/src/scene.rs:105,202-217). The harness opens one layer per
  translucent group with the clip rectangle at the identity (baselines.rs:673-703 `encode_vello`, doc 46-52). Layers count as draw objects (n_draw includes them).
- **clip_reduce / clip_leaf** (S/clip_reduce.wgsl, S/clip_leaf.wgsl; R:365-394): a bicyclic-monoid prefix scan that matches each BEGIN_CLIP with its END_CLIP and computes each clipped object's
  clip bbox (the intersection of enclosing clip bboxes), so binning can intersect `bbox ∩ clip_bbox` (S/binning.wgsl:86-99). Scene-sized, not surface-sized.
  Note clip_reduce is skipped when `(n_clips-1)/256 == 0`, i.e. up to 256 clips (C:248, R:368), clip_leaf runs once any clip exists (R:379).
- In coarse: BEGIN_CLIP writes a command unless the tile has no segments and its backdrop says empty, in which case a "clip zero" state suppresses every command until the matching END_CLIP (S/coarse.wgsl:410-425, 426-448).
  END_CLIP always writes a command with blend mode and alpha (426-435). So **every tile of the layer's clip box where the (rectangular) clip is not empty gets BEGIN + END commands** [I:
  the clip path is a rectangle, tile segments only at its edges, the interior tiles have backdrop = 1].
- In fine: BEGIN_CLIP pushes the current colour onto a per-thread blend stack (4 deep in registers/private memory, deeper in `blend_spill`) and clears (S/fine.wgsl:1120-1137);
  END_CLIP unpacks the background and does `blend_mix_compose` with `rgba * area * alpha` (1138-1180). That is 4 pixels x (pack/unpack, blend) per tile in the box. So layer cost is
  **area of the clip box in tiles** x (two commands + a blend). Scratch blend memory is only used past depth 4.
- The clip rect is in device space under the harness `full` frame (grown 1 px each side in device pixels) and in scene space under `retransform`
  (baselines.rs:46-52, 874-885).

## 6. Subgroup operations and vendor-specific features

None. `grep -rln subgroup` over `vello_shaders/` and `vello/` finds no use in any shader or in the pipeline setup; the README/ARCHITECTURE only list subgroups as an open question
(doc/ARCHITECTURE.md:12 "To what extent do advanced GPU features (subgroups, ...) help?") [V]. All scans are workgroup-memory prefix sums with barriers (e.g. S/tile_alloc.wgsl:84-91,
S/coarse.wgsl:293-300, S/backdrop_dyn.wgsl:46-56). Atomics: `atomicAdd/Or/Min/Max` on storage and workgroup memory, `workgroupUniformLoad`, `countOneBits`, `firstTrailingBit`. Shaders are WGSL
compiled to MSL by wgpu/naga [I]. fine.wgsl has SWAR packing in workgroup memory for the MSAA variants (S/fine.wgsl:60-135); a `#ifdef msaa` selects the sample path.

## 7. How the harness times it (spinext/crates/spinext-timing/src/workloads/baselines.rs)

- Blocks `baselines/<unit>/vello-full` and `vello-retransform` (naming, lines 105-130; doc 10-90; block code 1016-1060). The renderer is `ComputeBaseline`
  (715-798), the surface `Rgba8Unorm` storage texture (715-722), `AaConfig::Area` (741), `base_color` transparent (738), device from `Gpu::new` (478-491) made before timing.
- **`full` frame** (closure at 1024-1034): `t0 = Instant::now()` and the thread CPU clock, then `translate(scene, &view)` (the whole scene's
  entries for the view; 231-314), then `ComputeBaseline::draw` (785-789): `scene.reset()` + background rect (750-758), `encode_vello` for every
  fill (673-703; each path copied into a `BezPath` and encoded with `Scene::fill`, layers with `push_layer` + a clip rect computed per frame via `layer_boxes`, 831-870), then `render()` (762-775).
- **`retransform` frame** (1052-1058): content encoded once before timing (874-885); per frame: `view_affine`, `scene.reset` + background, `scene.append(content, Some(view))`
  (777-783; this multiplies the transform stream only, vello_encoding/src/encoding.rs:164-171) and `render()`.
- **Does the frame wait for the GPU?** Yes. `render()` calls `render_to_texture` (which only encodes and `queue.submit`s once per call:
  vello/src/lib.rs:474-500, vello/src/wgpu_engine.rs:757) and then `self.gpu.wait()` (770), which is `device.poll(PollType::wait_indefinitely())` (493-499). So `frame_wall` = translate + encode +
  `Resolver::resolve` (packing) + record + buffer allocation/upload/clears + submit + wait for the GPU. The doc says "GPU renderers timed to GPU completion" (baselines.rs:11-13)
  and "each submitted and waited for with poll(wait_indefinitely)" (68).
- `rows()` (973-986): `frame_wall` = `t0.elapsed()` in us after `draw` returns (including the wait); `frame_cpu` = the **measuring thread's** CPU time (`thread_cpu_ns`
  before and after) over the same span, so it counts translate, encode, resolve, wgpu command encoding and submit on this thread, and the time the thread is
  actually running while polling; time asleep in `poll` is not counted. [I: depends on whether the poll spins or parks; Metal backend waits on a fence/semaphore (park), so CPU is mostly the encode.] `gpu: None`: no GPU timestamps are taken for the baselines.
- So the stated figures decompose as `frame_wall` 29.1 / 29.0 ms = `frame_cpu` 18.9 / 18.8 ms + ~10 ms the thread spent waiting (not necessarily the GPU's whole busy time; the GPU also
  overlaps with submit, but there is a single submit at the end of recording so the overlap is small) [I]. The CPU part is surface-independent (scene-sized: translate, encode, packing).
  Under this reading **the GPU part of Vello's frame is about 10 ms at both sizes**, not 29 ms (the earlier note's GPU figure for Paris-30k: research/gpu-2d-state-of-the-art.md:201-202 gives 5.6 ms (M1 Max, 1600^2)
  and 28 ms wall at 2048^2 (M4 Air)).

## 8. Reading: what should cost the same, what should grow

(Assumes a scene fitted to the surface: its device-space size is proportional to the surface's edge length, same aspect handling for both sizes.)

**Same at both sizes** (scene-sized or constant): all CPU work (translate, encode, resolve; the dominant part of `frame_wall`: 18.9 of 29.1 ms); stages 1-8 (tag scans, bbox clear, draw/clip reduce, 11, 15); the flatten *launch* (n_path_tags/256 workgroups);
dispatch count (15-19); fixed-size buffer allocation/clears (e.g. the buffers sized 2^21-2^23 are allocated regardless: C:398-408) [I: whether the engine zeroes those on each frame is not settled, 5].

**Grow with the surface edge length (linear) if the scene is fitted**: flatten work if the number of lines grows (lines per curve ∝ sqrt(device scale) from the closed form at S/flatten.wgsl:412,444: ~x1.3 for x1.6 scale,
less than the edge ratio); lines x tiles-crossed (`path_count`, `path_tiling`, `segments`, `seg_counts`): the number of tile crossings for a boundary is perimeter in tiles, ∝ scale (linear), plus the line count change;
`backdrop` row loop length (∝ width in tiles).

**Grow with area**: `tile_alloc` (writes zeros for all allocated tiles; Paris paths' tile bboxes grow with area), `fine` (workgroups = tiles; x4.1 more tiles from 1280x800 to 2048x2048), the coarse per-tile command-list walk and the
CMD_END writes (all tiles of the surface), any layer BEGIN/END blend per tile.

**Parallelism steps that shrink per-workgroup load**: coarse has only 20 workgroups at 1280 x 800 and 64 at 2048 x 2048 (C:251-252,269). On a GPU with many cores 20 workgroups of 256 threads is a very small launch
and each one serially works through *all* objects overlapping its bin in rounds of 256 (S/coarse.wgsl:213-262,355-455). With a scene fitted to the surface, the per-bin object count at 2048 x 2048 is about 20/64 of that at 1280 x 800
(if objects are small and uniformly spread), so the critical path (latency of one workgroup) can *fall* while the total work stays about the same [I]. This is a candidate for why Vello's frame time is flat: the stage whose
critical path is one workgroup per bin is limited by how long one workgroup takes, not by the whole machine, so more bins (more parallel workgroups) offsets the area growth. [?] Needs a per-stage timing to confirm.
Binning has the opposite effect: each draw object loops over the bins it covers, so large objects (background, layers) loop over more bins at the bigger size (S/binning.wgsl:137-144), but that is a loop of at most 64 steps.

**Overdraw in fine**: cost of fine = tile count x commands per tile x 4 pixels per thread; it follows area for the part of the surface that has content, and with a scene that covers the whole surface at similar overdraw the
growth is ~x4.1 in fine launch size. If fine were the dominant GPU stage, GPU time would grow about with area; the measured 29.1 -> 29.0 ms says **the GPU part is not dominated by fine at these sizes**, or that the
part that grows is hidden under the ~10 ms of GPU wait while the CPU part (18.9 ms) is constant [I].

Numbers on stage costs in the checkout: none found. `doc/ARCHITECTURE.md` and `doc/roadmap_2023.md` have no per-stage timings; the only costs in comments are about
failure and limits (C:398-400 buffer sizes "hand picked"; R:206-217 "Trying to paint too large image"). The repository's own earlier note gives whole-frame figures only
(research/gpu-2d-state-of-the-art.md:199-203,281-298).

## 9. Not settled

1. How much of the 10.2 ms between `frame_wall` and `frame_cpu` is GPU execution, and how much is CPU thread asleep for other reasons (wgpu submit, drop of buffers, driver). Needs GPU timestamps (`wgpu-profiler` feature, vello/src/lib.rs:500-512) or per-stage markers.
2. Whether the per-frame buffer allocation/clear of the fixed 2^21-2^23-entry buffers (about 100 MB in total [I]: ptcl 32 MB, tiles 16 MB, lines 2^21 x 24 B, ...) is counted as GPU time
   (`clear_buffer`, vello/src/wgpu_engine.rs:731,1112) and how it depends on the surface (it does not by size).
3. Whether any of Paris at 2048 x 2048 overflows a fixed buffer (`tiles` 2^21, `bin_data` 2^18, `lines` 2^21, `seg_counts` 2^21, `segments` 2^21). With 50k paths and 64 bins `bin_data` (262,144 words) is the tightest: it holds one entry per (object, bin) pair, and per-workgroup chunking
   adds nothing but a size fit check. If a buffer overflowed the frame would be skipped silently (section 2), and the time would be low; the harness checks only view A against `cpu`. [?]
4. The fit rule of "fitted to the surface" (which edge sets the scale) and so the true scale ratio (1.6 to 2.56).
5. The cost of `flatten` itself (transcendentals: atan2, sin, cos, pow, asin; many in a divergent loop): per-curve work is high, and the interval halving loop's trip count varies per thread, so a workgroup runs as long as its worst segment. Not measured.
6. What `fine` costs per command on Apple GPUs (private arrays `blend_stack` and `rgba` may spill; S/fine.wgsl:1081-1088).
7. fine's tail (texture store) and `Rgba8Unorm` storage-write throughput; read only to line 1200.
