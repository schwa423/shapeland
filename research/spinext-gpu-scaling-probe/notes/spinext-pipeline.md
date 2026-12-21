# Spinext `metal` frame: dispatches, marks, elements, retention

Gathering note (a) of research/spinext-gpu-scaling.md. Paths are relative to
the tree root (worktree `spinext`); `crates/` means `spinext/crates/`. Tags:
[R] read in code or doc, [M] a number in a committed data file or report,
[I] inferred by me (basis given). Nothing was built or run.

## 0. The result that matters most

The `place` row of a first-preparation frame is NOT the place kernels alone. It
holds the whole rasterize flush too (flat transform, emit, piece sort, reduce),
because the flush is encoded ahead of marker 0 in the same command buffer and
marker 0 is not ordered after it. Evidence:

- [R] `crates/spinext-metal/src/renderer.rs:2605-2616` encodes the flush into
  the frame's command buffer before any pass; `:2852` encodes marker 0 after
  that; the doc at `reports/s4-metal-performance.md:957-960` says "marker 0 is
  not ordered after it, so the full redraw's first interval holds both".
- [R] `crates/spinext-metal/src/renderer.rs:5168-5205`: marker 0 binds only
  `counts`, the frame sort's `A`, and `records` (`:2852`); the flush writes
  none of them, so Metal's hazard tracking gives marker 0 no reason to wait.
- [M] `reports/data/vello-scenes/a/summary.tsv`, Paris 1280x800 zoom, sampled:
  `cb_outside_span` 6.6 us, `tick_ratio` 0.9995. The span (marker 0 start to
  marker 4 end) is the whole command buffer, so marker 0 starts at the start of
  the buffer, ahead of the flush's GPU time.
- [M] The same blocks on a whole-pixel `move` frame, which makes no raster
  (section 5), give `place` = 0.7 ms (1280x800) and 1.8 ms (2048x2048), against
  10.3 and 24.2 ms for `zoom`. Same summary.tsv files (`vello-scenes/a`,
  `vello-scenes-2048/a`), rows `bench/paris-*/move` and `/zoom`, `place`.
  So the place kernels are about 7% of the `place` row; the other ~9.6 and
  ~22.4 ms are the flush [I: difference of two blocks with the same views to
  within 3 px / 1%; candidates match, section 7].

## 1. The frame's GPU work, in order

### 1.0 How a frame reaches the GPU

- `bench` block frame (`crates/spinext-timing/src/workloads/bench_blocks.rs:504-545`,
  `timed_frame`): `Stage::build` (CPU: cull, prepare, queue fills),
  `render_in_place` over the whole surface, `token.wait()`, `release`.
  Frame kinds: `move` (+3 px pan, `bench.rs:74`), `zoom` (x1.01 about the
  centre, `bench.rs:76`), `rotate`, `fracpan`, and for Paris `deep-move`,
  `deep-zoom` (x1000, `bench.rs:82`); `kinds_of` at `bench.rs:126`. The charter's
  "full redraw" is `bench` `zoom`; "retained zoom" is `bench-second` `zoom`.
- `render_in_place` (`renderer.rs:1351`) calls `render_stages` (`:2586`), which
  does: (1) the flush, encoded into the frame's command buffer
  (`:2605-2616`, `flush_queue(frame_cb)`, only when place is on the GPU, which
  is the default `Stages::All`, `:2492`); (2) `Damage::of`, `frame_tables`,
  place items on the CPU (`:2634-2651`, `packed::place_items_from_bounds`
  `crates/spinext-metal/src/model/packed.rs:140`); (3) `issue` (`:2722`), which
  encodes one pass per plan. One plan unless candidates exceed 2^21
  (`MAX_KEY_CAPACITY`, `crates/spinext-core/src/layout.rs:650`; bands at
  `renderer.rs:2652-2675`). Both bench scenes at both sizes use 1 pass at T16
  [M] `reports/tile-sizes.md:21-30` (key passes 1).
- Everything the CPU hands the GPU (tables, params, zeroed counts) is a
  shared-buffer memcpy (`renderer.rs:2820-2870`), no blit or GPU upload pass.
  The target is not cleared: composite writes every in-surface pixel of every
  damaged tile (`composite.metal:328-345, 460`).
- Default tile T16 (`workloads/host.rs:198-204`, `--tile`, `run.rs` doc).
  `bench-tiles` blocks run T16/T8/T4 (`bench.rs:~240`, `TILE_SIZES`).

### 1.1 Order inside the frame's single command buffer

A. Pool maintenance, only when due: `pool_compact` (`rasterize.metal:975`),
   growth `pool_copy` (`:946`), encoded by `encode_and_commit`
   (`renderer.rs:1936-2000`, `encode_compact`, `encode_grow`). Not per-frame in
   steady state [I: due only on growth/compaction].
