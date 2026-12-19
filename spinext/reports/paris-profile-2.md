# Where the CPU time of a Paris frame goes, at the current build (step pf1)

Brief: `spinext/steps/pf1.md` (D-82). Method as
[paris-profile.md](paris-profile.md) (step dm4), whose build this
one replaces. Findings only: nothing was tuned or fixed. Figures are
**[M]** (measured here, with the run named) or **[I]** (inferred:
arithmetic on measured figures, or read from the code). Every figure
is **one informal run**: one profile run per kind, one 10 s sample,
no medians over runs.

## What was run

- **Binary.** `target/release/spinext-timing` of this tree
  (`cargo build --offline --release -p spinext-timing`: up to date,
  nothing rebuilt). The sources are those of `d1d957f` (the reorder
  reverted, tl6 kept); `8c764be` and `1e999ba`, which landed before
  and during the runs, change only documents. The runs record the
  commit at their start: `8c764be` for the first, `1e999ba` for the
  rest; `dirty` false in all.
- **A second build for attribution only**: the same tree with
  `CARGO_PROFILE_RELEASE_DEBUG=true` into a separate target directory
  in the scratchpad (09:32:52 to 09:33:15 PST), and a `dsymutil` copy
  of its debug information, used with `atos` to name the source lines
  of the most sampled addresses. Each kind was profiled on this build
  too. On the zoom frames its shares agree with the standard build's
  within 0.8 points on every row (1280 × 800: `commit`'s `held` map
  3.5% against 2.7%, retirees 0.8% against 1.3%, where inlining
  differs); on the others less closely (move: the wait 71.3% against
  75.2%; deep-zoom: the clipper's allocation 13.7% against 18.2%)
  [M]. **Every share and
  millisecond below is from the standard build**; only the line
  numbers marked "debug build" come from the second.
- **Profiles**, 2026-12-19, one at a time under the GPU lock, 09:33:30
  to 09:41:28 PST: `spinext-timing run --out target/timing-data/pf1-KIND
  --blocks bench:UNIT --bench-only KIND --samples N` in the
  background (no markers, `metal` in place, T16, back to back, warm),
  then 35 s after its start (setup took about 8 s [I, from the run
  lengths]) `/usr/bin/sample PID 10 1` (10 s, 1 ms) on that process.
  Kinds: Paris 1280 × 800 `zoom` (N = 800), `move` (10,000) and
  `deep-zoom` (3,000), Paris 2048 × 2048 `zoom` (700); each sample
  fell inside the timed loop (every run ended 4 to 21 s after its
  sample). Samples of the measuring thread only (7,475 to 8,405 per
  profile), each charged to a category by the functions on its stack
  (the innermost one that names a category wins; an allocator frame
  at the top is charged to its caller's allocation row). The raw
  output stays on the machine.
- **Conditions.** 1-minute load average at the first profile's start
  6.34 (the debug build had just finished), at the others' 1.70 to
  2.39 [M]; short analysis scripts of this step ran during some of the
  later profiles; nothing else of ours. `p_share` 0.9995 to 1.0000
  [M].

Profile runs' medians, ms [M, `pf1-zoom`, `pf1-move`,
`pf1-deep-zoom`, `pf1-zoom2048`; 1 run each]:

| block | `frame_wall` | `frame_cpu` | `prepare_wall` | `gpu_cb_plain` | fills in view | fills prepared | clipped | segments prepared |
|---|---|---|---|---|---|---|---|---|
| Paris 1280 × 800 zoom | 72.93 | 58.08 | 51.34 | 13.52 | 50,620 | 50,620 | 0 | 1,096,914; 1,096,346 |
| Paris 1280 × 800 move | 4.45 | 1.24 | 0.08 | 2.89 | 50,620 | 0 | 0 | 0 |
| Paris 1280 × 800 deep-zoom | 17.62 | 13.14 | 13.01 | 3.55 | 31 | 31 | 29; 28 | 1,209; 1,774 |
| Paris 2048² zoom | 84.07 | 60.07 | 52.92 | 22.95 | 50,620 | 50,620 | 0 | 1,226,877; 1,224,006 |

dm4's zoom frame was 136.8 ms and its move 52.0 ms [M there]; the
layer, the word hasher and the move's shift (dm5) took those to 72.9
and 4.5 ms [M].

## The zoom frame, Paris 1280 × 800

Share of the measuring thread's samples [M, `pf1-zoom`, 8,152
samples]; ms is the share times this run's `frame_wall` median, 72.93
ms [I].

