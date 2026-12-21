# 019 — Spinext: a frame's rasterize chains committed while its CPU work continues
Status: Draft
Answers: OQ-43. Amends design/007 (Summary item 1, goal 3, rule 1, "The
frame", "Rasterize") and design/014 (I7, "The second staging set");
raises OQ-44 and OQ-45.

## Summary

**A `metal` frame commits its rasterize chains as soon as the renderer
holds them, in command buffers of their own, and no longer with the
frame's passes: an *early flush* at each point where the queue closes a
chain (T1), and one when the caller says the frame's fills are all
queued (T2, a new inherent `MetalRenderer::submit()`). An early flush is
made only where it takes no wait; it writes staging sets of its own, so
design/014's two sets and every wait they define stay as they are. No
kernel, no `SPEC.md` rule, no trait of `spinext-core` and nothing in
`spinext-retain` changes; `cpu` and `simd` need nothing. Chains hold the
fills they hold today, so each raster and each pixel is today's.**

The renderer first sees a frame's fills in one batch call that comes
after all preparation, so what overlaps is that call's queueing, the
layer's commit and the render call's table work: about 13 and 20 ms of
CPU on a Paris full redraw (1280 × 800, 2048 × 2048), about 9 ms on a
retained zoom. The GPU runs the first 10 to 15 ms of work after an idle
stretch at about half speed (preliminary S1, S3); committed early, that
ramp falls inside the window too. Expected `frame_wall` [I,
"Predictions"]: full redraw 63.3 to 53 to 56 ms and 82.6 to 60 to 63.5
ms; retained zoom 33.4 to 24.5 to 27 ms and 45.9 to 35.5 to 37.5 ms.
Overlapping preparation itself needs the layer to hand fills over during
its request loop; that is left to a later design (Q2, OQ-44).

## Terms

design/007's and design/014's terms (chain, flush, staging set, value,
in flight, learned, fold, layout value) are used as defined there.

- **Early flush**: `flush_queue(None)` run before the frame's render
  call: the whole queue, in one command buffer of its own, committed and
  not waited for.
- **T1, chain close**: the moment a fill about to be queued would close
  the queue's open chain by capacity, as `plan_flush` and
  `cut_flat_chains` will cut it. **T2, submit**: a call of `submit()`.
- **Early set**: a staging set only early flushes write (two of them).
- **Window**: the CPU time from an early commit to the frame's commit.
  **Spill**: the flush's GPU time still to run at the frame's commit.
- **Passes**: place, key sort, segment, composite (the frame's command
  buffer without a flush). **Ramp**: the slow first stretch of GPU work
  after the GPU has idled.
- Marks: [R] read, file:line in `spinext/crates/` at `7253623`; [M]
  measured, with its table; [I] inferred, basis given. VS and VS2048 are
  `spinext/reports/data/vello-scenes{,-2048}/a/summary.tsv`; FS2 and FS3
  are `research/spinext-gpu-scaling-probe/data/flush-scenes-{2,3}/{a,b}/summary.tsv`;
  pf1 and pf3 are `spinext/reports/paris-profile-2.md` and
  `second-loop-profile-2.md`. **FS3 is preliminary**: one pair of runs
  on a machine busy with builds (load average 6 to 19); a quiet rerun
  follows. Pairs of figures are 1280 × 800 then 2048 × 2048, Paris.

## Context

- [The findings](../research/spinext-gpu-scaling-findings.md) (sections
  1, 3, 6, 7.2 D1): the flush is 70% to 77% of a Paris zoom frame's GPU
  time, 9.6 and 22.4 ms in a full redraw and about 8.9 and 17.6 ms in a
  retained zoom; staged, with the GPU busy, it is 7.3 and 15.4 ms.
- **The difference is the GPU's performance state** [M, FS3,
  preliminary]. S1: the staged flush after an idle gap of 0, 5, 20, 50,
  100 ms is 7.1, 14.9 to 15.3, 16.4 to 16.9, 16.4 to 17.6, 16.4 to 17.9
  ms when the thread sleeps and 7.1, 7.1, 7.4, 13.3 to 13.6, 13.9 to
  14.1 ms when it spins (2048 × 2048, spin: 15.2, 15.2, 15.2, 19.8 to
  20.8, 24.3 to 24.5). S3: in a steady zoom frame the real flush is
  13.8 to 14.4 and 21.3 to 22.5 ms; its chains cost 10.4 to 10.8 and 3.0
  to 3.1 ms (2.1 M and 0.81 M pieces; staged about 5.3 and 2.0), and at
  2048 × 2048 8.1 to 9.0, 6.8 to 7.0 and 5.7 to 5.8 ms (staged about
  5.5, 5.5, 4.4). So idle time alone makes the same dispatches 2 to 2.8
  times dearer; the onset is under 5 ms of idle with a sleeping thread,
  between 20 and 50 ms with a busy one; the ramp lasts roughly the
  first 10 to 15 ms of GPU work. S2 (a warm-up load before the real
  flush) is mixed: the longer load (about 16 ms) brought the flush to
  7.4 and 16.0 ms in one run and left 13.9 and 22.3 in the other; the
  shorter (5 to 7 ms) changed nothing.
