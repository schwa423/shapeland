# Loop audit: spinext-timing/src/workloads/d2.metal (d2_accumulate)

CPU-written: every word of D2Params (setBuffer of a shared buffer the CPU fills), and the
tiles/keys/runs/segments buffers (CPU-written, sized tiles/keys/runs/segments).

Loops
1. kk < kn; kn = min(t.key_count, p.keys - k0, p.keys_per_tile), k0 = min(t.key_start, p.keys).
2. clear: c = lid; c < D2_CELLS (272, constant); c += 256.
3. round < rounds; rounds = min(ceil(rn / 256), p.rounds); rn = min(key.run_count, p.runs - r0, p.rounds * 256).
4. walk_add: step < 2 * ITEM_CELLS (16, constant; source line checked by the CPU against ITEM_CELLS).
5. copy: c = lid; c < D2_CELLS (272, constant); c += 256.
6. running sum: c <= lx + 1 && c < D2_COLUMNS (17, constant).

Indices
- tiles[tile]: return unless tile_base <= tile < p.tiles (uniform for the group, before any barrier).
- keys[k0 + kk]: k0 + kk < k0 + kn <= p.keys.
- runs[r0 + r]: tested r < rn <= p.runs - r0.
- segments[run.segment]: tested run.segment < p.segments.
- cover/area[c] in add_piece: tested 0 <= row < 16 and col < 16; c = row*17 + (col < 0 ? 0 : col + 1) <= 271 < 272.
- cover/area in clear and copy, plain_cover/plain_area in copy: c < 272. Running sum (plain_cover, plain_area): ly = (lid >> 4) & 15, base + c <= 255 + 16 = 271; own cell base + lx + 1 <= 271.
- check[(key_index - check_key_base)*256 + lid]: written only when p.check != 0, key_index >= check_key_base and
  key_index - check_key_base < p.check_cap; the CPU sizes the check buffer check_cap * 256 int4
  (timing dispatches bind a 16-byte buffer with check = 0, check_cap = 0).
- out[tile*256 + lid]: tested tile < p.out_tiles; the CPU sizes out as out_tiles * 256 words.
- Divisions: as walk() (d > 0 under R7; dy == 0 returns first). Synthetic segments: dy = 234, dx = 107.

Barriers: four per key inside the key loop, whose bound kn is the same for every thread of the group.
Commit before first run: not made (the brief forbids commits); a copy of d2.metal and d2.rs is in
(scratchpad)/d2/backup/.

Revision 2 (after the first sweep smoke): the running sums read plain copies (plain_cover, plain_area) made after the adds; re-audited above.
Revision 3: the tile origin each key's pieces are compared with is the key's (D2Key x0, y0: its tile less its placement's offset), read with the key; no index or loop changed.

## Follow-up (revision 4): d2_acc<MODE> (d2_accumulate, d2_barriers_only, d2_no_pieces, d2_no_barriers, d2_three), d2_pixel, d2_grouped
Re-read top to bottom. D2Params now 16 words: + max_runs (CPU: most runs of a key), group_keys (CPU: 4 or 8), 3 reserved.
New buffer 7, run_rows (int2 a run, CPU-written, sized p.runs).

d2_acc<MODE>: loops and indices as d2_accumulate above (walk now `walk_into` with a sink, same 16-step bound;
CellSink::add has add_piece's two tests before its index). MODE 1 has only loop 1 (no index besides out).
MODE 2 skips the round loop. MODE 3 drops barriers only (indices unchanged; its sums race but every
index is still in range). MODE 4: one extra clear before the key loop (c < 272) and clears inside the copy loop
(same c < 272); the barrier at the end of each key is dropped (reasoned in the source: the plain copies are
rewritten only after the next key's second barrier).

d2_pixel (no threadgroup memory, no barrier):
- loop kk < kn as loop 1; loop r < rn, rn = min(key.run_count, p.runs - r0, p.max_runs), r0 = min(key.run_start, p.runs).
- run_rows[r0 + r], runs[r0 + r]: r < rn <= p.runs - r0. segments[run.segment]: tested < p.segments.
- walk_into: 16 steps. check/out: as above.

d2_grouped:
- gk = clamp(p.group_keys, 1, D2_G_MAX = 8). key_rounds = ceil(kn / gk), kn <= p.keys_per_tile.
- key-record loop i < D2_G_MAX (constant); keys[k0 + kb + i] only for i < g = min(gk, kn - kb), so index < k0 + kn <= p.keys.
  rn_i = min(key.run_count, p.runs - r0, p.rounds * 256).
- clear: c = lid; c < g * 272 <= 2176 (constant bound D2_G_MAX * 272 = the arrays' size).
- run loop j = lid; j < total; j += 256, total = sum rn_i <= D2_G_MAX * p.rounds * 256: at most D2_G_MAX * p.rounds iterations.
  set search: i + 1 < D2_G_MAX (constant). The search ends at the i with starts[i] <= j < starts[i+1] (or i = 7, where
  j < total = starts[8]), so j - starts[i] < rn_i and runs[rstart[i] + j - starts[i]] < r0_i + rn_i <= p.runs.
  CellSink base gcover + i*272, i < 8, cell < 272: index < 2176.
- sums loop i < D2_G_MAX, break at i >= g; base = i*272 + ly*17, + c (< 17) <= 7*272 + 271 < 2176.
- threadgroup memory 2 * 8 * 272 * 4 = 17,408 bytes (device limit reported in the block's `pipeline` item).
- Barriers: three a round; the round loop bound key_rounds is the same for every thread.
Backup: (scratchpad)/d2/backup2/.

Revision 5: MODE 5 (d2_loads_only): the round loop as MODE 0 (bounds as loop 3; runs[r0 + r] with r < rn; segments[run.segment] tested < p.segments); one atomic add at index (...) % D2_CELLS < 272. Backup refreshed in backup2/.