| Category | share | ms |
|---|---|---|
| build: the per-instance pass, own (`BTreeMap` lookups, `place`, culling test, `Key`) | 6.6% | 4.82 |
| build: `transformed_box` and the boxes map | 6.3% | 4.62 |
| layer `request`: map lookups (`index` entry, `held.get`) | 3.4% | 2.51 |
| layer `commit`: the new `held` map and the rasters list | 2.7% | 1.95 |
| layer `commit`: retirees (old map filtered) | 1.3% | 0.97 |
| layer `abandon` in `commit`: dropping the misses | 1.6% | 1.19 |
| miss closure: the path copied with its shift (`map_points`) | 4.8% | 3.50 |
| `prepare`: `Preparer::prepare` own | 13.0% | 9.48 |
| `prepare`: `Builder::finish` and the rest | 2.4% | 1.73 |
| allocation and free inside `request` (the copy's and `prepare`'s buffers) | 3.4% | 2.51 |
| `rasterize_all`: `validate_prepared_fill` | 3.0% | 2.19 |
| `rasterize_all`: `queue_fill` own (`segments_into` copy, `walk_box`) | 4.9% | 3.61 |
| `rasterize_all`: `walk_open_and_items` own | 4.7% | 3.46 |
| `rasterize_all`: `push_segment_items` | 10.6% | 7.77 |
| build: other (`Instance` list, the rest) | 0.3% | 0.24 |
| release (`Stage::release`) | 0.6% | 0.46 |
| render: `flush_queue` own (`write_tables`: staging copies) | 4.7% | 3.45 |
| render: `flush_queue`'s `learn_complete` | 2.5% | 1.81 |
| render: place items | 1.0% | 0.76 |
| render: frame validation, frame tables, encoding, other | 1.2% | 0.85 |
| waiting for the GPU (`InPlace::wait`) | 20.1% | 14.64 |
| rest (between frames, stacks not attributed) | 0.6% | 0.42 |

**The question's answer.** The build and the release rows sum to
69.6%, 50.8 ms, against `prepare_wall`'s 51.34 [I]. `prepare` with
the allocations made inside `request` is 18.8%, 13.7 ms, which fits
p36's 13.3 ms [I]. The other 37 ms are: `rasterize_all` 23.2% (16.9
ms: its walks 15.3%, the copy and box walk 4.9%, validation 3.0%);
the per-instance pass and the boxes 12.9% (9.4 ms); the retention
layer's maps 9.0% (6.6 ms); the path copy 4.8% (3.5 ms); the release
0.6% [I, sums of the rows]. The CPU time outside the build and the
release, `frame_cpu` less `prepare_wall`, 6.7 ms, is the render call:
9.4% of the thread, 6.9 ms, of which `flush_queue` 7.5% (5.5 ms: the
staging copies 3.45 ms, `learn_complete` 1.8 ms); `metal`'s frame
validation, frame tables, place items and encoding together 2.2%
(1.6 ms) [I]. Hashing cannot be told from probing: the word hasher
is inlined into the map's lookups.

### The five largest items outside `prepare`

Line numbers are of this tree. "Debug build" marks a line named by
`atos` from the attribution build.

1. **`rasterize_all`'s second walk: `walk_open_and_items` with
   `push_segment_items`, 15.3%, 11.2 ms [M].**
   `spinext-metal/src/raster.rs` 737 to 786, called by `queue_fill`
   (`renderer.rs` 1484) for each of the 50,620 fills, over 1.1 M
   segments a frame: for each segment `push_segment_items`
   (`model/rasterize.rs` 663 to 670) appends one `BatchItem` per
   `ITEM_CELLS` cells through an `extend` over a `step_by` range, and
   the row difference array for `open` is filled; then the rows are
   summed. `push_segment_items` alone is 10.6% (7.8 ms), about 7 ns a
   segment [I].
   - (a) The item append written as a plain loop into space reserved
     once per fill, instead of a per-segment iterator `extend`; the
     box walk (`walk_box`) folded into the same pass. Neither changes
     the output [I, from the code; not tried].
   - (b) design/012 piece 4, "What the CPU no longer sees": the item
     table found on the GPU (design/008 Q3), `open` false for every
     path-derived fill, box and piece bound from the stored path.
     That removes this walk, `walk_box` and most of `queue_fill`.

