# Rasterize count and emit with bounded work per thread (proposal for a design/007 amendment)

Status: proposal from a design agent, for Josh's approval (D-1). Nothing
in the project was changed. Tags: **[verified]** checked by my own
program against SPEC R3, R23 to R26 as I read them; **[measured]** from
the full-redraw diagnosis (`spinext/PROGRESS.md`, 2026-12-16 16:16, data
in `scratchpad/diag2-out/`); **[inferred]** my estimate, not measured.

## Conclusion

1. Recommend **work items of at most B major-axis cells** (option 4 below; B = 8): the CPU, when it queues a fill, cuts each sloped segment into items of 8 cells along its major axis (rows if |dy| ≥ |dx|, else columns) and writes one 8-byte item record (segment index, first cell); count and emit run one thread per item instead of one per segment.
2. Each thread computes its start state in closed form (one 64-bit division) and walks at most 2·B = 16 pieces; the bound holds for any segment length **[verified]**. The pieces and their order are bit for bit today's, so no existing expectation of the piece or sorted buffers changes **[verified]**.
3. Dispatches stay at 20; one buffer is added (the item table, about 12k × 8 B for the Glyph batch); count and scan run over items instead of segments.
4. Expected: emit about 65 µs worst per batch instead of 2210 µs, count about 8 µs instead of 92 µs, the Glyph flush about 0.5 ms of GPU instead of 2.72 ms; a full-surface diagonal, a full-height vertical edge and a full-width near-horizontal line all stay under the same 65 µs bound **[inferred]**.
5. Rejected: one thread per piece (correct but needs lattice-point counting and two binary searches, more divisions per piece than it saves); per pixel row alone (still unbounded for flat segments); cutting segments into new segments (changes pieces in 64% of cases tested); continuation records from count (count stays serial and unbounded).

## What the fault costs, and what a step costs

- Emit of the Glyph batch: 2210 µs, all of it the longest segment (fill 69: `Segment { x0: 0, y0: 18432, x1: 0, y1: 0 }`, 576 pieces), so about **3.8 µs per piece per thread** **[measured]**. With fill 69 replaced, the flush is 696 µs and emit about 200 µs, which matches the next-longest segments (56 pieces × 3.6 µs) **[measured / derived]**. Line has 4.3× the pieces and the same 2.37 ms emit: the stage's time is the longest segment, not the work.
- Count of the same batch: 92 µs for the same 576 steps, so about **0.16 µs per step** **[measured / derived]**.
- Why they differ **[inferred]**: `walk()` with `emit == false` never uses `xb`, `yb` (they feed only `pack_piece`), so the compiler drops the `rhu` division from count's loop. Emit pays one emulated 64-bit division (`floor_div` in `rhu`) and one 8-byte store per piece. Which of the two dominates the 3.8 µs is not measured (open point 1). The estimates below charge 3.8 µs per piece written and per 64-bit division, 0.16 µs per step without one; they are latency-bound, valid while the batch's threads fit in about one wave (about 12k to 16k threads here; M1 Max holds more than that resident, **[inferred]**).
- Segment statistics of the batch **[measured]**: 11,693 segments (10,837 not horizontal), 41,609 pieces, pieces per segment p50 2, p90 7, p99 22, max 576. Summed over SIMD groups of 32, the longest lane's pieces total 4036 (129,152 lane-steps for 41,609 useful).
- Costs from the audit: about 1.5 µs per dispatch in a pass, 3.4 µs per dependent pass.

## What must stay equal, and does order matter

- R25 fixes each segment's pieces (the cut points in order of parameter, equal parameters once) and says an implementation may find the cut points any way it likes if it produces the same integers. R26 fixes each piece's (px, py, cover, area).
- The raster value is an order-independent integer sum (P1), and reduce sums each run after a stable sort, so **entries, row tables and headers do not depend on emission order**. But the tests compare the emitted buffer and the sorted buffer byte for byte: `model_batch.rs` `emit_is_each_fills_pieces_in_order` (emit equals the single-fill `emit_pieces`, segments in order, pieces in parameter order), `sort_orders_by_fill_row_column`, `each_fill_in_the_pool_equals_the_fill_alone` (`run.pieces`, `run.sorted`), and the GPU stage checks (`stage_check::batch_buffers`: "batch pieces", "sorted batch pieces"; design/006 says the piece buffer after emit is compared "for comparison only"). An option that keeps today's order changes none of these; one that reorders must change the model's emit order and those expectations (the sorted buffer would then differ too, since the sort is stable within a pixel).
- The recommended option keeps the order exactly.

