# Spinext on Metal 4's queue, and memory by the page

*Charter (Josh, 2026-12-25). Findings to follow.*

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
