# 014 — Spinext's timeline and non-blocking release (design/012, piece 1)
Status: Approved (2026-12-17, D-61; amended 2026-12-18, D-72): the picks on Q1 to Q6 with Q1 (b); steps tl0 to tl5 with tl3a may be built (the hold on tl4 and tl5 lifted, D-73)
Answers: design/012 "Build order" item 1 and Topic 4; D-37 item 1;
OQ-32's failed command buffer, for this piece.
Build design under D-1 and D-51 of the first piece of the approved
design/012 (D-58).

## Summary

**One counter per `MetalRenderer` gives every committed command buffer
a value; the renderer polls command buffer status to advance
"completed" and blocks only in `wait_until`. Every structure that
today keeps command buffers to wait on keeps values instead.
`release` stops waiting: a released raster's size is folded in once
the flush that wrote it has completed, and its header slot returns to
the free list then; a queued fill's release drops it from the queue.
A second staging set lets a render with queued fills proceed while
the last flush runs. The only existing test expectations that change
are those of a release of a queued fill (D-71); no kernel changes, and
the `Renderer` trait is untouched.**

What it buys by itself: a caller that releases a raster or queues a
fill while its previous frame is still on the GPU no longer waits for
that frame. A caller that waits for each frame before the next (the
demo, every unit of the timing harness today) gains nothing. The
speedups design/012 promises for frame kinds come from piece 4; this
piece is their base and is built for its interface (design/012,
"What to measure", row "Timeline").

## Terms

SPEC's terms and design/006's and design/012's (handle, retention
layer, intermediate, timeline value, ready-at, busy-until) are used as
defined there. In addition:

- **Value**: a `TimelineValue`, the counter's number for one committed
  command buffer, 1, 2, 3 in commit order; 0 means "before any
  commit".
- **Issued**: the value of the last command buffer committed.
- **Completed**: the largest value v such that every command buffer
  with a value up to v has been seen completed. A value at or below
  completed is **complete**.
- **In flight**: committed and not yet complete.
- **Fold**: adding a released raster's size to the pool's holes and
  putting its header slot on the free list.
- **Learned**: a held raster whose header and entry count the CPU has
  read from the pool (`GpuPool::learn`, `spinext-metal/src/batch.rs`
  1043-1060).
- **Layout value**: the value of the last command buffer that grew or
  compacted the pool, both of which replace the pool's buffers.
- **Staging set**: the five shared buffers a flush's CPU tables are
  written into (`Tables<Grown>`, `renderer.rs` 954).
- **Churn frame**: a frame that releases one raster and queues one
  fill while the previous frame may still run.

Statements carry the file and lines they were read from, or [I] when
inferred. Files without a directory are in
`spinext/crates/spinext-metal/src/`.

## Context

design/012 Topic 4 (approved, D-58) picks one counter per renderer,
ready-at and busy-until per retained buffer, CPU writes and reuse
waiting on busy-until, CPU reads on ready-at, `release` forgetting a
handle at once. D-37 item 1 decided that `release()` and a render with
queued fills must not block. design/007 "Waits outside a frame"
records the waits being built. Pieces 2 to 4 (the raster-only
retention layer, the second preparation, the transform stage) need
`completed`, `ready_at` and `wait_until` to choose without blocking
whether a new raster is there yet.

## Goals / Non-goals

Goals: the counter and its three queries; every CPU wait on the GPU
expressed against it; `release` that never waits; a second staging
set; the churn experiment's block; existing bytes and counters
unchanged.

Non-goals: failure recovery
(Q4); any change to the `Renderer` trait, `cpu`, `simd`,
`rasterize(&PreparedFill)`, `render_in_place`'s signature or what
`InPlace` promises (D-37 item 3); a second queue or a kernel event
object (design/012 Topic 4); the frame-slot count (`SLOTS` = 2,
`renderer.rs` 97); the chunked path's internal waits (`raster.rs`
596-602), which a fill over the piece capacity still makes.

## The inventory

**Conclusion: ten places order CPU access against the GPU; six become
value comparisons, one disappears, three stay on test-only paths.**