- A zoom frame today [M, VS, VS2048, `no markers`]:

| ms | `frame_wall` | `frame_cpu` | `prepare_wall` | `gpu_cb_plain` |
|---|---|---|---|---|
| `bench` zoom | 63.3, 82.6 | 49.5, 52.8 | 43.7, 46.6 | 13.1, 28.7 |
| `bench-second` zoom | 33.4, 45.9 | 21.0, 21.1 | 16.5, 16.5 | 11.8, 24.1 |

- The frame's command buffer is made at the top of the render call, the
  flush is encoded into it first, and it is committed after the frame's
  tables are written [R, `spinext-metal/src/renderer.rs` 2606-2618,
  2670, 3001-3004]. The bench and the window run build, render call,
  `wait`, release [R, `spinext-timing/src/workloads/bench_blocks.rs`
  504-526; `demo/window.rs` 601-627].
- **When the renderer first holds the fills.** The demo's full pass
  requests every instance's fill from the layer, which prepares misses
  as it goes, and then makes one commit: `rasterize_all`, or
  `rasterize_checked_all` under the second preparation [R,
  `demo/frame.rs` 906-907, 1182; `spinext-retain/src/layer.rs` 373,
  640-696]. Of a full redraw's CPU at 1280 × 800, that call is 16.9 ms
  of 58.1 (walks, copy, validation), the layer's maps after it 4.1 ms,
  the render call 6.9 ms [M shares, pf1]. Of a retained zoom's 21.5 ms,
  queueing is 3.5 ms (1.8 of it validation, since removed by design/018
  section 3), the layer's `finish` 2.7 ms, the render call 5.3 ms [M
  shares, pf3].
- A flush apart, committed and not waited for, already exists and is
  tested: the hook `flush_no_wait` [R, `spinext-metal/src/batch_hooks.rs`
  247-250; `tests/gpu_staging.rs`, `gpu_timeline.rs`, `gpu_release.rs`].
  This design decides when the renderer makes one by itself.

## Goals / Non-goals

Goals: the flush's GPU time, its ramp included, inside the frame's CPU
time wherever the renderer holds the fills early enough; no wait added
anywhere; bytes unchanged (R46); no test from before this design edited;
rows that keep a frame's GPU time comparable across the change.

Non-goals: any kernel; the flush's own cost (findings N1, N2, D2);
overlap with preparation (Q2); pipelining frames; threads (D-40); a
load that holds the GPU's state (Q5).

## Where the code and the earlier documents disagree

1. **OQ-43 and the findings' D1 speak of committing chains "while later
   fills are prepared".** No fill reaches the renderer until preparation
   has ended (above). Inside the renderer, the CPU work that can overlap
   starts with the batch call. So D1's "two thirds to all" of the flush
   holds for a full redraw and not for a retained zoom at 2048 × 2048,
   whose window is about 9 ms against a 17.6 ms flush: the findings' 28
   to 34 ms there is out of reach without the layer (Q2).
2. **Findings, Summary 3 and section 6: with overlap "the flush also
   runs warm".** The first early chain is committed after about 39 and
   33 ms (full redraw) in which the GPU had none of the frame's work
   [I, the table above and the shares], inside S1's onset for a busy
   thread, so it still pays the ramp. What changes is where the ramp
   falls: in the window, not after the CPU has finished.
3. **design/007 rule 1 reads "One command buffer per frame".** The code
   already commits more for a fill over the piece capacity (which the
   Summary allows) and, below `Stages::Place`, a flush of its own [R,
   `renderer.rs` 1989-2018, 2607-2610]. Rule 1 is amended below, not
   first broken here.
4. **`FlushLog`'s documentation names "the flush a render,
   `raster_value()` or `release()` makes"** [R, `batch_hooks.rs` 9,
   46, 84]. Since design/014 step tl4 (D-71) a release makes none [R,
   `renderer.rs` 3305-3319]. Step f2 corrects the comment.
5. **design/014 "The second staging set": "A third set is the
   alternative to waiting; rejected, since frame slots stop at two
   too."** That is about frames in flight. Within one frame a Paris
   flush is 2 to 5 chains, queued faster than the GPU runs them under
   the second preparation, so two sets shared with the render would
   either strand chains or make a render wait for its own frame's flush
   (Q3).

## Design

### 1. What is committed early, and when

