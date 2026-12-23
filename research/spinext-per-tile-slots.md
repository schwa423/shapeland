# Per-tile slots: is the zoom loss the slot stage's form, or the approach?

Study pt0s (`spinext/steps/pt0s.md`), 2026-12-23. Reading only: nothing
was built or run. Sources: `spinext/reports/per-tile-zoom.md` and its
tables (`spinext/reports/data/pt0b-present/`, `pt0b-today/`); step
pt0b's scratch report (staged tables: smoke runs of 10 and 15 samples,
not judged); design/023; branch `spinext-pt0` at `157bef5`
(`per_tile.metal`, `renderer/per_tile/`);
`research/spinext-gpu-scaling-followup.md` (FU). Marks: [M] measured,
[C] counted (tables, or the code's text), [I] inferred here. Every GPU
figure is from one Apple GPU.

## Summary

- **The loss on the crossing rows is the form of one stage.** The records
  stage's time fits 1.25 ns a box slot plus 1.15 ns a segment on all 12
  rows within 0.13 ms [I, from M and C]; on Paris 2048 `crossing-back-in`
  the slot part is 14.7 of 15.5 ms. Each box slot costs 304 bytes of
  memory traffic, 256 of them its 16 carries [C].
- **A small change removes most of it** (form F1 below: counts stay a
  box array, carries and kinds move to the slots that have a record):
  about 36 to 40 bytes a box slot, no new pass over segments, frame
  kernels and pans untouched.
- **What would remain, under rule I** [I]: every row at or under 1.03,
  the three losing crossings at 0.81 to 1.03, 0.85 to 1.02 and 0.84 to
  0.92; Paris 2048 `bench-second` 0.93 to 0.98 (not the 0.84 predicted).
- **Under today's rule the path still loses** after F1 on Paris 2048
  `bench-second` (1.08 to 1.14) and Tiger 2048's crossing (1.04 to 1.21)
  [I]: its zoom case rests on rule I.
- **Prediction 6 is not a slot matter:** kept content is 0.23 to 0.39 of
  the pool's capacity; block reservation and doubling make the rest.
- Every range here is inferred; one smoke run can refute the cause.

## 1. What the records stage does, and what the 15.5 ms follows

The stage is count to write, one encoder a chain
(`chains.rs`, `encode_records`) [C]:

| Per | Work |
|---|---|
| box slot (every slot of every fill's vertex box) | `pt_zero` writes 72 B (count, cursor, 16 carries); two scans (counts to offsets, need to ranks) 12 B each; `pt_carry` reads and writes the 16 carries, 128 B, one thread a (tile row, pixel row) looping along the row; `pt_kinds` reads the count and, where it is 0, the 16 carries (68 B), evaluates 16 coverages, writes 8 B; `pt_slots` reads 4 B. **304 B a slot, 256 of them carries.** Scratch 92 B a slot, kept 4 B (the slot word) |
| record (a segment in a tile it crosses) | twice (`pt_count`, `pt_write`): two 64-bit row cuts a tile row, one atomic add a tile; in the count pass up to 16 atomic adds of cover a tile row; in the write pass a 16 B store |
| dispatch | 14 a chain, 16 when it holds prepared and placed fills, plus the flat transform's; nothing grows with items. The present chain: about 45 [I, design/023] |

Least squares over the 12 rows' staged `raster_records` [M, smoke, the
first run and the 15-sample repeat] against `slots` and the timed view's
segments [C, `runs.tsv`]:

- t = 1.25 ns × slots + 1.15 ns × segments + 0.42 ns × placed segments;
  residuals at most 0.13 ms. With segments alone as the second term:
  1.26 and 1.40 ns, residuals at most 0.41 ms. A fourth term, 0.07 ms a
  chain, changes the slot term to 1.20.
- Slot part: Paris 2048 crossing 14.7 of 15.5 ms (94%); `bench-second`
  2.5 of 4.7 (54%); Tiger 2048 `bench-second` 0.18 of 0.37 (48%); Tiger
  2048 crossing 2.6 of 3.0; Paris 1280 crossing 5.0 of 6.3.
- 304 B × 11,708,292 slots = 3.56 GB in 14.7 ms, 243 GB/s [I], over
  half the maker's nominal 400 GB/s for this machine (from memory,
  unchecked). So the stage reads as bound by bytes a slot, not by
  arithmetic; which kernel takes most is not measured.