| Where (read) | What it protects | Frame kinds reaching it | Becomes |
|---|---|---|---|
| `FrameSlot::pending`, `is_free`, `reclaim` (`renderer.rs` 358-377, 435-473); `free_frame_slot` 1638-1649; `reclaim_all` 835-845 | CPU writes of a slot's frame tables; reading its error word | every render; a wait when both slots run (third render in flight) | slot's busy-until value; `reclaim` calls `wait_until(busy_until)` |
| `wait_all` in `render` (`renderer.rs` 1826) | the target's pixels and the slot's error word before the copy | every `render()` | `reclaim_all` as above, one wait per slot holding a value |
| `Writers` (`renderer.rs` 714-717), updated 1793-1802; `InPlace::earlier`, `is_complete`, `wait`, `pixels` (736-831) | CPU read of the target buffer | every `render_in_place` read | target's ready-at (last render issued into it), the last of a list of values (`Writers`, `renderer.rs` 845); `InPlace` holds its value and the earlier ones (`earlier`, 879) |
| `flush_cbs` (`renderer.rs` 947-948), pushed 1478, 1543-1545, 1749-1751, 1803-1806 | staging buffers; the pool's CPU reads | every frame carrying a flush | a list of values (`flushes`, `renderer.rs` 1105) until tl4 and tl5; then per staging set busy-until and per header slot ready-at, and the list goes |
| status check of `flush_cbs` (`renderer.rs` 1716-1729, `keep_flush`, `metal.rs` 345-357) | panics on a failed flush | every render | the timeline's poll (same classifier, `keep_flush`'s message) |
| `wait_flushes` at `flush_queue`'s top (`renderer.rs` 1312-1315) and in `render_stages` (1734-1736) | staging buffers; compaction's table | typing step, full redraw, churn | pick a free staging set; wait for the older only when both are busy |
| `release` (`renderer.rs` 2286-2296): flush if queued, `sync_pool` | learning the released raster's size for holes and compaction | churn, full redraw (release all), demo's stale rasters | no wait; a queued fill dropped, no flush (below) |
| `raster_value` (`renderer.rs` 2300-2316), `sync_pool` 1597-1606 | CPU read of the raster's entries | tests | `wait_until(max(ready-at, layout value))`, then learn what is complete |
| compaction's table, a CPU write (`batch.rs` 1189); `encode_compact`'s "every held raster learned" (1157-1160) | the table; the CPU's view of bases | compaction frames | the table's busy-until; compaction learns and settles pending releases, waiting if needed (Q2) |
| `add_on_cpu` (1246-1270), the model paths below `Stages::Place` (1850-1858), `SortStage::load` (299-316), the hooks' `commit_and_wait` (3428, 3469, 3540, 3615), `force_compaction`, `flush()` and `pool()` (`batch_hooks.rs` 135-141, 184-187, 220-230), `skip_stat` (`frame_hooks.rs` 183-200) | CPU writes or reads on stage selections below `Stages::All` and in hooks | tests only | unchanged in behaviour; their waits become `wait_until(issued)` |

Two kinds of memory need no CPU wait at all, by reading of the code:
the pool's growth is a GPU copy (`encode_grow`, `batch.rs` 1084-1145)
and its compaction a GPU kernel (1151-1232); a released raster's
header slot and bytes are rewritten only by later flushes and
compactions, committed after every render that could name the raster,
and GPU work on the one queue (`kernels.rs` 484, 529) is ordered by
commit order and hazard tracking (`renderer.rs` 33-35; design/012
Topic 4). So `release()` waits today only to learn the size
(`renderer.rs` 2282-2285, its doc comment).

## Design

### The counter

**Conclusion: the value is assigned at commit; completion is learned
by polling each in-flight command buffer's status, oldest first, on
the renderer's thread; `wait_until(v)` blocks in `waitUntilCompleted`
on each in-flight command buffer up to v.**

- **What advances it:** a whole command buffer's completion. A point
  within one would need an event object; nothing here reads part of a
  command buffer's output early [I].
