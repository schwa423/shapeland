# Audit: waits, guards and state updates of spinext-metal

Read at HEAD fdfd09c (branch spinext; the audited sources did not change
after a78c411). Read-only: nothing built, nothing run. Paths are relative to
`spinext/crates/spinext-metal/src` unless they start with `tests/`,
`design/` or `spinext-sort/`. `R:` is `renderer.rs`, `B:` is `batch.rs`.

## 0. Result in short

- No second fault of the kind of a78c411 was found: on every path a public
  call can take, each CPU write and each CPU read of shared memory is behind
  a wait or a run-time test that is on in release builds, or it touches a
  buffer no command buffer can still use (fresh, or appended past the end).
- One state fault is plausible but outside the normal contract (P1): a panic
  inside `render_stages` after the joined flush was encoded and before the
  frame's command buffer is committed leaves pool slots Held, never written
  and never given a value. If the caller catches the panic and keeps the
  renderer, a later `raster_value` reads a header the GPU never wrote, with
  no check in release.
- Four checks that guard pixels or a race are debug-only: R:1974, R:3116,
  B:1237, B:1345. All are O(1) per flush, per render or per read.
- Waits no GPU test would miss: the frame slot's reclaim wait (admitted in
  `tests/gpu_frame_cost.rs:70`), the early guard's test of a busy early set
  and of a compaction that would wait (model only, as design/019 says), and
  several for which no mutation is recorded (section 6).

## 1. CPU-visible buffers

"Value" is the timeline value the CPU must see completed. "Guard" is the
code that makes it so.

