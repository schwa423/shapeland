# 008: Spinext's rasterize emit, bounded work per thread

Status: Approved (2026-12-16)
Amends: [design/007](007-spinext-metal-performance.md), "Rasterize:
deferred, batched, written into the pool" (the sentence "Count and
emit run one thread per segment of the batch")
Answers: none

## Summary

Count and emit run one thread per *item*, a run of at most 8 grid
cells of one segment along its longer axis, instead of one thread per
segment. A thread starts in the middle of a segment from a state it
computes directly, and walks at most 16 pieces. The pieces and their
order are bit for bit what they are now. A batch's emit time then
depends on how many pieces it has, not on its longest segment.

## Context

design/007's rule is that no stage's time may follow one item's
size. Its rasterize breaks the rule: count and emit give each segment
one GPU thread, which walks the segment's pieces one after another at
about 3.8 µs per piece, so the stage lasts as long as the longest
segment in the batch. Measured on the Glyph scene (385 fills, 11,693
segments, 41,609 pieces; step p4, M1 Max, back to back):

| | GPU time |
|---|---|
| emit | 2.21 ms |
| count | 0.09 ms |
| scan, sort (4 passes) and reduce together | 0.40 ms |
| the same emit with one fill replaced, a rectangle whose two vertical edges cross 576 pixels each | about 0.2 ms |

One fill sets the stage's time. A segment can cross the whole
surface, so nothing bounds it but the surface's size: a full-height
edge at 1280 × 800 costs about 3 ms, a full-surface diagonal about
8 ms. Half the pieces per segment are 2 or fewer and 99% are 22 or
fewer, so within each group of 32 GPU threads most wait for the
longest. A full redraw of the scene takes 4.9 ms against a 3 ms
target; with the rectangle replaced it measures 2.7 ms.

The arithmetic below is worked out and checked in
[the proposal note](../research/spinext-emit-items-proposal.md).

## Terms

- **Piece:** the part of a segment inside one pixel, with its cover
  and area (SPEC R25, R26).
- **Major axis** of a segment: y when |dy| ≥ |dx|, else x. **Major
  lines** are the pixel grid lines of that axis the segment crosses;
  they cut it into **cells**. A cell holds at most 2 pieces, because
  the segment moves at most one pixel along the other axis while it
  crosses one along the major axis.
- **Item:** at most B = 8 consecutive cells of one segment.

## Goals

1. Emit and count do bounded work per thread: at most 2·B = 16
   pieces, for any segment.
2. Emitted pieces, their order, and everything after them (sorted
   keys, entries, row tables, headers, pixels) are bit for bit
   unchanged.
3. The Glyph batch's rasterize takes about 0.5 ms of GPU time (2.7 ms
   now), and no single segment, whatever its length, adds more than
   a few tens of microseconds.

Non-goals: flattening on the GPU, or rasterizing segments the CPU
has not seen (OQ-31); any change to the sort, reduce or the pool.

## Design

**The item table.** When a fill is queued, the CPU already visits
each segment to bound its pieces. It also cuts each segment that is
not horizontal into items and appends one 8-byte record per item,
(segment index, first cell), to a persistent staging buffer. A
segment of M major lines has M + 1 cells and ⌈(M + 1) / 8⌉ items.
The Glyph batch has about 12,000 items for its 10,837 sloped
segments: about 95 KB more to upload per full redraw.

**The start state.** A thread whose item starts at cell c > 0 must
reproduce the state the serial walk has when it reaches major line
U = U_{c−1}: the point on the line and how many lines of each axis
it has consumed. With N = v0·(u1 − U) + v1·(U − u0) (u the major
coordinate, v the other) and d = |du|, one 64-bit division gives
q = ⌊N / d⌋ and the remainder r:

- the point is (U, q + [2r ≥ d]), which is the SPEC's rounding (R24);
- the major lines consumed are c;
- the minor lines consumed follow from q and v0 by floors of
  divisions by 32 (shifts).