## The arithmetic facts the options rest on

Notation: a segment (x0, y0) → (x1, y1), dy ≠ 0. Its major axis is y when |dy| ≥ |dx|, else x; write u for the major coordinate and v for the minor one. The major lines crossed are U_0 ... U_{M−1} in travel order (multiples of 32 strictly between u0 and u1); they cut the segment into M + 1 **cells**, cell c running from U_{c−1} (or the start) to U_c (or the end).

F1. **A cell holds at most 2 pieces** **[verified]**. Within a cell |Δu| ≤ 32 and |Δv| ≤ |Δu|, so the open v-interval holds at most one minor line; a minor line exactly on U_c is the same lattice point as the major cut (R24, counted once). Checked: no item of B cells ever produced more than 2B pieces (exhaustive and random runs below).

F2. **The state at a major line is closed form** **[verified]**. At U = U_{c−1}, with N = v0·(u1 − U) + v1·(U − u0) and d = |du| (N negated when du < 0), one division gives q = ⌊N / d⌋ and r = N − q·d. Then:
- the cut point is (U, q + [2r ≥ d]), which is R24's rhu(N, du) (and the exact lattice point when it is a tie, since rhu of an integer quotient is that integer);
- the minor lines already consumed (parameter ≤ that of U, ties included) are b = ⌊q / 32⌋ − ⌊v0 / 32⌋ when dv > 0, b = ⌈v0 / 32⌉ − ⌈⌈N / d⌉ / 32⌉ when dv < 0, 0 when dv = 0;
- the major lines consumed are U_0 ... U_{c−1}, so a = c.

So a walk can start at any major line with exactly the state today's serial walk has there (the loop indices a, b and the current point), and from there today's loop body produces the same points.

F3. **Lattice ties make a piece index hard to invert** **[verified for the count]**. The number of cuts is R + C − T, where T is the number of lattice points (both coordinates multiples of 32) strictly inside the segment. T has a closed form: with g = gcd(dx, dy) (binary gcd, no division), (ux, uy) = (dx, dy) / g, the integer points of the segment are P_n = (x0 + n·ux, y0 + n·uy), 0 < n < g; one of ux, uy is odd, its inverse mod 32 (Newton, 4 multiplies) gives the only residue n0 mod 32 that can be a tie, a check of the other coordinate says whether it is one, and T counts n ≡ n0 (mod 32) in (0, g). This count equals the SPEC's count on every segment tested. Locating piece k needs this T restricted to a prefix of the segment, inside a binary search (option 1).