| Buffer | CPU writes | CPU reads | GPU use | Value | Guard (file:line) | Rule |
|---|---|---|---|---|---|---|
| Frame slot tables (`FrameSlot`, `Persistent` items, tables, damage, pass buffers, ranges) | `issue` (R:3060-3359) | none | read by the frame's passes | `busy_until` of the slot | `free_frame_slot` R:2851-2862 -> `FrameSlot::reclaim` R:533-561 waits `busy_until`; check R:3116 is debug-only | 014 I2 |
| Frame slot counts and error words | none | `reclaim` if `unread` (R:533-561); `InPlace::wait` (R:1017-1131) only if the generation is unchanged; `render_stages` after `wait_all` (R:3041-3042) | written by composite | the render's value | waits named; generation test | 014 I3, Q on error words |
| Probe sample buffer per frame slot | none | `Probe::take`, reclaim (R:5601-5896) | written by the frame | the render's value | status test in `take`; entries closed at reclaim before reuse | 014 (probe) |
| Target buffer | zeroed when made (`target_buffer` R:2866, fresh) | `copy_damaged` R:3497 after `wait_all` R:3041; `InPlace::pixels` waits earlier renders, own value and every writer | written by composite | every writer's value (`writers` list, R:3008-3013) | R:3041, R:1017-1131 | 014 I3 |
| Staging sets 0, 1 (`Tables`: segments, fill_of, cell_runs, fills, rc) | `write_tables` R:2080, `write_flat_tables` R:2156 | rc words: `read_flat_words` R:2690 | read (rc also written) by the chains | `staging_busy_until[set]`, set in `on_commit` R:2672-2682 | `take_staging_set` R:2062-2075 (`choose_staging_set` R:866-878, wait at R:2069); check R:1974 debug-only | 014 I2, I7 |
| Early sets 2..5 | same functions | same | same | `staging_busy_until[STAGING_SETS+k]` | `early_guard` R:1846 (one poll, no wait; flush not made if busy); check R:1974 debug-only | 019 I9, I10 |
| Flat rows table per set (`flat.rows[set]`) | `write_flat_tables` R:2169-2181 | none | read by flat chains | the set's busy-until | the set's guard | 017 (tables under the staging value), 014 I2 |
| Flat `RC_OVERFLOW` words (`flat.unread[set]`) | zeroed with rc at R:2206-2208 | `read_flat_words` R:2690-2709 only when `value <= completed`; called from `poll_flushes` R:2752, `sync_pool` R:2731, `raster_value` R:3686, `Drop` R:3921 | written by flat chains | `UnreadWords.value` (given in `on_commit` R:2676-2680) | R:2694-2697; real `assert!` R:2212 that a set is not rewritten unread | 017 Reporting |
| Compaction table (`pool.table`) | `encode_compact` B:1591 | none | read by `pool_compact` | `table_busy_until` (B:1214) | `settle_for_compaction` R:2781-2786; real `assert!` B:1585-1590 | 014 I2 (the a78c411 fix) |
| Pool headers, rows, entries | `cpu_add` B:1627-1650 (below the GPU rasterize stage only) | `learn` B:1344-1372, `raster` B:1692-1703, `read_all` B:1709 | written by chains, chunked fills, growth, compaction | per slot `ready_at`, `layout_at` | `learn`: run-time tests B:1353 (slot kept) ; `raster`: `raster_value` waits `pool.ready_at` = max(ready-at, layout) R:3679-3683, B:1322; `read_all`: `wait_flushes`/`sync_pool` in the hooks; `cpu_add`: `add_on_cpu` R:1717-1743 waits all; `debug_check_read` B:1237 debug-only | 014 I3 |
| Pool state (`PoolState`) | `cpu_add` B:1643 | `learn` B:1371-1373 only if `!exact && last_writer <= completed`; `read_all` B:1711 | written by every pool writer | `last_writer` (B:1217-1219) | B:1371 (run-time) | 014 I3 |
| Pool spare buffers (compaction) | none | none | written by the next compaction, read by earlier frames still in flight | queue order | swap at B:1620-1630; no CPU access | none needed |
| Pool buffers replaced by `encode_grow` | none | none after the swap | GPU copy old -> new | `layout_at` (uncommitted.layout) | reads go to the new buffers under `layout_at` | 014 I3 (layout value) |
| Flat arena | `Arena::upload` appends past `book.end`; growth and `compact` make a new buffer and copy on the CPU (flat.rs 225-625) | `Arena::path`, `copy_words` (CPU-written words only) | read only | none: words below the end are never rewritten in place | by construction | 017 arena rules |
| Sort stage A/B (`SortStage` R:324-430), `load` | only below `Stages::Place`, after `wait_all` | after a wait | sort | unvalued, waited in call | `commit_and_wait` (metal.rs 255-460) | 014 "which command buffers get values" |
| `PieceKeys` A/B (raster.rs 192-262) | none | none | GPU only, replaced on growth | queue order | none needed | - |
| Chunked fill scratch and rc (raster.rs 880-1250) | fresh buffers per call | `read_word(rc, RC_ENTRIES)` after each intermediate `commit_and_wait` | written by the chunk | unvalued, waited | raster.rs 880-1250 | 014 (waited buffers need no value) |
| `ChainScratch`, `FlatScratch` | none (private storage) | none | GPU only | queue order | - | - |
| Kernel parameters | `Arg::Bytes` (setBytes copies at encode) | - | - | none | - | - |
| `kernels.upload` buffers | fresh shared buffer per call | - | read | none | kernels.rs 150-200 | - |
| Hooks (`batch_hooks.rs`, `flat.rs` hooks, `xform_hooks.rs`, `frame_hooks.rs`) | own or fresh buffers | after `commit_and_wait`, or after `flush` + `sync_pool` / `wait_flushes`; `skip_stat` after `wait_all_into` | - | waited in call | batch_hooks.rs 118-330, 760-770; xform_hooks.rs 716-733 | - |
| spinext-sort (`spinext-sort/src/metal.rs`) | none at encode | `counters`/`faults` only on the LookBack path (the renderer uses `Path::Ranking`) and in `metal/testing.rs` after `commit_and_wait` (674-676) | private table, totals, control | queue order | - | - |

