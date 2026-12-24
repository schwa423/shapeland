# Fewer dispatches a frame

Part B of `spinext/steps/day-1223.md`, 2026-12-23, on paper: nothing
built or run. [M] measured (a committed table or report), [R] read in
code, [I] inferred here. Every timing is from one Apple GPU (M1 Max);
section 6 says what that assumes.

Terms. A **dispatch** is one kernel launch. An **encoder** (a compute
pass) holds a line of dispatches; a **command buffer** holds encoders. A
**chain** rasterizes a batch of fills; the **passes** are the frame's own
dispatches (place, sort, segment, composite). A **scan** is a prefix sum.
An **indirect** dispatch takes its size from a GPU buffer. **F** is the
fixed cost of one dispatch, the figure part F is measuring; every saving
below is written as a count times F so that its number can be put in.

## Outcome (2026-12-23)

F inside a real frame is about 1.65 us, the low column below; an encoder
boundary costs nothing; an indirect dispatch costs 3.7 us more than a
direct one ([dispatch-cost.md](../spinext/reports/dispatch-cost.md)). So
J1 is not built, J4 saves nothing, and J7 (direct sizes) comes first.

## Summary

- **More than half of a frame's dispatches are the two radix sorts**
  [R]. Tiger: 71 dispatches, 38 of them in sorts; a pan: 21, 13 in the
  sort; Paris 2048 retained zoom: 297, 168 in sorts. Inside the sorts
  two thirds are the scan of the digit table: four dispatches a radix
  pass over a table of a few hundred rows.
- **The pick: the sort's scan in one dispatch** (design/010's step sp2,
  designed, never approved or built). It removes 3 dispatches a radix
  pass: 18 of Tiger's 71, 6 of a pan's 21. Output bytes cannot change:
  the same sort on the same bits.
- **Second, in one small step: three joins that add no GPU work**:
  `place_given` into the place scan, `batch_init` into a later kernel,
  and one encoder a command buffer instead of 7. Tiger: 2 dispatches
  and 6 encoder boundaries.
- **The ranking does not depend on F; how far down the list to go
  does.** Tiger 1280 x 800 full frame, GPU time 1,073 us [M]:

  | F, us a dispatch | Where the value comes from | The pick saves | With the three joins | What to do |
  |---|---|---|---|---|
  | 1.5 (low) | the cost audit's empty dispatch [M, noisy machine] | 21 us, 2% | 35 us, 3% | the joins only, then stop |
  | 4.5 (middle) | m1; one more chain; the stage table [M] | 75 us, 7% | 95 us, 9% | both steps |
  | 9 (high) | one radix pass removed in a frame, its work included [M] | 156 us, 15% | 185 us, 17% | both, and a design for a sort with fewer passes |

  All [I]: counts read in code times F, less added work guessed at 1
  us a radix pass; the joins' encoder part is the audit's figure.
- **Skipping when empty and the CPU for small inputs give nothing on
  Tiger, Paris, Glyph or a pan.** What the CPU knows to be empty is
  already skipped [R]; the rest is known only on the GPU. They matter
  for typing-size frames (design/010's sp3), a different piece of work.
- **Paris gains GPU time, not frame time.** Its chains run under the
  CPU's preparation [M, `research/spinext-overlap.md`]; at the middle F
  the pick saves at most 0.36 ms of 16.1 ms of GPU on Paris 2048
  retained zoom.
- **Not known:** F in a real frame. m1 timed four equal scans alone.
  The measurement that settles it is next.

## 1. The measurement that confirms or kills the fixed-cost reading

**Pad the real Tiger frame with dispatches that do nothing, and read
the slope.** A test hook encodes k extra one-thread dispatches of a
kernel that returns at once, in the frame's own encoders, bytes equal by
construction. Three arms, 16 runs each, alternated, on the harness's
Tiger 1280 x 800 `move` (GPU 530 us [M, `data/n3-bench/b`]) and full
frame rows, `gpu_cb_plain`:

- k = 0: today.
- k = 40, **interleaved**: one after each of the first 40 real
  dispatches.
- k = 40, **appended**: all 40 after the last real dispatch.

Reading it:

- Interleaved slope of 3 us or more a dispatch: **confirmed**. F is
  that slope; the tables below apply as they stand.
- Interleaved slope under 1 us: **killed**. m1's saving was idle GPU put
  to work, not a cost a dispatch; drop sections 4 and 5 but for the
  encoder join (J4) and the direct sizes (J7), which do not rest on F.
- Interleaved well above appended: the cost is the drain and refill
  between two wide dispatches, not the launch. Then joins count only
  where both neighbours are wide, and part F's row of nearly empty
  dispatches reads low for a real frame.

Part F's row (many nearly empty dispatches, serial against concurrent,
alone in a command buffer) gives F outside a frame; this gives it
inside one. If only one can be run, run this one: every saving below is
a claim about a frame. About 60 lines, a test hook, no kernel of the
renderer touched.