F4. **Cutting a segment into new segments changes the pieces** **[verified]**. Cutting at a major line with the rounded cut point as the shared end point gave different pieces in 153,909 of 239,810 random segments tested (64%) (the halves' lines are not the original line). Cutting at a lattice point of the line (exact in both coordinates) is exact (98,750 of 98,750 tested), but most segments have no such point.

F5. **Division-free stepping is exact** **[verified]**. rhu at successive major lines (and, by symmetry, at successive minor lines) can be stepped: keep the quotient and remainder of (2N + d) / (2d) and add the per-line increment's quotient and remainder, with one carry. Equal to rhu at every line tested.

### What I checked

`scratchpad/emit-tail/check.py` and `check2.py` (Python 3, `-I`), written from SPEC R3 (rhu), R23 to R26 as quoted in SPEC.md, not from project code. The reference (`ref_points`) is R24/R25 literally: every row and column cut with an exact `Fraction` parameter, sorted, equal parameters merged, start and end added. Against it:

- **Items** (F1, F2): every segment cut into items of B cells, each walked from F2's closed-form start; the concatenation must equal the reference's points exactly (same points, same order), consecutive items must share their boundary point, each item must have 1 to 2B pieces. B = 1, 2, 3 exhaustively over (x0, y0) ∈ [0, 32)² and (x1, y1) ∈ [−40, 73)²: 13,075,456 segments (spans up to 3.5 pixels in every direction and slope, all tie and on-line cases in that window). B = 1 and 8 on 300,000 random segments with |coordinates| up to 2^20 (R7) and spans up to 20,000 subpixels: random slopes, near-vertical, near-horizontal, lines through lattice points at slopes 1, 2, 3, 5 and with a half-pixel offset, small random ones. All passed; worst item pieces 5 at B = 3 and 16 at B = 8.
- **Closed count** (F3): equal to the reference's piece count on all of the above.
- **Stepping** (F5): equal to rhu at every major line of all the above, and at every minor line of the lattice set.
- **Splitting** (F4): as stated.

(The random run's output is in `scratchpad/emit-tail/rnd.out`; the exhaustive runs' in `ex0.out` to `ex7.out`.)

Not checked: the Metal code (none written), integer overflow in 64-bit (the products are today's kernel's: |N| < 2^43 under R7), timing.

## Options

### Option 1: one thread per piece (or per block of P pieces)

*Per thread.* Find the segment by binary search of the scanned positions (about 14 dependent loads for 11.7k segments). Then find cut k: the number of distinct cuts with parameter ≤ that of major line a is D(a) = a + (minor lines up to it) − (ties up to it); D is increasing, so binary-search a (about log₂ M probes, each one or two 64-bit divisions for the floors plus the tie count of F3 restricted to n ≤ ⌊g·(U_a − u0)/du⌋), and the same over the minor lines; the cut with D = k is cut k. Then one step of today's loop gives cut k + 1. The SPEC's definition is a merge, so the state to reproduce is (a, b, current point); F2 gives the point once a and b are known, but a and b for a given k need the tie count, which is why count has to know T too.

*Bound.* O(log segments + log pieces): about 14 loads and 20 to 30 divisions per thread.

*Dispatches and buffers.* Unchanged (20): count per segment becomes closed form (F3), scan as now, emit over pieces (grid sized by the bound, threads past the total return). Nothing added, if emit recomputes the tie parameters (else 8 B per segment for (n0, g)).

*Time* **[inferred]**: emit about 25 divisions × 3.8 µs ≈ 95 µs plus the search, over 41.6k threads (one to two waves): 0.1 to 0.2 ms for the batch and for every worst case. Blocks of P = 16 pieces amortize the search (16 steps after it) at about the same total. Count about 5 µs.

*Model and tests.* `segment_pieces` gains `piece_at(s, k)`; `emit_batch` may stay as is (the order is the same). No expectation changes; new tests for `piece_at` against the walk.

*Why not.* It is correct and keeps order, but the per-thread work is larger than the per-piece work it replaces, and the lattice-tie arithmetic (gcd, inverse mod 32, prefix counts) is new code in the kernel with its own corner cases (vertical segments, dx = 0, g = 1). Option 4 needs none of it.

### Option 2: one thread per (segment, pixel row)

*Is a row independent?* Yes **[verified as part of F2]**: the row's first point is the row cut (direct rhu from the end points) and the column lines already consumed are a closed-form floor. The row's pieces are then a walk over the columns it crosses.

*Bound.* 1 + the columns crossed within the row: up to the surface width for a near-horizontal segment, so unbounded. Taking the major axis per segment (rows or columns, by slope) bounds it at 2 pieces per cell (F1); that is option 4 with B = 1.

*Positions.* A cell's first piece is at the segment's position plus D(cell), which needs F3's tie count, or else per-cell counts and a second scan over cells (about as long as the piece count), with a binary search from thread to segment. Option 4 gets the same bound with a CPU-built item table and no second scan.

*Why not alone.* Unbounded on flat segments; with the major axis it becomes option 4 at B = 1, whose item table is about as long as the pieces.

### Option 3: cut long segments on the CPU

*Into new segments.* Not exact (F4): a cut's rounded point moves the line, and the halves' cut points differ. Exact only at lattice points on the line, which most segments do not have.

*Sub-segment records carrying the original end points.* Exact, and this is what option 4 does, with the record naming the original segment by index instead of copying its end points (8 B per item instead of 16 + 8). The cut must fall on a grid line of one axis so that the start state is closed form (F2); a cut at an arbitrary piece index needs F3 (option 1).

### Option 4 (recommended): items of at most B major cells, built by the CPU

*Records.* For each queued segment that is not horizontal, the CPU computes its major axis (|dy| ≥ |dx| means y) and its cells M + 1 = 1 + the major lines strictly between its end points (the same `lines_between` it already computes for the piece bound), and appends ⌈(M + 1) / B⌉ items `BatchItem { segment: u32, first: u32 }` with first = 0, B, 2B, .... Horizontal segments get no item (R23). The table goes in a persistent staging buffer next to the segments and the fill words, grown by doubling (rule 3); its length is known on the CPU, so it sizes the count and emit grids (rule 5).

*Count, per item.* Read the item and its segment; c0 = first, c1 = min(c0 + B, M + 1). If c0 = 0 the state is (a, b) = (0, 0); otherwise compute b by F2 (one 64-bit division) and set a = c0. Run today's loop (comparison by products, no division) until the major index reaches c1, or to the end for the last item, counting. Write the count at the item's index. At most 2B steps.

*Scan.* As today, over the items' counts (length word = item count instead of segment count).

*Emit, per item.* Same start, plus the start point from F2 (same division). Today's loop, writing each piece at the item's position + n with the fill read through `fill_of[item.segment]`; the last item writes the final piece to (x1, y1). At most 2B pieces and 2B rhu divisions, or none per step with F5.

*Bound.* Per thread: 1 division + at most 2B steps (count), 1 + 2B divisions and at most 2B stores (emit); B = 8 gives 16. Independent of segment length and surface size **[verified bound]**.

*Order.* Items are in segment order and each item's pieces in parameter order, so the scan puts every piece exactly where today's per-segment emit puts it: the emitted buffer, the sorted buffer and the pool are byte for byte today's **[verified for the pieces; the buffers follow]**.

*Dispatches.* 20, unchanged: the same count, the 3 scan kernels, emit, with item-sized grids. No indirect dispatch.

*Buffers.* Added: the item table (8 B per item). Changed: the counts and positions buffers hold one word per item instead of per segment. `fill_of` and the segments unchanged. Upload for the Glyph batch: items ≤ Σ⌈pieces / B⌉ ≤ 10,837 + 41,609 / 8 ≈ 16k, most segments having 1 item (p90 7 pieces), so about 12k items, about 95 KB more on top of 246 KB **[inferred]**. CPU: one more push per item in the pass that already appends segments; tens of µs at most **[inferred]**.

*Expected GPU time* **[inferred]**, at 3.8 µs per piece written or division, 0.16 µs per step without one, 1.5 µs per dispatch:

| Case | Today: emit / count | Items, B = 8: emit / count | With F5 stepping (B = 8) |
|---|---|---|---|
| Glyph batch (385 fills, 11,693 segments, 41,609 pieces) | 2210 / 92 µs | ≤ 65 / ≈ 8 µs | ≈ 20 / ≈ 8 µs |
| Full-height vertical edge, 800 rows (1280 × 800) | 3.0 ms / 0.13 ms | ≤ 34 µs (100 items of 8 pieces) / ≈ 5 µs | ≈ 12 µs |
| Full-surface diagonal 1280 × 800 (2079 pieces) | 7.9 ms / 0.33 ms | ≤ 65 µs (160 items of ≤ 13 pieces) / ≈ 6 µs | ≈ 20 µs |
| Full-width near-horizontal line (≈ 1280 pieces) | 4.9 ms / 0.2 ms | ≤ 34 µs (160 items of ≈ 8) / ≈ 5 µs | ≈ 12 µs |
| A segment at R7's extreme (2^16 pixels) | ≈ 0.25 to 0.5 s / 10 to 20 ms | ≤ 65 µs (8192 items) / ≈ 6 µs | ≈ 20 µs |

Glyph flush GPU: count 92 + scan 16 + sort 237 + reduce 148 + compaction 4.5 + emit 2210 = 2722 µs today **[measured]**; with items about 420 + 65 + 8 ≈ **0.5 ms** (0.45 ms with F5), inside design/007's expected 0.3 to 0.6 ms **[inferred]**. When a frame's items exceed one wave, the stage's time follows the total pieces, which the rules allow; it no longer follows one segment.

B is a constant in `layout.rs` (generated into the MSL header); B = 4 halves the emit bound (≈ 34 µs) for up to about 21k items, B = 16 doubles it (≈ 125 µs) for fewer. With F5, B = 16 or 32 costs about what B = 8 costs without it.

*Model changes.*
- `layout.rs`: `BatchItem { segment, first }` with its layout, and `ITEM_CELLS` (B). `BatchPiece`, `BatchPieceKey` unchanged.
- `model/rasterize.rs`: `segment_pieces` gets an item form, `item_pieces(s, first, cells, emit)`, which starts from F2's state and walks the item; `segment_pieces` stays (whole segment) and is what the item form is tested against. `emit_pieces` (single fill) may stay as is.
- `model/batch.rs`: `Batch` gains `items`; `batch_tables` builds them; `emit_batch` counts, scans and emits per item. `sort_batch`, `reduce_batch` unchanged.
- Kernels: `walk()` takes a start state and an end major index; `raster_count`, `batch_emit` (and `raster_emit`) read an item. `RC_SEGMENTS` becomes the item count.

*Tests.*
- Unchanged expectations: every comparison of emitted pieces, sorted pieces, pool entries, row words, headers, raster values (`model_batch.rs`, `gpu_batch.rs`, `stage_check`).
- Changed: `tables_hold_each_fills_bound` also checks the item table; `stage_check::batch_buffers` adds a "batch items" buffer (and a field function), so the GPU stage check compares it like "fill of segment".
- New: a model test that items' pieces concatenate to `segment_pieces` (a port of `check.py`'s exhaustive window, B = 1, 2, 3, and long segments at B = ITEM_CELLS), with a mutation such as taking b with ⌊·⌋ instead of ⌈·⌉ for dv < 0; a stage-check batch holding a full-height vertical edge, a full-surface diagonal, a near-horizontal line and a diagonal through lattice points, so items start on ties on the GPU; and a timing assertion in the frame-cost check that the Glyph flush's emit is under a fixed bound (for example 150 µs).