**One cheap measurement:** in the staged block, commit the by-slot
dispatches (zero, both scans, carry, kinds, slots) and the by-segment
ones (count, write, transform) in command buffers of their own, as
records and coverage already are. No kernel changes. Predicted by-slot
row: 14.1 to 14.8 ms on Paris 2048's crossing, 2.4 to 2.5 on its
`bench-second`, 0.17 to 0.18 on Tiger 2048's. A by-slot row under 80%
of the crossing's 15.5 ms refutes this section.

Weak point: `slots` is counted after the check frames, over the chains
then held; that these are the timed view's alone is inferred. Were the
other view's 2.0 million among them, the term would be about 1.5 ns.

## 2. Forms that visit only tiles that hold something

Slot shares that have bytes [C]: Paris 44% at 1280, 14.8% at 2048 on
`bench` and `bench-second`; crossings 4.8% and 2.9%; Tiger 24%, 11%,
7.8%, 3.3%. How the rest split into solid and empty is counted by the
renderer (`count_slots`) but not written to the tables: **not known**.

**(d) first, since the brief asks: no, boxes are not clipped.** A
raster's box is its fill's vertex box (`tile_box`); the kernels test
only that box. The harness clips a fill on the CPU only when it reaches
past 2^14 px (3 fills on Paris 2048's crossing [C]), to its guard
rectangle G, which is the surface grown by half each way: 65,536 tiles
at 2048 × 2048, 16,000 at 1280 × 800, against 16,384 and 4,000 on the
surface [C]. One fill may hold 2^21 slots.

| Form | Still follows the box | Interior tiles | Dispatches a chain | Kept | Atomics; subgroups | Frame kernels |
|---|---|---|---|---|---|---|
| Today | 304 B a slot | solid: a mark, no bytes; row-uniform: a block each | 14 to 16 | 4 B a slot | adds; none (one `simd_sum` for a statistic) | one read a slot word |
| **F1: counts by box, carries by rank** | 36 to 40 B a slot: a blit clear of counts, the two scans, one pass a tile row that writes the words | the row pass writes solid or empty from the carry after the last edge slot; a run of row-uniform slots shares one block | 17 to 19 | as today | as today (the carry adds move to the write pass, indexed by rank) | unchanged |
| (a) a start and end a tile row | slots outside a row's span go; those between its first and last edge stay at today's cost | as today inside the span | 18 to 20 (a third pass over segments, a scan over rows) | 4 B a span slot, 8 B a row | atomic min and max a row | one more dependent read |
| (b) records compacted and sorted by slot | nothing | runs between sorted edge slots: a mark or one shared block a run | 25 to 30 (a 32-bit radix sort of records) | 8 to 12 B an edge slot, a row index | none new; **but it is a sort**, what the path avoids on a 16-wide GPU | a search within a row |
| (c) hash | a table of twice the record bound | not found: carries need a row's slots in order, so a hash alone is no form | | | compare-and-swap loops | |
| (c') bitmap and rank, F2 | 3 bits a slot (bit, rank a word, entering run a word) | the run after an edge slot, kept in its entry; O(1) through the word's entering run | 20 to 23 (a third pass over segments marks bits) | 3 bits a slot, 8 B an edge slot | atomic or on shared words | 2 to 3 dependent reads a key and pixel |
| (d) box clipped to G | any form's box term, cut to the box inside G | as the form | +0 | less | none | none; a raster then serves pans inside G only |
| (e) 64 × 64 over 16 × 16 | 1/16 of the cells, then 16 slots a touched cell at today's cost; 64 carries a cell | a mark a cell or a slot | about 20 (a third pass over segments) | 4 B a cell, 64 B a touched cell | as today | two dependent reads |

Notes, all [I] unless marked:

- **F1.** `pt_count` keeps its atomic add a slot and drops the carry
  adds; the scans give each slot its record offset and each slot with a
  record its rank; `pt_write` adds each cover to 16 carries of the rank
  of its last column; the carry prefix runs over a tile row's ranks;
  one thread a tile row then walks its slots, writing a block word for
  an edge slot and the current run's mark otherwise. Row-uniform runs
  are flagged an edge slot and ranked by a scan over ranks, so every
  index is fixed (no atomic allocation). If time follows bytes it is
  0.16 ns a slot; taken below as 0.15 to 0.40.
- **The owner's shared full tile** is already there in a stronger form:
  a solid slot is a mark with no byte read [C, `pt_byte`]. The idea's
  use is the row-uniform run (147 and 752 slots on Paris, FU 10).
- **F2** has the least box work and kept memory (7.1 MB against 46.8 MB
  of slot words on Paris 2048's crossing) but pays a third pass over
  segments, 0.4 to 0.9 ns each, so it is slower than today where slots
  are dense (Paris 1280: −0.2 to −1.1 ms staged), and it adds reads to
  the blend, which every pan pays. (e) is the same trade, larger cells.
- **(d)** needs three kernel lines (clamp a row's columns to the box;
  add the cover of a segment left of the box at column 0, which today
  is dropped) and a rule for when a clipped raster ends. At a guard
  remake during a long pan every fill across G's edge is made again,
  not only the oversized ones. What it saves is not known: G is four
  surfaces.
- **(b)** is the published sparse form (sorted tiles, strips, solid
  spans: Vello's sparse strips; its GPU pipeline is (d) with a per-row
  backdrop prefix. Both from memory, unchecked).

## 3. Chains

The cut at 2^20 slots exists because scratch is 92 B a slot: 96 MB a
chain [C]. Paris 2048's crossing holds 11.2 × 2^20 slots in 9 chains,
so some chains are single fills above 2^20 [I]. Under F1 scratch by
slot is 12 B (count, offset, rank): the same memory holds 2^23 slots,
and the piece capacity cuts first, as on the present side, which makes
5 chains of the same fills with 4 early [C]. The closing command buffer
would then hold the frame's passes and one chain, about 4 to 5 ms
against 13.8 now and the present 2.8 [I]. Under (d) alone the count
depends on the slots inside G: not known.

## 4. What would remain, row by row

F1, slot term 1.20 to 1.26 ns now and 0.15 to 0.40 after, so 0.80 to
1.11 ns saved a slot. The share that reaches `frame_wall`: all of it
where the GPU ends the frame (Tiger `bench`, `bench-second` 1280), 0.85
to 1 on crossings, 0.4 to 1 on Paris `bench-second` (the flush is 91%
of its window and 2.2 ms run past it [M]), 0 to 0.2 on Paris `bench`
(the flush hides under preparation). "Now" is the judged ratio to the
present pipeline; today's rule is across the two runs. All ranges [I].

| Row | Slots [C] | Slot term now, ms | Reaches the frame, ms | Rule I: now, then | Today's rule: now, then |
|---|---|---|---|---|---|
| tiger 1280 `bench` | 23,762 | 0.03 | 0.02 to 0.03 | 0.879, 0.87 | 0.95, 0.94 |
| tiger 1280 `bench-second` | 23,762 | 0.03 | 0.02 to 0.03 | 0.821, 0.80 to 0.81 | 0.93, 0.91 |
| tiger 1280 crossing | 333,215 | 0.40 to 0.42 | 0.23 to 0.37 | 0.929, 0.77 to 0.84 | 1.13, 0.97 to 1.03 |
| tiger 2048 `bench` | 143,255 | 0.17 to 0.18 | 0.11 to 0.16 | 0.913, 0.88 to 0.89 | 0.97, 0.93 to 0.94 |
| tiger 2048 `bench-second` | 143,255 | 0.17 to 0.18 | 0.08 to 0.16 | 0.908, 0.86 to 0.88 | 1.01, 0.95 to 0.98 |
| tiger 2048 crossing | 2,088,532 | 2.5 to 2.6 | 1.4 to 2.3 | 1.287, 0.85 to 1.02 | 1.48, 1.04 to 1.21 |
| paris 1280 `bench` | 493,243 | 0.59 to 0.62 | 0 to 0.11 | 0.936, 0.93 to 0.94 | 0.92, 0.92 |
| paris 1280 `bench-second` | 493,256 | 0.59 to 0.62 | 0.16 to 0.55 | 1.015, 0.99 to 1.01 | 1.06, 1.04 to 1.06 |
| paris 1280 crossing | 3,995,864 | 4.8 to 5.0 | 2.7 to 4.4 | 1.066, 0.84 to 0.92 | 1.15, 0.91 to 1.00 |
| paris 2048 `bench` | 2,011,311 | 2.4 to 2.5 | 0 to 0.45 | 0.910, 0.90 to 0.91 | 0.89, 0.89 |
| paris 2048 `bench-second` | 2,011,327 | 2.4 to 2.5 | 0.64 to 2.2 | 0.999, 0.93 to 0.98 | 1.16, 1.08 to 1.14 |
| paris 2048 crossing | 11,708,292 | 14.1 to 14.8 | 8.0 to 13.0 | 1.365, 0.81 to 1.03 | 1.51, 0.96 to 1.17 |

- **Paris 2048 `bench-second`: the slot stage is part of its cause, not
  all.** Half of its records stage is the slot term; with it gone the
  row reads 0.93 to 0.98, not the 0.84 predicted. The rest [C, I]: the
  built path makes whole fills, 298,002 slots with bytes against the
  probe's 209,673 on the surface's grid, and its coverage stage is 6.97
  ms against the probe's 4.45; the keys stage (1.8 ms) was not in the
  probe's sum. The present pipeline pays for whole fills too.
- A check on the crossing: GPU time a frame is 23.6 ms per-tile against
  14.5 present [M]; less 9.4 to 13.0 it is 10.6 to 14.2.
- Paris 1280 `bench-second` stays a tie.
- F1 still grows with box area: a 2^21-slot fill costs 0.3 to 0.8 ms.
  The present pipeline has no such term; (d) or F2 would come next.

## 5. Memory

Content is 4 B a slot plus 256 B a slot with bytes (it sums to the
tables' figure on every row checked) [C].

| Row | Capacity over the pool's | Content over the pool's capacity | Slot words in content | Blocks reserved over used | Capacity over reserved |
|---|---|---|---|---|---|
| Paris 1280 `bench` | 1.42 | 0.39 | 3.4% | 1.23 | 2.96 |
| Paris 1280 crossing | 1.65 | 0.23 | 24% | 3.25 | 2.61 |
| Tiger 2048 crossing | 3.02 | 0.38 | 32% | 4.59 | 2.30 |
| Paris 2048 crossing | 1.03 | 0.24 | 35% | 3.33 | 1.69 |

- The failure is the pool's policy: a chain reserves blocks by a bound
  (1.2 times use for prepared fills, 3.3 to 4.6 for placed ones) and
  keeps the range until its last raster goes; capacity then doubles
  and holds two views.
- Cheapest repair [I]: a chain's blocks are a prefix of its range and
  the count is read back anyway (`read_totals`), so the unused tail can
  go back to the free ranges then. The peak still holds the new
  chains' reservation with the old content. A tighter bound for placed
  fills, or a block base the GPU advances chain by chain, would cut
  the peak; neither is designed.
- No slot form repairs it: slot words are under 9% of capacity on
  these four rows. F1 keeps them; F2 would cut them to about a sixth
  on crossings. Whether prediction 6 would hold after a repair is not
  known: the pool's own content was not recorded.

## 6. Cheaper experiments than building a form

1. **The split of section 1** (staged, about 20 lines in the renderer,
   one smoke run): confirms or refutes the cause.
2. **Counts on the CPU, no GPU:** write `count_slots`' empty and solid
   counts to the tables, and per row the box slots inside G and on the
   surface. With 1.25 ns a slot this prices (a), (d) and (e).
3. **(d) as a probe:** the three kernel lines and a test hook that
   clips boxes to the harness's G; the existing pixel checks apply.
   It lowers slots without a new form, so the crossing rows show
   whether `frame_wall` follows the slots as section 4 says. Smaller
   than F1, but its result is bounded by G being four surfaces.
## Recommendation

Go on, in two steps, with a stop between them. First experiments 1 and
2 (half a day, one smoke run, no kernel change): if the by-slot
dispatches are under 80% of the crossing's records stage, stop and keep
per-tile for pans and one-shot content only. Then form F1 as step pt0e:
the raster part of `per_tile.metal` (about 290 lines) and
`encode_records` (about 190) rewritten, frame kernels untouched, the
chain cut raised to 2^23 slots, the tail of each chain's blocks given
back; judged by the two comparisons of pt0b (about 42 minutes). It must
reach the design's own lines under rule I (no zoom row above 1.03,
Paris 2048 `bench-second` below 1.00) and a staged records stage of at
most 6.5 ms on Paris 2048's crossing; section 4 puts the rows at 0.81
to 1.03, so it may land on the line, and then (d) is the next lever, not
F2. For the present pipeline: it wins every crossing today with no work,
it has no cost that follows a box, and nothing here delays its cheap
improvements. For per-tile: its loss is one stage's form, but its zoom
case then needs rule I as well, since under today's rule F1 leaves two
rows at 1.04 to 1.21.

## Not known

- Any figure of sections 2 to 4 as a measurement; the per-kernel split
  of the slot term; whether the stage is bound by memory traffic.
- Solid against empty among slots without bytes; slots inside G and on
  the surface; so what (a), (d) and (e) would save.
- F1's row pass on long rows (one thread a tile row, up to 2,048 slots).
- Anything on another GPU: contended atomics, F2's shared bitmap
  words, memory traffic on a mobile GPU.
- The varying pixels of a build with one function not inlined
  (`spinext/steps/pt0k.md`): F1 rewrites kernels beside it.