## 2. What is measured about F today

| Source | What was timed | us a dispatch |
|---|---|---|
| Cost audit, section 3 [M, load 4.8 to 9.5] | 100 one-threadgroup dispatches in one encoder; the same, indirect | 1.5; 4.5 |
| The same audit | 100 encoders of one dispatch each, dependent | 3.4 |
| m1, 16,384 elements [M, `data/m1/timing.txt`] | 12 dispatches, serial: 55.8 us | 4.65 |
| m1, all five lengths [M] | 36 to 56 us saved by overlapping 12 | 3.0 to 4.7 |
| Stage table [M, `reports/s4-metal-performance.md`] | reduce, 14 dispatches, 8,002 pieces: 53.6 us | at most 3.8 |
| One more chain [M, `reports/gpu-transform-experiment.md`] | Tiger, 1 to 2 chains, same fills: +259 us of frame | 4.9 to 5.8 over 45 dispatches |
| sp1 [M, `data/sp1/a`, `b`; my division] | one radix pass fewer (6 dispatches), six frames of 5,183 to 7,647 keys: GPU 49 to 62 us less | 8.1 to 10.4, the pass's work included |

- **Low 1.5, middle 4.5, high 9** are taken from these rows.
- 55.8 / 12 is the "4.65 us for a nearly empty dispatch" whose source
  `research/spinext-overlap.md` could not find [I].
- The audit's kernel is one threadgroup; a renderer dispatch is tens to
  thousands. The gap between 1.5 and 4.5 may be width, the indirect
  size, or the noisy machine: not separated.
- Apple's own guidance, as `research/radix-sort-survey.md` records it
  from the WWDC 2022 talk on compute workloads [V there]: back-to-back
  serial dispatches cost synchronisation and a ramp-up each. It gives
  no figure.

## 3. The count

Read in `spinext-metal` (`batch.rs`, `renderer.rs`, `kernels.rs`) and
`spinext-sort` (`metal.rs`) [R]. Checked against the flush log: 25
dispatches without the sort for one flat chain, 73 for three, 121 for
five [M, `data/g5-flat-gpu`].

| Part | Dispatches | Of which |
|---|---|---|
| Flat stage, a chain | 4, and 1 more in a flush's first chain | `flat_transform`; scan (3); `flat_expand` |
| Emit | 6 | `batch_init`, `raster_count`, scan (3), `batch_emit` |
| Piece sort, P radix passes | 1 + 6P | setup; a pass: count, scan (4), scatter |
| Reduce | 14 | `batch_heads`, scan (3), `raster_run_starts`, `raster_run_sums`, scan (3), `batch_compact`, `batch_prefix`, `batch_header`, `batch_row_words`, `batch_advance` |
| Place | 6 | `place_count`, scan (3), `place_write`, `place_given` |
| Frame sort, P = 2 | 13 | as the piece sort |
| Segment, composite | 2 | one each, an encoder each |