*The per-fill path and the chunked path.* `raster_count` and `raster_emit` share `walk()`; they take items the same way (the chunked path builds its chunk's items on the CPU). The chunked path for one fill over the piece capacity is **not** affected and cannot be dropped: it exists for buffer capacity (2^21 pieces), not thread time, and a fill can exceed the capacity with any segment lengths. Chunks may stay cut at segment boundaries (one segment has at most about 2^17 pieces under R7), or at item boundaries if finer chunks are ever wanted.

*Trade-offs.* An extra CPU-written table (about 8 B per segment) and a CPU step per item, against design/007's "one copy of the segments". A GPU-only variant avoids the table: count per segment writes ⌈(M + 1) / B⌉ (closed form), a scan gives item starts, a second count per item finds its segment by binary search (about 14 loads), then the piece scan and emit as above: about 4 more dispatches (≈ 6 µs plus the search), no upload. I would take the CPU table first, since the CPU already touches each segment when it queues it.

### Option 5: continuation records from count (cap of 16 or 32 pieces per thread)

Count walks each segment and writes a record every 16 or 32 pieces (the loop state a, b, point), a scan over records, emit per record. Emit is bounded, but count still walks each segment serially: at 0.16 µs per step, 0.33 ms for a 1280 × 800 diagonal and 10 to 20 ms at R7's extreme, so the stage still follows one segment, at a lower rate. It also needs a record buffer sized by a bound and another scan. F2 makes the serial count unnecessary, so this is dominated by option 4.

### Complement: division-free stepping (F5), with or without items

F5 removes the per-piece division from emit's loop. Alone, it leaves the tail unbounded (if the division is most of the 3.8 µs, emit would fall to roughly count's 0.16 µs per step, about 0.1 ms for fill 69, and 0.3 ms for a 1280 × 800 diagonal), so it does not satisfy the rule by itself. With items it is a second, separable step: it cuts the per-item time about 3×, or allows a larger B. It is worth taking only after open point 1 shows the division is the cost.

## Open points

1. **What the 3.8 µs per piece is.** Division (dead in count) or the store. A one-off measurement: emit with the store but `rhu` replaced by a constant, and count with `rhu` kept live. This decides whether F5 is worth doing and which B to pick; it does not change the recommendation.
2. **B.** 8 is proposed; 4 or 16 are equally correct. Measure emit at 4, 8, 16 on Glyph and Line.
3. **Occupancy.** The estimates assume the batch's ~12k item threads run in about one wave, latency-bound; the 64-bit loop's register use decides that. The timing step should report emit's time against item count.
4. **Upload.** About 95 KB more per Glyph flush. If that shows in the CPU time, the GPU-only variant above (4 more dispatches) removes it.
5. **Rules wording.** design/007's "Count and emit run one thread per segment" becomes "one thread per item of at most B cells of a segment's major axis"; the rule that no stage's time follows one item's size then holds for rasterize.