**Conclusion: the unit is the existing flush; it is made at T1 and T2
when a guard holds, and otherwise the fills stay queued for the next
attempt or for the render, exactly as today.**

- **T1.** `queue_fill` and `place_flat` [R, `renderer.rs` 1520-1552,
  3489-3536] keep, per queue, the open chain as the plan will cut it
  (the same `takes` and `add` as `ChainLayout` and `FlatChainPlan`).
  When the fill about to be queued does not fit by capacity (Σ pieces'
  bound past 2^21), an early flush is attempted before the fill is
  queued. So the flush holds whole chains and the fill opens the next,
  as in a single flush. Every rasterize entry point queues through
  those two functions, so T1 serves `rasterize`, `rasterize_all`,
  `rasterize_placed`, `rasterize_placed_all` and
  `rasterize_checked_all` alike.
- **T2.** `submit()` attempts an early flush of whatever is queued, if
  the queue's bound is at least `SUBMIT_FLOOR` = 2^19 pieces (a quarter
  chain, about 1.3 ms of flush at the findings' 2.5 ns a piece). Below
  the floor the fills join the frame's command buffer as today, so a
  small frame stays one command buffer. Callers: `bench_blocks`'
  `timed_frame` and `draw`, and the window, each after `Stage::build`,
  through a new `Stage::submit()` (a no-op on `cpu` and `simd`).
  `Stage::build` itself does not call it: `demo/frame_oracle.rs`
  compares a `Stage`'s logs with those of a frozen builder (890-893).
- **The guard** (all of): rasterize on the GPU (`Stages::All`); no fill
  over the piece capacity queued (its chunked path waits inside the
  flush, design/014 "Non-goals"); an early set free at one poll; no
  compaction due, or one whose settling needs no wait (every unlearned
  raster's and pending release's value complete,
  `GpuPool::settle_value`); and for T1, a piece capacity and key width
  that no hook has forced. The last keeps every existing test of forced
  chains on the flushes it pins; a new hook, `force_early(t1, floor)`,
  turns T1 on under a forced capacity and sets the floor, for this
  design's tests.
- **A failed guard** changes nothing: the fill is queued, the attempt is
  counted (`early_deferred`), and the next T1, T2 or the render carries
  the fills. No timer and no retry in between: a poll per queued fill
  would cost about 0.55 µs each (design/014 "Not known") on 50,620
  fills.
- **What the render does** is today's: it flushes what is still queued
  into its own command buffer, by design/014's choice among sets 0 and
  1, then encodes the passes.

Paris, with both triggers [I: cuts from the findings' piece counts and
bounds; times from the shares in "Context" scaled to VS's `frame_cpu`;
the flush from its staged sum to its cost from a cold start, FS3]:

| | chains | T1 commits, ms before the frame's commit | T2, ms before | flush, ms |
|---|---|---|---|---|
| full redraw 1280 × 800 | 2 | 13 | 5.9 | 7.3 to 14.4 |
| full redraw 2048 × 2048 | 3 | 20, 14 | 6.2 | 15.4 to 22.5 |
| retained zoom 1280 × 800 | 3 | 8 to 9.5, 7.5 to 8.5 | 4.5 | up to 8.9 |
| retained zoom 2048 × 2048 | 5 | 8.5 to 10, then every 0.4 to 0.7 | 4.6 | up to 17.6 |