2. **The retention layer's maps, 9.0%, 6.6 ms [M].**
   `spinext-retain/src/layer.rs`: `request` (106) hashes the 72-byte
   `Key` into `index.entry` (112) and again into `held.get` (115),
   3.4%; `commit` (144) builds a new `held` map (159), hashing every
   key a third time (167), and the rasters list (168), 2.7%; the
   retirees (172) look every old key up in the new map, a fourth
   hash, 1.3%; `abandon` (187, from `commit`) drops the 50,620
   `PreparedFill`s in `misses` (190), whose segments `queue_fill`
   already copied, 1.6% (frees and the allocator's own bookkeeping).
   On a zoom every key is new, so every request misses and every old
   raster retires.
   - (a) One hash per key: computed in `request`, kept beside the
     want, reused for the new map's insertion and for the retirees'
     test. Same hasher, same insertion order and capacity, so the
     same iteration and retirement order [I, not tried].
   - (b) Recycling the misses' segment buffers into the `Preparer`
     instead of freeing them needs a `spinext-core` API and an
     amendment to design/015 (what the layer owns between frames).
     Not keying per fill on a transform change at all is design/012
     pieces 3 and 4.

3. **The per-instance pass's own time, 6.6%, 4.8 ms [M].** The placing
   closure of `full` (`spinext-timing/src/demo/frame.rs` 568 to 674),
   once per instance: `scene.anchors.get(&fill)` (570 to 573) and
   `scene.desc.fills.get(&fill)` (574 to 578), both `BTreeMap`
   searches, `place` (584), the culling and oversized tests (607 to
   619), the `Key` (620). The two most sampled addresses of the
   closure are inside the `BTreeMap` search for the anchor (debug
   build, line 572); `sample` lists no more addresses, so the rest of
   the split is not known.
   - (a) Each instance's anchor and fill resolved once, at load, into
     a vector the pass indexes (`DemoScene`), instead of two searches
     a frame. No behaviour change.

4. **`transformed_box`, 6.3% with its map, 4.6 ms [M].**
   `frame.rs` 591 to 596 calls `clip::transformed_box`
   (`demo/clip.rs` 99) for every fill when L changes: every control
   point transformed, for culling and the oversized test. `prepare`
   then transforms the same points again for each fill kept.
   - (b) Culling on the four corners of the untransformed
     control-point box under L (the box design/016 pick 1 uses for its
     range check) costs 4 points a fill in place of all; it is a
     looser box, so a few fills near G's edge would be kept or clipped
     where today they are culled or whole: an amendment to design/013
     ("Culling").

5. **`queue_fill`'s own time, 4.9%, 3.6 ms [M].** `renderer.rs` 1479:
   `segments_into` (`model/rasterize.rs` 40) copies each prepared
   fill's segments into the queue's list; 1481: `walk_box`
   (`raster.rs` 698) walks them for the box and piece bound (the
   debug build's two top addresses are these two lines).
   - (a) The box and bound computed in the copy loop, one pass for
     two [I, not tried].
   - (b) design/012 piece 4 removes the box walk (item 1).

Next, within 0.2 ms of item 5 [M]: the path copy, 4.8%, 3.5 ms
(`frame.rs` 653 to 655, `map_points` with the shift s before
`prepare`; (a) a scratch path reused across misses saves its
allocation, not the copy; (b) design/016's `place` takes the phase
itself and needs no copy); `write_tables`, 4.7%, 3.45 ms
(`renderer.rs` 1691 to 1750, at the flush in the render call: the
queue's segments and cell runs copied again into the staging set;
writing them there at queue time would make one copy of two, but the
staging set is chosen at the flush, so that changes the flush's
staging rule, not one function; which design owns that rule was not
checked). Smaller: `validate_prepared_fill`
3.0% (`renderer.rs` 2708, every fill the layer's own `Preparer`
just made is validated again; skipping it needs a trusted path
through the `Renderer` trait, design/015); `learn_complete` 2.5%
(`batch.rs` 1181: 50,620 headers read back a frame, each `read_one`
asking the buffer for its length and contents, a Metal call visible
in the samples; (a) the contents taken once per `learn`).

## The move frame, Paris 1280 × 800

[M, `pf1-move`, 8,405 samples]; ms at 4.45 ms.

| Category | share | ms |
|---|---|---|
| build: `shift` (offsets moved, the last frame copied) | 1.5% | 0.07 |
| render: place items (an `IntoIter` fold 8.2%, `item_order` 2.3%, `Damage::of` 0.5%) | 11.0% | 0.49 |
| render: frame validation (`check_contiguity`) | 3.5% | 0.16 |
| render: frame tables | 3.0% | 0.13 |
| render: other (`render_stages` own, copies) | 4.8% | 0.21 |
| render: encoding and Metal calls | 0.8% | 0.04 |
| waiting for the GPU (`InPlace::wait`) | 75.2% | 3.35 |

A move frame no longer builds anything per fill (dm5's shift): 1.24
ms of CPU, three quarters of the frame waiting for 2.9 ms of GPU
[M]. What it adds to the zoom's list: nothing in the build; in the
render call, place items for 50,620 instances (0.5 ms) [M].

## The deep-zoom frame, Paris 1280 × 800

[M, `pf1-deep-zoom`, 8,213 samples]; ms at 17.62 ms.

| Category | share | ms |
|---|---|---|
| build: the per-instance pass, own (`BTreeMap` lookups, `place`, culling test, `Key`) | 23.8% | 4.20 |
| build: `transformed_box` and the boxes map | 20.1% | 3.54 |
| the clipper (`clip_fill`), own | 8.6% | 1.51 |
| the clipper's allocation and free | 18.2% | 3.20 |
| `rasterize_all`: walks | 0.6% | 0.10 |
| layer `commit`, `prepare`, build other | 0.9% | 0.15 |
| render: all of the render call | 1.0% | 0.17 |
| waiting for the GPU (`InPlace::wait`) | 25.9% | 4.57 |
| rest (between frames, stacks not attributed) | 1.1% | 0.19 |

What it adds, for 31 fills in view of 50,620:

- **The pass over every instance, 43.9%, 7.7 ms [M].** All 50,620
  instances are placed, their two `BTreeMap` lookups made and every
  box made again under the new L, to cull 50,589. The debug build's
  two top addresses of the closure are again the anchor's `BTreeMap`
  search. Item 3's (a) and item 4's (b) shrink it; skipping culled
  instances altogether needs a spatial index over the scene's boxes
  (design/013's culling, an amendment). dm4's per-instance
  `format!` is gone (`Who`, made only on the error path).
- **The clipper, 26.8%, 4.7 ms [M]**, two thirds of it allocation:
  `clip_subpath` (`demo/clip.rs` 565) calls `project_along` (481),
  which makes a `Vec` with capacity 4 for each edge it projects
  (483), freed at once; the free path's bookkeeping alone is
  7.8% (the allocator's clock reads inside `free`) [M]. (a) A fixed array of four in place of that `Vec`, and the
  vertex lists of `vertices` (214) reused: no behaviour change [I].

## The zoom frame, Paris 2048 × 2048

[M, `pf1-zoom2048`, 7,475 samples]; ms at 84.07 ms.

| Category | share | ms |
|---|---|---|
| build: the per-instance pass, own | 5.2% | 4.41 |
| build: `transformed_box` and the boxes map | 5.5% | 4.63 |
| layer `request`: map lookups | 2.8% | 2.36 |
| layer `commit`: the new `held` map and the rasters list | 2.4% | 2.06 |
| layer `commit`: retirees | 1.2% | 0.97 |
| layer `abandon` in `commit`: dropping the misses | 1.4% | 1.19 |
| miss closure: the path copy (`map_points`) | 4.1% | 3.44 |
| `prepare` (`Preparer::prepare`, `Builder::finish`) | 13.8% | 11.63 |
| allocation and free inside `request` | 3.1% | 2.61 |
| `rasterize_all`: `validate_prepared_fill` | 2.8% | 2.35 |
| `rasterize_all`: `queue_fill` own | 4.6% | 3.89 |
| `rasterize_all`: `walk_open_and_items` own | 5.6% | 4.70 |
| `rasterize_all`: `push_segment_items` | 9.0% | 7.58 |
| build: other | 0.3% | 0.22 |
| release (`Stage::release`) | 0.5% | 0.39 |
| render: `flush_queue` own (`write_tables`) | 4.3% | 3.66 |
| render: `flush_queue`'s `learn_complete` | 2.3% | 1.91 |
| render: place items | 0.9% | 0.75 |
| render: frame validation, frame tables, encoding, other | 1.1% | 0.94 |
| waiting for the GPU (`InPlace::wait`) | 28.5% | 23.97 |
| rest | 0.5% | 0.39 |

The same CPU items as at 1280 × 800, each within 1.3 ms of its
figure there (the walks 1 ms more, for 12% more segments); the frame
is 11 ms longer because it waits for 23 ms of GPU [M].

## Not known

- Run-to-run spread: one run and one 10 s sample of each kind.
- Hashing against probing in the layer's and the boxes' maps: the
  word hasher is inlined into the lookups.
- The split of the placing closure's own time beyond its two most
  sampled addresses (the anchor's `BTreeMap` search); `place`, the
  tests and the `Key` are not separable from the samples.
- What any (a) or (b) above would save: none was tried. The
  milliseconds are what the code spends now, not what a change would
  remove.
- Why the first profile's load average was 6.34: the debug build had
  finished 15 s before; whether anything else ran then is not
  recorded (D-41).

## What the first three steps gave (o1, o2, o3; D-83 item 1)

Tables: `spinext/reports/data/o1-bench/`, `o2-bench/`, `o3-bench/`.
Each step against the build before it: `compare --runs 16 --blocks
bench:tiger-1280x800,bench:paris-1280x800`, back to back,
2026-12-19 11:27:13 to 12:36:49 PST, on a machine the owner had
freed; one builder was paused and two agents only read files.
Builds: `141248c` (before), `67afb10` (o1), `8d14d1e` (o2),
`9ff55da` (o3). Figures are medians of run medians [M], B over A
with the harness's 95% interval; no-markers blocks unless said.

| Step | Paris zoom `frame_wall`, µs | ratio | Paris deep-zoom `frame_wall`, µs | ratio | Paris zoom `frame_cpu` ratio |
|---|---|---|---|---|---|
| o1: `queue_fill`'s three passes over a fill's segments made two, items by a plain loop | 72,400 to 67,765 | 0.936 [0.927, 0.946] | 17,663 to 17,034 | 0.964 [0.943, 0.981] | 0.937 [0.923, 0.944] |
| o2: one hash per key in the retention layer | 66,883 to 66,883 | 1.000 [0.994, 1.006] | 16,880 to 17,381 | 1.030 [1.007, 1.037], drift | 0.996 [0.989, 1.007] |
| o3: the demo's full pass without two tree searches an instance; the clipper without a `Vec` an edge | 67,046 to 64,097 | 0.956 [0.950, 0.965] | 17,631 to 11,440 | 0.649 [0.630, 0.660], drift | 0.945 [0.936, 0.959] |

- **o1 and o3 are kept.** Together: Paris zoom 72.4 to 64.1 ms (the
  two ratios multiply to 0.895), deep-zoom 17.7 to 11.4 ms. Rotate
  and fracpan move as zoom does (o1 0.924 and 0.937; o3 0.967 and
  0.957). Tiger: o1 `frame_cpu` 0.94 to 0.95 on zoom, rotate and
  fracpan, `frame_wall` 0.979 [0.973, 0.984] on fracpan and not
  established on zoom and rotate (0.988, 0.992); o3 nothing
  established. Whole-pixel moves unchanged by all three.
- **o2 gave nothing and is reverted** (`0e79ce6`; the owner agreed):
  0 rows established faster of 270; one slower (Paris deep-zoom,
  sampled block, `prepare_wall` 1.024 [1.0002, 1.049]). So the 6.6 ms
  this report puts in the layer's maps is not hashing: the profile
  could not separate hashing from probing (the hasher is inlined),
  and the probing, the insertions and the dropped buffers remain.
  The change also made the retirees' order depend on the standard
  map's layout being the same for two key types.
- **Rows established slower.** o1: one (Tiger rotate
  `gpu_cb_plain` 1.028 [1.016, 1.033]; that block's `frame_wall`
  0.992). o3: eleven, all GPU stage rows of the Paris blocks with
  markers (`composite` 1.15 to 1.20, `gpu_cb` 1.06 to 1.07, `place`,
  `segment`, `span`; intervals up to ±12%); the same blocks'
  `frame_wall` is established faster and the no-markers
  `gpu_cb_plain` is 0.994 [0.954, 1.037]. In o1's run the same stage
  rows were established faster (`composite` 0.84 to 0.89). Not
  repeated: no row would revert a step whose frame is faster.
- **Not explained:** o3 changed only CPU code, yet deep-zoom's
  `gpu_cb_plain` fell from 3,623 to 2,740 µs (0.756, drift). A
  shorter frame changing the GPU's clock level
  (`spinext/reports/gpu-levels.md`) is a guess [I].
- **Against the profile's figures:** o1's code held 14.8 ms
  (walks 11.2, `queue_fill`'s own 3.6) and gave back 4.6 ms; o3's
  held 4.8 ms on zoom and gave back 2.9 ms, and on deep-zoom the
  clipper's allocation and the placing of 50,620 instances gave
  back 6.2 ms.
- Process names: 87, 92 and 101 names in the runs' local files, 5
  exported files each, 0 occurrences of any name but the harness
  binaries' own; no samples file exported.
