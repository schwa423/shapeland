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
fixed by the queue's contents, not by GPU timing. No API, no kernel, no
`SPEC.md` rule and nothing in `spinext-core`, `spinext-retain`, `cpu` or
`simd` changes. Chains hold the fills they hold today, so each raster
and each pixel is today's.**

The renderer first sees a frame's fills in one batch call after all
preparation, and an early flush's own CPU work precedes its commit.
What overlaps is the queueing after the first chain closes, the layer's
commit and the render call's frame tables: about 9 and 16 ms on a Paris
full redraw (1280 × 800, 2048 × 2048), 6 to 8 ms on a retained zoom. Expected `frame_wall` of the build
after against the build before, by `compare` ("Predictions"): 0.85 to
0.89 and 0.77 to 0.82 (`bench`), 0.78 to 0.82 and 0.83 to 0.87
(`bench-second`). Overlap with preparation needs the layer to hand
fills over during its request loop: a later design (Q4, OQ-44).

## Terms

design/007's and design/014's terms (chain, flush, staging set, value,
in flight, learned, fold) are used as defined there.

- **Early flush**: `flush_queue(None)` before the frame's render call:
  the whole queue, one command buffer of its own, not waited for.
- **T1**: the fill being queued does not fit the queue's open chain by
  capacity, as `plan_flush` and `cut_flat_chains` will cut it. **T2**:
  the end of `rasterize_all`, `rasterize_placed_all` or
  `rasterize_checked_all` with the queue's bound at least `TAIL_FLOOR`
  = 2^19 pieces (about 1.3 ms of flush at 2.5 ns a piece).
- **Group**: the early flushes since the last flush that was not early,
  with the flush or render that follows them (the *closing* flush).
- **Early set**: one of `EARLY_SETS` = 4 staging sets only early
  flushes write. **Window** W: the CPU time from the first early commit
  to the frame's commit. **Passes**: the frame's command buffer without
  a flush. **Waiting caller**: one that waits for each frame before it
  queues the next frame's fills (the bench, the window, most tests).
- Marks: [R] read, file:line in `spinext/crates/` at `d808b1d`; [M]
  measured; [I] inferred. VS, VS2048:
  `spinext/reports/data/vello-scenes{,-2048}/a/summary.tsv`. FS3:
  `research/spinext-gpu-scaling-probe/data/flush-scenes-3/{a,b}/summary.tsv`,
  **preliminary** (one pair of runs, machine busy; a quiet rerun
  follows). pf1, pf3: `spinext/reports/paris-profile-2.md`,
  `second-loop-profile-2.md`. Pairs: 1280 × 800, 2048 × 2048, Paris.

## Context