- **Which command buffers get values:** every one whose completion any
  state is later compared with: a render's (with its joined flush), a
  flush's own, a chunked fill's last (`renderer.rs` 1478), a
  compaction or growth committed apart. A command buffer committed and
  waited for within one call (the chunked path's intermediate ones,
  `add_on_cpu`'s growth, test hooks) needs none, since nothing records
  it [I]. All valued commits go through one function,
  `Timeline::commit(cb) -> TimelineValue`.
- **How completion arrives:** options (A) poll `status()` on every
  query, as `is_finished` and the `flush_cbs` check do today
  (`metal.rs` 306-311, `renderer.rs` 1722-1729); (B) a completion
  handler setting an atomic and waking a waiter. **Pick (A).** (B)
  needs `objc2-metal`'s `block2` feature, which `addCompletedHandler`
  is gated behind (`objc2-metal` 0.3.2 `MTLCommandBuffer.rs` 481-489)
  and which `spinext-metal/Cargo.toml` 31-45 does not enable; on which
  thread Metal runs the handler is not known here (Apple's
  documentation or a test logging the thread would settle it), and
  D-40 keeps threads out of the renderer. A poll walks the in-flight
  list from the oldest and stops at the first unfinished one: a few
  status calls per query [I, at most `SLOTS` renders and their flushes
  in flight].
- **Order:** completed advances only over a prefix with every value
  finished, so it does not depend on whether Metal makes statuses
  visible in commit order. The repository states that one queue
  completes in commit order (`tests/gpu_frame_cost.rs` 73-75;
  design/012 Topic 4); in which order the statuses become visible is
  not known here.
- **`wait_until(v)`:** polls, and returns at once if v ≤ completed;
  else calls `waitUntilCompleted` on each in-flight command buffer with
  a value up to v, oldest first, then polls (`model/timeline.rs`
  210-235). It counts one wait in the thread's `Tally` (`metal.rs`
  49-56) per call, and returns whether it blocked (v > completed after
  that first poll), which the call sites add to `FrameLog::waits` as
  `!is_finished` does today. A holder of a list of values (below) waits
  until each through `wait_each` (`renderer.rs` 829-837, 1000-1006,
  kept with its unit tests), one call each. A value above issued
  panics: it would never complete.
- **Values given:** a frame gets its render command buffer's value,
  which covers a joined flush; a flush apart gets its own; a chunked
  fill's raster gets its last command buffer's; a release gets none.
  `InPlace` carries its render's value, or issued at its return when
  nothing was rendered.
- **Failure.** Options: (a) the poll or wait that first sees a status
  of error panics with today's text followed by the error's: a poll
  with `keep_flush`'s, "internal error: a flush's or a joined render's
  command buffer did not complete", a wait with `wait_each`'s,
  "internal error: a render's command buffer did not complete"
  (`model/timeline.rs` 75-83, `metal.rs` 352-363); (b) mark the value failed and report every handle with that ready-at
  or later lost for the layer to recreate (design/012 Topic 4).
  **Pick (a):** no hook can end a command buffer in error
  (`renderer.rs` 1719-1721), so (b) could not be tested; piece 2's
  layer has nothing to recreate from until it exists. `Timeline` keeps
  the status classifier in one place, so (b) adds a state and a query
  later (Q4). Whether Metal runs command buffers committed after a
  failed one is not known here (design/012 "Not known").

### Per-buffer state

**Conclusion: values live beside what they guard: one busy-until per
frame slot, per staging set and for the compaction's table; a ready-at
per header slot; the pool's layout value; the target's ready-at.
Rasters carry no busy-until of their own.**

| Holder | Field | Set by | Rule |
|---|---|---|---|
| `FrameSlot` | `busy_until: Option<TimelineValue>` | `issue`, at commit | CPU writes the slot only after `reclaim` (completed ≥ busy-until) |
| staging set k | `busy_until` | the flush that read it: its own value or the render it joined | written only when completed ≥ busy-until |
| compaction's table | `busy_until` | the compacting command buffer | as above |
| `SlotInfo` (`batch.rs` 893-900) | `ready_at` | the flush that wrote the raster | CPU reads its header and entries only when completed ≥ max(ready-at, layout value) |
| `GpuPool` | `layout_at`, `last_writer` | growth or compaction; every flush | `PoolState` read only when completed ≥ `last_writer` |
| target | `ready_at`: the last of `Writers`' values (shared with tokens) | every render into it | `InPlace::pixels` waits until each |
| `GpuPool` | `pending: Vec<(slot, ready_at)>` | `release` | folded when completed ≥ max(ready-at, layout value), and before a compaction is encoded |

Three holders keep a list of values where the table gives one:
`Writers` (`renderer.rs` 845) and `InPlace::earlier` (879) keep the
renders issued into the target and not seen complete when the next
was issued, and `flushes` (1105) the flushes not yet waited for or
seen complete; the last value of each list is the holder's. A read or
a wait goes until each value, one `Tally` wait and one count in
`FrameLog::waits` each, as each command buffer those lists held before
the timeline was waited for, so that both counters stay exact.
`flushes` goes when tl4 and tl5 give the header slots and staging
sets their own values; `Writers` and `earlier` stay with `InPlace`'s
promise (D-37 item 3).

A raster's busy-until is bounded by issued at its release: no render
after the release can name it (`validate_frame`, `renderer.rs`
1100). The pending entry records that bound so the tests can
check it, but nothing waits on it, because no CPU write touches a
released raster's memory on the `Stages::All` path (above) [I].