P of the frame sort is 2 at tiles of 16 and 8 on Tiger and Paris [M,
`data/u1-tiles/b`, `sort_passes`]. P of the piece sort is the key's bits
over 8, rounded up: Paris 5 [M, `reports/gpu-levels.md`]; Tiger 4 and
Glyph 3 [I, from `BatchPieceKey::for_batch`: 8 bits for 182 fills and up
to 12 a side; 9 + 6 + 6]. Chains a frame from [M, `data/pt0b-present/a`].

| Frame | Chains | Dispatches | By kind: sort scans / other sort / other scans / one-thread or clear / the rest | Encoders |
|---|---|---|---|---|
| A pan (`move`), any scene | 0 | 21 | 8 / 5 / 3 / 1 / 4 | 4 |
| Glyph, full frame | 1 | 65 | 20 / 12 / 15 / 3 / 15 | 7 |
| Tiger, full frame | 1 | 71 | 24 / 14 / 15 / 3 / 15 | 7 |
| Paris 1280 x 800 `bench` | 2 | 132 | 48 / 27 / 27 / 5 / 25 | 10 |
| Paris 2048 `bench` | 3 | 187 | 68 / 38 / 39 / 7 / 35 | 13 |
| Paris 2048 `bench-second` zoom | 5 | 297 | 108 / 60 / 63 / 11 / 55 | 19 |

- Tiger's 71 is the "about 80" of `research/spinext-overlap.md`; it is
  77 if the piece key needs a fifth pass.
- At the middle F the 71 are 320 us, 30% of Tiger's 1,073 us of GPU
  [I]: the "about a third" of the overlap study.
- A frame in bands adds 21 a band; a frame with new images 1 or 2 and
  an encoder. Neither is in the rows.
- The per-tile path (branch `spinext-pt0`) has no radix sort: about 15
  dispatches a chain and 8 for the frame's keys and blend [I, from the
  table in `research/spinext-overlap.md`; the branch was not read here].

## 4. The candidates

n is the dispatches removed. Saved = n x F less the work added.
"Tiger" is the full frame, "Paris" the 297-dispatch row. J5's n is a
guess at which scans are short [I]; the others are counted [R].