B. The flush's chains (the rasterize), in queue order. `encode_and_commit`
   (`renderer.rs:1936-2108`). Which chain kind depends on the preparation:
   - first preparation: "prepared" chains from the CPU-prepared segments;
   - second preparation: "flat" chains (design/017) via `encode_flat_chains`
     (`renderer.rs:2109-2300`), which share the same reduce half.
   Chains are cut at 2^21 summed piece bounds or when the key widths exceed
   the budget (`plan_flush`, `renderer.rs:728-765`, `ChainLayout::takes`
   `:668`; piece capacity `raster.rs:71`). Fills over the capacity are chunked
   in their own command buffers (`renderer.rs:1980-2010`) [not seen to happen
   on the bench scenes; not checked]. Per chain, in order (table 1.2):
   emit encoder, piece sort, reduce encoder.
C. Marker 0 (`renderer.rs:2852`), a one-thread pass.
D. place encoder (one compute encoder, 6 direct dispatches, table 1.3).
E. Marker 1 (`:2896`).
F. Frame key sort (`SortStage::encode`, `renderer.rs:387-423`, `spinext-sort`
   Ranking path, indirect count from `counts[COUNT_TOTAL]`).
G. Marker 2 (`:2960`); `segment` dispatch; marker 3 (`:2970`); `composite`
   dispatch; marker 4 (`:2990`).

### 1.2 Flush dispatches (inside the `place` interval, items 1-3 per chain)

