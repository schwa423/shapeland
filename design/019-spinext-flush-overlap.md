# 019 — Spinext: a frame's rasterize chains committed while its CPU work continues
Status: Draft
Answers: OQ-43. Amends design/007 (Summary item 1, goal 3, rule 1, "The
frame", "Rasterize") and design/014 (I7, Q2 (a)); raises OQ-44, OQ-45.

## Summary

**A `metal` frame commits its rasterize chains as soon as the renderer
holds them, in command buffers of their own: an *early flush* each time
the queue closes a chain (T1), and one at the end of a batch call whose
queue holds a quarter chain or more (T2). An early flush is made only
where it takes no wait; the k-th of a frame writes early staging set k
of four, so for a caller that waits for each frame every outcome is
fixed by its calls, not by GPU timing. No API, no kernel, no `SPEC.md`
rule and nothing in `spinext-core`, `spinext-retain`, `cpu` or `simd`
changes. No raster and no pixel changes; a Paris frame's chains are
today's.**

The renderer first sees a frame's fills in one batch call after all
preparation, and an early flush's own CPU work precedes its commit.
What overlaps is the queueing after the first chain closes, the layer's
commit and the render call's frame tables: about 9 and 16 ms on a Paris
full redraw (1280 × 800, 2048 × 2048), 6 to 8 ms on a retained zoom.
Expected `frame_wall`, build after over build before ("Predictions"):
0.85 to 0.88 and 0.80 to 0.82 (`bench`), 0.78 to 0.82 and 0.83 to 0.87
(`bench-second`). Overlap with preparation, and the rule that then
feeds the GPU, is a later design (Q4, OQ-44).

## Terms

design/007's and design/014's terms (flush, staging set, value, in
flight, learned, fold) are used as defined there.

- **Chain**: a batch of many fills rasterized together by one fixed
  sequence of about 45 dispatches (emit, piece sort, reduce), cut where
  the fills' piece bound would pass 2^21, the sort's capacity. It is
  not one raster: Paris's 50,620 fills make 2 to 5 chains. One more
  chain costs 0.22 to 0.26 ms of GPU and 0.01 ms of CPU whatever it
  holds [M, `spinext/reports/data/g0-chains/{a,b}/summary.tsv`]; a full
  one runs about 5 ms. A flush may hold several chains.
- **Early flush**: `flush_queue(None)` before the frame's render call:
  the whole queue, one command buffer of its own, not waited for.
- **T1**: the fill being queued does not fit the queue's open chain by
  capacity, as `plan_flush` and `cut_flat_chains` will cut it. **T2**:
  the end of `rasterize_all`, `rasterize_placed_all` or
  `rasterize_checked_all` with the queue's bound at least `TAIL_FLOOR`
  = 2^19 pieces (about 1.3 ms of flush).
- **Group**: the early flushes since the last flush that was not early,
  with the flush or render that follows them (the *closing* flush).
- **Early set**: one of `EARLY_SETS` = 4 staging sets only early
  flushes write. **Window** W: the CPU time from the first early commit
  to the frame's commit. **Passes**: the frame's command buffer without
  a flush. **Waiting caller**: one that waits for each frame before it
  queues the next frame's fills (every caller in the tree).
- Marks: [R] read, file:line in `spinext/crates/` at `9a01b3b`; [M]
  measured; [I] inferred. VS, VS2048:
  `spinext/reports/data/vello-scenes{,-2048}/a/summary.tsv`. FS3:
  `research/spinext-gpu-scaling-probe/data/flush-scenes-3/{a,b}/summary.tsv`,
  **preliminary** (one pair of runs, machine busy; a quiet rerun
  follows). pf1, pf3: `spinext/reports/paris-profile-2.md`,
  `second-loop-profile-2.md`. Pairs: 1280 × 800, 2048 × 2048, Paris.

## Context

- [The findings](../research/spinext-gpu-scaling-findings.md) (sections
  1, 3, 6, 7.2 D1): the flush is 70% to 77% of a Paris zoom frame's GPU
  time: F = 10.2 and 22.2 ms in a full redraw, 8.9 and 17.6 ms in a
  retained zoom [M, VS: `gpu_cb_plain` less the move frame's].
- **The GPU is slow after it has idled** [M, FS3]. The same staged
  flush costs 7.1 ms back to back and 14.9 to 17.9 ms after 5 ms or
  more of sleep; after a spin of 20 ms Paris is not yet slower (7.4)
  and Tiger at 2048 × 2048 is (3.7 to 4.1 against 1.5); inside a frame
  the first chain costs about twice its staged time, the last 1.3 to
  1.5 times. The onset under a busy thread is not settled.
- **Two states of one block.** `bench` Paris zoom at 1280 × 800 reads
  `frame_wall` 63.3 to 63.9 (VS, `h1-bench`) and 66.6 to 66.7
  (`q5b-bench`, `h2-bench`), `gpu_cb_plain` 13.0 to 13.1 and 15.6 to
  16.6. So gains are stated against a build's own A side.
- **When the renderer first holds the fills.** The demo's full pass
  requests every fill from the layer, which prepares misses as it goes,
  then makes one commit: `rasterize_all`, or `rasterize_checked_all`
  under the second preparation [R, `spinext-timing/src/demo/frame.rs`
  1182; `spinext-retain/src/layer.rs` 373, 640-696]. The render call
  encodes the flush into the frame's command buffer, then the passes.
- **CPU after preparation**, ms a frame [M shares, pf1 at 1280 × 800;
  pf3]:

| | validation | queueing | layer's commit | flush's CPU in the render | rest of the render |
|---|---|---|---|---|---|
| full redraw | 2.2 | 14.8 | 4.1 | 5.3 (copies 3.45, learn 1.81) | 1.6 |
| retained zoom | 0 to 1.8 | 1.7 | 2.7 | 2.0 + most of 3.25 | about 1 |

## Goals / Non-goals

Goals: the flush's GPU time inside the frame's CPU time wherever the
renderer holds the fills early enough; no wait added for any order of
calls; bytes unchanged (R46); outcomes that tests can pin; no earlier
test edited; rows that stay comparable across the change. Non-goals:
any kernel; the flush's own cost (findings N1, N2, D2); overlap with
preparation (Q4); pipelining; threads; a GPU load (Q5).

## Where the code and the earlier documents disagree

1. **OQ-43 and the findings' D1: chains committed "while later fills
   are prepared".** No fill reaches the renderer until preparation has
   ended, and a flush's CPU work precedes its commit. The findings' 28
   to 34 ms for the retained zoom at 2048 × 2048 is out of reach
   without the layer (Q4).
2. **Findings, Summary 3: with overlap "the flush also runs warm".** The
   first early chain follows 33 to 39 ms with none of the frame's work
   on the GPU, so it starts as today's flush does. What moves is where
   that slow start falls: inside the window.
3. **`renderer.rs` 30-35 and design/014 order GPU work "by commit
   order"**: Metal documents less (section 3). **design/014 rejects a
   third staging set "since frame slots stop at two too"**: that
   reasons about frames in flight, not chains in a frame (section 2).

## Design

### 1. The triggers

**Conclusion: the unit is the existing flush, made at T1 and T2 when
the guard of section 2 holds; otherwise the fills stay queued for the
render, as today.**

- **The tracker.** Each queue keeps its open chain as the plan will cut
  it (`ChainLayout::takes`, `FlatChainPlan::takes`; [R, `renderer.rs`
  668-673, 743-750]). A fill over the capacity is skipped, as the plan
  chunks it; a chain the plan closes by key width triggers nothing; a
  queued fill dropped by `release` (`drop_queued`, 2465) rebuilds the
  tracker from the queue.
- **T1 in `queue_fill`.** The fill's piece bound is known only once
  `queue_walk_segments` has appended its segments to the queue's list
  (1523-1526), which a flush swaps away. So at T1 the fill's segments
  are moved aside, the flush is made, and they are put back as the new
  list's first: one fill's copy per early flush. `place_flat` has its
  bound before it queues. Every entry point queues through these two.
- **T2** runs after a batch call's last fill is queued; a single
  `rasterize` has none. Under the floor the tail joins the frame's.
- **On by default.** A renderer whose piece capacity or key width
  differs from the default (`force_piece_capacity`, `force_piece_bits`)
  makes no early flush unless the new hook `set_early` turns them on:
  every existing test of forced chains keeps the flushes it pins.
- **D-84.** T1 cuts where the plan cuts, so a frame's chains stay
  ⌈bound / 2^21⌉. One more chain per early flush arises only when both
  queues hold fills at it, when a second batch follows a T2, or after a
  drop: none in a Paris zoom frame, whose fills are all flat [M,
  `spinext/reports/data/g0-counts/counts.tsv`].

### 2. The guard, the early sets, and what depends on GPU timing

**Conclusion: the k-th early flush of a group writes early set k. It
is made if k < 4, set k is free, no chunked fill is queued, and, for
k = 0 only, no compaction is due whose settling would wait. Once one is
not made (*deferred*), the rest of the group goes to the render. For a
waiting caller every condition is fixed by its calls.**

- **Compaction: only the first flush made in a group may start one.**
  Later early flushes neither compact nor are deferred for one, and
  the closing flush compacts only if no early flush was made. So a
  release anywhere inside a group, which can make a compaction due at
  once (section 5), changes nothing until the next group.
- **Why fixed.** A wait for a frame's value blocks on every command
  buffer up to it, oldest first [R, `model/timeline.rs` 206-228]. So at
  a waiting caller's next group every early set is free and every
  raster a compaction must settle is complete; T1 and T2 depend only on
  the queue. Its `FlushLog`, `FrameLog` and `PoolLog` are functions of
  its calls, as today.
- **Other callers** (frames in flight): set k may still be busy, or
  the first flush's compaction may need a wait. For them `early`,
  `early_deferred`, the grouping of chains into flushes,
  `command_buffers`, `buffers_created`, flat `dispatches` and
  `PoolLog::grows` follow GPU timing, as `waits` and the making of set 1
  do today. Rasters, pixels, `fills`, `chains` and the pool's layout
  never do. The new hook `hold_early_set(k, held)` makes the guard
  read set k as busy, so deferral is tested without a race.
- **Four sets.** Paris cuts 2, 3, 3 and 5 chains. A fifth early flush
  goes to the render; the GPU is then busy with four chains [I].
- **Memory.** Sets are made at first use and persist (rule 3). An early
  set holds what was queued since the last early flush: a chain or a
  tail, never more, since a deferral ends the group's early flushes.
  Paris writes 37.1 and 43.0 MB of tables a frame, a full chain of its
  prepared fills 25.5 MB [I, design/014 "Memory"]. For a waiting caller
  the early sets together hold the frame's tables, which today sit in
  set 0: no more than today. Worst case, frames in flight: the early
  sets a frame's tables, sets 0 and 1 a frame's each as today: three
  frames' (111 to 129 MB) against two (74 to 86).

### 3. Order

**Conclusion: every buffer an early chain shares with later work is
either written on the GPU and hazard-tracked, or written by the CPU
under a busy-until value. Commit order fixes which use is the earlier.
Nothing here needs command buffers to complete in commit order.**

- **What Metal documents.** A command buffer starts after those ahead
  of it in its queue, and a commit of a buffer never enqueued takes the
  next place then
  ([commit](https://developer.apple.com/documentation/metal/mtlcommandbuffer/commit())).
  For a tracked resource Metal delays writes until earlier reads have
  finished and holds later commands until writes complete; buffers are
  tracked by default, heaps are not
  ([hazard tracking](https://developer.apple.com/documentation/metal/mtlhazardtrackingmode)).
  `spinext-metal` calls no `enqueue()` and makes no heap or untracked
  buffer [R, searched], and an early flush is encoded and committed
  inside one call, so its place in the queue is before the frame's.
- **GPU-written, tracked**: the pool's entries, row words, headers and
  `PoolState`; the spare set a compaction copies into; the chains'
  scratch, the piece keys and the sorter's buffers; the flat scratch;
  the arena. A grown or compacted buffer is a new one, retained by the
  command buffers that use it [R, `batch.rs` 153-177; `flat.rs` 591].
- **CPU-written, guarded**: each staging set's tables, flat rows and
  unread counts rows, written only when completed ≥ the set's
  busy-until (I2's assertion, `renderer.rs` 1698-1703); the
  compaction's table. The arena's CPU writes go past the used words.
- **Growth**: per flush, before its chains; a frame may grow twice.
  **A released raster an earlier frame still reads**: design/014's
  argument stands; an early flush follows every render issued before.
- **Assumption, tested**: tracking orders a pass after an early
  chain's writes across command buffers as within one; the reuse and
  equality cases of the testing plan fail if not.

### 4. design/007 and design/014: kept and amended

| Statement | Fate |
|---|---|
| 007 Summary 1, "A frame is one command buffer ..."; goal 3; "The frame" row 1 | **Amended**: one for the passes and the chains not committed early, and at most four early ones, one per closed chain or tail: the count follows the piece bound only (D-84). The code already commits more for a chunked fill [R, `renderer.rs` 1989-2018] |
| 007 rule 1, "One command buffer per frame. No wait inside a frame." | First sentence amended as above; second **kept**, for any order of calls |
| 007 rules 2 to 6; "Waits outside a frame" | **Kept** |
| 007 "Rasterize", "The fill's raster exists on the GPU after the next frame's command buffer completes" | **Amended**: "or after the early flush that carries it" |
| 014 I1 to I6, I8; "Which command buffers get values"; Q4 (a) | **Kept**; an early flush is "a flush's own"; the panic's poll may be a T1's or T2's |
| 014 I7, "A flush writes a staging set that is free, or the call has recorded one blocking wait for the older set first" | **Kept** for sets 0 and 1; an early flush writes only its own free early set |
| 014 Q2 (a), a compaction waits until every raster is learned | **Amended** (Q3): only a group's first flush compacts |
| 014 "A cancelled compaction" | **Kept**; an early flush always has fills |

New invariants: **I9**, an early flush makes no blocking wait and no
`Tally` wait and commits one command buffer. **I10**, a CPU write of an
early set happens only when completed ≥ its busy-until, and no early
flush writes set 0 or 1. **I11**, a compaction is encoded only into a
group's first flush.

### 5. Waits, errors, an abandoned frame

- **A release inside a group.** Releasing the last frame's rasters
  while this frame's are flushed and unlearned makes a compaction due
  at once: live counts learned rasters only [R, `batch.rs` 1360-1362,
  1413-1421]. By design/014 Q2 (a) the next flush would wait for the
  group's own early flush (`renderer.rs` 1648, 2445-2455), where today
  a render waits for nothing. Section 2's rule leaves it pending: the
  next group's first flush carries it, with design/014's wait if that
  flush is the closing one. A compaction due at a group's start is
  never moved. Cost, for a caller that releases before each render
  (none in the tree does): the pool's peak rises by a frame's entries.
- **Waits otherwise.** None added; a call that waits for every flush
  (`flush()`, the hooks) counts one wait per early flush in flight.
- **Errors.** Batch calls validate every fill before queueing any [R,
  3277-3291, 3407-3447], so a refused batch commits nothing of itself.
  A failed command buffer or a flat chain's overflow word panics at the
  poll that first sees it, now possibly inside a `rasterize*` call.
- **An abandoned frame** (a refused render; `commit_flat`'s unwind):
  its early fills are held rasters, where today they are dropped from
  the queue for nothing (D-71). Cost: the GPU time spent, pool space
  until released, a pending release to settle. No CPU wait.

### 6. The API

Unchanged: `Renderer`, `FlatRenderer`, `Intermediates`,
`spinext-retain`, the demo, `cpu` and `simd`. `ready_at` gives a value
sooner. `testing::Hooks` gains `set_early(Option<u32>)` (off, or on with
a floor), `hold_early_set(k, held)`, `early_set_bytes()` (each early
set's table bytes, 0 if not made) and `take_flush_times()`.

### 7. Bytes, logs, and the tests that pin them

**Bytes.** Kernels and dispatches are unchanged. A chain's inputs are a
function of its fills and T1 cuts where the plan cuts. Where a chain is
split, each raster is still today's: the fill leads the piece key, as
a lowered capacity already shows [R,
`spinext-timing/src/workloads/flat_metal/chains.rs` 107-124].

**Logs.** `FlushLog` gains `early` and `early_deferred`; no test builds
it by a full literal. `flush_log()` is the sum over the group; with no
early flush it is today's. In a group of k flushes `fills`, `chains`,
`flat_chains` and `items` are a single flush's; `command_buffers` and
flat `dispatches` are k − 1 more (one transform dispatch a flush). A
closing `flush()` or render that finds nothing queued keeps the group's
sum and its last chains, where today such a `flush()` stores an empty
log [R, `batch_hooks.rs` 148-153]; f0's test pins this. `FrameLog`
keeps its meaning (the render call). `FlushLog`'s comment that a
`release()` flushes is corrected (D-71). `SPEC.md` and `COUNTERS.md`
define neither log: untouched.

**Existing tests and blocks, none edited:**

| Where | Pins | Why it stands |
|---|---|---|
| `spinext-metal/tests/gpu_frame_cost.rs`, `gpu_batch.rs`, `gpu_items.rs`, `gpu_flat_renderer.rs`, `gpu_rasterize_all.rs`, `gpu_timeline.rs`, `gpu_release.rs`, `gpu_intermediates.rs` | command buffers, waits, buffers, logs, values | one chain under the floor, or a capacity that is not the default, as far as reading shows; the test step's run decides |
| `gpu_flat_bounds.rs` 469-483; `spinext-timing/tests/gpu_flat_scenes.rs` 263-275 (Paris, Tiger at 2048 × 2048) | `flat_chains ≥ 1` after a `flush()` that may find nothing queued | the group sum |
| `gpu_staging.rs`, `timeline_model.rs` | sets 0 and 1, `SetChoice`, `STAGING_SETS` | untouched; the model logs an early set's write as `Event::Write` of `Guarded::Staging(2 + k)`, no `SetChoice`, no new `Event` variant |
| `spinext-timing` `demo/frame_oracle.rs` 889-893 | equal logs of two renderers | both wait per frame and get the same calls |
| `workloads/flat_metal/` (`chains.rs` 113-156, 343; `gpuflat.rs` 375-382) | chains by the rule; a pair that prices one more chain; items `dispatches`, `command_buffers` | these blocks call `set_early(None)`: only one side of the pair would overlap otherwise |

If the test step finds an existing test failing unedited, it stops for
the owner (D-16).

### 8. Rows

T1 and T2 move the flush's CPU work from the render call into the
build, so `prepare_wall` rises (about 5 ms on a full redraw) and
`gpu_cb_plain` loses the early chains: neither is comparable across
this change; `frame_wall` and `frame_cpu` are. `bench` and
`bench-second` frames gain the rows `early_cpu` (wall inside early
flushes; `prepare_wall` − `early_cpu` is comparable), `gpu_flush` (Σ
GPU time of the early flushes), `gpu_frame` (`gpu_cb_plain` +
`gpu_flush`), `early_bubble` (the batch call's start to the first early
commit), `early_window` (W), `gpu_gap` (last early flush's GPU end to
the frame's GPU start), `early`, `early_deferred` (rows, not items).

## Steps

Each built step follows a test step by a different agent (D-19), on a
branch off `spinext`, merged only after approval (D-83 item 3), and is
timed by `compare A B --runs 16 --blocks bench,bench-second`, A the
commit before; reverted only if a slower verdict repeats (D-66).

| Step | Builds | Must pass |
|---|---|---|
| f0 | section 8's rows; `FlushLog`'s fields and group sum; `take_flush_times`; a Tiger row pair, flush apart (`flush_no_wait`) against joined: one more command buffer's cost; a paced Paris zoom unit (`Unit::Paced` runs Glyph, Line and Paragraph only, all under the floor) | rows present; existing tests unedited |
| f1 | `model::timeline`: early sets, the early-flush operation with its guard and deferral, I9 to I11 | new `timeline_early.rs`: seeded runs as tl1's with early flushes, and releases at every point of a group; existing model tests unedited |
| f2 | the renderer: tracker, T1, guard, early sets, the compaction rule, hooks, flush times; `flat-metal` blocks' `set_early(None)`; `FlushLog`'s comment | new `gpu_early.rs`; every existing test unedited, `SPINEXT_REQUIRE_METAL=1` |
| f3 | T2 and `TAIL_FLOOR`; kept only if its own `compare` establishes a judged row faster and Tiger's line below holds | further cases of `gpu_early.rs` |
| f4 | report `spinext/reports/flush-overlap.md`: each prediction against its `compare` row; the paced Paris pair, not judged (D-44); design/007's and design/014's text amended as section 4 | |

## Predictions

A frame's fall in `frame_wall` is min(F, W) − p [I]: F the A side's
flush on the GPU (Context), W the window, p what the passes cost more
when they follow a gap instead of chains (0 when the flush runs past
the frame's commit; else 0 to 1.7 ms: 3.7 to 5.7 against 2.9 in FS3's
frames after a waited flush). W [I, the Context table's rows scaled to
VS's `frame_cpu`]: the queueing left after the first cut, the later
flushes' CPU, the layer's commit and the rest of the render.

Judged by `compare`, A the commit before f2, B f3, zoom frames, `no
markers`: `frame_wall`'s ratio (`median_b / median_a`) and its interval.

| Block, Paris | F | W; T2's window | Fall, ms | Ratio | False if the interval lies above | Floor |
|---|---|---|---|---|---|---|
| `bench` 1280 × 800 | 10.2 | 9.2; 4.9 | 7.5 to 9.2 | 0.85 to 0.88 | 0.90 | 0.84 |
| `bench` 2048 × 2048 | 22.2 | 16.4; 5.1 | 15 to 16.4 | 0.80 to 0.82 | 0.84 | 0.73 |
| `bench-second` 1280 × 800 | 8.9 | 6 to 7.5; 3.7 to 4.2 | 6 to 7.5 | 0.78 to 0.82 | 0.85 | 0.73 |
| `bench-second` 2048 × 2048 | 17.6 | 6 to 8; 3.7 to 4.2 | 6 to 8 | 0.83 to 0.87 | 0.89 | 0.62 |

- **Reading a row.** Intervals on these rows are 0.2% to 3.1% wide at
  16 runs (`tl5-bench`, `h2-bench`). The floor is 1 − F / `frame_wall`:
  an interval below it is not this mechanism, and the report must say
  what else changed. An interval that straddles a threshold or a floor
  decides nothing: the blocks are run once more and that interval read
  alone; a second straddle is reported as undecided.
- **Either state.** F ≥ W on every row, so the GPU works from the
  first early commit on and the fall is W whatever the chains cost;
  the ratio is against A's own median. In f4's report: the fall within
  2 ms of min(F, W) − p with W as `early_window` measures it; less, or
  `gpu_flush` over 1.1 F, means overlapped chains run slower than A's.
- **f2 alone** (T1): the table's lower ends less 2.5 ms, or better. f3
  adds 0 to 2.5 ms, on `bench` at 1280 × 800 (its tail is a chain).
- `frame_cpu`: ratio 0.97 to 1.03. `chains` as A's. `early` 2, 3, 3,
  4; `early_deferred` 0, 0, 0, 1 (the fifth chain's tail).
- **Tiger at 2048 × 2048, `bench-second`**: its bound is 648,353 to
  654,465 pieces [M, `g0-counts`], over the floor, so its zoom and
  rotate frames make one T2 flush of the whole frame (`early` 1) with a
  window under 0.1 ms: the same GPU work in two command buffers.
  `frame_wall` 0.98 to 1.03. False if `compare` establishes it slower
  with the interval above 1.03 and that repeats (D-66); f3 is then not
  kept as built: the floor goes above that bound, or T2 goes (Q1 (b)).
- **No early flush**: Tiger elsewhere (180,457 and 420,543 prepared
  pieces in `bench`; 352,017 to 353,411 at 1280 × 800 in
  `bench-second`), move frames, `damage`, `churn`, multi-app: false by
  a slower verdict that repeats. Crossing blocks fall as their view's
  zoom frame; stated, not judged.
- **Paced frames and the window** are not measured by `bench` or
  `bench-second`. The window sleeps between frames, so each first
  chain starts slow and F is larger; the fall is still about W [I].
  f0's paced Paris unit, compared at f4, is the only measurement of
  it: reported, not judged (D-44).
- **What leans on FS3.** Only p. The quiet rerun's `frame_gpu` after a
  waited flush replaces 3.7 to 5.7; `bench`'s upper ratios move with it
  (0.88 at p = 1.7, 0.85 at p = 0).

## Testing plan

**Conclusion: the bookkeeping is tested in the model on every host; on
the GPU, a lowered capacity with `set_early` on makes frames of several
early flushes whose rasters and pixels must be `cpu`'s, every count
exact.** New `spinext-metal/tests/gpu_early.rs`, Glyph and Line:

- **Equality** (f2). A full redraw the plan cuts into four chains:
  every `raster_value` and the pixels equal `cpu`'s; `chains` equals
  the frame's with early flushes off; `early` = 3; early sets 0 to 2
  hold bytes; the render's flush carries the last chain in set 0. With
  T2 (f3) and the floor under that chain: `early` = 4, the render
  flushes nothing.
- **No wait.** After an unwaited frame: T1 makes no `Tally` wait and
  one command buffer (I9). `hold_early_set(0, true)`: `early` 0,
  `early_deferred` 1, the render carries every chain, pixels `cpu`'s. A
  fill over the capacity queued: no early flush.
- **Order by reuse** (design/014's tl4 case, an early flush as the
  writer): frame F in place naming R, not waited; release R; fills
  that take R's slot flushed early; frame G. F's and G's pixels are
  `cpu`'s; the case fails if F was not in flight at the flush.
- **Release before the render.** A large frame, waited; a smaller one
  rasterized early; the large frame's rasters released (they outweigh
  the new ones, learned or not); render: `FrameLog::waits` 0,
  `PoolLog::compactions` unchanged; the next frame's first flush
  compacts. **Release between two T1s**: the second early flush is
  made and compacts nothing.
- **Growth and compaction** carried by a group's first early flush; one
  whose settling would wait defers it. **A refused batch** after an
  early flush: nothing of it held. **T2** under the floor: the logs of
  a frame without it; over: one flush; then a second batch; then a
  `flush()`: the group's log.

Mutations, run and restored: T1 with the closing fill left in the
flush, and the tracker not rebuilt after a drop (`chains` differs); an
early flush writing set 0 (`early_set_bytes`); its value not given to
the pool (I3 in `raster_value`); the closing flush compacting
(`PoolLog::compactions`); a second early flush deferred for a
compaction, and early flushes going on after a deferral (`early`); T2
ignoring the floor; the group sum giving the last flush only; early
flushes on at a lowered capacity (a `gpu_batch` case). In the model
only, so that no kernel reads a table being rewritten: the guard
ignoring a busy early set (I10); a first flush's compaction that would
wait not deferring (I9).

## Portability notes

Triggers, guard and sets are bookkeeping in `spinext-metal::model`
(pure Rust); Fuchsia's counterpart of the queue is its fences (OQ-32).
Nothing enters the renderer abstraction or the core-portable crates.

## Alternatives considered

- **A cap on flushes in flight**: flush whatever has accumulated
  whenever fewer than two are in flight, so the GPU is fed from the
  first fill. It would remove the *bubble* before the first T1, the
  first chain's accumulation: 9.1 and 5.1 ms of a full redraw's
  queueing, 0.6 ms of a retained zoom's [I, Context table]. Its gain
  over T1 and T2 is at most F − W, as far as the first commit moves
  earlier: about 1 and 4.7 ms on `bench`, under 0.4 ms on
  `bench-second`. A larger batch saves no dispatch: a chain cannot
  pass 2^21 pieces, T1 cuts only full chains, and merging chains into
  one command buffer saves about 20 µs each. A smaller first flush
  costs one chain more; with a quarter-chain minimum, at most four
  times today's chains. What decides: what is in flight at a fill
  follows GPU speed, so the cuts, `chains`, `dispatches` and `early`
  vary run to run for every caller, waiting or not (rasters and the
  pool's layout do not: entries are appended in fill order). Cuts kept
  at full chains with only the grouping varying is Q2 (b), and gains
  nothing here. A fixed first cut at a quarter chain keeps the logs
  fixed and most of the 4.7 ms, but costs every frame of 2^19 to 2^21
  pieces a second chain (Tiger at 2048 × 2048: 0.24 ms on 3.8). Not
  the pick while fills arrive in one batch; `early_bubble` measures
  what it would win; it is the rule OQ-44 needs.
- **`MetalRenderer::submit()`, called by the demo after the build.**
  Its window is the rest of the render call, about 1.5 ms [I, pf1], for
  a method and three callers. T2 has the layer's commit too.
- **A keep-alive load** through the CPU work. FS3 makes it a real
  option: a cold start costs a full redraw's flush 4 to 8 ms. As a
  replacement it leaves the flush after the CPU's work; a short load
  did nothing (FS3, S2), so the GPU would work through 20 to 50 ms on
  nothing, at an unmeasured power cost. Beside this design: Q5.
- **Pipelining whole frames**: shortens the period between frames, not
  the time from a view change to its pixels, which `frame_wall` and
  D-28's bar measure. It composes later.
- **A lent thread for the staging copies** (D-93 lends the demo two):
  the renderer is one thread's (`SharedTimeline` is `Rc<RefCell>`,
  `renderer.rs` 856); D-40 forbids one of its own. **Doing nothing**:
  6 to 16 ms of GPU time after the CPU has gone idle, every zoom frame.

## Open questions introduced

**OQ-44 — Overlapping a Spinext frame's preparation with its GPU
work.** Handing misses to the renderer during the layer's request loop
would open the 10 to 30 ms before the batch call as window; it changes
`spinext-retain`'s commit contract and what an abandoned frame leaves.
Fills would then arrive several times slower than the GPU rasterizes
them (a full chain in 15 to 30 ms, run in 5 to 10 [I]), so the GPU
would idle, and slow, between chains. The trigger there is the cap of
"Alternatives" with a minimum size, and with it the decision this
design avoids: logs that follow GPU timing for every caller.

**OQ-45 — Whether Spinext should hold the GPU's performance state.**
After this design the slow start still reaches `frame_wall` where no
chain precedes the passes: move frames at a paced cadence, any frame
after a pause. A load, its power cost and who drives it are not
designed; OQ-35 covers how such figures are stated.

## Questions for the owner

**Q1. The triggers.** (a) T1 and T2 (pick): no API; a floor constant;
Tiger at 2048 × 2048 gets a second command buffer for no gain. (b) T1
only: 0 to 2.5 ms less on `bench` at 1280 × 800; a frame of under one
chain never overlaps. (c) T2 only, one early flush a batch: the fall is
at most T2's window, 4 to 5 ms. (d) A cap on flushes in flight with a
quarter-chain minimum: about 1 and 4.7 ms more on `bench`; chain counts
and logs follow GPU timing for every caller, so Q2's pick falls; up to
four times the chains. Recommended with OQ-44, not now.

**Q2. What may depend on GPU timing.** (a) Four early sets, the k-th
flush writes set k, a deferral ends the group's early flushes (pick):
every log is fixed for a waiting caller and tests pin them; memory as
today for a waiting caller, at worst three frames' tables against two
(111 to 129 MB against 74 to 86 on Paris). (b) Two sets, the first free
at a poll, deferred fills retried: fewer buffers; `early`, the
grouping, `command_buffers` and `dispatches` vary run to run for every
caller, tests pin only rasters, pixels, `fills` and `chains`; each of
the four sets can grow to a whole frame's tables (150 to 170 MB).

**Q3. A release inside a group.** (a) Only a group's first flush
compacts (pick): no wait for any order of calls; design/014 Q2 (a)
amended; for a caller that releases before each render the pool's peak
rises by a frame's entries. (b) design/014 unchanged: such a flush
waits for the group's own early flush, counted in `FrameLog::waits`,
against rule 1, and a waiting caller's logs follow GPU timing.

**Q4. Overlap with preparation (OQ-44).** (a) Not here; taken up from
f4's report (pick). (b) Designed now, before any step.

**Q5. A keep-alive load (OQ-45).** (a) Not built; f4 reports what is
left of the slow start (pick). (b) A probe step now, never merged.

## What approval covers

This design with its picks; the four hooks, `FlushLog`'s two fields
and the group meaning of `flush_log()`; section 8's rows and f0's paced
Paris unit; steps f0 to f4 on a branch off `spinext`; section 4's
amendments, written into design/007 and design/014 at f4. No earlier
test, protected file or rule of `SPEC.md` or `COUNTERS.md` changes.

## Not known

- FS3 on a quiet machine: the onset under a busy thread, and p.
- W and the bubble: scaled from pf1's and pf3's shares, which predate
  design/018's steps; `early_window` and `early_bubble` measure them.
- Whether CPU queueing and GPU chains contend for memory bandwidth;
  what a second to fifth unwaited command buffer costs a frame (an
  empty waited one: 19 to 23 µs, cost audit; f0's Tiger pair).
- Whether a default-capacity case of an existing test reaches 2^19
  pieces in one batch call: the test step's run tells.
- The best `TAIL_FLOOR`; whether four sets is right once n1 tightens
  the flat chains' bounds.
