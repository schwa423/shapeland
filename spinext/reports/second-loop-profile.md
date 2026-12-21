# Where a Paris zoom frame's CPU time goes under the second preparation (step pf2)

Brief: `spinext/steps/pf2.md`, side branch `spinext-017`. Findings only.
**[M]** measured, **[I]** inferred. Timing is **unjudged**: one run and
one 10 s sample per profile, nothing else of ours running.

## The question

g7's Paris 1280 × 800 zoom under `Second`: 35.5 ms CPU, 25.9 ms in
`prepare_wall`; g5 placed the same fills in 2.7 ms and queued them in
7.2 ms. Where do the 25.9 ms and the other 9.6 ms go?

## Method

1. Binary of `86e1c0c` (crates as `0ddd1fb`). 2026-12-20 PST, GPU lock:
   `run --blocks bench-second:paris-1280x800 --samples 4000` 06:02:08 to
   06:19:14; `bench:paris-1280x800 --bench-only zoom` (N 800)
   06:19:23 to 06:20:23.
2. Block told by 1 s probes: `bench_time` with the full pass (zoom, the
   first such block), with the clipper (deep-zoom), with flattening
   (crossing); then `/usr/bin/sample` 10 s at 1 ms, 15 to 20 s in.
3. Measuring thread only (7,427 to 7,542 samples), each charged to the
   innermost frame naming a row; ms = share of non-waiting samples ×
   g7's `frame_cpu` (35.47 ms `Second`, 49.42 ms `First`).
4. Line numbers only from a debug-info build profiled once (06:21:40;
   shares within 1 point).

This run's zoom medians: 48.35 ms `frame_wall`, 35.32 ms `frame_cpu` [M].

## The zoom frame

ms a frame [M shares, I ms]:

| Row | `Second` | `First` |
|---|---|---|
| per-instance pass, `Resolved::holds`, rest of build | 1.28 | 2.09 |
| culling boxes with the per-frame boxes map (control box; `transformed_box`) | 2.91 | 4.20 |
| layer `request_with` own (index, held map, flat map search); `request` | 4.94 | 2.44 |
| layer `flat_segments` search (`layer.rs` 409) | 1.67 | |
| the fill: `place_figures`, `validate_placed`; `prepare`, path copy, allocation | 2.52 | 16.87 |
| queueing: `rasterize_placed_all`, its `validate_placed`, `place_flat`; `queue_fill`, `validate_prepared_fill` | 7.05 | 12.81 |
| layer `finish` (new held map, retirees), `abandon`, rest of commit | 2.71 | 3.73 |
| layer `flat_bytes_held` | 2.39 | |
| release | 0.48 | 0.56 |
| render: `flush_queue` own | 5.50 | 3.43 |
| render: `learn_complete` (settling the pool's compaction) | 1.88 | 1.87 |
| render: flat rows, chains, encoding, validation, rest | 2.14 | 1.41 |
| waiting, share of the thread | 26.6% | 23.7% |

**Answer.** Build and release: 25.95 ms. Placing (2.52) and queueing
(7.05) match g5; the other 16.4 ms is the demo's loop: layer 11.7,
culling boxes 2.9, pass 1.3, release 0.5 [I]. The 9.6 ms outside is
the render call, 9.5 ms [I].

Much of it searches `BTreeMap`s of 50,620 entries [M, top addresses]:
`flush_queue`'s own time sits on two `ArenaBook::record_mut` searches
per fill (`renderer.rs` 1668, base refresh; 1733, queued
count); `place_flat`'s on `book.get` (3456) and `record_mut` (3494);
`rasterize_placed_all`'s on `book.get` (3415); `flat_bytes` on
`book.get` (3433); `request_with`'s on the flat map (`layer.rs` 83);
the culling box's on `scene.control_boxes` (`frame.rs` 982): nine
searches a fill a frame, g5's five.

## The crossing frame

Scaled to 67.0 ms, the mean of this run's two frame kinds [I]:

| Row | ms |
|---|---|
| `flatten` in the miss closure | 16.56 |
| `upload_flat` (arena copy, book insert) | 7.16 |
| `validate_flat`, twice: in `request_flat`, in `upload_flat` | 5.58 |
| layer `finish` (held map, flat inserts), `abandon` | 7.75 |
| `release_due_flat` (book searches) | 3.46 |
| arena compaction (`BTreeMap` removals) | 2.37 |
| as on a zoom: `request_with`, queueing, `flush_queue`, boxes, `flat_bytes_held` | 18.36 |
| rest | 5.76 |

**Against g7's report.** Two kinds of frame alternate [M, this run]:
B (20,592 fills flattened) 76.5 ms `frame_wall`, 52.8 ms `frame_cpu`;
A (50,620) 98.3 and 81.2 ms. The median falls on either mode: 94.9 ms
here, 77.0 in g7, whose figure is B's. An A crossing costs 47% more than
`First`'s zoom, not 15%.

## Candidates, ranked

1. **Arena book searches**, up to 11.5 ms (`flush_queue` own 5.5,
   `place_flat` 4.1, `rasterize_placed_all` own 1.9) [I]; on a crossing
   also release and compaction. `ArenaBook::records`
   (`spinext-metal/src/flat.rs` 163) reached by a vector indexed by
   `FlatId`, as `header_of` maps raster ids; the flush's base refresh only
   after a compaction. Same records, bases and moves: no pixel or count
   changes. One data structure.
2. **Culling boxes**, 2.9 ms (deep zoom 2.7 of 6.8 ms [I]). Each
   instance's control box resolved at load into `Resolved` (as o3 did for
   anchors), its box under L computed directly, no per-frame map. Same
   box bit for bit, same culling. `frame.rs` only.
3. **`flat_bytes_held`**, 2.4 ms: a running total in the layer, adjusted
   at upload and release by the renderer's `flat_bytes`. Same count.
   `spinext-retain` only.
4. **The layer's flat lookups**: `flat_segments` dropped, n taken from the
   figures `request_flat` returned, 1.7 ms; the flat map's search (part
   of 4.9 ms) by a hash index, which changes the order `take_all_flats`
   documents: an amendment to design/017.
5. **Double validation**: one `validate_placed` a fill, about 1.0 ms; one
   `validate_flat` an upload, 2.6 ms of a crossing. Needs a trusted path
   through `FlatRenderer`, whose contract validates: design/017.

Inherent: the layer's per-key maps (`finish`, index, held map; o2's one
hash per key gave nothing), `learn_complete` (the compaction that
releasing every raster makes due), placing, flattening.

## Side questions

Not shown. Paris's GPU fall: a CPU profile does not see the GPU and
`bench-second` has no stage rows. Tiger 2048² move: `frame_cpu` 93 µs
and `candidates` equal under both [M, g7 tables].