Invariants a test checks (I1 to I8):

1. completed never decreases, never exceeds issued, and every value up
   to it has been seen finished.
2. A CPU write to a frame slot, staging set or the compaction's table
   happens only when completed ≥ its busy-until.
3. A CPU read of a header, entries or `PoolState` happens only when
   completed ≥ the holder's ready-at and the layout value.
4. `release` makes no blocking wait and no `Tally` wait.
5. A slot is in exactly one of queued, held, pending, free; it enters
   the free list once per release: by a fold, or by its fill's drop
   from the queue.
6. holes plus live equals the learned sizes of every raster folded
   since the last compaction and every held raster learned; a
   compaction is encoded only with no held raster unlearned and no
   release pending.
7. A flush writes one of staging sets 0 and 1 that is free, or the call
   has recorded one blocking wait for the older of the two first; an
   early flush (design/019) writes only its own early set, which is
   free.
8. `wait_until(v)` returns with completed ≥ v, counting one `Tally`
   wait.

### Release, fold and reuse

**Conclusion: `release` maps the id to `RELEASED` at once, as today
(`renderer.rs` 2588); drops a queued fill from the queue; folds a held
raster at once when its size is known or learnable without waiting;
otherwise records it as pending. Pending releases fold at the next
`release`, `raster_value` or `flush()`, and before a compaction is
encoded. A release polls the timeline, learns and folds only when a
release is pending or the raster released is held and not learned;
otherwise it touches neither the timeline nor the command buffers
(D-81).**

- **A held, learned raster** folds at once: its size is in `SlotInfo`
  (`batch.rs` 1064-1075 needs nothing more).
- **A held raster not learned:** `release` first learns, without
  waiting, every unlearned slot whose ready-at and the layout value
  are complete, and `PoolState` if `last_writer` is (as `sync_pool`
  does today when the GPU is idle); then folds if this one was learned,
  else records it pending. When the GPU is idle this is today's
  `sync_pool` without its waits: the same reads, the same exact
  bounds, the same compaction trigger [I].
- **A queued fill:** options (a) flush the queue in a command buffer of
  its own, committed and not waited for, then record the release
  pending at that flush's value; (b) drop it from the queue (D-37
  item 1). **Pick (b)** (Q1, D-71): nothing is submitted for it; its
  id becomes unknown as for any release; its header slot goes back on
  the free list without a fold, since no size of it entered live or
  the holes. (a)'s flush is a flush like any other, so it can wait for
  the older staging set or for a due compaction (Q2, Q3), against I4.
  (b) changes one GPU case's expectation, and the model's release rule
  with its tests: `tests/gpu_batch.rs` 1365-1377
  releases a queued fill and asserts `queued_fills() == 0` and the pool
  equal to the model's after both batches (1380-1387) ("The counters
  and existing tests").
- **A fill over the piece capacity** (a chunked fill) is queued like
  any other (`queue_fill`, `renderer.rs` 1427-1457) and chunked only
  when a flush plans it (`plan_flush`, 703-733). At its release it is
  either still queued, and dropped as above, or already submitted, and
  released as a held raster whose ready-at is its last command
  buffer's value (1734-1739).
- **Reuse:** a folded or dropped slot is pushed on the free list, the last
  released first (`batch.rs` 924-925, `free`), and `assign` takes it at once
  (1003-1020). Safe without a wait: the new raster's header and
  entries are written by a flush committed after every render that
  named the old one [I, above]. **No release needs a command buffer of
  its own.**
- **Compaction** is requested when a fold makes holes exceed live
  (`batch.rs` 1072-1074). Options when held rasters are unlearned at
  the compacting flush: (a) that flush waits for their writers' values
  and learns them, as a compacting render today waits for every flush
  (`renderer.rs` 1734-1736), then re-checks the threshold with live
  exact; (b) postpone until none is unlearned, which never happens in
  steady churn, so holes grow without bound [I]; (c) a compaction
  kernel that also moves the unlearned tail. **Pick (a)** (Q2): it is
  rare (once per live size of churn) and counted; (c) changes a kernel.
  Only the first flush of a group may compact (design/019, Q3 (a)): a
  group is the early flushes since the last flush that was not early,
  with the flush or render that follows them. A compaction that comes
  due inside a group is left to the next group's first flush, and an
  early flush is not made where a compaction would make it wait.