| # | Change | n: pan / Tiger / Paris | Work added [I] | Lines [I] | Risk |
|---|---|---|---|---|---|
| J1 | **The sort's scan in one dispatch** (design/010 sp2): one threadgroup of 256 threads sums each digit's column over the blocks, forms the 256 starts, writes the positions | 6 / 18 / 81 | one thread walks one word a block, twice: 210 blocks on Tiger's piece sort, 2,048 at the sort's capacity. Guess 0 to 2 us a pass on Tiger, 10 to 20 at capacity | 80 MSL, 150 Rust, 200 tests | low to middle: new kernel in the sort crate, checked by its suite against `sort_reference` |
| J2 | **`place_given` into `place_scan_sums`**: its thread 0 already holds the total; it writes the two given words | 1 / 1 / 1 | none | 15 MSL, 30 Rust | low. With no candidates the lone kernel stays (the CPU knows) |
| J3 | **`batch_init` into `batch_heads`**, dispatched for the larger of the piece bound and the fill count | 0 / 1 / 5 | none | 15 MSL, 20 Rust | low: nothing reads the fill scratch before `batch_prefix` [R] |
| J4 | **One encoder a command buffer**: segment and composite into the place encoder; the sorter gains an entry that encodes into a given encoder (it has one inside) | 0 dispatches; 3 / 6 / 13 encoder boundaries | none | 80 Rust | low. Runs with stage markers keep their encoders: Apple GPUs sample at encoder boundaries only [V, `research/metal-profiling.md`] |
| J5 | **Scan in two dispatches below a size**: each block sums the block sums before it and then scans itself; the last block writes the total | 1 / 3 / 1 | about as much again as the third dispatch: under 2 us at 100 blocks, more than F above about 200 [I, from m1's rows] | 60 MSL, 60 Rust | middle: a size chosen on the CPU; the block sums are left unscanned |
| J6 | **`batch_advance` gone**: the pool's cursor kept in two slots, read from one and written to the other by thread 0 of `batch_compact` | 0 / 1 / 5 | none | 40 MSL, 80 Rust | middle: the cursor's layout changes for place, compaction and the CPU's reads. Folding it into a kernel that reads the cursor would be a race |
| J7 | **The sort's indirect sizes made direct**, sized by the CPU's bound, blocks past the count returning at once | 0; 8 / 24 / 108 dispatches made cheaper (half that after J1) | idle threadgroups: the bound is 1.08 of the pieces on Tiger, 1.18 to 1.35 on Paris [M, g0] | 20 MSL, 80 Rust | low. Rests on the audit's 3.0 us more for an indirect dispatch, the least sure figure here |
| J8 | **Wider digits when the bits just miss**: Tiger's piece key of 29 to 32 bits in 3 passes of 10 or 11 bits, not 4 of 8 | 0 / 6 (3 after J1) / 0 | a quarter of the sort's work saved; a scatter into 1,024 or 2,048 places may be slower | a design | middle to high: every sort kernel |
| J9 | **Look-back** (built and tested in the sort crate): 3 + P dispatches a sort | 8 / 26 / 123 | its scatter does more work: 0.81 to 0.84 of the time at 30,000 to 70,000 keys for 28 fewer dispatches [M, design/010] | 10 | reverses design/006's rule that no renderer kernel reads another threadgroup's writes inside a dispatch |
| J10 | **Small sort in one dispatch** (design/010 sp3) | 0 on these frames | | a design | typing-size frames only |
| J11 | **A small chain rasterized on the CPU** and written to the pool | 0 on these frames; a whole chain (49) on a typing step | CPU time, an upload | a design | high: the pool's cursor is known exactly only on the GPU. A CPU route into the pool exists for a fill over the sort's capacity [R, `flat.rs`]; not read further |

**Bytes.** J1, J8 and J9 are a stable sort on the same bits: the sorted
buffer is the same whatever the digit or the path [I, by construction;
each path passes the same suite]. J2, J3 and J6 move a write to another
dispatch; J5 computes the same positions and total; J7 runs the same
threads; J4 encodes the same dispatches in the same order. What does
change is scratch that nothing reads (block sums in J5, the sort's
tables in J1) and the cursor's layout in J6. No change to SPEC,
COUNTERS, conformance checks or goldens.

**Tests.** Each: the GPU suite's bytes against `cpu`, the stage checks
(`gpu_batch`), shader validation on. J1: the sort suite at the block
counts 1, 2, 255, 256, 2,048. J5: lengths of 0, 1, one block, one more,
and the size at which the CPU switches. Tests that pin the dispatch
count change by name (`dispatches_do_not_follow_the_fill_count`, the
frame-log checks); they state the new constants. Timing: the harness's
A/B, 16 runs a side, `gpu_cb_plain`.

**What a timing can show.** The harness tells a ratio from 1 outside
0.98 to 1.02. One dispatch at the middle F is 0.9% of a pan's 530 us and
0.4% of Tiger's frame, so J2, J3 and J4 cannot be established one at a
time: land them as one step, and judge it on the typing and 640 x 400
rows (GPU 180 to 400 us [M, `data/sp1/b`]).

**Skipped when empty.** Already done where the CPU knows: place with no
candidates, a sort with no sorted bits, the image head with no new
image [R]. An empty that only the GPU knows needs a read-back, which
the renderer does not do, or an indirect dispatch of no threadgroups,
whose cost on an Apple GPU is not measured and which the sorter refuses
today [R, `research/gpu-sort-study-findings.md`].

**D-84** holds for every row: a sort's dispatch count stays a constant
of its path and pass count, and a size chosen on the CPU picks between
two constants.

## 5. The ranking

Saved on Tiger's full frame, us [I]: n x F, less 1 us a radix pass for
J1 and 2 us a scan for J5. J4 at the audit's 1.9 us an encoder boundary
and J7 at its 3.0 us are the same in every column: neither is F.

| Rank | Change | F = 1.5 | F = 4.5 | F = 9 | With part F's number |
|---|---|---|---|---|---|
| 1 | J1, the sort's scan | 21 | 75 | 156 | 18 F - 6 |
| 2 | J2 + J3 + J4, one step | 3 + 11 | 9 + 11 | 18 + 11 | 2 F + 6 E |
| 3 | J7, direct sizes (after J1) | 36 | 36 | 36 | 12 I |
| 4 | J5, the short scans | -1.5 | 7.5 | 21 | 3 F - 6 |
| 5 | J6, the cursor | 1.5 | 4.5 | 9 | 1 F |
| 6 | J8, wider digits (after J1) | 4.5 + work | 13.5 + work | 27 + work | 3 F + a quarter of the sort |
| - | J9, look-back | not ranked: a rule to reverse and a slower scatter |

E is the cost of an encoder boundary and I the extra cost of an
indirect dispatch; part F's test can give both with two more rows (k
encoders of one dispatch; k indirect dispatches of one threadgroup).