Not found anywhere: heaps, untracked hazard mode, `enqueue`, blit
synchronisation, parallel encoders, a second queue in the renderer.

## 2. GPU to GPU order

- One queue per renderer (kernels.rs:541), every command buffer from
  `commandBuffer()` (retained references, tracked resources), every pass a
  serial compute encoder. Order of execution is order of commit.
- Encode order equals commit order for everything that shares scratch (the
  sorter's private buffers, `PieceKeys`, `ChainScratch`): the frame's command
  buffer is created before the flush (R:2941) but nothing is encoded into it
  before the chunked fills' own buffers are committed (R:2296-2326), and the
  chains and then the frame's passes follow in it.
- Command buffers without a value: chunked intermediates, hook runs, the
  bands below `Stages::Place`, `add_on_cpu`'s growth. Each is waited for in
  the call that commits it, so no later value depends on it.
- A chunked fill's first command buffer may hold the compaction and the
  growth (R:2257-2264). It gets no value of its own; `pool.committed` gives
  the fill's last value to layout and table (R:2323-2325, B:1206-1220). That
  value is later than the true one: conservative.
- Things that rely on "completed": none on the GPU side. The spare pool set
  written by compaction N+1 may still be read by frames committed before it;
  the queue orders them.
- Not settled by reading: that Metal's tracking orders a write in a later
  command buffer after reads in an earlier one still running. design/019
  section 3 assumes it; `tests/gpu_early.rs` (reuse, equality) tests it.

## 3. Model against renderer

| Model (`model/timeline.rs`) | Renderer | Difference |
|---|---|---|
| `render`: poll; pick frame slot, wait to reclaim; `encode_flush`; commit; `close_group` | `render_stages` R:2917: poll; flush (settle, set choice) first; frame slot reclaimed inside `issue` | Order of the two waits differs. Both complete before any write. Harmless: only wait counts in logs can differ. |
| `flush`: one wait for `value.unwrap_or(last_writer)`, learn, fold | public `flush()` = `flush_queue(None)` + `sync_pool` (R:2731): one wait per value in `flushes` | More `wait_until` calls, the same final completed. Harmless. |
| `release`: always `learn_complete` + `fold_pending` | R:3654-3668: learns and folds only when `release_learns` (D-81) | Folding is later. Every consumer (`settle_for_compaction`, `raster_value`, `sync_pool`) learns and folds itself, and `encode_compact` asserts nothing is unlearned or pending (B:1553). Harmless. |
| `raster_value`: wait max(ready-at, layout), learn, read | R:3674-3698 the same, plus `read_flat_words` | Same. |
| `encode_compaction`: learn; wait need; learn; fold; cancel if holes <= live; wait table if busy; write | `settle_for_compaction` R:2769-2788 then `encode_compact` B:1546 | Same since a78c411. The table wait uses `completed` from before a possible first wait's re-poll (R:2777), which is current. |
| cancelled compaction still commits a valued command buffer | R:2265 `encoded = compaction_due`, R:2398-2409 | Same by design ("A cancelled compaction"). |
| `choose_set` | `choose_staging_set` R:866-878, `take_staging_set` R:2062 | Same. An unchained flush takes set 0 without writing or marking it (R:1968-1972, R:1996-1998). Harmless: nothing is written. |
| `early_flush` guard: not deferred, k < EARLY_SETS, not held, set free, k == 0 and compaction would wait | `early_guard` R:1831-1856 | Renderer adds `chunked_queued == 0` (a chunked fill waits in call, so no early flush). It tests `settle_value` without learning first: a superset of the model's waits, so it defers at least as often. Harmless. |
| `compaction_would_wait`: settle or table busy | R:1847-1849 | Same. |
| I11: compaction only in a group's first flush | `flush_queue` passes `group.made == 0` (R:1795), `early_flush` passes `k == 0` (R:1817) | Same. |
| events and group log | `Group`, `FlushLog` | Not compared field by field. |
| not modelled | chunked fills, flat rows and unread words, the arena, the probe, hooks, `InPlace` tokens | Covered in sections 1 and 2. |

## 4. Debug-only assertions

No `cfg(debug_assertions)` in either crate.

| Place | Checks | Kind | Make `assert!`? | Cost |
|---|---|---|---|---|
| R:1974 | staging or early set free when written (I2, I10) | race, wrong rasters | yes | one compare per flush |
| R:3116 | frame slot free when written (I2) | race, wrong pixels | yes | one compare per render |
| B:1237 `debug_check_read` | I3 at `learn` (redundant with B:1353), `raster` B:1697, `read_all` B:1710 | stale read, wrong value | yes | one compare per learned slot, per `raster_value`, per `read_all` |
| B:1345 | `learn` with slots flushed but not yet given a value | read of a header never written (see P1) | yes | one test per `learn` call |
| B:1226 `waited` | no flushed slots when a waited buffer is forgotten | slip; if wrong, slots keep an old ready-at | optional | per hook call |
| R:1700 | new raster id is the table's length | slip | no | per raster |
| R:2130, R:2205 | a chain's row words add up | slip (layout) | no | per chain |
| B:705 | scratch reserved by `encode_emit` | slip | no | per chain |
| B:1306 | `set_entry_bound` on a queued slot | slip | no | per chunked fill |
| model/timeline.rs 1070, 1176; model/flat.rs 213; model/place.rs 359; model/composite.rs 35, 64, 315; model/rasterize.rs 174 | model preconditions | slip (CPU model) | no | - |
| spinext-sort/src/metal.rs 787, 1292, 1518; metal/testing/bounds.rs 79, 83, 109, 110 | sorter bookkeeping | slip | no | per sort |

Already permanent: B:1553 (compaction with unlearned or pending slots),
B:1585 (table I2), R:2212 (flat words rewritten unread), `wait_until` above
issued.

## 5. Suspected faults

### Demonstrated by reading

None beyond a78c411.

### Plausible, not proven

P1. A panic between a joined flush and the frame's commit.
- `render_stages` encodes the flush into the frame's command buffer
  (R:2943). `flush_queue_as` clears the queue (R:2014-2031) and
  `encode_and_commit` marks the chained slots Held and unlearned with no
  value (R:2386, B:1327-1336); `staging_uncommitted` is set (R:1999).
- The value is given only at R:3001 (`on_commit`), after `issue`.
- Between them a panic is possible: `assert_ne!(header, RELEASED)` R:2971
  (reachable through `render_unchecked` only), a tile with more candidates
  than a pass holds (model/packed.rs:297), and inside `issue` the reclaim's
  report of an unread error word (R:533-561, the case of
  `tests/gpu_error_word.rs` reclaim). The command buffer is dropped
  uncommitted.
- If the caller catches the panic and keeps the renderer: the slots'
  `ready_at` is ZERO or the earlier occupant's (B:1275, B:1209). In release
  B:1345 is off, so the next `learn` passes B:1353 and reads headers the GPU
  never wrote; `raster_value` then returns a wrong value without a panic.
- Sequence: `rasterize(A)`; `render_in_place(frame naming A)` panicking at
  one of the three points, under `catch_unwind`; `raster_value(A)`.
- Not settled: whether a validated frame can reach packed.rs:297 at the
  default capacity (2^21 keys, 2^20 instances), and whether a renderer is
  meant to be usable after a panic. The error-word and released-id panics
  need a hook or an internal error first. A real `assert!` at B:1345 turns
  this into a panic.

### Refuted

- `learn` between `flushed` and `committed` on a normal path: no call of
  `learn_complete`, `sync_pool` or `settle_for_compaction` lies between
  R:2943 and R:3001, nor between B `flushed` and `pool.committed` for a
  chunked fill (R:2319-2325).
- A chunked fill's `pool.committed` giving the staging set or the chains'
  slots a too early value: it bypasses `on_commit`, and the chains' slots
  are marked only after the loop (R:2386).
- A compaction in the frame's command buffer valued by a chunked fill: with
  a chunked fill the compaction goes into the fill's first buffer (R:2261).
- A flat set rewritten before its overflow words were read: every set guard
  polls through `poll_flushes`, which reads them; R:2212 asserts it.
- A raster read through a stale mirror after a compaction: the mirror is
  moved at encode (B:1575-1576) and `pool.ready_at` includes `layout_at`.
- Arena compaction reusing a buffer a flush in flight reads: it always
  allocates.
- A pool writer missing from `flushes`: all four commit sites push
  (R:2325, R:2407, R:2957, R:3016).
- A stale `InPlace` reading a reused slot's error word: generation test.
- The probe reading a reused slot's samples: closed at reclaim.

## 6. Tests per wait

| Wait or guard | Test that fails without it |
|---|---|
| Table wait in `settle_for_compaction` R:2781 | `tests/gpu_timeline.rs` `a_second_compaction_waits_for_the_table` (mutation note at 844); plus `assert!` B:1585 |
| Settle wait R:2773-2779 | `tests/gpu_release.rs` `release_pending_at_a_compaction_is_settled_first`, through `assert!` B:1553; no mutation recorded |
| Both staging sets busy, R:2069 | `tests/gpu_staging.rs`, the three-batch case (a wait at least once; pixels); no mutation recorded |
| `raster_value` wait R:3683 | `tests/gpu_batch.rs` `raster_value_flushes_after_a_frame_carrying_a_batch` (its recorded mutation is of older code), `tests/gpu_timeline.rs` ready-at cases; likely, not recorded |
| Layout value in `ready_at` B:1322 | `tests/gpu_timeline.rs` `raster_value_after_a_compaction` |
| `InPlace::pixels` waits | `tests/gpu_in_place_damage.rs:90`, `tests/gpu_frame_cost.rs` in_place/generated |
| `InPlace::wait` generation test, `unread = true`, `skip_stat` wait | `tests/gpu_error_word.rs` 49, 60, 72, 86 |
| `read_flat_words` value test, `poll_flushes` reading | `tests/gpu_flat_bounds.rs` `report_at_render` |
| `Drop` wait | `tests/gpu_flat_bounds.rs` `report_at_drop` |
| `render` `wait_all` before the copy | every pixel test through `render`; no mutation recorded |
| Probe | `tests/gpu_render_times.rs` |

No test would miss:
1. The frame slot's reclaim wait (R:533-561). `tests/gpu_frame_cost.rs:70`
   says so: the older render has finished when a third is encoded. R:3116
   catches it in debug builds only.
2. `early_guard`'s test of a busy early set (R:1846). GPU cases use
   `hold_early_set` (the `early_held` flag); in `no_wait` and `reuse` the set
   is free. Model only (`tests/timeline_early.rs`), as design/019 states.
   R:1974 catches it in debug builds only.
3. `early_guard`'s test of a compaction that would wait (R:1847-1849). Model
   only. Without it the early flush waits (I9 broken), pixels stay right.
4. `learn`'s run-time tests B:1353 and B:1371: no recorded mutation.
5. `add_on_cpu`'s `wait_all`, `SortStage::load` after `wait_all`, the
   chunked intermediates' wait before `read_word`: no recorded mutation.
6. The I2 check for a set chosen as `Free`: nothing but R:1974.

## 7. Not settled

- Metal's cross-command-buffer hazard tracking (section 2).
- P1's reachability from a validated frame and the after-panic contract.
- Read in part only: `xform_hooks.rs`, the hooks in `flat.rs` 840-1215,
  `batch_hooks.rs` 380-755, `spinext-sort/src/metal/testing.rs`; all test
  hooks with their own or fresh buffers as far as read.
- Whether the tests of section 6 without a recorded mutation really fail;
  nothing was run.