- **Pending releases at a compaction** are settled before it is
  encoded. The compaction moves held rasters only, so a release still
  pending would later be folded from a header the compaction did not
  carry. The compacting flush's one counted wait in Q2 (a) is until the
  largest of max(writer's value, layout value) over the unlearned held
  rasters and the pending releases; it then learns them, folds the
  pending releases, and re-checks the threshold.
- **A cancelled compaction:** when the re-check finds holes no longer
  above live, the flush encodes no compaction and still commits its
  command buffer with a value, empty if nothing was queued
  (`model/timeline.rs` 1073-1081, 1099-1119).

### The second staging set

**Conclusion: in this piece. Two sets; a flush takes the first free set
by index; if both are busy it waits for the older. The second set is
grown only when used.**

Without it, a churn frame whose `release` no longer waits would wait
in its render instead, for the staging set the previous frame's
joined flush reads (`renderer.rs` 1312-1315) [I], so the piece would
buy nothing. "First free by index" rather than alternating keeps set 0
in use whenever the previous flush completed, so every test that
waits between flushes creates the buffers it creates today
(`tests/gpu_frame_cost.rs` 489 asserts none created on an added
raster's frame; `tests/gpu_batch.rs` 1439-1455 on a second flush)
(Q3).

Memory: a set holds, per queued segment, a 16-byte `Segment`
(`spinext-core/src/layout.rs` 203-212) and a 4-byte fill word, 8 bytes
per item (`BatchItem`, 1067-1074) and 32 bytes per fill (`BatchFill`,
976-), grown by doubling (`batch.rs` 152-177). Glyph's full redraw
writes 187 KB of segments (design/007 "Rasterize"); Line's 73,709
segments (OQ-32) make about 1.5 MB before items, so a set for Line is
about 1.5 to 4 MB after doubling [I; Line's item count is not
recorded]. The second set costs as much again, and only for a caller
that queues while a flush runs. A third set is the alternative to
waiting; rejected, since frame slots stop at two too (`SLOTS`).

### The public surface

**Conclusion: three inherent methods on `MetalRenderer`, one on
`InPlace`, a value type in `spinext-core`; `release` keeps its trait
signature and stops blocking; nothing else changes.**

```rust
// spinext_core::timeline; re-exported as spinext_metal::renderer::TimelineValue
// and spinext_metal::model::timeline::TimelineValue
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TimelineValue(u64);
impl TimelineValue {
    pub const ZERO: Self;
    pub const fn new(n: u64) -> Self;
    pub fn get(self) -> u64;
    pub fn next(self) -> Self;
}

impl MetalRenderer {
    /// The largest value such that every command buffer up to it has
    /// finished. Polls; never blocks. Frozen by a failed command buffer
    /// (design/030).
    pub fn completed(&self) -> TimelineValue;
    /// The value after which the raster can be read: the later of its
    /// writer's value and the pool's layout value at the call, so it
    /// grows when a later flush grows or compacts the pool. `None`
    /// while its fill is queued; `UnknownRaster` if not held.
    pub fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error>;
    /// The one blocking call. Panics above issued or on a failure.
    pub fn wait_until(&self, value: TimelineValue);
}
impl InPlace { pub fn value(&self) -> TimelineValue; }
```

`&self` because the timeline is shared with `InPlace` tokens through
interior mutability (`SharedTimeline`, `Rc<RefCell<..>>`,
`renderer.rs` 777), as `Writers` is (`Arc<Mutex<..>>`, 845). A newtype rather than a bare `u64` keeps values
from mixing with ids and counts (Q5). The type lives in `spinext-core`
(`timeline.rs`; design/015, step rl0) with its field private; `new`,
`ZERO`, `get` and `next` are public because `spinext-metal` issues
values from outside the core crate (D-67). `ready_at` returns `None`
for a queued fill because its value is not known until a flush
commits it; the layer reads `None` as "not ready". A read of a raster needs its
writer complete and also the pool's layout value, since a growth or
compaction moves every held raster's entries; `ready_at` answers with
the later of the two as they stand at the call. A flush committed
after the call that grows or compacts the pool makes the answer
larger, so a caller asks again after each frame it issues rather than
keeping an earlier answer (step tl3a). `bytes(handle)` (design/012's
interface) waits for piece 2.

Stays as it is: `rasterize(&PreparedFill)`, `rasterize_all`,
`render_in_place` and `InPlace`'s promise (D-37 item 3), `flush()`
(it still waits, `batch_hooks.rs` 122-141), `queued_fills()`. The
`Renderer` trait (`spinext-core/src/renderer.rs` 29-76) needs nothing:
the queries serve the retention layer, which piece 2 designs; if it
puts them on the trait, `cpu` and `simd` return completed = issued and
`ready_at` = `Some(0)`, since they finish every call before returning
[I].

### The counters and existing tests

**Conclusion: every counter keeps its meaning; the existing
expectations that change are those of a release of a queued fill
(D-71) and of `ready_at` across a compaction, and two ignored cases
run.**

`COUNTERS.md` defines no wait or buffer counter (it defines S2's tile
and key counts, read in full for "wait", "buffer", "GPU"), so it is
untouched. The counters in question are `FrameLog`'s (`waits`,
`waits_made`, `buffers_created`, `bytes_uploaded`, `bytes_read_back`,
`command_buffers`), `FlushLog`'s and `PoolLog`'s (`renderer.rs`
2463-2505, `batch_hooks.rs` 100-112). Their values change only where
the CPU blocked before and no longer does. The tests that pin them,
and why each stands:

- `gpu_frame_cost` `steady` and `read_back_and_waits` (382-424,
  1383-1452): one `Tally` wait per slot holding a value, as `reclaim`
  makes today, so `waits_made` stays 1 for a steady `render` and for a
  reused in-place slot, 0 on a fresh renderer.
- `added_raster` (452-530): the render before the release waited, so
  `release` learns every slot as `sync_pool` does and the next frame
  uploads the same bytes; set 0 is free, so no buffer is created.
- `full_redraw`, `repeated_full_redraw` (592-679, 1086-1150): releases
  follow a waited frame, so folds and compactions fall where they do
  today; set 1 is never grown.
- `gpu_batch` `after_frame_second_value` (1338-1390), `release_queued`
  (1005-1048), `threshold` and the compaction cases (1595-1955):
  `release_queued` checks only what a released id does and the values
  and pixels of the other fills, which a drop leaves as they are [I];
  releases after `flush()` fold at once. The mutation notes of
  `raster_value_flushes_after_...` and `release_flushes_after_...`
  (`gpu_batch.rs` 195-215) name the wait at `flush_queue`'s top, which
  becomes the set choice; restating those comments needs the owner's
  yes (D-16).
- Changes at tl4 (D-71): `gpu_batch` `after_frame_second_release`
  (`after_frame_second_batch(true)`, 1338-1390) releases a queued fill
  of the second batch, which is dropped and flushes nothing, so its
  `queued_fills() == 0` (1377) and its pool equal to
  `model_pool(&[&first, &second])` (1380-1387) no longer hold, and its
  mutation note names a flush the release no longer makes. In the
  model, `Model::release` (`model/timeline.rs` 882-942) flushes a queued
  fill and panics where that flush would wait; that rule,
  `release_would_wait` (943-951) and the unit test
  `a_release_whose_flush_would_wait_is_undefined` (1609-1622) go. In
  `timeline_model.rs` the shadow's release flushes (498-504), the
  generator skips a release whose flush would wait (1050-1066) and the
  runs assert such skips occur (1196-1202); the cases
  `gap1_release_whose_flush_waits_for_a_set_panics` and
  `..._for_a_compaction_panics` (1543-1592) expect the panic; and
  `gap2_a_release_pending_across_a_compaction` (1594-1643) folds the
  pending release after the compaction. Each becomes a drop with no
  wait, or a fold before the compaction.
- Changes at tl3a: `gpu_timeline` `raster_value_after_a_compaction`
  (175-179, ignored, `raster_value_probe(true)` 836-914) asserts that
  R's ready-at asked after the compacting frame is still R's flush's
  and below the frame's; with the layout value it is the frame's. It
  then runs. In `raster_value_probe(false)` R's ready-at stays R's
  flush's unless the frame's flush grows the pool [I: whether it does
  is not checked here]. `raster_value_after_a_later_flush` (167-171) stays
  ignored until tl4: `raster_value` waits for every flush until
  `flushes` goes, and only then for max(ready-at, layout value) alone.
- `metal.rs`'s `keep_flush` tests and `renderer.rs`'s `wait_each`
  tests: both functions stay, used by the timeline.

## Steps

Each step ends with `scripts/presubmit.sh` green and, from tl2 on,
every GPU test run with `SPINEXT_REQUIRE_METAL=1` (D-21) unless the
owner's ban on GPU work still holds, in which case the step waits.

| Step | What | Kind | Must pass |
|---|---|---|---|
| tl0 | The churn block in `spinext-timing` (below), on today's renderer | no renderer change | its pure tests; its pixel check against `cpu` |
| tl1 | `model::timeline`: values, poll over a completion trait, `wait_until`, the slot states, pending releases, staging choice; pure Rust | no renderer change | the seeded model tests (Testing plan) on every host |
| tl2 | The renderer on the timeline; `release` and staging still wait (`wait_until` of the last flush) | behaviour-preserving: same bytes, same counters | every existing test unchanged; I1 to I3 asserted in debug builds |
| tl3 | `completed`, `ready_at`, `wait_until`, `InPlace::value` public | behaviour-preserving | new GPU cases of the queries |
| tl3a | `ready_at` the later of the writer's value and the layout value | behaviour-preserving; `ready_at`'s answer only | existing tests; `raster_value_after_a_compaction` runs with its expectation changed (above) |
| tl4 | Non-blocking release, a queued fill dropped (Q1 (b)), pending folds, Q2 (a) with pending releases settled before a compaction; `raster_value` waits only until max(ready-at, layout value); the model's release rule and its tests to match | changes when the CPU waits | existing tests, the tl4 changes above; `raster_value_after_a_later_flush` runs; new: release after an unwaited frame makes no `Tally` wait; reuse-after-release case; drop and compaction cases (Testing plan) |
| tl5 | Second staging set | changes when the CPU waits; buffers only where it waited | existing tests; new: queued fills after an unwaited flushing frame make no wait; both sets busy makes one |
| tl6 | `release` polls, learns and folds only with a pending release or a held, unlearned raster (D-81) | changes when the CPU polls; no wait added or removed | every existing test unedited; a unit test of the rule |

design/007's "Waits outside a frame" is amended to match after tl5,
with the owner's yes (as D-37 item 7 amended it before).

## Testing plan

**Conclusion: the bookkeeping is one pure module, tested by seeded
state-machine runs on every host; the GPU tests show the plumbing and
look for reuse violations by pattern; every existing conformance,
golden and counter test runs unchanged. No kernel changes, so the
run's kernel safety rules are met trivially.**

- **Model (tl1).** The `Timeline` is generic over a completion source;
  the test's source lets any subset of in-flight values finish in any
  order at each step, so completed must skip no gap (I1). Operations:
  queue, flush (into a set), render (into a slot), release, fold
  points, `raster_value`, compaction, `wait_until`, poll. A run is 200
  operations from a fixed seed; 10,000 seeds per test; each step checks
  I1 to I8 against a shadow of which values finished. Mutations to
  check: completed advancing past a gap; a fold before ready-at;
  choosing a busy set; `release` calling `wait_until`; a queued fill's
  release committing a flush; a compaction encoded with a release
  pending.
- **GPU, release and reuse (tl4).** On Glyph and Line (Line's frame is
  long enough that the previous frame is likely in flight [I]): render
  frame F in place naming raster R, its token not waited; release R;
  queue a fill of a distinct pattern (a solid rectangle where R was
  not) so that its slot is R's; render G; then F's pixels must equal
  `cpu`'s F and G's `cpu`'s G. A reuse that overwrote R before F ran
  changes F's pixels. The case records through `InPlace::is_complete`
  whether F was still running at the release, and fails if it never
  was over its repetitions, so that it cannot pass vacuously.
- **GPU, drop and compaction (tl4).** A queued fill released after an
  unwaited frame: no command buffer committed, no `Tally` wait,
  `queued_fills()` one less, its slot the next fill's, every other
  raster's value `cpu`'s. A raster released unlearned and still
  pending when a compacting flush is encoded: folded before the
  compaction, every held raster's value `cpu`'s afterwards.
- **GPU, staging (tl5).** As `after_frame_second_batch` with three
  batches and no waits: every raster's value is `cpu`'s; the frame log
  shows one wait only when both sets were busy.
- **Queries (tl3).** `ready_at` is `None` while queued, then a value
  ≤ issued; after `wait_until` of it, `completed()` ≥ it and
  `raster_value` makes no blocking wait.
- **Ready-at and the layout (tl3a).** After a frame whose flush
  compacts the pool, a held raster's `ready_at` is that frame's value;
  after `wait_until` of it, `raster_value` makes no blocking wait.
- **Unchanged:** every conformance, golden, model and counter test in
  `spinext-metal/tests/`; the timing harness's pixel checks.

## What to measure, and when

**Conclusion: one new unit, `churn:{scene}`, compared by A/B between
tl0's commit and tl5's. The build does not wait for it; benchmarking
is held, so the comparison runs when the owner allows it.**

The block (b2b, 1280 × 800, T16, damage 640 × 400 by
`window_damage`; scenes `glyph` and `line`): each frame rasterizes one
fill of the scene again under a new id, renders the frame naming it in
place, releases the id the previous frame named, then waits for the
previous frame's token and keeps this one (a double-buffered caller).
Rows: `frame_wall`, `frame_cpu` (as `paced.rs` 62-88), `release_wall`,
`render_wall` (the `render_in_place` call), `waits` (the render's
`FrameLog::waits`), and `in_flight_at_release`, 1 when the current
frame's token is not complete just before the release (a status query,
identical in both builds). Today the release blocks on the frame just
issued, whose command buffer holds the flush it waits for
(`renderer.rs` 1803-1806) [I].