A full redraw's first chain, cold, is 10.4 to 10.8 and 8.1 to 9.0 ms
(S3): inside its 13 and 20 ms. T1 at a full chain, not sooner, keeps
D-84: a frame's chains stay ⌈bound / 2^21⌉. Two cases add one chain per
early flush: a frame with fills in both queues (an early flush cuts the
other queue's open chain), and fills queued after a `submit()`. Neither
occurs in a Paris zoom frame [M,
`spinext/reports/data/g0-counts/counts.tsv`: `first_preparation_fills`
0].

### 2. Order

**Conclusion: one queue and commit order give every ordering needed;
no command buffer is open across calls.**

- **Against the passes.** An early flush is encoded and committed inside
  one `rasterize*` or `submit` call; the frame's command buffer is made
  and committed inside the later render call. GPU work on the one queue
  runs in commit order, with hazard tracking on the shared buffers [R,
  `renderer.rs` 30-35; design/014 "The inventory"]. So every chain of a
  frame's fills runs before the passes that read their rasters, and
  sorts execute in the order they were encoded, as the sorter requires
  (`renderer.rs` 1625-1626). The passes need nothing read back: place
  items come from the bounds recorded at queueing (`renderer.rs`
  17-23).
- **Scratch and the arena.** The chains' scratch, the piece keys and
  the flat buffers are GPU-written and reused by chains in commit
  order, as today between a chunked fill's command buffers and the
  chains'. A buffer that grows, and the arena when the CPU compacts it,
  is replaced by a new one, and a command buffer retains what it uses
  [R, `batch.rs` 153-177; `flat.rs` 591-600; `kernels.rs` 574-582].
- **Pool growth.** Each flush grows the pool for its own bound before
  its chains, a GPU copy [R, `batch.rs` 1465-1527]. The CPU's bound of
  the pool's end adds each flush's bound as now. A frame that grows may
  now grow twice (rare: the pool stops growing in the steady state).
- **Compaction.** A due compaction goes first in the first flush that
  can settle it without waiting, early or not, then growth, then chains
  (`renderer.rs` 1946-1976). `encode_compact` still requires every held
  raster learned and no release pending (`batch.rs` 1543-1546); the
  guard keeps an early flush from waiting for that. In the bench the
  frame's first early flush carries it: the releases followed a waited
  frame, so everything is learned.
- **Releases of rasters an earlier frame still reads.** design/014's
  argument stands: a released raster's slot and bytes are rewritten
  only by flushes and compactions committed after every render that
  could name it, and an early flush is committed after every render
  issued before it.

### 3. Staging: early sets

**Conclusion: two early sets, beside sets 0 and 1; an early flush takes
the first free early set and is not made when neither is free.**

- Sets 0 and 1, `choose_staging_set` and the one counted wait when both
  are busy are untouched, and no early flush can make a render wait:
  rule 1's "no wait inside a frame" holds for a caller that waits per
  frame.
- Two, because chains are queued faster than they run: a retained
  zoom's 3 and 5 chains are queued in about 2 to 3.5 ms and run 3 to
  3.5 ms each. With two early sets the GPU has work from the first T1
  to the end of the flush in all four rows of the table above [I].
- An early set's buffers are made at its first use and then persist
  (rule 3). Size [I, design/014 "Memory": 16 + 4 bytes a segment, 8 an
  item, 32 a fill]: a chain of Paris's prepared fills is about 25 MB of
  tables, up to 28 MiB of buffers a set; under the second preparation
  about 2 MiB a set.
- Its busy-until, its flat rows buffer and its unread flat counts rows
  are kept per set as for sets 0 and 1 (`flat.rs` 1358-1361).

### 4. design/007 and design/014: kept and amended

| Statement | Fate |
|---|---|
| 007 Summary 1, "A frame is one command buffer holding a fixed number of compute passes per rasterize chain" | **Amended**: one command buffer for the passes and for the chains not committed early; one more per early flush |
| 007 goal 3, "per frame, one command buffer (and more only for a fill over the sort's capacity)" | **Amended**: "or for an early flush" |
| 007 rule 1, "One command buffer per frame. No wait inside a frame." | First sentence **amended** as above; second **kept** |
| 007 rule 2 (D-84) | **Kept**; one more chain per early flush only in the two cases of section 1 |
| 007 rules 3 to 6 | **Kept** |
| 007 "The frame", row 1, rasterize in the frame's command buffer | **Amended**: there, or earlier in command buffers of its own |
| 007 "Rasterize", "The fill's raster exists on the GPU after the next frame's command buffer completes" | **Amended**: "or after the early flush that carries it" |
| 007 "Waits outside a frame" | **Kept**; an early flush adds none |
| 014 "Which command buffers get values" | **Kept**: an early flush is "a flush's own" |
| 014 I1 to I6, I8 | **Kept** |
| 014 I7, "A flush writes a staging set that is free, or the call has recorded one blocking wait for the older set first" | **Amended**: an early flush writes only a free early set |
| 014 "The second staging set", two sets | **Kept** for flushes that are not early |
| 014 "A cancelled compaction" | **Kept**; an early flush always has fills, so its command buffer is never empty |
| 014 Q4 (a), panic at a failed command buffer | **Kept**; the poll can now be a T1's or T2's |

New invariants, checked by the model and in debug builds:

- **I9.** An early flush makes no blocking wait and no `Tally` wait, and
  commits exactly one command buffer.
- **I10.** A CPU write of an early set happens only when completed ≥ its
  busy-until; sets 0 and 1 are never written by an early flush.
- **I11.** Every flush that writes a raster a render names has a value
  below that render's.

### 5. Waits, errors, and a frame abandoned after an early commit

- **Waits.** None added. `raster_value`, `flush()`, the hooks and a
  compacting flush wait as design/014 says; `flushes` holds each early
  flush's value, so a call that waits for every flush makes one counted
  wait per early flush still in flight.
- **Errors.** The batch calls validate every fill before queueing any
  [R, `renderer.rs` 3277-3291, 3407-3447], so a refused batch commits
  nothing and "retains no raster of the call" holds. A command buffer
  that ends in error, or a flat chain's overflow word, panics at the
  poll that first sees it, which may now be inside a `rasterize*` call
  or `submit()`; the texts are unchanged.
- **An abandoned frame.** The renderer has no notion of a frame before
  the render call, so nothing is rolled back. Fills flushed early for a
  frame that is never rendered (a refused render; `commit_flat`'s
  unwind after a later batch fails, `layer.rs` 640-696) are held
  rasters: the caller's releases fold them once learned (design/014)
  where today they would be dropped from the queue for nothing (D-71).
  The cost is the GPU time already spent, at most the flush (7 to 22 ms
  of GPU on Paris, no CPU wait), pool space until the release, and a
  compaction that may come one frame sooner. The layer's `abandon`
  before its commit reaches no fill of the renderer's.

### 6. The API

```rust
impl MetalRenderer {
    /// Says that the fills queued so far are all the next frame needs:
    /// commits their rasterizing now if that takes no wait and their
    /// bound is at least SUBMIT_FLOOR; else leaves them for the render.
    /// Never waits. Returns the flush's value, if one was committed.
    pub fn submit(&mut self) -> Option<TimelineValue>;
}
// spinext-timing demo: Stage::submit(&mut self), metal only.
// testing::Hooks gains: force_early(t1: bool, floor: u32);
// take_flush_times() -> Vec<FlushTimes> (value, gpu_start, gpu_end).
```

`Renderer`, `FlatRenderer`, `Intermediates`, `spinext-retain`, `cpu`
and `simd`: unchanged, no no-op needed. What existing calls promise is
unchanged: `ready_at` is `None` while a fill is queued and a value once
flushed, now sometimes sooner; `queued_fills()` counts what is still
queued; `flush()` still waits.

### 7. Bytes, logs, and the tests that pin them

**Bytes.** Kernels and their dispatches are unchanged. A chain's inputs
(segments, fill words, items, `BatchFill`s, counts row, key widths) are
a function of its fills, and T1 cuts where the plan cuts, so a chain has
today's fills. Where a chain is split (section 1's two cases) each
raster is still today's: the fill leads the piece key, so a fill's
entries are those of the fill alone (design/007 "One chain for the
batch"), as a lowered capacity already shows [R,
`spinext-timing/src/workloads/flat_metal/chains.rs` 107-124]. Pool
positions can differ from a single flush's; R29, R30 and R46 do not see
them. So: same dispatches, same inputs, other commit points. A wrong
order is caught by the reuse case and the equality cases of
`gpu_early.rs` ("Testing plan") and by I11 in the model.

