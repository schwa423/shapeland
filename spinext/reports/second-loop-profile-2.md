# What is left of a Paris zoom frame under the second preparation, after q1 to q3 (step pf3)

Brief: `spinext/steps/pf3.md`, side branch `spinext-017`. Findings only.
**[M]** measured, **[I]** inferred. Timing is **unjudged**: one run and
one 10 s sample per profile, nothing else of ours running.

## Method

1. Binary of `1def64d` (crates as `1bd1378`, q3). 2026-12-20 PST, GPU
   lock: `run --blocks bench-second:paris-1280x800 --samples 4000`
   08:43:48 to 08:57:07; the same with a debug-info build, 08:57:13 to
   09:06:13 (stopped after its crossing sample).
2. Blocks told by 1 s probes (zoom: first block with `place_figures`
   and no `flatten`; crossing: `flatten`, twice in a row), each 10 s
   sample at 1 ms confirmed by a probe after it.
3. Measuring thread; shares from the debug-info build, inlined frames
   resolved (within 1 point of the release build's groups). Zoom ms =
   share of busy samples × q3's `frame_cpu`, 21.45 ms.
4. This run's zoom medians, perturbed by sampling: 35.17 ms `frame_wall`,
   21.71 ms `frame_cpu`, 11.76 ms `gpu_cb_plain` [M].

## The zoom frame

ms a frame [M shares, I ms]:

| Row (pf2's) | pf2 | pf3 |
|---|---|---|
| per-instance pass, `Resolved::holds`, rest of build | 1.28 | 1.75 |
| culling boxes | 2.91 | 0.22 |
| layer `request_with` own (index, held map, flat map search) | 4.94 | 5.20 |
| of which the flat map's search (`Flats::request_flat`, `layer.rs` 87) | | 4.63 |
| layer `flat_segments` search | 1.67 | 0 |
| the fill: `place_figures`, `validate_placed` | 2.52 | 2.51 (validation 1.53) |
| queueing: `rasterize_placed_all`, `place_flat` | 7.05 | 3.48 (validation 1.76) |
| layer `finish`, `abandon`, rest of commit | 2.71 | 2.69 |
| layer `flat_bytes_held` | 2.39 | 0 |
| release | 0.48 | 0.34 |
| render: `flush_queue` own | 5.50 | 0.27 |
| render: `learn_complete` | 1.88 | 1.74 |
| render: flat rows, chains, encoding, validation, rest | 2.14 | 3.25 |
| waiting, share of the thread | 26.6% | 36.9% |
| `frame_cpu` | 35.47 | 21.45 |

**pf2's candidates.**
1. Arena book searches (up to 11.5): about 0.1 left [I]; q1's vector
   and hash replaced every tree search. `flush_queue` own is buffer
   address calls; queueing outside validation (1.72) is the queue's
   push, the pool's slot and the id map.
2. Culling boxes (2.9): 0.22 left, `control_under`'s four points per
   instance (q2).
3. `flat_bytes_held` (2.4): none left (q3's running total); so is
   `flat_segments`' search.

## The crossing's dearer frame

Frame A (home: 50,620 paths flattened, uploaded, placed): this run
89.5 ms `frame_wall`, 68.6 `frame_cpu`, 16.2 `gpu_cb_plain` [M]; frame B
59.1, 40.5, 14.9. The sample holds both: each row is split by its count
(fills, segments, releases; the arena compaction is B's), which gives
both frames' `frame_cpu` within 0.2 ms. Frame A, ms [I]:

| Row | ms |
|---|---|
| `flatten` in the miss closure | 20.5 |
| `upload_flat` (a word vector per path, the copy, the record) | 10.8 |
| `validate_flat`, twice (`request_flat` 3.2, `upload_flat` 3.1) | 6.3 |
| `finish`: `flat_segments` inserts (`BTreeMap<FlatId, u32>`) | 6.6 |
| `finish`: held map, flat map inserts, retirees | 3.1 |
| flat map search | 5.5 |
| queueing | 3.4 |
| placing | 2.5 |
| pass, culling, index | 2.9 |
| render (tables, flush, `learn_complete`, encoding) | 5.1 |
| rest of commit, releases | 1.8 |

## Ranked, ms a frame on Paris 1280 × 800 [I]

**(a) No pixel, count, order or documented behaviour changes.**
1. Flat map search, zoom 4.6, crossing A 5.5: a hash index beside the
   tree (`spinext-retain`), or the tree dropped and its keys sorted in
   `take_all_flats`, the only reader of its order. Saves about 4 on a
   zoom.
2. `flat_segments` (crossing A 6.6): a hash or an id-offset vector in
   place of the tree, same n for each id. About 6.
3. `Arena::upload` (crossing A, part of 10.8): words written into the
   buffer, not through `arena_words`' two vectors and a copy. About 4.
4. `GpuPool::learn` (zoom 1.74): `read_one` calls `length`, `contents`
   and the tally per header and per row count; one of each per buffer
   per learn, same bytes counted. About 1.2.

**(b) Needs a change to design/017.**
1. Keep the previous level's flats (crossing A): returning home would
   hit, saving `flatten`, upload and `validate_flat`, about 37. Changes
   "Either commit, on success, makes the pending level current and
   retires the old level's flats" and the held counts.
2. Flatten misses on worker threads ahead of the requests: most of 20.5
   on several cores; `request_flat` calls `make` inside the request.
3. One `validate_placed` a fill: zoom about 1.6 (contract of
   `rasterize_placed_all`, "Validates every pair first").
4. One `validate_flat` a path: crossing A 3.1 (`upload_flat`,
   "`validate_flat`, then a copy").

**(c) Inherent at this design.** Zoom: the held map rebuilt, every key
retired (2.7; keys carry L), placing (1.0), queue writes (1.7), the pass
(2.0), the render's tables and encoding (3.5), the index (0.6), release
(0.3). Crossing A: one flattening per path and level, the arena copy.

## CPU and GPU in this block

Each frame is build, render call (encoding, commit), `wait`, release;
nothing is committed before the render call. This run's samples show
the GPU starting 22.7 ms after the frame starts and the frame ending
0.78 ms after the GPU finishes (medians) [M]; q3's medians leave as
little: 34.06 ms `frame_wall` against 21.45 `frame_cpu` plus 11.76
`gpu_cb_plain`, 0.85 ms apart [M]. CPU and GPU do not overlap, so a CPU
saving reaches `frame_wall` one for one [I]; with all of (a) a zoom
frame would be about 28.9 ms [I].
