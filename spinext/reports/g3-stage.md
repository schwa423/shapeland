# g3: design/017's GPU stage (side branch `spinext-017`)

Builder's report for step g3 (`spinext/steps/g3.md`): `flat.metal`, the
arena, the scan's offset variant, the clamps and `RC_OVERFLOW`,
`flat_scan_params`, the `testing` hooks and `bench_flat_fills`. Not g4's
`FlatRenderer` impl, flat queue, report reading or fallbacks.

## What was built, by file

- `spinext-metal/src/flat.metal` (new): `flat_transform`, `flat_expand`.
- `spinext-metal/src/flat.rs` (new, macOS): `FlatPipelines` (compiled in
  `Kernels::new`, the renderer's start); `flat_scan_params` (asserts both
  words in `RC_LOOP_WORDS..RC_WORDS` and distinct, with its unit tests);
  the arena (`ArenaBook`, the layout and counts, unit-tested on the host;
  `Arena`, its shared buffer); the CPU writer `flat_rows` and
  `flat_chain_fills` (unit-tested equal to the model's `flat_tables` and
  `flat_batch`); `encode_flat_transform`, `encode_flat_items`; the hooks
  `run_flat_stage`, `run_flat_chains`, `force_flat_reserve`, `arena_log`,
  `force_next_flat_id`; `FlatState` on `MetalRenderer`.
- `msl.rs`: `FlatTransformParams`, `FlatExpandParams`, `FLAT_K`,
  `flat_constants()` (the three counts words, not in `KERNEL_CONSTANTS`,
  whose length a layout test pins), `flat_declarations()` (the MSL
  `FlatRow` with `static_assert`s of size 80, alignment and offsets from
  Rust's `offset_of!`, so the twin's layout is compared at compile time).
- `rasterize.metal`: `walk` gains `cap` (a key write at or past it is
  skipped); `raster_count`/`raster_emit` pass `NO_CAP` (2^32 − 1);
  `batch_emit` passes `pieces_cap`, and its thread 0 clamps `RC_KEYS` to
  `pieces_cap` and sets bit 0 of `RC_OVERFLOW` only when it clamps;
  `batch_heads` runs to min(`RC_KEYS`, `pieces_cap`). `raster.rs` puts
  `flat_constants()` before the source.
- `batch.rs`: `scan_into` (the offset variant: `values` as an `Arg`, sums
  and positions given); `encode_emit_into` and `encode_sort_reduce_into`
  on given scratch and keys, which the existing functions call with the
  same encoding; `scratch_bytes`.
- `kernels.rs`: `Plain` for `FlatRow` and the two parameter structs;
  `Kernels::flat`.
- `renderer.rs`: the hooks wired; the loop-input hook's doc now says
  `RC_LOOP_WORDS`. `bound_overflows` stays a skeleton (the reading is g4).
- `spinext-timing`: `bench_flat_fills` (`flat_bounds.rs`) through
  `flat_bench::load` and a new `whole_fills` helper.
- Tests: the `#[ignore = "g3"]` lines removed (6 + 1 + 5), nothing else.

## The arena as built