Verdict, per design/009 "Measurement method": `spinext-timing compare`
of the two binaries built by `spinext/scripts/build-rev.sh`, at least
16 runs a side; a row's difference is established when the 95%
bootstrap interval of the ratio of medians excludes 1 and the ratio is
outside 0.98 to 1.02; back-to-back rows only (D-44), with the drift and
near-zero guards (D-45).

The piece is pure groundwork if `frame_wall` is not established
faster on either scene, or `in_flight_at_release` is near 0 (the GPU
finishes before the CPU reaches the release). It is built either way
(design/012, row "Timeline"). Every existing unit, and the demo
(`demo/window.rs` 378-385 releases after `token.wait()`), waits per
frame, so none will move; the speedups for frame kinds (transform
change, fractional moves) are piece 4's.

## Portability notes

**Conclusion: the bookkeeping is core-portable; polling a Metal
command buffer is Metal's; nothing enters Shapeland's renderer
abstraction.**

`model::timeline` is pure Rust, no Metal type, generic over its
completion source; it lives in `spinext-metal::model` (built on every
host), since it models `metal`'s pool; its value type is
`spinext-core`'s (design/015). Fuchsia's counterpart is its fences
(OQ-32). The Metal part is `status()`, `waitUntilCompleted` and the
one queue's ordering. The retention layer sits below Shapeland's
renderer abstraction (D-53), so Forma never sees a value and stays a
drop-in, unmodified.