- **Low F:** do rank 2 because it is nearly free, measure I, and stop.
  J1 is then 2% of Tiger and not worth a new sort kernel.
- **Middle F:** ranks 1 and 2. Tiger 71 to 51 dispatches, about 95 us
  of 1,073 (9%); a pan 21 to 14, about 35 us of 530 (7%). J5 and J6
  after, if a timing can still see them.
- **High F:** ranks 1, 2, 4 and 5, and J8 gets a design: at 9 us a
  dispatch the sort's remaining 20 dispatches on Tiger are the largest
  line left.
- J7 moves from third to first if the audit's 3.0 us is confirmed and F
  is low; it is the one row that F says nothing about.

Other frames at the middle F, ranks 1 and 2 [I]: Glyph 65 to 48; Paris
2048 `bench-second` 297 to 210, about 0.39 ms of 16.1 ms of GPU, and J1
there only if its one threadgroup is fast at 2,048 blocks, which is not
known: below that the CPU's bound picks today's scan for the chains and
J1 saves 6, not 81.

## 6. What assumes Metal or an Apple GPU (D-103)

- **F itself.** Every figure is one M1 Max. On Vulkan a driver may
  charge nothing a dispatch or far more; the joins remove work on any
  GPU and add none but J1 and J5, which trade dispatches for one
  threadgroup's time.
- **A serial encoder runs its dispatches in order, each seeing the
  writes before it.** All of today's code and J2 to J6 rest on it. No
  quotation of Apple's documentation for it was found in this
  repository: **unconfirmed here**, relied on since S4 and never seen
  to fail [R, `kernels.rs`; `reports/waits-audit.md`].
- **Dispatches of one encoder cost less than encoders** (J4): the
  audit's 3.4 against 1.5 us only. Unconfirmed by Apple's text.
- **256 threads a threadgroup** (J1, J5): within Apple's 1,024 [V,
  `research/radix-sort-survey.md`, feature set tables]. Vulkan
  guarantees 128; design/026 notes the same limit.
- **A threadgroup barrier orders threadgroup memory inside one
  threadgroup** (J1, J5): as today's scan uses it [R, `scan.metal`].
  Neither needs device memory ordered inside a dispatch.
- **An indirect dispatch costs more than a direct one** (J7): the
  audit's row only.

## Not known

- F in a frame, E and I: section 1 and part F.
- The time of J1's kernel at any block count, and of J5's third
  dispatch: guesses here. design/010 planned a bench step (sp2-h) that
  was never run.
- Tiger's and Glyph's piece-sort passes as logged: inferred from the
  key's widths, no committed table holds them.
- Whether Paris frames are drawn in one band at 2048 with tiles of 16.
- The candidates a Tiger pan places, so which of its scans are short.
- Whether design/010's reasons for deferring sp2 ("after the flattening
  design") still stand: flattening is built (design/017).
