# Spinext on Metal 4's queue, and memory by the page

*Charter (Josh, 2026-12-25); findings below.*

Why: per-tile's coverage pool is one large buffer that is copied when it grows. Metal's
placement sparse buffers (macOS 26) reserve addresses and get memory by the page, 64 KB if
we like, which is one of our chunks; pages are mapped through an `MTL4CommandQueue`, and
Spinext uses an `MTLCommandQueue` (OQ-113). Josh asks why not switch queues altogether.

**Questions**
1. *Sparse buffers.* Who maps, when, and in what order with work that reads the buffer; what
   an unmapped page reads or takes; page sizes; limits; what a mapping may cost (any
   published figure, marked as such); can an ordinary command buffer use one, and how are
   the two queues ordered (events); giving pages back.
2. *The two queues.* Hazard tracking, barriers, residency, argument tables, allocators,
   feedback and errors, timestamps, pipeline compiling, presenting a window image. Which of
   Spinext's promises lean on what the old queue does for it: list every place, by file, in
   the sort-based path and in per-tile (`spinext-pt8`).
3. *The barriers per-tile would need*, step by step, for one frame, two in flight, a growth,
   a release, a failure; and what OQ-110 (frame 2's coverage beside frame 1's drawing) and
   steps side by side (D-181) would add.
4. *What is shared with Vulkan* (floor 1.3, D-135; design/026): barriers, residency, sparse
   binding on the phones we have figures for. What a common description of a frame's steps
   and their accesses could give both, and tests for a missed barrier.
5. *Which Macs and systems* are left out, and whether the old queue must stay beside it.
6. *The order of work* and its cost: the probe first (mapping time, chains and blend on a
   sparse buffer against a plain one, the two queues ordered by an event), then steps that
   can each be checked; what would end it. Not before per-tile's comparison (c1).

**Method**: reading only: the SDK's headers, the bindings crate, our code and reports, public
documents whose robots.txt allows it. Marks as elsewhere: read, measured, inferred, not known.

---

# Findings (2026-12-25)

Nothing was built or run. [R] read (source named), [M] measured (report named), [I] inferred
here, [N] not known. "Headers" are the macOS 26 SDK's Metal headers; "Apple's pages" are its
Metal documentation; "pt8" is per-tile's newest branch.

## The answer

**Do not switch queues for the sake of the pool. Keep the old queue, add one Metal 4 queue
that does nothing but map pages, and order the two with a shared event**, if a probe
confirms two things nobody has written down: that an ordinary command buffer may use a
sparse buffer, and that an event signalled on the mapping queue comes after the mapping.

Why not switch altogether:

- The new queue orders nothing by itself: "In Metal 4, the framework considers all resources
  untracked" [R, Apple's page on the Metal 4 core API]. Two dispatches in one compute pass
  may run at once unless a barrier separates them [R, Apple's page on stages within a pass].
  Almost every dispatch of ours reads what the one before wrote [R, `research/spinext-overlap.md`],
  so nearly every dispatch gets a barrier.
- Our own barriers after every dispatch cost 1 to 9% against Metal's ordering, on the old
  concurrent encoder [M, `spinext/reports/independent-dispatches.md`]. On the new queue: [N].
- What a switch could win is overlap, bounded at 2 to 4% of Paris's zoom frames (D-181), and
  less CPU time encoding, which is [N] for us.
- It replaces binding, completion, timing, retention and presenting at once (section 2).

Two things change the picture. Since macOS 26 the **old** encoders take a queue barrier too
(`barrierAfterQueueStages:beforeStages:`) [R, `MTLCommandEncoder.h`; Apple's page on consumer
barriers says so], and a buffer can be made untracked [R, `MTLResource.h`]: OQ-110 can be
tried on the old queue. And memory "by the page" is in fact **by the heap**: pages are
mapped from placement heaps that we make, so memory goes back when a whole heap is unmapped
and dropped [I, `MTL4CommandQueue.h`, `MTLHeap.h`]; whether a heap takes memory before its
pages are mapped is [N].

## 1. Sparse buffers

| Question | Finding |
|---|---|
| Making one | `newBufferWithLength:options:placementSparsePageSize:` on the device, macOS 26.0 [R, `MTLDevice.h`]; 1 GiB made here with 0 bytes behind it [M, OQ-113] |
| Page sizes | 16, 64, 256 KB [R, `MTLResource.h`]; 64 KB is one chunk (design/037) |
| Who maps | The Metal 4 queue itself, not a command buffer: `updateBufferMappings:heap:operations:count:`, each operation a range of pages and a page offset in a placement heap whose `maxCompatiblePlacementSparsePageSize` is at least the buffer's [R, `MTL4CommandQueue.h`] |
| Order with work on that queue | Mapping is the stage `MTLStageResourceState`; the header tells the caller to place a barrier against it (said of textures; for buffers [I]) |
| Order with the old queue | Events work across both kinds of queue [R, Apple's core API page]: `signalEvent:value:` on the new one, `encodeWaitForEvent:value:` on ours, which pt8's test gate already uses [R, `per_tile_queue.rs`]. Whether the signal waits for a mapping: [N] |
| An unmapped page | Reads zero, a write does nothing (tier 1) [R, `MTLResource.h`]: a mistake draws holes and faults nothing |
| Giving back | Unmap with a nil heap; mappings can also be copied between sparse buffers [R]. Memory returns with the heap [I] |
| An ordinary command buffer using it | Not forbidden in the headers; [N] |
| Hazard tracking of it on the old queue | [N]; design/037's item 6 leans on it |
| Limits, time to map | No limit stated beyond the buffer's length; no published figure found in the pages read [N] |
| Bindings | objc2-metal 0.3.2 has the buffer, the heap property and the queue's calls; it lacks `supportsPlacementSparse` (26.4), which needs a hand-written message send [R] |

## 2. The two queues

| Topic | Old queue | Metal 4 queue [R, headers unless marked] | Where Spinext leans on the old one [R] |
|---|---|---|---|
| Order | Tracks every buffer; a serial encoder runs dispatches in turn | Nothing tracked; barriers name stages, never a resource; fences | `kernels.rs` (`encode_place`: each dispatch sees the one before), `batch.rs`, `flat.rs`, `raster.rs`, `renderer.rs`; pt8 `per_tile.rs` (`Part`), `per_tile_frame.rs` (merge's indirect arguments), `per_tile_queue.rs` (module comment; a released chunk given out again at once); design/039 (render N+1 after copy N) |
| Retention | A command buffer retains what it uses | No strong references [R, Apple's page] | `kernels.rs` (`command_buffer`); a replaced pool or slot-word buffer lives on through the frame that reads it |
| Residency | Implicit | Residency sets on the queue (32 at most) or the command buffer; required [I] | every buffer made in `batch.rs`, `renderer.rs`, `raster.rs`, `flat.rs`, `images.rs`, `per_tile.rs` |
| Binding | `setBuffer` per dispatch | Argument tables, 31 buffers at most, bound by address | one helper each: `metal.rs` (`dispatch_at_in`), pt8 `per_tile.rs` (`bind`) |
| Completion, errors | `status`, `waitUntilCompleted`, `error` per command buffer | None of these: a feedback block per commit (error, start, end) or a shared event | `metal.rs` (`wait`, `Statuses`), `images.rs`, `renderer.rs` (trace), `per_tile.rs` (clear), `per_tile_queue.rs` (`run_and_wait`); design/030's polling |
| Timing | `GPUStartTime`/`GPUEndTime` per command buffer | Per commit; timestamps into a counter heap | `renderer.rs` (trace), `batch_hooks.rs`, `xform_hooks.rs`, `images.rs`, `per_tile_hooks.rs` |
| Allocation | 64 uncompleted command buffers a queue | Command buffers reused; an allocator a frame in flight, reset when it completes | `per_tile_queue.rs` (the gate counts to 64) |
| Compiling | Device calls | `MTL4Compiler`; whether a pipeline made the old way is accepted: [N] | `metal.rs` (`compile`, `make_pipeline`) |
| Presenting | `presentDrawable` in a command buffer | `waitForDrawable`, commit, `signalDrawable`, then the window image's own `present` | `spinext-timing`'s `window/present.rs`; design/039 |

## 3. The barriers per-tile would need

Stage barriers only; "intrapass" orders within one pass and touches no other [R, Apple's page].

| Moment | Barriers |
|---|---|
| A chain (12 kernels, 10 parts) | intrapass dispatch to dispatch before each part and within each scan: about 12 |
| Growth by copy | blit to dispatch before the chain; by mapping: resource state to dispatch, or the event |
| A frame (clear, keys, list, sort, merge, blend) | one consumer barrier, dispatch to dispatch, against the chains; 5 intrapass |
| Copy to the window image | consumer barrier, dispatch to fragment; then `signalDrawable` |
| Two in flight | none more: the consumer barriers hold every later pass, which is today's order |
| Release | none while frames run in turn; a page is unmapped only once the last frame reading it completed (the timeline knows) |
| Failure | per commit, not per command buffer; the queue's state after one: [N]. A reset unmaps the whole range in one operation |
| OQ-110 | leave out the chain's barrier against frame 1's blend: needs chunks and slot words that frame 1 reads kept from reuse until it completes, at design/037's two-in-flight capacities |
| Steps side by side | chains' like dispatches between shared barriers (m1's form c), scratch a chain: 96 MB at 2^20 slots [R, overlap study] |

## 4. Shared with Vulkan

| | Metal 4 | Vulkan 1.3 | Common |
|---|---|---|---|
| Barriers | stages only | stages and accesses, a buffer range if wanted [I] | design/026's access table and planner: "a barrier before this dispatch" serves both; on the old queue it is a checker |
| Completion | shared event | timeline semaphore [R, design/026] | `Completion` under `Timeline` |
| Retention | ours | ours [R, design/026] | deferred release |
| Sparse | placement heap, mapped on a queue | sparse binding, bound on a queue, ordered by a semaphore [I] | a pool form: address range, page table, heaps |
| Phones with it | | [N]: the report site forbids automated reading; our Vulkan findings have no figure | the several-buffer form stays (OQ-109) |

Tests for a missed barrier: the planner's planted omissions, with no GPU [R, design/026 v1];
on the GPU a hook that delays each producer in turn, bytes equal to the CPU model's [I];
Vulkan's synchronization validation [R, design/026]. Whether Metal's validation reports one: [N].

## 5. Left out

Metal 4's family and queue: macOS and iOS 26.0; the support query 26.4 [R, `MTLDevice.h`].
Apple silicon only [I]; Intel Macs and systems before 26 are out. The repository states no
oldest system [N]. The old queue and growth by copy stay for them either way.

## 6. The probe, then the work

One test file, after c1. Each rule is fixed now.

| Row | Does | Go | Stop |
|---|---|---|---|
| p1 | A chain and a blend from an old command buffer on a sparse pool | bytes equal the plain pool's | any difference or error: the mapping-queue path ends |
| p2 | Map on the Metal 4 queue, signal, old command buffer waits and writes the new pages; and unmap behind a reader; 1,000 times | no write lost | one lost: ends, unless a barrier on that queue repairs it |
| p3 | Time to map 1, 16, 256, 4,096 pages, CPU call and until the event | under the copy's time at the same pool size (`time_per_tile_growth`) and flat in the pool's size | above it at 256 pages |
| p4 | Chains and blend, sparse against plain, Tiger and Paris | ratio at most 1.02 | 1.04 or more (eight pages cost 4 to 10%) |
| p5 | Memory behind a heap before mapping, after, after unmapping and dropping it | returns on drop: fixes the heap's size | never returns |
| p6 | Read and write of an unmapped page | zero, nothing, no error | an error |
| p7 | Writer after reader on the sparse buffer, held by the gate | ordered as today | not: item 6 needs the event |
| p8 | A per-tile chain on the Metal 4 queue with its barriers | at most 1.03 of the old queue: a switch is worth a design | more: the switch rests |

Then, each checked by bytes against the CPU model and a memory row: (s1) a sparse form of the
pool beside the two built, heaps of a fixed size, the mapping queue and its event; (s2)
unmapping, heaps dropped, the reset; (s3) the query and the fallback. Ends it: p1, p2 or p4
at stop, or p3 slower than the copy.

## For Josh

1. **Switch altogether?** (a) no: old queue plus a mapping queue (pick); (b) a switch
   designed after per-tile lands, if p8 passes; (c) now.
2. **Oldest system.** (a) keep growth by copy as the fallback (pick); (b) 26.4 and Apple
   silicon only.
3. **p8 in the probe?** (a) yes, it puts a number on "why not switch" (pick); (b) no.
4. **OQ-110's route.** (a) untracked buffers and the old encoders' queue barrier, after
   per-tile (pick); (b) wait for a switch; (c) drop.
5. **The access table for per-tile.** (a) written with the first step that places a barrier
   of our own, as a checker on Metal (pick); (b) at the port.

Not settled here: everything marked [N] above, chiefly p1, p2, the mapping's time, whether
a heap commits memory lazily, and sparse binding on phones.