One thread = what in column 3. All `run()` dispatches are direct,
`ceil(threads/256)` groups of 256 (`batch.rs:85-120`, `RASTER_THREADS` 256
`msl.rs:34`). "bound" = the CPU's upper bound on the chain's pieces (not the
GPU's count), so threads past the true count return early.

Emit encoder (`encode_emit_into`, `batch.rs:612-665`, 6 dispatches,
`EMIT_DISPATCHES` `batch.rs:56`; flat chains also run the "before" dispatches
inside this same encoder, `batch.rs:590-606`):

| # | kernel (file:line) | thread = | dispatch size | reads / writes |
|---|---|---|---|---|
| f0 | `flat_transform` (`flat.metal:87`) flat only, once per flush, in the first flat chain's emit encoder (`renderer.rs:2266-2276`) | one dense segment (a stored point pair of a path at its level) | `params.segments` = sum over flat fills (`flat.rs:766-790`) | reads FlatRow table, arena points; writes Segment (16 B), fill index, item count; 2 binary searches <=32 steps |
| f1-f3 | `raster_scan_reduce`/`_sums`/`_blocks` (`rasterize.metal:451/471/487`) via `scan_into` (`batch.rs:531-572`), flat only, over the chain's item counts | block of 1024 values / 1 group / block | `ceil(segments/1024)` groups x 256 | item_count -> positions |
| f4 | `flat_expand` (`flat.metal:146`) flat only | one item slot (8 cells of one segment) up to the chain's item bound | `item_bound` (`flat.rs:842-860`) | positions -> BatchItem table; 32-step binary search per thread |
| 1 | `batch_init` (`rasterize.metal:707`) | one fill | `fill_count` | zero fill scratch |
| 2 | `raster_count` (`:414`) | one cell run (`BatchItem`: up to ITEM_CELLS = 8 cells of one segment along its major axis, `layout.rs:1047`) | `cell_run_count` (prepared: CPU count, `renderer.rs:3012-3140`; flat: `item_bound`) | segments, items -> counts |
| 3-5 | scan: reduce `:451`, sums `:471`, blocks `:487` (3 dispatches) | block / group / block | `ceil(cell_runs/1024)` groups | counts -> positions, total to `rc[RC_KEYS]` |
| 6 | `batch_emit` (`:724`) | one cell run: writes its pieces (<= 2*ITEM_CELLS = 16) as 8-byte piece keys | `cell_run_count` | segments, items, positions, fills -> `keys.a` |

Piece sort between the encoders (`encode_sort_reduce_into`, `batch.rs:718-740`):
`sort_indirect` of the pieces on bits `lo..63`, count read from `rc[RC_KEYS]`,
`max_count = bound`. Radix passes = `ceil((64-lo)/8)` (`batch.rs:737`), where
`lo = 64 - (fill_bits + row_bits + column_bits)` of the chain
(`layout.rs:857-870`; `for_batch` takes bits for the number of fills, the
tallest fill bound's rows, the widest's columns). `spinext-sort` Ranking path,
1024-key blocks (`renderer.rs:142-150`); per pass a count, a 4-dispatch scan and
a scatter, one-thread setup kernel first (`crates/spinext-sort/src/metal.rs:21-42`)
[per-pass dispatch count from the doc comment, not re-read in the kernels].

Reduce encoder (`batch.rs:718-896`, 14 dispatches, `REDUCE_DISPATCHES`
`batch.rs:59`), all in one compute encoder:

| # | kernel | thread = | size | note |
|---|---|---|---|---|
| 7 | `batch_heads` (`rasterize.metal:757`) | one sorted key | `bound` | flag first key of each (fill,row,column) run |
| 8-10 | scan (3) | | `ceil(bound/1024)` groups | flags -> run numbers, total `RC_RUNS` |
| 11 | `raster_run_starts` (`:518`) | one run head | `bound` | |
| 12 | `raster_run_sums` (`:535`) | one run: sums cover/area, flags nonzero | `bound` | |
| 13-15 | scan (3) | | `ceil(bound/1024)` | kept runs -> entry numbers, `RC_ENTRIES` |
| 16 | `batch_compact` (`:773`) | one kept run -> one entry (16 B: i, cover, area, prefix; `layout.rs:220`) written at pool end | `bound` | |
| 17 | `batch_prefix` (`:814`) | one entry that starts its row: walks the row writing running cover | `bound` | |
| 18 | `batch_header` (`:852`) | one fill | `fill_count` | |
| 19 | `batch_row_words` (`:898`) | one row word of the batch | `row_words` (sum over fills of rows+1) | 32-step binary search |
| 20 | `batch_advance` (`:932`) | one thread | 1 | |

Loop counts: none inside a chain; the number of chains per flush =
about `ceil(sum of piece bounds / 2^21)` (cut rule `plan_flush`), so the whole
flush repeats the 20 dispatches + sort once per chain, serialized. A flat
flush also runs `flat_transform` once. Dispatch total per flush:
`1 + 4*c_f + 20*(c_p + c_f - c)` plus sorts (design/017 summary,
`design/017-spinext-gpu-transform.md:11-30`; `FlushLog`,
`batch_hooks.rs:50-110`). Paris: chains "number over 2^21" (same doc).

### 1.3 Place, sort, segment, composite (frame passes)

`encode_place` (`kernels.rs:592-664`): ONE compute encoder, 6 DIRECT dispatches,
sizes from the CPU's candidate count `n` (`candidates`, `kernels.rs:353`):

| # | kernel | thread = | size | reads / writes |
|---|---|---|---|---|
| p1 | `place_count` (`place.metal:276`) | one (item, tile) CANDIDATE | `ceil(n/256)` groups x 256 | binary-searches `items` for its item (<=33 steps, `:49`); damage bitmask; then `place_candidate` count mode (`:87`): loops the T rows of the tile, per row 2 binary searches (<=33 steps each, `:63`) of that raster row's entries; returns at the first row with an entry or nonzero carry, else runs all T rows. Writes `flags[gid]` (4 B) |
| p2 | `place_reduce` (`:302`) | block of 1024 flags (256 threads x 4) | `ceil(n/1024)` groups | flags -> `sums` |
| p3 | `place_scan_sums` (`:317`) | 1 group, chunks of 1024 sums | 1 group | sums -> block starts; total to `counts[COUNT_TOTAL]` |
| p4 | `place_scan_blocks` (`:331`) | block of 1024 | `ceil(n/1024)` | flags -> `positions` (exclusive scan) |
| p5 | `place_write` (`:344`) | one candidate; returns at once if its flag is 0 | `ceil(n/256)` x 256 (same as p1) | for a flagged candidate: item search again, atomic add to its tile row's count, `place_candidate` write mode (T rows x 2 searches, writes the record: 1 + 3T words = 49 words = 196 B at T16, `layout.rs:737`), `solid_mark` (`:188`, loops T rows and each group of the chain: the opaque skip, `skip.on` always true, `renderer.rs:2800`), writes 8-byte key |
| p6 | `place_given` (`:399`) | one thread | 1 | writes min(total, capacity) into the segment and composite parameters |

Sort: indirect dispatches (count read on the GPU), passes = `ceil((64 - tile_lo)/8)`
where the sorted bits are the tile row and column bits only
(`frame_sort_lo`, `renderer.rs:296-298`; `KeyPass::sort_passes`
`frame_hooks.rs:49-67`). Keys are 8 bytes. At T16 the tile grid is 80x50 and
128x128, so ~13-14 sorted bits, 2 passes [I: from bit widths; `sort_passes` is
logged in `KeyLog.passes` and is not in any block output at T16].

`segment` (`kernels.rs:667-682`, `composite.metal:56`): 1 DIRECT dispatch,
`ceil(box_tiles/64)` groups x 64; thread = one tile of the damage box; 2 binary
searches (<=33 steps) over the sorted keys; with the skip on, walks back from
the tile's last key to the last solid key (bounded). Writes `TileRange` (8 B).
`simd_sum`/`simd_is_first` for the stats word (`composite.metal:108-109`).

`composite` (`kernels.rs:688-715`, `composite.metal:328`): 1 DIRECT dispatch,
`damage.tiles.len()` threadgroups x T*T threads (256 at T16); thread = one
pixel. Per thread: 33-entry level arrays and clip arrays initialized
(`:350-362`), then loops over the tile's key range (from `ranges`),
`record_coverage` per key, writes 1 target word. Tiles with no key still run
(initialize, write background). The group count is not trimmed to tiles that
have keys.

## 2. The marks

- `MARKS = 5` (`renderer.rs:5007`). Each mark is its own compute encoder with
  one thread (`probe_mark`, `renderer.rs:5017`, writes nothing) and start/end
  counter samples (`Probe::mark`, `:5168-5205`: sample indices `2i`, `2i+1`).
- Calls (first pass only, `renderer.rs:2785-2796`): marker 0 `:2852` (before
  place; binds counts, sort A, records); marker 1 `:2896` (after place + given;
  binds counts, A, records, seg params, comp params); marker 2 `:2960` (after
  the sort); marker 3 `:2970` (after segment); marker 4 `:2990` (after
  composite). When the model is used instead of GPU place, marks 0 and 1 are
  adjacent (`:2917-2920`) [not the default].
- `stage_times` (`crates/spinext-timing/src/workloads/stages.rs:269-281`): stage
  `i` = `marks[i+1].start - marks[i].end`, so `place` = marker 1 start minus
  marker 0 end, `sort` = marker 2 start - marker 1 end, `segment` = marker 3
  start - marker 2 end, `composite` = marker 4 start - marker 3 end.
  `span` = marker 4 end - marker 0 start; `gpu_cb` = command buffer GPU time;
  `cb_outside_span = gpu_cb - span` (`render_measures`, `:283-305`).
- Interval contents:
  - `place` = everything the GPU executes between the end of marker 0 and the
    start of marker 1: [I, section 0] the flush chains' encoders that had not
    finished when marker 0 ended (in practice the whole flush, since marker 0
    starts and ends at the start of the buffer), and the place encoder p1-p6.
    On a frame with an empty flush (move, deep-move) it is p1-p6 only.
  - `sort` = the frame key sort only (F).
  - `segment` = the segment dispatch; `composite` = the composite dispatch.
  - Outside all four: nothing measured (cb_outside_span 6.6 us), but see the
    ordering caveat: because marker 0 can start before the flush ends, "outside
    the span" only means before marker 0's start sample.
- Marks serialize the stages: sampled buffer 1430 us vs 1280 us unsampled on
  Glyph [M] `reports/s4-metal-performance.md:941-948`.
- bench-second blocks run with NO markers (`bench_second.rs:1-40`, "no
  markers"): only `gpu_cb_plain` exists for a second-preparation frame.

## 3. The elements

[R] terms: SPEC R23-R30 (`SPEC.md:356-422`), `COUNTERS.md:29-60`, design/006
Terms (`design/006-spinext-metal.md:69-92`), design/008.

| unit | definition | bytes | where |
|---|---|---|---|
| segment | directed edge of a prepared fill; flat path: a stored point pair at the layer's level | 16 (`Segment`, 4 x i32) | `layout.rs:203` |
| cell run / item (rasterize) | <= 8 consecutive cells of one segment along its major axis; thread unit of count/emit | 8 (`BatchItem`) | `layout.rs:1047, 1067` |
| piece | part of a segment inside one pixel (R24/R25); one per grid line crossed (rows + columns) + 1; bound `piece_bound` = lines_between(y)+lines_between(x)+1, 0 if horizontal | 8 (piece key) | `raster.rs:158-170`, `rasterize.metal:414` |
| entry | pixel of a raster whose (cover, area) is nonzero | 16 | `layout.rs:220` |
| raster | entries + row table + header per fill | header (`RasterHeader`) | `layout.rs:237` |
| place item | one instance (or clipped group): its raster's bounding box moved by the offset, cut by clip, surface and damage, in tiles | 32 | `layout.rs:357`, `packed.rs:140-190` |
| candidate | one (item, tile) of an item's rectangle; thread unit of place; candidates = sum of items' tile-rectangle areas, prefix scan numbers them | flag + position words, 4 B each | `kernels.rs:353-358`, `place.metal:276` |
| key | one (item, tile) candidate that has an edge entry or a nonzero carry ("edge" or "span" tile); a span key is an interior tile with no entry | 8 | `COUNTERS.md:52-58`, `place.metal:87` |
| record | per key: head + T rows x (first entry index, entry count, carry) | 1+3T words = 49 words = 196 B (T16), 100 B (T8), 52 B (T4) | `layout.rs:643-645, 737` |
| tile | T x T pixels, T in {4, 8, 16}; set per render by `--tile`/`TileSize`; default 16 | | `damage.rs:12`, `workloads/host.rs:198` |
| tile range | the start/end of a tile's keys in the sorted keys | 8 (`TileRange`) | `layout.rs:441` |
| key limit | `MAX_KEY_CAPACITY` 2^21 keys a pass; more candidates means bands, one pass each | | `layout.rs:650`, `renderer.rs:2652` |

How counts should depend on the surface when the same scene is refitted
(`View::home`: scale = min(W/w, H/h), `crates/spinext-timing/src/demo/view.rs:104-117`;
Paris home rectangle 1100 x 1062, `demo/scenes.rs:63-73`):

- Paris scale: 1280x800 -> min(1.164, 0.753) = 0.753; 2048x2048 -> min(1.862,
  1.928) = 1.862; ratio 2.47. At 1280x800 the scene covers about 829 x 800 of
  the surface; at 2048x2048 about 2048 x 1977 [I, arithmetic]. Scene pixel
  area x6.1, surface area x4.1, linear scale x2.47.
- Segments (prepared, R19 tolerance flattening): grow slowly (curves
  subdivide by ~sqrt(scale), lines not at all) [I, `design/012:235-250`];
  measured below.
- Pieces: one per pixel row or column a segment crosses, so about
  proportional to total segment length in pixels, i.e. linear in scale
  (x2.47) for segments longer than a pixel [I from `piece_bound`]. NOT
  measured (section 7).
- Cell runs / items: ceil((major lines + 1)/8) per segment, also ~ linear in
  scale (`flat.metal:60-66`).
- Entries (pixels with an edge): ~ edge length in pixels, linear in scale.
- Candidates: sum of bounding-box tile areas: quadratic in scale for large
  items, linear for items thinner than a tile, constant floor of 1 per small
  item.
- Keys: edge tiles ~ perimeter in tiles (linear), plus span tiles ~ filled
  interior area (quadratic).
- Rows (row words): sum of rows+1 over fills, linear in scale.

## 4. Per-pixel and per-tile work (follows the surface/scene area)

At T16, 1280x800 -> 4000 tiles (1.02 M px), 2048x2048 -> 16384 tiles
(4.19 M px), x4.1 [I: arithmetic; `damage.tiles` = all tiles for a whole-surface damage].

- `composite`: `damage.tiles.len()` groups x 256 threads: x4.1 threads, each
  with fixed per-thread setup (33-entry arrays), plus a loop over the tile's
  keys. [M] composite 2.4 -> 4.5 ms on zoom, 2.0 -> 4.5 on move
  (`vello-scenes*/summary.tsv`), ratio 1.9-2.25 against 4.1x threads.
- `segment`: one thread per box tile, 2 binary searches: x4.1 threads, 0.14 ms
  either size [M].
- place: per-tile work only through candidates (bounding-box tiles, not all
  surface tiles); counts buffer zeroed `4*(rows+2)` words (CPU memset,
  `renderer.rs:2828`); `ranges` buffer `most_tiles * 8 B` (`:2750-2760`).
- frame key sort: ~2 passes over keys; keys not tiles. 0.21 -> 0.23 ms [M].
- Whole-surface clears: none on the GPU. Target buffer is W x H x 4 B, made
  once per size (`renderer.rs:2535`).
- Scratch sized by candidates: flags, positions 4 B each, records 196 B each
  (`kernels.rs:360, 416`).

## 5. Retention (second preparation)

[R] design/012 summary (`design/012-spinext-retention.md:10-57`): the layer keeps
the FLATTENED PATH (integer points on a per-path grid, 8 B a point,
`design/017:11-14`) per (path, level) and transforms it on the GPU "one segment
out per segment in, when a 2x2 part or translation changes". It retains no
raster and no key index (topic 3 deferred, `012:513`).

What a second-preparation zoom frame skips [R]:
- CPU flatten/validate/copy: paths_uploaded = 0 in steady frames [M]
  `reports/data/g7-bench-second/a/runs.tsv`, `paths_uploaded_B 0`.
- The CPU walk and the cell-run tables of prepared fills (`design/017:155-200`):
  "the CPU computes the corner box, P and I in O(1)".
- The upload of segments (a staging memcpy; not GPU time).

What it repeats on the GPU:
- Every raster is made again each zoom frame. The raster cache key is (fill,
  the 4 entries of L, phase, clip, level) (`crates/spinext-timing/src/demo/frame.rs:261-266`),
  and a zoom changes L, so every key misses. [M] `fills_placed_B 50620` of
  `fills_in_view 50620` for Paris zoom at both sizes.
- That means flat_transform + 4 flat dispatches + the 20 + sort per chain
  (section 1.2), for ALL stored segments: [M] `segments_placed_B` 1,277,120
  (level 2) at 1280x800 and 1,447,073 (level 4) at 2048x2048, against
  `segments_prepared` 1,096,914 and 1,226,877 in the first preparation.
  Levels are powers of two (`design/017:491-500`); a level serves down to a
  quarter of itself "at up to twice the segments".
- Then place, sort, segment, composite on the whole surface as before.
- Only a whole-pixel `move` takes the `shift` path (`frame.rs:838`): "Nothing
  is hashed, prepared or released" so no flush, GPU = place p1-p6 + sort +
  segment + composite = 3.1 / 6.7 ms (gpu_cb at 1280x800 / 2048x2048) [M].
- [M] retained zoom gpu_cb_plain 11.9 / 24.1 ms (`g7-bench-second/a/summary.tsv`)
  against first-prep zoom gpu_cb 13.3 / 29.1 (`vello-scenes*`): 17% saved at
  2048x2048 [I, from the CPU-free flat chain having fewer dispatches (no
  CPU-made items); not decomposed].
- The tile/key retention of design/012 topic 3 ("persistent key index") is not
  built, so place and sort are repeated on every frame (`012:513-557`).
- A crossing (level change, `CROSS_ZOOM` 4, `bench.rs:191`) additionally
  flattens on the CPU (`design/018:1-30`); not relevant to the zoom blocks.

## 6. Scans and SIMD-group functions

Scans (all reduce-then-scan over 1024-value blocks: 256 threads x
`SCAN_PER_THREAD` 4, `msl.rs:41-49`; `scan.metal:1-120`):
- Hillis-Steele inside a threadgroup, log2(256) = 8 steps, 3 barriers per step
  (`scan.metal:36-48`), 1 KB threadgroup memory.
- 3 dispatches each (reduce `place_reduce`/`raster_scan_reduce`, sums
  `*_scan_sums` (ONE threadgroup, loops over chunks of 1024 block sums,
  `scan.metal:69-95`), blocks `*_scan_blocks`).
- Frame: 1 scan over candidates (place p2-p4). Flush per chain: scan of cell
  runs (or of segment item counts for a flat chain: 1 more), scan of heads
  (length `bound`), scan of kept runs (length `bound`) = 3 or 4 scans.
  The reduce half's two scans run at `bound` length, the loose CPU bound, not
  the true piece count (`batch.rs:766-790`).
- `spinext-sort` has its own per-pass scan (not re-read).

SIMD-group functions:
- `place.metal:380-381`: `simd_sum` + `simd_is_first` in `place_write`, inside
  `if (p.skip != 0)`, accumulates the number of solid keys into the stats word
  (one atomic per SIMD-group). [R] statistics only; its position is after a
  divergent early return (`:355`).
- `composite.metal:108-109`: `simd_sum` + `simd_is_first` in `segment`, same
  purpose (skipped keys), guarded by `skip != 0 && stats != NO_STATS`.
- `crates/spinext-sort/src/sort.metal:144-146, 424-427, 475-476` and
  `lookback.metal:206-208, 507-510, 585-586`: `simd_broadcast`, `simd_all`,
  `simd_ballot`, `popcount`, `simd_prefix_exclusive_sum`, `simd_sum` in the
  digit histogram/rank (the rank scatter used by the frame sort and the piece
  sort).
- None in the scans (`scan.metal` uses threadgroup memory and barriers only),
  none in `rasterize.metal`, `flat.metal`, `xform.metal` or composite.

## 7. What can already be measured

Block output (rows) for `bench` sampled blocks (`stages.rs:283-305`): `gpu_cb`,
`place`, `sort`, `segment`, `composite`, `span`, `cb_outside_span`,
`tick_ratio`, `frame_wall`, `frame_cpu`, `prepare_wall`. Without markers:
`gpu_cb_plain`.

Items (counts) in `bench` blocks (`bench_blocks.rs:345-378`): `fills_in_view`,
`fills_prepared`, `fills_clipped`, `fills_culled`, `segments_prepared`,
`candidates`; `bench-second` adds per frame (`bench_second.rs:263-300`) level,
`fills_placed`, `segments_placed`, `fills_refused`, `paths_uploaded`,
`flats_held`; `bench-tiles` blocks add `tile`, `key_passes`, `sort_passes`,
`key_capacity`, `tiles_repeated` (`bench_blocks.rs:435-470`).
Existing values [M] (`vello-scenes{,-2048}/a/runs.tsv`):

| zoom | 1280x800 | 2048x2048 | ratio |
|---|---|---|---|
| Paris fills | 50,620 | 50,620 | 1 |
| Paris segments_prepared | 1,096,914 | 1,226,877 | 1.12 |
| Paris candidates | 185,739 | 640,656 | 3.45 |
| Paris segments_placed (2nd prep) | 1,277,120 | 1,447,073 | 1.13 |
| Tiger fills | 182 | 182 | 1 |
| Tiger segments_prepared | 46,932 | 73,554 | 1.57 |
| Tiger candidates | 23,748 | 142,943 | 6.0 |
| Paris place (zoom), ms | 10.3 | 24.2 | 2.35 |
| Paris place (move), ms | 0.7 | 1.8 | 2.6 |
| Paris composite, ms | 2.4 | 4.5 | 1.9 |
| Tiger place (zoom), ms | 1.0 | 1.9 | |
| Tiger place (move), ms | 0.1 | 0.4 | |

NOT exposed in any block: pieces, entries, keys, cell runs, chains per flush,
piece-sort passes per chain, bound vs true piece count. Where each exists:
- Keys: `RenderTimes.keys` (`renderer.rs:5044`, COUNT_TOTAL), set when a probe
  is on; `render_measures` does not emit it. `KeyLog` (`frame_hooks.rs:70-84`)
  has candidates, `passes[].capacity`, `sort_passes`.
- Flush: `FlushLog` (`batch_hooks.rs:50-110`): fills, chains, `items` (cell runs),
  dispatches, sorts, sort_passes, flat_chains; read by `Hooks::flush_log`.
- Pieces, runs, entries per chain: words `RC_KEYS`, `RC_RUNS`, `RC_ENTRIES`,
  `RC_ITEMS` of each chain's counts row in the staging `rc` buffer
  (`renderer.rs:2150-2160`, `raster.rs:60`), a shared buffer readable after
  completion. Today only `RC_OVERFLOW` words are read (`read_flat_words`,
  `renderer.rs:2369`) and, in tests, `run_flat_chains` (`flat.rs:942`).
- CPU-side counters: `spinext-cpu::counters` (`crates/spinext-cpu/src/lib.rs:103-128`,
  definitions `COUNTERS.md:29-98`): `pieces`, `entries`, `edge_tiles`, `span_tiles`,
  `keys` per raster; `keys_all`, `keys_damage`, `tiles_touched`, `blends` per
  frame. CPU renderer only, computed from raster values; this is how the
  true piece/entry/key counts of Paris/Tiger could be had without the GPU.
- `flat-counts` command (`bin/spinext-timing.rs:65`, `workloads/flat_bench/counts.rs:742`)
  prints design/017 counts (segments, items, bounds), CPU only.

Stage timers:
- `time_batch_stages` (`batch_hooks.rs:440-565`, rows in `BatchStageTimes`
  `:353-372`): init, count, scan, emit, sort, reduce each in its own command
  buffer, only for the PREPARED-chain kernel set on a `Vec<FillSegments>`.
  It asserts `pieces_bound <= 2^21` (`batch_hooks.rs:386-390`), so Paris
  would have to be cut into chains by the caller. Used only by `flush_part`
  (`stages.rs:150-230`) on Glyph, Glyph rounded and 3 worst-case segments;
  never on Tiger or Paris, and has no flat-chain variant. It does not run
  the frame's place/sort/segment/composite.
- `take_render_times` (`renderer.rs:4030`, `RenderTimes` `:5030-5052`): command
  buffer time, marker samples, keys.
- `Hooks::flush()` / `MetalRenderer::flush` (`batch_hooks.rs:~120-135`) runs the queued
  rasterize in its own command buffer and waits; a probe could time the
  flush's `GPUStartTime/GPUEndTime` separately from the frame by calling it
  before `render_in_place` (the frame then has an empty flush).
- `time_compaction`, `xform_hooks.rs` (xform kernel timings, own CBs).

Invocation: `spinext-timing run --out DIR --blocks LIST [--size WxH] [--tile
4|8|16] [--samples N] [--bench-only KIND]` (`run.rs` doc and `:236-300`).
`--blocks bench` = four fixed units `tiger-1280x800`, `tiger-2048x2048`,
`paris-1280x800`, `paris-2048x2048` (`bench.rs:44-49`, `run.rs:258`); a unit's
scene and surface come from its NAME (`bench::unit_parts`, `bench.rs:141-146`),
NOT from `--size`, which is for the stage-set, damage, paced, b2b workloads
(`stages.rs` multiapp scenes). `unit_by_name` accepts only the listed units
(`run.rs:156-176`), so another size needs a new `Unit` constant. `--blocks
bench-second` has the same four units. `--blocks bench-tiles` runs move, zoom
(and deep-zoom for Paris) at T16/T8/T4 without markers.
Scene files: `SPINEXT_BENCH_SCENES` or `target/bench-scenes/`
(`bench.rs:21-30`); present in the worktree's `target/`.

A probe would add:
(a) GPU time per dispatch of `place`: marker encoders between the flush's
encoders and between p1-p6 (the `Probe::mark` machinery, `renderer.rs:5168`),
binding the buffers each stage writes so hazard tracking orders them
(`MARK_BUFFERS` 5, `renderer.rs:5013`); or per-dispatch counter sampling by
splitting the single encoders into one encoder per dispatch; or calling
`flush()` and timing its own command buffer(s). The marker set must also bind
the flush's output (pool entries/headers) so marker 0 is ordered after it,
else the split is wrong (section 0). The flush has 20 dispatches + sort per
chain, flat adds 1 + 4.
(b) Element counts of a frame: pieces, runs, entries (read `RC_*` words of each
chain's `rc` row), keys (emit `RenderTimes.keys`), chains per flush and
piece-sort passes (FlushLog), cell runs (`FlushLog.items`), the loose bound
(sum of `piece_bound`, `ChainLayout.pieces`), candidates/keys per tile
(already `KeyLog.candidates`). All can be read after `wait()`; the GPU does the
counting already.

## 8. Not settled

1. **Overlap of the flush with place.** I could not read the GPU's schedule.
   The statement that marker 0 is not ordered after the flush is the repo's
   own (`reports/s4-metal-performance.md:959`), supported by `cb_outside_span` and
   the move/zoom difference; no per-dispatch time for Paris exists, so how the
   10.3 / 24.2 ms divides over emit, sort, reduce, and over the several chains,
   is unknown. Whether any flush encoder overlaps with place or with marker
   0's own encoder (Apple GPUs can overlap hazard-free encoders) is unknown.
2. **Piece, entry and key counts of Paris/Tiger on the GPU path**: not exposed;
   the only existing counts are segments, candidates, fills (table in section
   7). The piece count of the first-preparation flush at both sizes, and
   how far the CPU's loose piece bound (`bound`, which sizes 11 of the 14
   reduce dispatches and the sort's max_count) exceeds the true count: not
   measured (`design/017:11-30` states the bound exceeds the true count but
   gives no ratio).
3. **Number of chains and sort passes per chain** at each size for Paris, hence
   whether the flush grows by an extra chain or radix pass at 2048x2048. The
   key's bit widths come from the largest fill's bound rows/columns and the
   fill count (`layout.rs:857-870`); I did not compute them for Paris.
4. **Why the retained zoom saves little.** Section 5 explains what is repeated
   (rasters made again because L changes), but `bench-second` has no markers, so
   its interval split is unmeasured. The 11.9 vs 13.3 ms (1280x800) and
   24.1 vs 29.1 ms (2048x2048) comparison is across two data directories
   (`g7-bench-second`, `vello-scenes*`) and two builds.
5. **Cost model of the place kernels.** p1/p5 cost per candidate depends on
   how many T rows are visited and the entry-row lengths (32-step searches);
   no code read shows which dominates. Move-frame place 0.7 -> 1.8 ms follows
   candidates (x3.45) less than composite follows tiles (x4.1); not explained.
6. **Spinext-sort per-pass dispatch count and dispatch-size rule** (count
   scan scatter) was taken from the module doc (`spinext-sort/src/metal.rs:21-42`)
   and the older audit ("1 + 6P", `research/spinext-metal-cost-audit.md:~103`),
   not re-read in the host code.
7. **Chunked fills** (fills above 2^21 piece bound, own command buffers) and
   **pool compaction/growth in the frame** (A in 1.1): not checked whether
   they occur in bench frames; if they do, their GPU time falls in the
   command buffer but outside or inside `place` depending on ordering.
8. The note's Paris scale arithmetic (0.753 and 1.862, ratio 2.47) is mine
   from the home rectangle in `scenes.rs:63-73` and `View::home`; the data
   files do not record the scale.

### Where the older audit (research/spinext-metal-cost-audit.md, 2026-12-16) differs from the code now

- Audit: "9 passes, 45 dispatches (24 indirect) per render pass" and place = 5
  passes (`audit:163-176`). Now: place = 1 encoder, 6 direct dispatches
  (`kernels.rs:592-664`); segment and composite direct; only sorts are
  indirect.
- Audit: rasterize per fill, 48 dispatches, one command buffer per
  `rasterize()` call. Now: batched chains of 20 dispatches + 1 sort per ~2^21
  piece bounds (`batch.rs:4-17`), joined into the frame's command buffer
  (`renderer.rs:2605`), plus the flat transform path (`design/017`).
- Audit: whole 4 MB target copied back on each render. Now: `render_in_place`
  returns a token with no copy (`renderer.rs:1351-1410`).
- Audit: pool fully re-uploaded after any raster change. Now: GPU-resident
  pool the chains append to (`batch.rs:19-26`).
- Audit: no markers. Now: 5 markers (`renderer.rs:5007`), and the first
  interval's flush content was found by the s4 report, not the audit.