## Alternatives considered

- **Completion handlers** (above): a new crate feature and an unknown
  thread; polling suffices at a few command buffers in flight.
- **Per-raster busy-until updated per frame**: O(instances) per frame
  for a bound nothing waits on.
- **Alternating staging sets**: creates buffers in existing tests.
- **Failed values now**: untestable without a fault hook.
- **Folding pending releases in every render**: its reads would enter
  the render's `bytes_read_back`, which tests pin.

## Questions for the owner

**Q1. Releasing a queued fill.** (a) Flush it in a command buffer of
its own, not waited for: that flush can wait for the older staging set
or a due compaction, against I4. (b) Drop it from the queue (D-37
item 1; pick, D-71): no command buffer and no wait; `gpu_batch`'s
`after_frame_second_batch(true)` and the model's release cases change
(D-16).

**Q2. A compaction due while held rasters are unlearned.** (a) The
compacting flush waits for them and for the pending releases, folding
those first, as today's compacting render waits for every flush (pick:
rare, counted); only a group's first flush compacts (design/019,
Q3 (a)). (b) Postpone: unbounded holes
under churn. (c) A kernel that moves the unlearned tail: no wait, a
kernel change.

**Q3. Choosing a staging set.** (a) First free by index, wait for the
older when both are busy (pick). (b) Alternate. (c) Grow a third set
instead of waiting.

**Q4. A failed command buffer.** (a) Panic where first observed
(pick). (b) Failed values and lost handles now.

**Q5. The value's type.** (a) `TimelineValue(u64)` (pick). (b) A bare
`u64`.

**Q6. Timing of the experiment.** (a) Land tl0 first and build
without waiting; A/B when benchmarking is allowed (pick). (b) Hold the
build until the experiment has run.

## What approval covers

The picks above, the public surface as written, steps tl0 to tl5 with
tl3a, and the testing plan. It does not cover the restated mutation comments in
`gpu_batch.rs` (each needs its own yes, D-16), design/007's amendment
or any change to the `Renderer` trait.

## Not known

- On which thread Metal calls a completion handler; whether statuses
  become visible in commit order (the design does not depend on it).
- Whether Metal runs command buffers committed after a failed one.
- What polling `status()` costs per query: about 0.55 µs a release
  made while a command buffer is in flight [I from three sizes,
  retention-layer.md "rl5 as a reorder"]; other queries not measured.
- Whether churn's wait is a measurable share of a frame: the
  experiment.
- Line's item count, hence a staging set's exact size.
