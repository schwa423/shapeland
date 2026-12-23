# How much of a Spinext frame could overlap on the GPU

Study ovl (`spinext/steps/ovl.md`), 2026-12-23, on paper: nothing built
or run. [M] measured (a committed table), [R] read in code, [I] inferred
here. Every figure is from one Apple GPU (M1 Max).

Terms. A **dispatch** is one kernel launch. A **chain** is the fixed
sequence of about 45 dispatches that rasterizes a batch of fills; an
**early flush** commits a chain in a command buffer of its own while the
CPU goes on (design/019). The **passes** are the frame's own dispatches
(place, sort, segment, composite). **Overlap**: in a concurrent compute
encoder Metal may run dispatches at once, ordering only what a barrier
separates (`spinext/reports/independent-dispatches.md`, step m1).
**Scratch** is a buffer that holds nothing between chains.

## The answer
**Little, on every frame we have measured.**

- **Tiger at any size, and any pan: nothing** (under 0.02 ms). A Tiger
  frame is one chain and one pass, a pan is one pass, and each is a line
  of dispatches where every one reads what the one before wrote [R].
  About a third of Tiger's GPU time is the fixed cost of its roughly 80
  dispatches [I]; overlap cannot reach a line, fewer dispatches could.
- **Paris full redraw (`bench`): nothing in frame time.** Its chains
  already finish under the CPU's preparation: 0 ms of flush runs past
  the CPU's window [M].
- **Paris retained zoom and level crossing: at most 1.1 to 2.0 ms, 4% to
  8.5% of the frame; more likely 0.4 to 1.0 ms, 2% to 4%.** This is the
  frame's 3 or 5 chains side by side, at about 100 MB of scratch a chain
  beside another and a sort that can be encoded for several key sets.
- **Everything else there is under 0.1 ms**: dispatches inside a chain,
  clears, bookkeeping, an image upload beside place.