- [The findings](../research/spinext-gpu-scaling-findings.md) (sections
  1, 3, 6, 7.2 D1): the flush is 70% to 77% of a Paris zoom frame's GPU
  time: 9.6 and 22.4 ms in a full redraw, about 8.9 and 17.6 ms in a
  retained zoom [M, VS: `gpu_cb_plain` less the move frame's].
- **The GPU is slow after it has idled** [M, FS3]. The same staged
  flush costs 7.1 ms back to back and 14.9 to 17.9 ms after 5 ms or
  more of sleep; after a spin of 20 ms Paris is not yet slower (7.4)
  and Tiger at 2048 × 2048 is (3.7 to 4.1 against 1.5); inside a frame
  the first chain costs about twice its staged time and the last about
  1.3 to 1.5 times. So the onset under a busy thread is not settled.
- **Two states of one block.** `bench` Paris zoom at 1280 × 800 reads
  `frame_wall` 63.3 to 63.9 with `gpu_cb_plain` 13.0 to 13.1 (VS,
  `h1-bench`) and 66.6 to 66.7 with 15.6 to 16.6 (`q5b-bench`,
  `h2-bench`). So gains below are stated against a build's own A side.
- **When the renderer first holds the fills.** The demo's full pass
  requests every fill from the layer, which prepares misses as it goes,
  then makes one commit: `rasterize_all`, or `rasterize_checked_all`
  under the second preparation [R, `spinext-timing/src/demo/frame.rs`
  1182; `spinext-retain/src/layer.rs` 373, 640-696]. The render call
  makes the frame's command buffer, encodes the flush into it, then the
  passes [R, `spinext-metal/src/renderer.rs` 2606-2618]. The bench and
  the window run build, render, wait, release [R, `bench_blocks.rs`
  504-526; `demo/window.rs` 601-627].
- **CPU after preparation**, ms a frame [M shares, pf1 at 1280 × 800;
  pf3]:

| | validation | queueing | layer's commit | flush's CPU in the render | rest of the render |
|---|---|---|---|---|---|
| full redraw | 2.2 | 14.8 | 4.1 | 5.3 (copies 3.45, learn 1.81) | 1.6 |
| retained zoom | 0 to 1.8 | 1.7 | 2.7 | 2.0 + most of 3.25 | about 1 |

- A flush apart and not waited for exists and is tested: the hook
  `flush_no_wait` [R, `spinext-metal/src/batch_hooks.rs` 247-250].

## Goals / Non-goals

Goals: the flush's GPU time inside the frame's CPU time wherever the
renderer holds the fills early enough; no wait added for any order of
calls; bytes unchanged (R46); outcomes that tests can pin; no test from
before this design edited; rows that stay comparable across the change.

Non-goals: any kernel; the flush's own cost (findings N1, N2, D2);
overlap with preparation (Q4); pipelining; threads; a GPU load (Q5).

## Where the code and the earlier documents disagree

1. **OQ-43 and the findings' D1: chains committed "while later fills
   are prepared".** No fill reaches the renderer until preparation has
   ended, and a flush's CPU work precedes its commit. D1's "two thirds
   to all" of the flush holds for a full redraw at 2048 × 2048 only;
   the findings' 28 to 34 ms for the retained zoom there is out of
   reach without the layer (Q4).
2. **Findings, Summary 3: with overlap "the flush also runs warm".** The
   first early chain follows 33 to 39 ms (full redraw) with none of the
   frame's work on the GPU, so it starts as today's flush does. What
   moves is where that slow start falls: inside the window.
3. **`renderer.rs` 30-35 and design/014 "The inventory" order GPU work
   "by commit order".** Metal documents less: section 3 states what it
   does guarantee and what this design assumes.
4. **design/014 "The second staging set" rejects a third set "since
   frame slots stop at two too".** That reasons about frames in flight;
   within a frame Paris cuts 2 to 5 chains (section 2, Q2).

## Design

### 1. The triggers

**Conclusion: the unit is the existing flush, made at T1 and T2 when
the guard of section 2 holds; otherwise the fills stay queued for the
next trigger or the render, as today.**

- **The tracker.** Each queue keeps its open chain as the plan will cut
  it (`ChainLayout::takes` and `add`, `FlatChainPlan::takes`; [R,
  `renderer.rs` 668-673, 743-750]). A fill over the capacity is skipped,
  as the plan chunks it. A chain the plan closes by key width opens the
  next and triggers nothing. A queued fill dropped by `release`
  (`drop_queued`, 2465) rebuilds the tracker from the queue.
- **T1 in `queue_fill`.** The fill's piece bound is known only once
  `queue_walk_segments` has appended its segments to the queue's list
  (1523-1526), which a flush swaps away. So at T1 the fill's segments
  are moved aside, the flush is made, and they are put back as the new
  list's first: one fill's copy per early flush. The slot is assigned
  after. `place_flat` has its bound before it queues (3489-3536). Every
  rasterize entry point queues through these two.
- **T2** runs after a batch call's last fill is queued; a single
  `rasterize` has none. Under the floor the tail joins the frame's
  command buffer, so a small frame stays one command buffer.
- **On by default.** A renderer whose piece capacity or key width
  differs from the default (`force_piece_capacity`, `force_piece_bits`)
  makes no early flush unless the new hook `set_early` turns them on:
  every existing test of forced chains keeps the flushes it pins.
- **D-84.** T1 at a full chain keeps a frame's chains at ⌈bound /
  2^21⌉. One more chain per early flush arises only when both queues
  hold fills at it, when a second batch follows a T2, or after a drop.
  None occurs in a Paris zoom frame [M,
  `spinext/reports/data/g0-counts/counts.tsv`:
  `first_preparation_fills` 0].
- **The render** flushes what is still queued into its own command
  buffer by design/014's choice among sets 0 and 1, then the passes.

### 2. The guard, the early sets, and what depends on GPU timing

**Conclusion: the k-th early flush of a group writes early set k; it is
made if k < 4, set k is free, no chunked fill is queued, and no
compaction is due whose settling would wait. For a waiting caller all
four are fixed before the frame starts.**

- **Why fixed.** A wait for a frame's value blocks on every command
  buffer up to it, oldest first [R, `model/timeline.rs` 206-228], so
  after it each early flush of that frame is complete: every early set
  is free and every raster learnable. T1 and T2 depend only on the
  queue. So a waiting caller's `FlushLog`, `FrameLog` and `PoolLog` are
  functions of its calls, as today.
- **Other callers** (frames in flight, no wait): set k may still be busy
  with the last group's flush, or a compaction's settling may need a
  wait. The early flush is then *deferred*: counted, the fills stay
  queued, and the next trigger or the render carries them. For such a
  caller `early`, `early_deferred`, the grouping of chains into
  flushes, `command_buffers`, `buffers_created`, flat `dispatches` and
  `PoolLog::grows` follow GPU timing, as `waits` and the making of set 1
  do today. Rasters, pixels, `fills`, `chains` and `flat_chains` never
  do.
- **Tests** pin every log for waiting callers. The new hook
  `hold_early_set(k, held)` makes the guard read set k as busy, so
  deferral is tested without a race.
- **Four sets.** Paris cuts 2, 3, 3 and 5 chains. A fifth early flush
  is deferred to the render; the GPU is then busy with four chains, so
  nothing is lost [I]. Sets are made at first use and persist (rule
  3). For a waiting caller each holds one chain or a tail (about 25 MB
  a chain of Paris's prepared fills, about 2 MiB under the second
  preparation [I, design/014 "Memory"]): together the frame's tables,
  which today sit in set 0. For other callers a deferred flush carries
  several chains: at worst each set grows to a whole frame's tables.
- **Compaction.** A due compaction goes into the group's first early
  flush when its settling needs no wait (`GpuPool::settle_value`
  complete); the bench's is, since its releases follow a wait. The
  closing flush of a group that has an early flush starts no
  compaction (section 5, Q3).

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
  the arena. A grown or compacted buffer is a new one, and a command
  buffer retains what it uses [R, `batch.rs` 153-177, 1465-1527;
  `flat.rs` 591-600].
- **CPU-written, guarded**: each staging set's tables, flat rows and
  unread counts rows, per set, written only when completed ≥ the set's
  busy-until (I2's assertion, `renderer.rs` 1698-1703); the
  compaction's table. The arena's CPU writes go past the used words.
- **Growth**: per flush, for its own bound, before its chains; a frame
  may grow twice (rare after warm-up). **A released raster an earlier
  frame still reads**: design/014's argument stands; an early flush is
  committed after every render issued before it.
- **Assumption, tested**: tracking orders a pass after an early
  chain's writes across command buffers as it does within one. The
  reuse case and the equality cases of the testing plan fail if not.

### 4. design/007 and design/014: kept and amended

| Statement | Fate |
|---|---|
| 007 Summary 1, "A frame is one command buffer ..."; goal 3; "The frame" row 1 | **Amended**: one for the passes and the chains not committed early, and at most four early ones, one per closed chain or tail: the count follows the piece bound only (D-84). The code already commits more for a chunked fill [R, `renderer.rs` 1989-2018] |
| 007 rule 1, "One command buffer per frame. No wait inside a frame." | First sentence amended as above; second **kept**, for any order of calls (section 5) |
| 007 rules 2 to 6; "Waits outside a frame" | **Kept** |
| 007 "Rasterize", "The fill's raster exists on the GPU after the next frame's command buffer completes" | **Amended**: "or after the early flush that carries it" |
| 014 I1 to I6, I8; "Which command buffers get values"; Q4 (a) | **Kept**; an early flush is "a flush's own"; the panic's poll may be a T1's or T2's |
| 014 I7, "A flush writes a staging set that is free, or the call has recorded one blocking wait for the older set first" | **Kept** for sets 0 and 1; an early flush writes only its own free early set |
| 014 Q2 (a), a compaction waits until every raster is learned | **Amended** (Q3): not in the closing flush of a group with an early flush |
| 014 "A cancelled compaction" | **Kept**; an early flush always has fills |

New invariants: **I9**, an early flush makes no blocking wait and no
`Tally` wait and commits one command buffer. **I10**, a CPU write of an
early set happens only when completed ≥ its busy-until, and no early
flush writes set 0 or 1.

### 5. Waits, errors, an abandoned frame

- **A release between an early flush and the render.** Releasing the
  last frame's rasters while this frame's are flushed and unlearned
  makes a compaction due at once: live counts learned rasters only [R,
  `batch.rs` 1360-1362, 1413-1421]. By design/014 Q2 (a) the render's
  flush would then wait for the frame's own early flush (`renderer.rs`
  1648, 2445-2455), where today it waits for nothing. So the closing
  flush of a group with an early flush leaves a due compaction pending.
  The next group's first flush carries it; a group with no early flush
  compacts as today, so it is never starved. Cost: the holes live one
  frame longer. The bench and the window release after the wait and
  never meet this.
- **Waits otherwise.** None added; a call that waits for every flush
  (`flush()`, the hooks) counts one wait per early flush in flight.
- **Errors.** Batch calls validate every fill before queueing any [R,
  3277-3291, 3407-3447], so a refused batch commits nothing of itself.
  A failed command buffer or a flat chain's overflow word panics at the
  poll that first sees it, now possibly inside a `rasterize*` call.
- **An abandoned frame** (a refused render; `commit_flat`'s unwind):
  its early fills are held rasters, where today they are dropped from
  the queue for nothing (D-71). Cost: the GPU time spent (at most the
  flush, 7 to 22 ms on Paris), pool space until released, and a
  pending release the next compaction must settle. No CPU wait.

### 6. The API

Unchanged: `Renderer`, `FlatRenderer`, `Intermediates`,
`spinext-retain`, the demo, `cpu` and `simd`. `ready_at` gives a value
sooner. `testing::Hooks` gains `set_early(Option<u32>)` (off, or on with
a floor), `hold_early_set(k, held)` and `take_flush_times()`.

### 7. Bytes, logs, and the tests that pin them

**Bytes.** Kernels and dispatches are unchanged. A chain's inputs are a
function of its fills and T1 cuts where the plan cuts. Where a chain is
split, each raster is still today's: the fill leads the piece key
(design/007 "One chain for the batch"), as a lowered capacity already
shows [R, `spinext-timing/src/workloads/flat_metal/chains.rs` 107-124].
Same dispatches, same inputs, other commit points.

**Logs.** `FlushLog` gains `early` and `early_deferred`; no test builds
it by a full literal [R; `batch_hooks.rs` 158-161 is a struct update].
`flush_log()` is the sum over the group; with no early flush it is
today's. In a group of k flushes `fills`, `chains`, `flat_chains` and
`items` are a single flush's; `command_buffers` is k − 1 more and flat
`dispatches` k − 1 more (one transform dispatch a flush); `largest_walk`
is the last flush's. `FrameLog` keeps its meaning (the render call).
`FlushLog`'s comment that a `release()` flushes is corrected (D-71
ended that). `SPEC.md` and `COUNTERS.md` define neither: untouched.

**Existing tests and blocks, none edited:**

| Where | Pins | Why it stands |
|---|---|---|
| `spinext-metal/tests/gpu_frame_cost.rs`, `gpu_batch.rs`, `gpu_items.rs`, `gpu_flat_renderer.rs`, `gpu_flat_bounds.rs`, `gpu_rasterize_all.rs`, `gpu_timeline.rs`, `gpu_release.rs`, `gpu_intermediates.rs` | command buffers, waits, buffers, logs, values | one chain under the floor, or a capacity that is not the default |
| `gpu_staging.rs`, `timeline_model.rs` | sets 0 and 1, `SetChoice`, `STAGING_SETS` | untouched; the model logs an early set's write as `Event::Write` of `Guarded::Staging(2 + k)` and no `SetChoice`, so no new `Event` variant |
| `spinext-timing` `demo/frame_oracle.rs` 889-893 | equal logs of two renderers | both wait per frame and get the same calls: section 2 |
| `tests/gpu_flat_scenes.rs` 274 | `flat_chains ≥ 1` | group sum |
| `workloads/flat_metal/` (`chains.rs` 113-156, 343; `gpuflat.rs` 375-382) | chains by the rule; a pair that prices one more chain; items `dispatches`, `command_buffers` | these blocks call `set_early(None)`: they price a chain and the flat path, and only one side of the pair would overlap otherwise |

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
`gpu_flush`), `early_window` (W), `gpu_gap` (last early flush's GPU end
to the frame's GPU start, 0 if none), `early` and `early_deferred`
(rows, not items: they may differ between runs for no fault). The
window's readout adds the early flushes to its GPU figure.

## Steps

Each built step follows a test step by a different agent (D-19), on a
branch off `spinext`, merged only after approval (D-83 item 3), and is
timed by `compare A B --runs 16 --blocks bench,bench-second`, A the
commit before; reverted only if a slower verdict repeats (D-66).

| Step | Builds | Must pass |
|---|---|---|
| f0 | section 8's rows (zero or `gpu_cb_plain` for now); `FlushLog`'s fields and group sum; `take_flush_times`; one row pair on Tiger, flush apart (`flush_no_wait`) against joined: the cost of one more command buffer | rows present; existing tests unedited |
| f1 | `model::timeline`: early sets, the early-flush operation with its guard, the closing flush's compaction rule, I9, I10 | new `timeline_early.rs`: seeded runs as tl1's with early flushes and releases between them; existing model tests unedited |
| f2 | the renderer: tracker, T1, guard, early sets, compaction rule, hooks, flush times; `flat-metal` blocks' `set_early(None)`; `FlushLog`'s comment | new `gpu_early.rs`; every existing test unedited, `SPINEXT_REQUIRE_METAL=1` |
| f3 | T2 and `TAIL_FLOOR`; kept only if its own `compare` establishes a judged row faster | further cases of `gpu_early.rs` |
| f4 | report `spinext/reports/flush-overlap.md`: each prediction against its `compare` row; design/007's and design/014's text amended as section 4 | |

## Predictions

A frame's fall in `frame_wall` is min(F, W) − p [I]: F the A side's
flush on the GPU (`gpu_cb_plain` less the move frame's), W the window,
p what the passes cost more when they follow a gap instead of chains (0
when the flush runs past the frame's commit; else 0 to 1.7 ms: 3.7 to
5.7 against 2.9 in FS3's frames after a waited flush). W [I, the
Context table's rows scaled to VS's `frame_cpu`]: the queueing left
after the first cut, the later flushes' CPU, the layer's commit and the
rest of the render.

Judged by `compare`, A the commit before f2, B f3, zoom frames, `no
markers`, `frame_wall`'s ratio (`median_b / median_a`) with its
interval:

| Block, Paris | F (VS) | W; T2's window | Fall, ms | Ratio | False if the interval lies above |
|---|---|---|---|---|---|
| `bench` 1280 × 800 | 9.6 | 9.2; 4.9 | 7 to 9.6 | 0.85 to 0.89 | 0.91 |
| `bench` 2048 × 2048 | 22.4 | 16.4; 5.1 | 15.5 to 18.5 | 0.77 to 0.82 | 0.84 |
| `bench-second` 1280 × 800 | 8.9 | 6 to 7.5; 3.7 to 4.2 | 6 to 7.5 | 0.78 to 0.82 | 0.85 |
| `bench-second` 2048 × 2048 | 17.6 | 6 to 8; 3.7 to 4.2 | 6 to 8 | 0.83 to 0.87 | 0.89 |

- **Either state.** Where F ≥ W the GPU works from the first early
  commit on, and the fall is W whatever the chains cost: all rows but
  the first. `bench` at 1280 × 800: F is 9.6 in the fast state (fall 7
  to 9.6) and 12.7 to 13.7 in the slow one (fall 9.2). The ratio is
  against A's own median, so the day's state does not decide the test.
- **The mechanism**, in f4's report: the fall within 2 ms of min(F, W)
  − p with W as `early_window` measures it. Less, or `gpu_flush` over
  1.1 F, means overlapped chains run slower than A's.
- **f2 alone** (T1): the table's lower ends less 2.5 ms, or better. f3
  adds 0 to 2.5 ms, on `bench` at 1280 × 800 (its tail is a chain).
- `frame_cpu`: ratio 0.97 to 1.03; above it, the CPU's walks and the
  GPU's chains contend. `chains` as A's. `early` 2, 3, 3, 4;
  `early_deferred` 0, 0, 0, 1 (the fifth chain's tail).
- Crossing blocks of `bench-second`: fall as their view's zoom frame;
  stated, not judged. Tiger (under the floor in `bench`: 180,457 and
  420,543 pieces), move frames, `damage`, `churn`, multi-app: no early
  flush; a slower verdict that repeats is a fault. The demo, paced (not
  judged, D-44): each frame's first chain is slow; W of it is hidden.
- **What leans on FS3.** Only p, and whether the first row's flush ends
  before the frame's commit. The quiet rerun's `frame_gpu` after a
  waited flush replaces 3.7 to 5.7: `bench`'s lower ends move one for
  one with it (ratio 0.89 at p = 1.7, 0.86 at p = 0). No other figure
  in the table uses the probe.

## Testing plan

**Conclusion: the bookkeeping is tested in the model on every host; on
the GPU, a lowered capacity with `set_early` on makes frames of several
early flushes whose rasters and pixels must be `cpu`'s; callers wait
per frame, so every count is exact.**

New `spinext-metal/tests/gpu_early.rs` (f2-t, f3-t), Glyph and Line:

- **Equality.** A full redraw that closes four chains: every
  `raster_value` and the pixels equal `cpu`'s; `chains` equals the
  frame's with early flushes off; `early` = 4, sets 0 and 1 hold no
  buffer (the pool-buffers check `gpu_staging.rs` uses).
- **No wait.** After an unwaited frame: T1 makes no `Tally` wait and
  one command buffer (I9). `hold_early_set(0, true)`: deferred,
  `early_deferred` = 1, the render carries the fills, pixels `cpu`'s. A
  fill over the capacity queued: no early flush.
- **Order by reuse** (design/014's tl4 case, an early flush as the
  writer): frame F in place naming R, not waited; release R; fills
  that take R's slot flushed early; frame G. F's and G's pixels are
  `cpu`'s; the case fails if F was not in flight at the flush.
- **Release before the render.** Rasterize (early), release the last
  frame's rasters, render: `FrameLog::waits` 0, compaction pending;
  the next frame's first flush compacts; pixels `cpu`'s.
- **Growth and compaction** carried by an early flush; a compaction
  whose settling would wait defers it. **A refused batch** after an
  early flush: nothing of it held.
- **T2.** Under the floor: the logs of a frame without it. Over: one
  flush, the render with nothing left. A second batch after it.

Mutations, run and restored: T1 with the closing fill left in the
flush (`chains` differs); the tracker not rebuilt after a drop
(`chains`); an early flush writing set 0 (the buffer check); its value
not given to the pool (I3 in `raster_value`); the closing flush
compacting (the release case's wait); T2 ignoring the floor; the group
sum giving the last flush only; early flushes left on at a lowered
capacity (a `gpu_batch` case). In the model only, so that no kernel
reads a table being rewritten: the guard ignoring a busy early set
(I10); a compaction that would wait not deferring (I9).

## Portability notes

Triggers, guard and sets are bookkeeping in `spinext-metal::model`
(pure Rust); several command buffers on one queue are Metal's, and
Fuchsia's counterpart is its fences (OQ-32). Nothing enters Shapeland's
renderer abstraction or the core-portable crates.

## Alternatives considered

- **`MetalRenderer::submit()`, called by the demo after the build.**
  Its window is the rest of the render call, about 1.5 ms [I, pf1], and
  it adds a method and three callers. T2 at the batch's end has the
  layer's commit too (3.7 to 5.1 ms) with neither.
- **A keep-alive load** through the CPU work. FS3 makes it a real
  option: a cold start costs a full redraw's flush 4 to 8 ms. It lost
  as a replacement: it leaves the flush after the CPU's work; a short
  load did nothing (FS3, S2), so the GPU would work through most of 20
  to 50 ms on nothing, at an unmeasured power cost; and it needs calls
  throughout preparation or a thread. Beside this design: Q5.
- **Pipelining whole frames.** It keeps the GPU busy, but shortens the
  period between frames, not the time from a view change to its
  pixels, which `frame_wall` and D-28's bar measure. It composes later.
- **Early flushes smaller than a chain**: more chains than D-84 allows.
  **A lent thread for the staging copies** (D-93 lends the demo two):
  the renderer is one thread's (`SharedTimeline` is `Rc<RefCell>`,
  `renderer.rs` 856); D-40 forbids one of its own.
- **Doing nothing**: 6 to 18 ms of every Paris zoom frame is GPU time
  spent after the CPU has gone idle.

## Open questions introduced

**OQ-44 — Overlapping a Spinext frame's preparation with its GPU
work.** Handing misses to the renderer during the layer's request loop
would open the 10 to 30 ms before the batch call as window; it changes
`spinext-retain`'s commit contract and what an abandoned frame leaves.

**OQ-45 — Whether Spinext should hold the GPU's performance state.**
After this design the slow start still reaches `frame_wall` where no
chain precedes the passes: move frames at a paced cadence, any frame
after a pause. A load, its power cost and who drives it are not
designed; OQ-35 covers how such figures are stated.

## Questions for the owner

**Q1. The triggers.** (a) T1 and T2 (pick): no API; a floor constant; a
frame of two batches may cut one more chain. (b) T1 only: nothing but
the chain close; 0 to 2.5 ms less on `bench` at 1280 × 800, and a frame
of under one chain never overlaps. (c) T2 only, one early flush a
batch: one early set; the fall is at most T2's window, 4 to 5 ms. (d)
T1 and a `submit()` method: an API and callers for 1.5 ms of window.

**Q2. What may depend on GPU timing.** (a) Four early sets, the k-th
flush writes set k (pick): every log is fixed for a waiting caller and
tests pin them; deferral is tested by a hook; memory as section 2.
(b) Two sets, the first free at a poll: half the buffers; `early`, the
grouping, `command_buffers` and `dispatches` vary run to run for every
caller, tests pin only rasters, pixels, `fills` and `chains`, and the
oracle's equal logs need an exception.

**Q3. A release between an early flush and the render.** (a) The
closing flush leaves a due compaction to the next group (pick): no
wait for any order of calls; design/014 Q2 (a) amended; holes live one
frame longer. (b) design/014 unchanged: such a render waits for its own
early flush, counted in `FrameLog::waits`, against rule 1; callers are
told to release after rendering.

**Q4. Overlap with preparation (OQ-44).** (a) Not here; taken up from
f4's report (pick). (b) Designed now, before any step.

**Q5. A keep-alive load beside this design (OQ-45).** (a) Not built;
f4 reports what is left of the slow start (pick). (b) A probe step
now, never merged, with its GPU time as its cost.

## What approval covers

This design with its picks; the three hooks, `FlushLog`'s two fields
and the group meaning of `flush_log()`; section 8's rows; steps f0 to
f4 on a branch off `spinext`; section 4's amendments, written into
design/007 and design/014 at f4. No earlier test, protected file or
rule of `SPEC.md` or `COUNTERS.md` changes. Not OQ-44 or OQ-45.

## Not known

- FS3 on a quiet machine: the onset under a busy thread, and p.
- W: scaled from pf1's and pf3's shares, which predate design/018's
  steps; `early_window` measures it at f2.
- Whether CPU queueing and GPU chains contend for memory bandwidth;
  the cost of a second to fifth unwaited command buffer a frame (an
  empty waited one is 19 to 23 µs, cost audit; f0's Tiger pair).
- The best `TAIL_FLOOR`; whether four sets is right once n1 tightens
  the flat chains' bounds; Tiger's second-preparation bounds.