From that state the kernel runs today's loop for at most 16 pieces
and stops at the item's last cell. An item's first piece position in
the output comes from the scan, as a segment's does now.

**Count** runs over items the same way (it needs only the number of
pieces per item); the scan runs over items; emit runs one thread per
item. The chain keeps its 20 dispatches. One buffer is added (the
item table).

**What stays.** The piece key, the sort, reduce, the pool, the
bounds and the cut of a batch at the piece capacity are unchanged.
design/006's chunked path for a single fill over the piece capacity
stays: it exists for buffer capacity, not for thread time.

**Expected cost** (estimates from the measured 3.8 µs per piece; not
measured): a thread walks at most 16 pieces, about 65 µs; all items
run side by side, so emit is about 65 µs for the Glyph batch and for
any worst case (full-height edge, full-surface diagonal, full-width
near-horizontal line), count under 10 µs, the rasterize batch about
0.5 ms, and a full redraw of the Glyph scene about 2.3 ms after
design/007's steps p5 and p7.

**Crates touched.** `spinext-core::layout` (`BatchItem`, B),
`spinext-metal` (the model's `batch_tables`, `emit_batch`, a form of
`segment_pieces` that starts at a cell; `rasterize.metal`'s
`raster_count` and `batch_emit`; staging in `batch.rs`).

## Steps

| Step | What | Passes when |
|---|---|---|
| e1 | tests first: the layout, model stubs, tests | they fail at the stubs only |
| e2 | the model and the kernels | stage equality; every earlier expectation of pieces, sorted keys and the pool unchanged; pixels |
| e3 | timing | emit's GPU time for the Glyph batch and for three worst-case segments, against goal 3 |

Tests added: an item's pieces, concatenated over a segment's items,
equal the segment's pieces (generated segments, and exhaustively over
a small grid including segments through grid corners); a batch of
long segments and of segments through grid corners in the GPU stage
check; no item yields more than 16 pieces.

## Portability

Core-portable: the item table and the start state are plain integer
arithmetic on segments, with no dependence on Metal. Nothing here
touches the renderer boundary or Forma.

## Testing plan

As the steps say. The GPU stage is compared with the model byte for
byte as now; the model's item form is compared with the existing
per-segment walk, which stays as the reference inside the model.

## Alternatives considered

- **One thread per piece.** Exact and needs no item table, but a
  thread must find its piece by counting grid-corner crossings and
  two binary searches, about 25 divisions per thread: more work per
  piece than the walk it replaces.
- **One thread per pixel row of a segment.** Unbounded for a
  near-horizontal segment; taking the major axis makes it this
  design with B = 1 and an item table as long as the pieces.
- **Cutting long segments into shorter segments on the CPU.** Not
  exact: the cut point is rounded, so the halves lie on different
  lines. It changed the pieces of 64% of the segments tried.
- **Items found on the GPU** (items per segment in closed form, a
  scan, each thread finding its segment by binary search): no item
  table and no CPU work per segment, for three more dispatches and a
  search per thread. Not chosen now because the CPU visits every
  segment at queue time anyway. It is the form to take if segments
  come to live on the GPU (OQ-31).

## Choices made at approval

Josh approved the pick in each, 2026-12-16 (D-30).

1. **Q1, the cure:** items of 8 cells built by the CPU, as above.
   Pick: yes.
2. **Q2, B:** 8 cells (16 pieces at most per thread; about 12,000
   items for the Glyph batch). 4 halves the bound and nearly doubles
   the table; 16 the reverse. Pick: 8, with the timing step free to
   change it on measurement.
3. **Q3, where items are found:** on the CPU now; on the GPU when
   OQ-31 is taken up. Pick: as stated.

## Open questions

None new. Not known: whether the 3.8 µs per piece is the emulated
64-bit division or the store; step e3's profile will say, and a
division-free stepping of the rounding, checked exact in the note,
is available if it is the division.