- **Frames with several images have the best ratio** (short independent
  renders: m1's 0.34 to 0.43) and no measurement. From design/025's
  model: up to 0.4 ms at 2 images, 1.4 at 8, 2.9 at 16. To take up
  again when design/022's first animated run gives a frame to measure.

Why so little: in absolute time m1 saved 36 to 56 us for 12 dispatches
at every length from 16 thousand to 2 million elements [M]: 3.0 to 4.7
us a dispatch, about what a nearly empty dispatch costs (4.65 us [M]),
and in line with the 0.22 to 0.26 ms one more chain of 45 dispatches
costs whatever it holds [M, `g0-chains`]. So the gain reads as a fixed
cost a dispatch, not as idle GPU put to work [I], and a frame has few
independent dispatches.

## 1. The dependencies
**The present path**, in encoding order [R, `batch.rs`, `flat.rs`,
`renderer.rs`, `kernels.rs`]:

| # | Dispatches | Reads | Writes |
|---|---|---|---|
| F | `flat_transform` (once a flush); a chain's scan (3) and `flat_expand` | transform rows, path arena | flat segments, item counts, items; flat `positions`, `sums` |
| E1 | `batch_init` | | fill scratch |
| E2 | `raster_count`, scan (3), `batch_emit` | segments, items, fills | `counts`, `positions`, `sums`, piece keys A |
| S | piece sort, about 25 | keys | keys A and B, the sorter's buffers |
| R1 | `batch_heads`, scan (3), `raster_run_starts`, `raster_run_sums`, scan (3) | sorted keys | `flags` (twice), `positions`, `run_start`, `run_sums`, the entry count |
| R2 | `batch_compact`, `batch_prefix`, `batch_header`, `batch_row_words` | R1's output, fill scratch, **the pool's cursor** | pool entries, headers and row words from the cursor; `entry_fill`, `entry_row`; fill scratch |
| R3 | `batch_advance` | the entry count | the pool's cursor |
| I | `image_upload`, `image_copy`, for images new this frame | staged texels | image pool |
| P | `place_count`, three scan dispatches, `place_write`, `place_given` | items, instances, groups, **pool headers, entries, rows** | place scratch, frame keys, records, parameters |
| S' | frame sort | frame keys | frame keys A and B |
| G | `segment` | keys, counts, records | tile ranges |
| C | `composite` | keys, ranges, records, pool, instances, groups, image pool | the target |

    chain:  F -> E2 -> S -> R1 -> R2 -> R3        (E1 anywhere before R2)
    frame:  every chain -> P -> S' -> G -> C      (I anywhere before C)

Order that comes only from shared scratch, not from data:

1. **One chain after another.** All chains share nine scratch buffers,
   two piece-key buffers, the sorter's buffers and the flat `positions`
   and `sums`. No chain reads another's output.
2. **The pool's cursor.** R2 reads a cursor that the chain before
   advanced by its exact entry count: data, but one number, and F to R1
   need none of it. The CPU could give each chain a base by its bound
   (holes until a compaction), or R2 and R3 alone could keep their order.
3. **The bands of one frame** (several passes when one cannot hold its
   keys): shared keys, records, scratch and ranges; disjoint tiles.
4. `batch_init` before count; an image upload before place; a frame in
   flight reading the pool while the next frame's chains write other
   ranges of it (Metal tracks whole buffers).

Place is not on the list: `place_count` reads the rasters the frame's
own chains write, so the passes wait for every chain by data.

**The per-tile path** (branch `spinext-pt0`) [R, `per_tile/chains.rs`,
`per_tile.metal`]; a slot is a tile of a fill's box:

| # | Dispatches | Reads | Writes |
|---|---|---|---|
| Z, T | `pt_zero`; `flat_transform` | rows, arena | `counts`, `cursor`, `carry`; flat segments |
| N | `pt_count` | segments | `counts`, `carry` (atomic adds) |
| A | scan (3), then `pt_write` | `counts`, segments | `offsets`, `sums`, records |
| B | `pt_carry`, `pt_kinds`, scan (3), `pt_slots`, `pt_args` | `counts`, `carry` | `carry`, `need`, `ranks`, `sums`, the chain's slot words, the list, the indirect arguments |
| V | `pt_cover` | A's and B's output | the chain's coverage bytes |
| Keys | `pt_clear`, `pt_keys`, scan (3), `pt_list`, `pt_sort` | items, instances, groups, **slot words** | tile lists, ranges |
| Blend | `pt_blend` | lists, ranges, slot words, **coverage bytes** | the target |

    chain:  Z, T -> N -> ( A beside B ) -> V
    frame:  B of every chain -> Keys -> Blend <- V of every chain

From scratch only: **one chain after another, wholly** (the CPU reserves
each chain's ranges of slot words and blocks, so there is no cursor on
the GPU); A and B share `sums`. Coverage and the frame's keys are
independent by data: keys read slot words, not bytes.

## 2. The candidates
| Candidate | What stands in the way | Memory | What bounds the gain |
|---|---|---|---|
| **Chains of a frame side by side** (present) | Overlap exists only inside one encoder, so chains must be encoded level by level together; the sort takes a command buffer and makes its own encoder [R]; early flushes commit each chain alone as it closes, which gained 6 to 16 ms on full redraws (design/019), so only chains already waiting may be grouped (on crossings all commit within 3 ms and the GPU runs 6 to 9 ms behind [M]); the cursor | about 100 MB a chain beside another at the bound of 2^21 pieces: 32 MB keys, 64 MB scratch [R, `scratch_bytes`] | the flush time that runs past the CPU's window; chains this long fill the GPU |
| The same, per-tile | scratch only: one encoder already holds a flush's chains [R] | 96 MB a chain at 2^20 slots (`research/spinext-per-tile-slots.md`) | its by-slot dispatches move 304 B a slot and look bound by memory |
| **Dispatches inside a chain** | present: only `batch_init` is independent. Per-tile: A beside B, a second `sums` | under 1 MB | 1 dispatch a chain; per-tile 5 |
| **Place against rasterize** | present: impossible, place reads the rasters. Per-tile: coverage beside keys | none | the shorter of the two; both are long dispatches |
| **Images before the frame** | an upload is one dispatch beside place. A render to an image (design/024) is a small frame that shares all pass scratch and the image pool with the next | under 1 MB a render of 256 x 256 [I] | the images' GPU time: 0.3 ms each in design/025's model, unmeasured |
| **Clears, bookkeeping** (`batch_init`, `place_given`, `pt_zero`, `pt_clear`, `pt_args`) | a barrier each | none | one dispatch each |

## 3. The bound
**Rule R, the ceiling:** work that may overlap takes m1's ratio at its
length (0.83 for a Paris chain of about 2 million pieces, so 17% of its
GPU time is saved), and a frame gains no more than the flush time past
the CPU's window (`raster_out_window`). **Rule O, the likely figure:**
3.0 to 4.7 us for each dispatch that shares a group; for k chains,
(k - 1) x 0.22 to 0.26 ms. **Rule R applies a ratio measured on four
equal prefix sums to emit, sort, reduce, coverage and blend, none of
which is a scan** and all of which do more work an element, and to 2, 3
and 5 chains where m1 ran 4. It is generous on both counts.

Present path, ms [M, `data/pt0b-present/a`, 16 runs; pans from
`data/n3-bench/b`; chains from the tables' `chains` item]:

| Frame | `frame_wall` | Chains | Flush on the GPU | Past the window | Ceiling (R) | Likely (O) |
|---|---|---|---|---|---|---|
| Tiger, both sizes, zoom and crossing | 1.5 to 5.3 | 1 | 0 to 2.4 | 0 to 2.4 | 0 | 0 |
| Any pan (`move`) | 0.8 to 7.7 | 0 | 0 | 0 | 0 | 0 |
| Paris 1280 `bench` zoom | 56.81 | 2 | 7.81 | 0 | 0 | 0 |
| Paris 2048 `bench` zoom | 64.64 | 3 | 12.94 | 0 | 0 | 0 |
| Paris 1280 `bench-second` zoom | 25.24 | 3 | 6.94 | 1.06 | 1.06, 4.2% | 0.44 to 0.52, 2% |
| Paris 2048 `bench-second` zoom | 30.95 | 5 | 9.09 | 2.62 | 1.55, 5.0% | 0.88 to 1.04, 3% |
| Paris 1280 crossing | 19.21 | 3 | 8.83 | 6.25 | 1.50, 7.8% | 0.44 to 0.52, 2.5% |
| Paris 2048 crossing | 23.42 | 5 | 11.67 | 9.46 | 1.98, 8.5% | 0.88 to 1.04, 4% |

- The other candidates: one dispatch a chain, two a pass, 5 us each:
  0.015 ms on Tiger, 0.05 ms on Paris 2048 [I].
- **Per-tile**, rule I [M, `data/pt0b-present/b`; stages from
  `data/pt0m-3`, one staged run]. Chains side by side: Paris 2048
  crossing, 9 chains, 21.4 ms of raster stages: ceiling 3.6 ms (11% of
  31.97), likely 0.6; its `bench-second`, 5 chains, 11.7 ms: 2.0 ms
  (6.5%), likely 0.3. A beside B: 2.7 and 0.8 ms on those rows, likely
  0.2 and 0.1. Coverage beside keys: at most the keys' 1.8 ms, likely 0.03.
- **Several images: no table.** In design/025's model (0.3 ms of GPU an
  image) rule R at m1's short lengths saves up to 60% of the images'
  time: 0.4, 1.4 and 2.9 ms at 2, 8 and 16 images; rule O, at about 33
  dispatches a render, 0.16, 1.1 and 2.3 ms. A blur's passes are a line.

## 4. Cost and risk
- **Hazards that become ours.** In a concurrent encoder every "after" of
  section 1 needs a barrier. Easy to miss [R]: `positions` and `sums`
  reused by a chain's three scans; `flags` rewritten by
  `raster_run_sums`; `batch_header` between `batch_prefix` and
  `batch_row_words`, joined only by fill scratch; `pt_slots` overwriting
  words `pt_kinds` wrote. Between encoders Metal's tracking stays.
- **How a missing barrier is caught.** Not reliably by pixels: it is a
  race and may pass (m1's planted faults were caught, on short scans).
  The dependable check is design/026's planner: each kernel's reads and
  writes in a table, barriers derived from it, tested in plain Rust with
  no GPU. On the GPU: bytes against `cpu`, the order inside a group
  shuffled, each barrier removed in turn (a pass then proves nothing).
- **What carries to Vulkan.** The table, the planner and the levels:
  Vulkan tracks nothing, so the port needs them anyway. Not the gain: a
  driver may run dispatches one at a time whatever the barriers allow.

## 5. The pick

**Outcome (2026-12-23): dropped at step 1.** At 8 million elements and 4
chains the saving is 99.5 us a repeat, under the line of 100, in three
runs that agree within 1.6 us
([dispatch-cost.md](../spinext/reports/dispatch-cost.md)). What follows is
the pick as it was written before.

**The frame's rasterize chains side by side, on the present path**, the
only candidate over 1 ms on a measured frame. Two steps, the first free:

1. **m1 again, longer and wider** (its own test file, no renderer
   source): the same prefix sums at 8 million elements, and at 2 and 8
   chains. Rule O says the saving stays 36 to 70 us a repeat; rule R
   says about 230 us. **Drop the pick if the saving at 8 million
   elements is under 100 us a repeat.**
2. Only if not dropped: a test hook that encodes k real chains level by
   level, each with its own scratch and keys (F and E2 in one concurrent
   encoder, the sorts as today, R1 in another, R2 and R3 in chain
   order), against serial encoders on Paris 2048 `bench-second`'s five
   chains, 16 runs alternated, bytes equal. **Drop it under 0.5 ms
   saved of the flush's 9.1 ms.** At 1 ms or more a design follows.

## Not established
- The source of the 4.65 us for a nearly empty dispatch: no committed
  table or report was found to hold that figure on checking. Read it as
  unconfirmed; the 0.22 to 0.26 ms a chain does not depend on it.
- Whether the time saved is a fixed cost a dispatch or idle GPU. Apple's
  counter shows the GPU fuller when dispatches overlap (77% to 91% at 2
  million elements, `spinext/reports/independent-dispatches.md`), which
  fits both: a GPU that drains and refills between dispatches is a fixed
  cost.
- Any figure of sections 3 and 5 as a measurement; rule O is read from
  five rows of one kernel. The gain for any kernel that is not a scan.
- Whether two command buffers ever overlap on this GPU (early flushes
  could then overlap as they are). Metal's rules here are from m1's
  report and from memory, unchecked.
- The pieces in each Paris chain at 1280 x 800 and on crossings (0.83 is
  taken for all; a chain a quarter as long doubles the 1280 crossing's
  ceiling); the bands of the measured frames; a chain's split between
  emit, sort and reduce; any timing of a frame with images.