Shared buffer of `u32` words; per path its kept points then one end per
kept subpath; n = 0 takes no words. Upload validates (`validate_flat`),
appends at the end with `write_at`, never waits or commits. Growth: when
the path does not fit, capacity (at least 2^16 words) doubles until it
does; a new buffer receives the old used words verbatim by a CPU copy
(bases unchanged). Release marks dead, live → holes. Compaction (due when
holes > live; called by g4's flush): records live or named by a queued
fill kept in base order, copied into a new buffer of the same capacity,
bases rewritten, holes = words of the dead kept ones; counted. Not yet
reachable from the renderer (g4); covered by `ArenaBook` unit tests.

## The hooks

`run_flat_stage`: validates every pair (panics before any buffer),
uploads to a fresh arena sized exactly + 64 guard words, writes the rows
with `flat_rows` under the forced reserve, one command buffer: transform,
then per chain scan (offset variant) and expand; every buffer shared,
cleared, 64 guard words, checked (panics if changed). Counts rows at a
256-byte stride. `run_flat_chains`: also asserts each chain's Σ P ≤ 2^21,
then per chain its twenty dispatches and sort in a command buffer of its
own on exact-sized guarded scratch, keys and pool (piece and item bounds
taken as at least 1, as the kernels' caps are), reading the counts row
and sorted keys after each.

## wip commits

1. `3fa58ab` everything above, before the first GPU run.
2. `3380453`, `a54d8e6`, `9d82ffb`, `ba30cff`: flat.metal mutations M1 to
   M4 (each restoring the previous), each committed before its run.
3. `779bc3a` flat.metal restored, byte-equal to the audited version.

## Loop audit

Read top to bottom before the first GPU run (version 1). "CPU" = a value
the CPU wrote (a parameter, a table row, or a counts word the CPU set).
Each count `c` written as a clamp's upper end is used as max(c, 1) - 1.

### flat.metal: flat_transform (one thread per dense segment g)

| Item | Bound / clamp | CPU-written value |
|---|---|---|
| thread g | returns if g >= p.segments | FlatTransformParams::segments = Σ n |
| loop: row search | step < 32 && hi - lo > 1, hi starts at p.rows | p.rows; 32 constant |
| read rows[mid] | mid in [lo, hi), hi <= p.rows | rows buffer holds p.rows rows |
| read rows[f] | f = min(lo, max(p.rows,1) - 1) (second guard, model's place) | p.rows; buffer >= 1 row + guard |
| l | min(g - dense_base, max(row.segments,1) - 1) | row.segments (CPU row) |
| loop: subpath search | step < 32 && slo < shi, shi starts at row.subpaths | row.subpaths; 32 constant |
| read arena[ends_base + mid] | min(., last_word), last_word = max(p.arena_words,1) - 1 | p.arena_words = arena's used words <= capacity |
| sub | min(slo, max(row.subpaths,1) - 1) | row.subpaths |
| read arena[ends_base + sub - 1], [ends_base + sub] | min(., last_word) | p.arena_words |
| read arena[arena_base + 2l (+1)], [arena_base + 2next (+1)] | min(., last_word) | p.arena_words |
| write segments/fill_index/item_count[out] | out = min(out_base + l, max(p.slots,1) - 1) | p.slots; each buffer holds p.slots (+ guard in the hooks; >= 1 element) |
| `long` products | G6 (validate_placed on every pair before any buffer: hook panics) | the placement |

No other loop. No threadgroup memory, barrier or atomic.

### flat.metal: flat_expand (one thread per item slot of a chain, I = p.items)

| Item | Bound / clamp | CPU-written value |
|---|---|---|
| n | min(rc[RC_FLAT_TOTAL], p.items): kernel-written total clamped before use | FlatExpandParams::items = chain's I |
| thread 0 writes rc[RC_ITEMS], rc[RC_OVERFLOW] | constant words 6 and 10 of the chain's counts row | row bound at its offset, stride 64 words >= RC_WORDS = 11 |
| thread gid | returns if gid >= n | p.items |
| loop: segment search | step < 32 && hi - lo > 1, hi starts at p.segments | p.segments = chain's n; 32 constant |
| read positions[mid] | mid < hi <= p.segments | positions buffer >= longest chain's segments |
| read positions[j] | j = min(lo, max(p.segments,1) - 1) | p.segments |
| write items[gid] | gid < n <= p.items; bound at item_base | items buffer holds last item_base + item_bound >= this chain's item_base + I |

### The flat scan (raster_scan_reduce / _sums / _blocks, unchanged kernels)

Bound through `scan_into` with `flat_scan_params(segments)`:
len_word RC_FLAT_LEN (8), total_word RC_FLAT_TOTAL (9), both asserted in
RC_LOOP_WORDS..RC_WORDS and distinct; cap = the chain's segments.

| Item | Bound / clamp | CPU-written value |
|---|---|---|
| len | min(rc[RC_FLAT_LEN], sp.cap) | rc[RC_FLAT_LEN] and cap both the CPU's n |
| reduce/blocks: values[at + q] | at + q < len; values bound at segment_base | item_count holds slots >= segment_base + n |
| reduce: sums[group]; blocks: starts[group] | group < dispatched blocks = ⌈n / 1024⌉ (>= 1); returns if group·1024 >= len | sums buffer >= that many words |
| scan_sums loop | chunks = ⌈blocks(len) / 1024⌉ | len clamped above |
| positions[at + q] | at + q < len | positions >= longest chain's n |
| rc[len_word], rc[total_word] | constants 8, 9 from flat_scan_params (asserted) | |

### rasterize.metal: walk (changed: `cap`)

| Item | Bound / clamp | CPU-written value |
|---|---|---|
| loop | step < 2·ITEM_CELLS (16) | constant |
| key write keys[at + n] (both places) | only if at + n < cap (the write index itself is tested) | batch_emit: BatchParams::pieces_cap = max(piece bound, 1), keys hold >= that; raster_emit / raster_count: NO_CAP = 2^32 - 1, unchanged behaviour (their keys sized by the fill's own bound) |

### rasterize.metal: batch_emit (changed)

| Item | Bound / clamp | CPU-written value |
|---|---|---|
| thread 0: rc[RC_KEYS] > p.pieces_cap -> rc[RC_KEYS] = cap, rc[RC_OVERFLOW] bit 0 | constant words 0 and 10 | p.pieces_cap; no thread of the dispatch reads RC_KEYS; on a count within the cap nothing is written (byte-equal on valid data) |
| thread gid | returns if gid >= rc[RC_ITEMS] | flat chain: RC_ITEMS written by flat_expand as min(total, I), clamped against the CPU's I when written; prepared chain: CPU-written |
| items[gid], positions[gid] | gid < RC_ITEMS <= I = cell_run_count | items region holds I; positions holds max(P, I) |
| fill_of[item.segment], segments[item.segment] | item.segment = flat_expand's j, clamped to n - 1 | chain's slots from segment_base |
| fills[f] | f = fill_of value = the CPU row's `fill` (< the chain's fills, by the writer), copied by flat_transform | fills table holds the chain's fills |
| key writes | walk's cap (above) | |

Existing unclamped reads (fill_of, fills, segments, positions) are as
before the change: the design adds no clamp to them; on a flat chain each
index traces to a clamped kernel value or a CPU-written word (rows above).

### rasterize.metal: batch_heads (changed)

| Item | Bound / clamp | CPU-written value |
|---|---|---|
| thread gid | returns if gid >= min(rc[RC_KEYS], p.pieces_cap) | p.pieces_cap |
| keys[gid], keys[gid - 1], flags[gid] | gid < cap | keys hold >= cap keys; flags sized from max(P, 1) in the hooks, from a Grown >= 256 bytes in production |

Later chain kernels are unchanged and run within the reserve: the sort's
max_count is the piece bound; run_starts runs to RC_KEYS (clamped by
batch_emit), the run and entry scans to the clamped key count and runs.

### Buffers in the hooks (run_flat_stage, run_flat_chains)

Every buffer shared, cleared, with 64 guard words past its used length
(arena: guard past its used words, capacity exactly used + 64); the
chains' scratch sized as `scratch_bytes` with the piece bound and the item
bound taken as at least 1 (the kernels' caps); keys A and B, the pool's
entries max(P, 1) + guard; rows, headers, state, BatchFill table + guard.
Validation of every pair (validate_flat, validate_placed) before any
buffer; run_flat_chains asserts each chain's Σ P <= 2^21 before any buffer.

Result of the reading: every loop and index covered; nothing to fix.

### Mutation M1 (flat_vertex: the tie term dropped)

`return int(s >> FLAT_K);`: arithmetic on the value only; no index reads
it (the output index is out_base + l). Every loop and clamp unchanged.

### Mutation M2 (the closing segment to the subpath's second point), M1 restored

`next = l + 1 == end ? start + 1 : l + 1`: next feeds only the arena
indices arena_base + 2next (+1), each still clamped to last_word. Loops
and clamps unchanged.

### Mutation M3 (floor for ceiling in the item count), M2 restored

flat_items: `(m + 1) / ITEM_CELLS`: a value written to item_count only;
the scan's length and cap stay the CPU's n and the expand is still
clamped to I. Loops and clamps unchanged.

### Mutation M4 (flat_expand's `first` off by one cell), M3 restored

`first = (gid - positions[j])·ITEM_CELLS + 1`: a value written into the
item only; run_flat_stage runs no chain kernel on it. Loops and clamps
unchanged.

### Restored (M4 undone)

flat.metal byte-equal to the audited version 1 (cmp). The audit of
version 1 above stands.

## Unjudged GPU time of the stage (one read, after a warm-up)

Transform + per chain scan and expand, one command buffer's GPU time,
measured through `run_flat_stage` by temporary code since deleted:

| Input | Segments | Chains | ms |
|---|---|---|---|
| Line (122 fills) | 102,113 | 1 | 0.205 |
| Tiger 1280 × 800, A / B | 69,751 | 1 | 0.147 / 0.148 |
| Tiger 2048², A / B | 96,094 | 1 | 0.181 / 0.182 |
| Paris 1280 × 800, A / B | 1,277,120 | 3 | 1.94 / 1.78 |
| Paris 2048², A / B | 1,447,073 | 5 | 1.87 / 1.22 |

Above design/017's inferred 0.1 to 1 ms on Paris; unjudged.
