# 037 — Spinext: per-tile's coverage memory in chunks
Status: Draft
Answers: OQ-56; OQ-83 in part. Amends design/034: section 4 ("Memory"), "Kept for a
port", section 5's recovery row, and steps t2 to t6, t8 to t10 and c1 as "Steps"
says; design/014 gains one invariant. Basis:
[research/spinext-gpu-allocation.md](../research/spinext-gpu-allocation.md) ("the
study"), D-140, D-84, design/014, design/030.

## Summary

**Today's plan gives each chain a range of the pool sized by a bound made before the
GPU has placed the outline, up to 8 times what is used. Proposed: coverage lives in
chunks of 64 KB in up to 8 buffers; the GPU places each chain's coverage at one
running counter; the CPU keeps enough free chunks listed ahead of it. Part A stocks
them by the bound, so no frame can run short. On the eight measured rows it needs
less memory than today when each frame is waited for, and no more with two frames
in flight. Part B, stocking by need with a redo on a miss, is described and not
proposed.**

- **Gained, for coverage:** no compaction; no copy for the first eight growths, then
  one page at most; no second pool beside the first (up to 973 MB today); OQ-56's
  binding limit met.
- **Prices:** the blend chooses among buffers for each block it reads (measured in
  t3). The pool ends at 1 GiB; today's model allows 4. **Shapes of mixed age: at
  worst one kept block holds 64 KB, and an hour of such typing fills the pool; the
  repair, making the emptiest chunks' shapes again, is built when a row asks.**
- **Not ended:** Tiger at 2048 x 2048 crossing a detail level needs 1.30 of the
  sort-based pool (89 MB against 68), 1.52 with two frames in flight. Agreed is
  1.25; D-140 allowed 1.71.

| Question for the owner | Pick |
|---|---|
| Q1. Several buffers from the start | yes; one buffer if t3's figure fails |
| Q2. Chunk size | 64 KB |
| Q3. Stock (answered) | by the bound, plus a spare set at creation; by need refused until part B |
| Q4. When | before t2, as a follow-up to the CPU model |

## Terms

- **Slot word**: 4 bytes for a 16 x 16 pixel tile of a shape: empty, solid, or the
  place of a **block** (256 coverage bytes). **Chain**: the fixed dispatches that
  turn a batch of shapes into slot words and blocks. **Holding**: what a batch's
  rasters keep of the pool. **Bound**, **use**: the CPU's limit on a chain's
  blocks; those written.
- **Chunk**: 256 blocks in a row. **Page**: one buffer of chunks. **Stock**: free
  chunks listed ahead of the counter. **Read**: the CPU taking a completed chain's
  totals at a poll, never a wait.
- Marks: [M] replayed from logged requests (the study); [R] read in source; [C]
  computed; [I] inferred. Nothing here has been timed.

## Context

A chain already packs its blocks at base + rank; only base and end come from the
CPU [R, model `per_tile/raster.rs`]. What remains is the reserved range, with its
holes, compaction and copy at growth. t2 waits for the rule's merge.

## Goals / Non-goals

Goals: part A, ready to build, and the figures that judge it. Non-goals: a
tighter bound; fewer bytes (OQ-84); building part B.

## Design

```
slot word   [ kind 2 | block in page 19 | page 11 ]      (chunk: high 11 of the 19)
chain k     n = first_k + rank;  chunk id = ring[(n >> 8) & 32767]
ring        ... | used | stocked chunks        | free to write ...
                       ^low    ^next    ^high  ^limit of chain k = the stock's end
pages       [ 0 ][ 1 ] ... at most 8, each at most 128 MiB;  words: a buffer apart
```

### Part A

1. **The word.** Unchanged in form: `BLOCK_BITS` is 19 with pages, the page 11
   bits; in the one-page form it stays 24 (4 GiB). One constant, compiled in [R,
   `layout.rs` carries both]. No block index is assumed contiguous or ascending.
2. **Slot words stay ranges.** Their number is exact before a chain is encoded, so
   the CPU hands them out in whole-raster runs, in a buffer of their own, which
   grows by a quarter or is compacted by today's copy (`rebase` stays). They are
   0.2 to 12 MB of the rows.
3. **The claim.** One 32-bit word, `next`, counts blocks. `args`, which reads only
   the totals [R], moves before `slots` and makes the claim: no dispatch is added
   (D-84). One invocation adds min(need, bound) to `next` (the need is the low 20
   bits of the summed word) and stores the old value and the whole need in the
   totals. Chains run in commit order on one queue, so places repeat. A slot of
   rank r takes block `first + r`.
4. **The ring.** 2^15 chunk ids (128 KB), made once, never replaced. Its size
   divides 2^24, so `(n >> 8) & 32767` runs through the wrap of `next`, which
   Paris at 2048 reaches in four minutes of zooming [C]. A chain tests
   `rank < limit − first` in wrapping arithmetic; past it a slot gets no block
   and the chain sets `ERR_SHORT`, which in part A only a fault in the CPU's
   books can set. The CPU counts in 64 bits. **I12** (design/014): the CPU writes
   a ring entry only at or past the largest limit of any encoded chain, only
   over an entry below `low`, and before committing the chain that may read it.
5. **Stock by the bound: two counts.** `low` is first + count of the last chain
   read. `high` is `low` plus the bounds of every chain encoded and not yet read,
   worked out again at each read. **Invariant, tested before each chain: low ≤
   `next` when the chain runs ≤ high, and high + bound ≤ the stock's end, which
   is the chain's limit.** If the stock is short the CPU polls, then appends free
   chunks, then grows. What a chain does not use stays stocked.
   **The spare** is one setting, given when the renderer is made: bytes, rounded
   up to chunks, kept free beyond the bound. Bytes, since a memory budget is
   stated in them and they outlive a change of chunk size. The default, 0, covers the bound: no frame runs short. More means fewer growths
   in mid-scene, for that much memory; a phone sets 0. The setting's other side,
   stock by need, is refused at creation until part B exists.
6. **When a chunk is free again.** A holding lists (first, count) for each chain
   that made it, once read; a chunk counts the holdings with blocks in it. It
   goes to the free list, once, when its count is 0 and `low` is past its last
   block. No wait: the chain that reuses it is committed after every render that
   could name the raster (design/014). A release before the read is settled at
   the read.
7. **Growth, and the largest frame.** The first eight growths add pages, the
   larger of what is missing and a quarter of the pool; nothing is copied. With
   eight pages, the smallest page's buffer is replaced by a larger one under the
   same page number: a GPU copy, chunks at the same offsets, no word, id or ring
   entry changed, the old buffer alive until the copy completes. **The largest pool is 1 GiB.** A chain whose bound does not
   fit is refused before it is encoded: `PoolFull`, nothing changed, as today.
8. **Recovery.** `recover()` (design/030) empties ring, counts, free list and
   unread totals, and sets `next` to 0.
9. **Mixed ages.** A chunk is held while one block in it lives. Worst case [C]: 20
   short-lived blocks a frame and one 1-block shape kept from each chunk hold
   176 MiB after ten minutes and the whole pool after an hour, for 4.3 MB in
   use; then `PoolFull`. Typical cases are far below [I]. "Blocks held in chunks"
   is counted from t1c on. The repair, later: where held passes twice the use and
   16 MiB, the rasters of the emptiest chunks are made again (OQ-106).
10. **Memory** [M]. Waited for: use(n−1) + bound(n), and both views' words. Two
    in flight: bound(n) + bound(n+1), the frame before being read and released by
    then; if it is not, its use is added (13 to 529 MB).

| Zoom row, placed shapes, MB | Sort-based pool | Today (D-140) | Part A, waited for | Part A, two in flight | In use |
|---|---|---|---|---|---|
| Tiger 1280, second zoom; crossing | 17; 34 | 11; 37 | 7; 33 | 11; 37 | 3; 7 |
| Tiger 2048, second zoom; crossing | 35; 68 | 40; 117 | 25; **89** | 40; **104** | 9; 19 |
| Paris 1280, second zoom; crossing | 281; 281 | 179; 208 | 144; 176 | 177; 208 | 112; 95 |
| Paris 2048, second zoom; crossing | 558; 556 | 447; 541 | 259; 349 | 363; 453 | 153; 145 |

    The sort-based and today's columns are for frames waited for. Today's ranges
    reserve two bounds either way [I]; the sort-based pool with two in flight is
    not known. The four prepared rows have no figure.
11. **The CPU model** (branch `spinext-pt-model`) [R, counted]: `pool.rs` (228
    lines, 83 of tests) keeps ranges for words and gains chunks; 43 to 60 lines
    in six other files; 209 lines of pool tests. About 500 lines rewritten of
    4,000, and 150 for a queue that runs late [I].
12. **Counters.** Added: chunks stocked, blocks held in chunks, pages.
    `FrameParams.blocks` goes.
13. **Tests that pin places** compare through the word: each slot's kind and the
    256 bytes it names: the pool's move test, `assert_marks`, `slots_of`, the
    growth, compaction and refusal tests, `replaced` in the panning test, the
    chain test of bytes outside its range, two places in
    `per_tile_model_equals_cpu.rs`. New: the counter started 1,000 blocks below
    2^32; two frames in flight; a release before the read; a chunk shared by
    chains released apart; I12; a chain past its limit writes nothing and reports
    its need (by a hook); with a spare, the stock past `high` holds bound plus
    spare after each chain while the pool can grow, and stock by need is refused.

A model of items 3 to 7 ran 300 random histories of 400 frames with no short
chain and no block handed out twice; four other readings of the text each failed
in all 300 [C].

### Part B, not proposed

Stock by need: the bound times the highest use-to-bound ratio read, times 1.25.
Tiger 2048 crossing falls to 31 MB, or 85 with the views in the other order and
one redo; 7 of 1,102 logged frames run short [M]. The owner's policy: drop the
frame and redo it (the study, section 3). The blend is a direct dispatch [R,
model `blend.rs`]; B would give it indirect arguments or a test of one word.
**A holds ready, and nothing more:** `ERR_SHORT` apart from a wrong bound; a
short chain writes no block and reports its whole need; a chain's inputs outlive
the read of its totals.

### What decides it

- **The blend.** With one page a block's address is its index times 256, as with
  ranges, so nothing sends the design back to them. The cost is choosing among 8 bindings. t3 times the blend on the pan
  rows with the pool forced into 1 page and into 8. **If 8 pages take over 1.03
  of 1 page's blend time on any pan row, twice, the pool is one page** on Metal,
  with `BLOCK_BITS` 24: growth then copies the whole buffer, ids and words do not
  change, the rest of part A stands, and pages return at a port.
- **The raster part.** t2 times a chain with and without the ring and the page
  choice. Over 1.02, twice, goes to the owner.

## Steps: what changes in design/034's

Another agent writes each step's tests first (D-19), t1c's included.

| Step | Loses | Gains | Lines [I] |
|---|---|---|---|
| t1c (new, on `spinext-pt-model`, before its merge) | block ranges and their moves | items 3 to 9, the spare; a late queue for tests | 650 |
| t2 | base and end in a chain's parameters | `next`, the ring, `ERR_SHORT`, a totals word, the page chosen in `cover` (one a group); its timing | +80 |
| t3 | | the page chosen in the blend; a hook to force pages; its timing | +60 |
| t4 | growth by copy and compaction for blocks; "the replay gives the computed capacities" | free list, pages, a page enlarged, I12, the reset, the spare as an argument at creation; "the replayed capacity, page rule included" | −100 |
| t5 | "all twelve rows within 0.02 of computed" | the eight placed rows not above the waited column by more than 0.02 | 0 |
| t6 | | the page chosen in `resolve`; a split shape's holding of several chains | +30 |
| t8 | | chunks shared by chains released apart; a paced row with two frames in flight | +120 |
| t9, t10, c1 | the row "old and new pool together" | item 10's capacities: Tiger 2048 crossing up to 1.32 waited for, 1.54 paced | 0 |

design/034's recovery row reads "its holdings, and its bound
leaves `high`".

## Portability notes

- All inside Spinext; the renderer boundary does not change.
- **Vulkan and phones (D-103).** A page of at most 128 MiB meets the least binding
  a driver must give (OQ-56). The blend binds about 13 buffers, 16 with images
  [R]; eight pages make 20 and 23, against 4 a stage in Vulkan's core and 30 in
  its 2022 profile (design/026). Robust access is off in timing runs: the ring's
  test is the kernel's own. The claim is one add a chain by one invocation, so
  nothing contends; chain k+1 must see chain k's sum, which on Vulkan needs a
  barrier. A switch over constant bindings always works; the number of pages
  compiled in (1, 2, 4, 8) lets a one-page pool pay nothing [I].
- **Metal** gives buffer atomics the relaxed order only [R, `metal_atomic` in the
  system's runtime compiler].

## Testing plan

Item 13; mutations on the CPU model only; its replay of the logged requests must
give item 10's two columns.

## Alternatives considered

- **Ranges with the end returned; one counter in a range:** holes, waits in
  mid-frame, copies of up to 3.4 GB [M]. **Joining eight pages:** passes 128 MiB.
  **A chunk a shape:** 3,263 MB lost on Paris [M].

## Questions for the owner

**Q1. Several buffers from the start.** (a) Yes; one buffer if t3's figure fails
(pick): the first eight growths copy nothing. Price: the blend's choice, measured
before anything rests on it, and a pool that ends at 1 GiB, beyond which a frame
is refused. (b) One buffer on Metal, pages at a port: 4 GiB; growth copies up to
1,449 MB over a scene's first frames, and the port finds the blend's cost late.

**Q2. Chunk size.** (a) 64 KB (pick). (b) 16 KB: a kept block holds a quarter as
much; the ring is four times as long. (c) 256 KB: the reverse. Not measured.

**Q3. Stock: answered.** By the bound, with the spare of item 5 a setting at
creation; stock by need is that setting's refused side until part B.

**Q4. When.** (a) Before t2 (pick): one step on the model; t2 to t4 are built
once. (b) After the comparison: it judges ranges, and t2 to t4 are built twice.

## What approval covers

t1c; design/034's steps as amended; I12; D-140's exception read as 1.30 and 1.52,
each with 0.02; the two stop figures; the 1 GiB limit. Not covered: part B; item
9's repair; any kernel before the rule's merge.

## Open questions introduced

- **OQ-106 — Chunks held by rasters of mixed age:** what typing and scrolling
  really hold, and when item 9's repair is built.
- **OQ-107 — Stock by need (part B):** built only when a memory row asks.