**Logs.**

- `FlushLog` gains `early` (early flushes) and `early_deferred`; it is
  never built by a literal outside `renderer.rs` 1704 [R]. `flush_log()`
  becomes the sum over a group: the early flushes since the last flush
  that was not early, with that flush; a render with nothing left to
  flush closes the group too. Without an early flush it is today's
  value. `largest_walk` is that of the group's last flush with chains.
  On a frame with flat chains in k flushes `dispatches` is k − 1 more
  (one transform dispatch a flush).
- `FrameLog` keeps its definition (the render call): on a frame flushed
  early `command_buffers` is 1 and `bytes_uploaded` holds no staging
  tables. Its comment "the frame's, which holds its flush" is reworded.
- `COUNTERS.md` defines no flush or command-buffer counter and
  `SPEC.md` no rule on either [R, both searched]: untouched.

**Existing tests and checks, none edited** (each stays because no early
flush occurs in it, or because the group sum equals today's count):

- `spinext-metal/tests/gpu_frame_cost.rs` (`command_buffers`,
  `waits_made`, `buffers_created`, `bytes_uploaded`),
  `gpu_batch.rs`, `gpu_items.rs`, `gpu_flat_renderer.rs`,
  `gpu_flat_bounds.rs`, `gpu_rasterize_all.rs` (`FlushLog`; pools equal
  to the model's), `gpu_timeline.rs`, `gpu_release.rs`,
  `gpu_intermediates.rs` (values, `ready_at`): under one chain, or a
  forced capacity (T1 off); none calls `submit()`.
- `gpu_staging.rs` (`three_batches_wait_only_when_both_sets_are_busy`,
  `a_run_that_never_flushes_while_one_is_in_flight_grows_no_second_set`)
  and `timeline_model.rs` (its shadow sized by `STAGING_SETS`, 188-189,
  405, 963): sets 0 and 1 and the constant are untouched.
- `spinext-timing`: `workloads/flat_metal/chains.rs` 113-118, 194-198,
  343 (`flush_log().chains` equal to the rule's count on Paris-sized
  frames: holds by the group sum and T1's cuts; a lowered capacity is
  forced, so T1 is off); `flat_metal/gpuflat.rs` 375-376 (items);
  `tests/gpu_flat_scenes.rs` 274; `demo/frame_oracle.rs` 890-893 (both
  renderers meet the same T1s; neither calls `submit()`).

If the test step finds an existing test that fails unedited, the step
stops for the owner (D-16).

### 8. Rows

`gpu_cb_plain` and the sampled `place` row lose the chains committed
early, so they stop being comparable across this change. `bench` and
`bench-second` frames gain `gpu_flush` (Σ GPU time of the frame's early
flushes), `gpu_frame` (`gpu_cb_plain` + `gpu_flush`: the comparable
row), `gpu_gap` (from the last early flush's GPU end to the frame
command buffer's GPU start, 0 if none) and the items `early`,
`early_deferred` and `chains`. The host's GPU span covers the early
flushes. The window's readout adds them to its GPU figure.

## Steps

Each built step has a test step first, by a different agent (D-19 for
equality tests a builder adds), on a branch off `spinext`, merged only
after the owner approves this design (D-83 item 3); each is timed by
`compare A B --runs 16 --blocks bench,bench-second` against the commit
before, and reverted only if a slower verdict repeats (D-66).

| Step | Builds | Must pass |
|---|---|---|
| f0 | rows `gpu_flush`, `gpu_frame`, `gpu_gap` and the items; `FlushLog`'s two fields and the group sum; `take_flush_times` (empty). No behaviour change | rows present with `gpu_flush` 0 and `gpu_frame` = `gpu_cb_plain`; existing tests unedited |
| f1 | `model::timeline`: early sets, the early-flush operation with its guard, I9 to I11; pure Rust | seeded runs as tl1's (200 operations, 10,000 seeds) with early flushes among the operations, on every host; existing model tests unedited |
| f2 | the renderer: early sets, the guard, T1 in `queue_fill` and `place_flat`, `force_early`, flush times recorded; `FlushLog`'s comment corrected | new `gpu_early.rs` (Testing plan); every existing test unedited, with `SPINEXT_REQUIRE_METAL=1` |
| f3 | `submit()`, the floor, `Stage::submit`, its three callers, the readout | new cases of `gpu_early.rs`; `demo` frames equal `cpu`'s with and without `submit()` |
| f4 | report `spinext/reports/flush-overlap.md`: each prediction against its row, read with FS3's quiet rerun; design/007's and design/014's text amended as section 4, with the owner's yes | |

## Predictions

`frame_wall`, ms, zoom frames (rotate and fracpan as zoom) [I: the
frame's commit at today's `frame_cpu`; spill from section 1's table
with the first chain at its cold cost (S3) and later chains between
staged and S3's; passes 2.9 to 4.6 and 6.3 to 7.6, the move frame's to
FS2's frame after a waited flush]:

| Block, Paris | Today | After f2 (T1) | After f3 (T1, T2) | Shown false by |
|---|---|---|---|---|
| `bench` 1280 × 800 | 63.3 | 55 to 57 | 53 to 56 | f3 above 57.5, or f2 not established faster |
| `bench` 2048 × 2048 | 82.6 | 64.5 to 66.5 | 60 to 63.5 | f3 above 65.5 |
| `bench-second` 1280 × 800 | 33.4 | 27 to 28.5 | 24.5 to 27 | f3 above 28.5 |
| `bench-second` 2048 × 2048 | 45.9 | 38 to 39.5 | 35.5 to 37.5 | f3 above 39.5 |

- **Where the gain comes from.** Full redraw: the whole flush with its
  ramp leaves the frame's tail (spill 0 to 0.9 and 0 to 1.8 ms).
  Retained zoom: its flush starts 11 to 21 ms after the last GPU work,
  under S1's onset for a busy thread, so it has little ramp today and
  the gain is hiding alone: all of 8.9 ms, and about 9 of 17.6.
- `gpu_flush`: no more than today's flush in the same run (`place` less
  the move frame's: 9.6 and 22.4 in VS); false if over 10% above it,
  which would mean overlap slows the GPU.
- `gpu_cb_plain` after f3: 2.9 to 4.6 and 6.3 to 7.6. The report sets it
  against `gpu_gap`: a rise with the gap means the state falls within a
  few ms even under a busy thread, against S1's spin rows.
- `frame_cpu`: unchanged within 2 ms; a rise beyond that means the
  CPU's walks and the GPU's copies contend, which nothing here predicts.
- `chains`: 2, 3 (full redraw) and 3, 5 (retained), as today; `early`
  2 and 3 (full redraw), 3 and 3 with `early_deferred` 2 (retained).
- `bench-second` crossing blocks, Paris: each falls as its view's zoom
  frame does, 6 to 9 ms at 1280 × 800 (the same calls deliver the same
  fills); stated, not judged per block.
- Tiger: one chain, so no T1; under the floor in `bench` (180,457 and
  420,543 pieces): unchanged. Where a second-preparation bound reaches
  the floor, within ±0.1 ms (the render call is 0.1 ms of CPU; an empty
  command buffer is 19 to 23 µs, cost audit). Move frames, `damage`,
  `churn` and the multi-app units: no early flush, unchanged. False by
  any verdict that repeats.
- The demo and paced frames (not judged, D-44): the thread sleeps
  between frames, so by S1's sleep rows every frame starts with the GPU
  slow. A full redraw's ramp then falls in the window as in the bench.
  A retained zoom's flush, cold, is up to about twice 8.9 and 17.6 ms,
  so its spill grows by about 5 to 6 ms where the bench's does not [I].

**What the preliminary S1 to S3 carry here, and what the quiet rerun
could change** (the design is the same in each case):

| Result used | Carries | If the rerun differs |
|---|---|---|
| S1 spin: no inflation up to 20 ms of idle, 1.9 times at 50 | the retained zoom's flush has little ramp today; the passes after a `gpu_gap` under 6 ms run near the move frame's time | onset under 10 ms: the retained flush is inflated today too, and `bench-second` gains more (to about 31 ms at 2048 × 2048); the passes' upper ends apply |
| S1 sleep: 2.1 times after 5 ms | the demo's frames start cold | no effect on the judged rows |
| S3: first chain 2 times staged, decaying over 10 to 15 ms of GPU work | the first chain's cold cost fits the full redraw's window; spill 0 to 1.8 ms | a first chain over 13 and 20 ms: spill grows one for one; inflation in `real.reduce` only (memory, not the state): chain times do not depend on the commit point, the upper ends apply |
| S2: mixed | nothing: no step depends on it | a warm-up that reliably restores the staged sum strengthens Q5 (b) |

## Testing plan

**Conclusion: the bookkeeping is tested in the model on every host; on
the GPU, forced small chains make frames of several early flushes whose
rasters and pixels must be `cpu`'s; every existing suite runs
unedited.**

New `spinext-metal/tests/gpu_early.rs` (f2-t, f3-t), with
`force_piece_capacity` lowered and `force_early` on, on Glyph and Line:

- **Equality.** A full redraw whose queue closes four chains: every
  `raster_value` and the frame's pixels equal `cpu`'s; `chains` equals
  the same frame's count with T1 off; `early` ≥ 2.
- **No wait.** T1 and `submit()` after an unwaited frame: no `Tally`
  wait, one command buffer each (I9). Both early sets busy, or a fill
  over the capacity queued: deferred, the render carries the fills.
- **Order by reuse** (design/014's tl4 case with an early flush as the
  writer): frame F in place naming R, not waited; release R; fills that
  take R's slot, flushed early; frame G. F's pixels are `cpu`'s F, G's
  are `cpu`'s G; the case fails if F was never in flight at the flush.
- **Growth and compaction.** A forced small pool grown by a frame's
  second early flush while the first runs; a compaction carried by an
  early flush; one whose settling would wait defers it. Values and
  pixels `cpu`'s in each.
- **`submit()`.** Under the floor: nothing committed, the frame's logs
  those of a frame without the call. Over it: one flush, the render
  with nothing left to flush. Fills queued after it: the render's.
- **A refused batch** after an early flush of earlier fills: nothing of
  the batch held, the earlier rasters intact.

Mutations, each run and restored: T1 after the closing fill is queued
(`chains` differs); the guard ignoring a busy early set (I10's debug
assertion; the model's I9); the guard ignoring a compaction that would
wait (a `Tally` wait); the early flush's value not given to the pool
(I3's assertion in `raster_value`); an early flush taking set 0 (the
staging case's buffer count); `submit()` ignoring the floor; the group
sum reporting the last flush only; T1 left on under a forced capacity
(an existing `gpu_batch` case fails). No kernel changes, so no kernel
is run with a clamp altered.

## Portability notes

The triggers, the guard and the early sets are bookkeeping in
`spinext-metal::model` (pure Rust, every host), as design/014's
timeline; committing several command buffers to one queue is Metal's,
and Fuchsia's counterpart is its fences (OQ-32). Nothing enters
Shapeland's renderer abstraction or the core-portable crates; Forma
stays a drop-in, unmodified.

## Alternatives considered

- **A keep-alive load** that holds the GPU's state through the CPU
  work. S1 and S3 make it a real option: the ramp is 6 to 7 ms of a
  full redraw's flush (13.8 to 14.4 against 7.1; 21.3 to 22.5 against
  15.2). It lost as a replacement on three counts. It removes the ramp
  and leaves the flush after the CPU's work, 7.3 and 15.4 ms that this
  design hides as well. A short load does not do it (S2), so the GPU
  would have to work through most of a frame's 20 to 50 ms of CPU, on
  nothing, at a power cost nobody has measured. And it needs calls into
  the renderer throughout preparation, or a thread (D-40). Under this
  design the frame's own chains are the load; what a load could add
  beside it is Q5.
- **Pipelining whole frames** (no wait per frame; frame N's GPU work
  under frame N + 1's CPU work). The timeline already allows it, and it
  would keep the GPU busy. It shortens the period between frames, not
  the time from a view change to its pixels, which `frame_wall` and
  D-28's bar measure; it needs the harness's rows and the window's
  present redefined. It composes with this design later.
- **Doing nothing**: 6 to 22 ms of every Paris zoom frame is GPU time
  spent after the CPU has gone idle, up to 7 ms of it ramp.
- **Early flushes smaller than a chain**, to start the ramp sooner:
  more chains than D-84 allows, about 45 dispatches each, for a first
  chain that already fits its window.
- **A flush at the end of every batch call**, with no `submit()`:
  changes the logs of every test that rasterizes a batch and renders.
  **Sharing sets 0 and 1**: Q3 (c). **A worker thread**: D-40.

## Open questions introduced

**OQ-44 — Overlapping a Spinext frame's preparation with its GPU
work.** The retention layer hands a frame's misses to the renderer in
one call after the request loop; handing them over during the loop
would open about 10 ms more window on a retained zoom (about 8 ms of
`frame_wall` at 2048 × 2048 [I]) and changes `spinext-retain`'s commit
contract and what an abandoned frame leaves. Pipelining frames is the
other route.

**OQ-45 — Whether Spinext should hold the GPU's performance state.**
After this design the ramp still reaches `frame_wall` where no chain
precedes the passes or the window is short: move frames at a paced
cadence, a retained zoom after a pause. A load, its power cost, and who
drives it (D-40) are not designed; OQ-35 covers how such figures are
stated.

## Questions for the owner

**Q1. The triggers.** (a) T1 and T2 (pick): one inherent method and one
call in the bench and the window. (b) T1 only: no API at all; the last
partial chain, and on a retained zoom at 2048 × 2048 three chains, stay
with the frame: 1.5 to 3.5 ms less gain per block [I, "Predictions"].
(c) T2 only: nothing inside the queueing calls; the gain falls to the
render call's 4.5 to 6 ms, less than a full redraw's ramp.

**Q2. Overlap with preparation (OQ-44).** (a) Not here; decided on
f4's report (pick): it changes `spinext-retain` and is worth about 8 ms
on one block. (b) Designed now, in this document, before any step.

**Q3. Staging for early flushes.** (a) Two early sets (pick): up to
about 56 MiB more on a Paris full redraw [I, section 3]. (b) One: half
the memory; up to 4.5 ms less gain on `bench` at 2048 × 2048 and about
2 ms on `bench-second` [I]. (c) None, sets 0 and 1 shared: no memory; a
render may wait for its own frame's flush, against rule 1.

**Q4. On by default.** (a) Yes, with T1 off wherever a hook has forced
the capacity or key width (pick): the product path is the default one,
and the forced-chain tests keep their flushes. (b) Opt-in by a setting
the demo and bench turn on: no existing caller changes by construction;
the `flat-metal` blocks and any other embedder stay as today.

**Q5. A keep-alive load beside this design (OQ-45).** (a) Not built;
f4 reports what is left of the ramp (`gpu_cb_plain` against `gpu_gap`,
the spill at 2048 × 2048) and the question is taken up from that
(pick): its gain on the judged rows is at most the 0 to 1.8 ms of
spill. (b) A probe step now, never merged: a fixed load through the
window, timed with its GPU time as the cost; a few hours, and a number
for OQ-45 sooner.

## What approval covers

This design with its picks; `submit()`, `Stage::submit`, the two hooks,
`FlushLog`'s two fields and the group meaning of `flush_log()`; the
rows of section 8; steps f0 to f4 on a branch off `spinext`; the
amendments of section 4 to design/007 and design/014, written into
those documents at f4. It edits no test from before this design and no
protected file, and changes no rule of `SPEC.md` or `COUNTERS.md`. It
does not cover OQ-44 or OQ-45.

## Not known

- FS3 on a quiet machine: the onset under a busy thread, why it differs
  from a sleeping thread's, and whether the passes after a waited flush
  stay dear (3.7 to 5.7 ms in FS3 against the move frame's 2.9).
- The staged time of flat chains, hence how much of the retained zoom's
  8.9 and 17.6 ms is ramp.
- Whether CPU queueing and GPU chains contend for memory bandwidth, and
  what a second and third unwaited command buffer cost per frame (only
  an empty waited one is measured: 19 to 23 µs).
- The best `SUBMIT_FLOOR`; Tiger's second-preparation bounds.
- pf1 and pf3 predate design/018's steps: the windows are scaled from
  their shares, not measured; f0's rows and f2's `gpu_gap` measure them.
