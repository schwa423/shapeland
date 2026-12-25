# 037 — Spinext: per-tile's coverage memory in chunks
Status: Draft
Answers: OQ-56; OQ-83 in part. Amends design/034: section 4 ("Memory"), "Kept for a
port", and steps t2 to t5, t8 to t10 and c1 as "Steps" below says. Basis:
[research/spinext-gpu-allocation.md](../research/spinext-gpu-allocation.md) ("the
study"), D-140, D-84, design/014, design/030.

## Summary

**Today's plan gives each chain a range of the pool sized by a bound made before the
GPU has placed the outline, up to 8 times what is used. Proposed: the pool is chunks
of 64 KB in several buffers; the GPU places each chain's coverage at one running
counter; the CPU only keeps enough free chunks ahead of it. Part A stocks them by the
bound, so no frame can run short, and every measured row needs less memory than
today. Part B, stocking by need with a redo on a miss, is described and not
proposed.**

- **Gained:** no compaction, no copy at growth, no second pool alive beside the
  first (up to 973 MB today), OQ-56's binding limit met.
- **Price:** the blend chooses among several buffers for each block it reads. Step
  t3 measures it; the stop figure is in "What decides it".
- **Not ended:** Tiger at 2048 x 2048 crossing a detail level needs 1.30 of the
  sort-based pool (89 MB against 68), over the agreed 1.25. D-140 allowed 1.71.

| Question for the owner | Pick |
|---|---|
| Q1. Several buffers from the start | yes, one buffer if t3's figure fails |
| Q2. Chunk size | 64 KB |
| Q3. Stock | by the bound only; part B waits until memory asks |
| Q4. When | before t2, as a follow-up to the CPU model |

## Terms

- **Slot word**: 4 bytes for a 16 x 16 pixel tile of a shape: empty, solid, or the
  place of a **block** (256 coverage bytes). **Chain**: the fixed dispatches that
  turn a batch of shapes into slot words and blocks. **Holding**: what one chain's
  rasters keep of the pool. **Bound**, **use**: the CPU's limit on a chain's
  blocks; the blocks written.
- **Chunk**: 256 blocks in a row. **Page**: one buffer of chunks. **Stock**: free
  chunks listed ahead of the counter.
- Marks: [M] replayed from logged requests (the study); [R] read in source; [I]
  inferred. Nothing here has been timed.

## Context

A chain already packs its blocks: block = base + rank, the rank from its own prefix
sum; only base and end come from the CPU [R, model `per_tile/raster.rs`]. What
remains is the reserved range, with its holes, its compaction and its copy at
growth. t2, the first GPU step, waits for the rule's merge: nothing built is lost.

## Goals / Non-goals

Goals: part A, ready to build; what each step changes; the figure that judges it.
Non-goals: a tighter bound; coverage in fewer bytes (OQ-84); building part B.

## Design

```
slot word   [ kind 2 | block in page 19 | page 11 ]
                         |  high 11 bits: chunk     low 8: offset
chain k     n = first_k + rank          (first_k: the counter when k ran)
            chunk id = free[n >> 8]     (page, chunk in page)
free[]      | used ... | stocked: s chunks | not yet written |
                         ^ counter          ^ limit of chain k
pages       [ buffer 0 ][ buffer 1 ] ... up to 8, each up to 128 MiB
```

### Part A

1. **The word.** Unchanged in form. `BLOCK_BITS` becomes 19, the page 11 bits; the
   model's word already carries both [R, `layout.rs`]. No block index is assumed
   contiguous or ascending anywhere.
2. **The claim.** One word, `next`, counts blocks. After a chain's second prefix sum
   has its exact need, one invocation adds it to `next` and stores the old value
   in the chain's totals. Chains run in commit order on one queue, so places
   repeat and nothing contends. A slot of rank r takes block `first + r`: one
   read of `free[]` more for each slot with bytes.
3. **The free array.** Chunk ids, 4 bytes each, written by the CPU. Each chain
   carries the index its stock ends at and tests it before reading; past it, the
   slot gets no block and the chain sets `ERR_SHORT`. In part A no input sets it.
   The CPU writes only entries beyond every committed chain's limit, and reuses
   entries below the last `first` it has read.
4. **Stock by the bound.** Before a chain is encoded, the stock ahead of the CPU's
   own count of `next` (advanced by bounds, corrected when totals are read) must
   hold the chain's bound. If not: released chunks are appended; failing that, a
   page is added, the larger of what is missing and a quarter of the pool, and
   **nothing is copied**. What a chain does not use stays stocked for the next.
5. **When a chunk is free again.** The CPU reads a chain's blocks (first, count)
   from its totals at a poll, as the sort-based `learn` does. A chunk counts its
   holdings; consecutive chains share one, so none is wasted. It is free when the
   count is 0, the releasing command buffer has completed (design/014) and `next`
   has left it. A release before the totals are read waits for them.
6. **Pages.** At most 8, bound together. A 9th growth joins them into one by a GPU
   copy that rewrites words by a delta a page: the only move left.
7. **Memory** [M]: the peak is the old view's use plus the new view's bound.

| Zoom row, placed shapes | Sort-based pool, MB | Today (D-140) | Part A | In use |
|---|---|---|---|---|
| Tiger 1280, second zoom; crossing | 17; 34 | 11; 37 | 7; 33 | 3; 7 |
| Tiger 2048, second zoom; crossing | 35; 68 | 40; 117 | 25; **89** | 9; 19 |
| Paris 1280, second zoom; crossing | 281; 281 | 179; 208 | 144; 176 | 112; 95 |
| Paris 2048, second zoom; crossing | 558; 556 | 447; 541 | 259; 349 | 153; 145 |

8. **The CPU model** (branch `spinext-pt-model`) [R, counted]: `pool.rs` is
   replaced, 229 lines of source and 81 of tests; 43 lines in six other files name
   ranges, moves or pages (`ChainParams`' base and end, `slots`, `chain_tables`,
   `make_unit`, `rebase`); the pool section of `per_tile_from_design.rs` is 209
   lines. About 500 lines rewritten of the model's 4,000 [I].
9. **Counters.** Added: chunks stocked, chunks in use, pages. "Replacements" and
   "bytes copied" count joins only.
10. **Tests that pin places** (the pool's move test, `assert_marks`, the growth
    and compaction tests, the chain test of bytes outside its range) compare
    through the word instead: each slot's kind and the 256 bytes it names. New: a
    chain past its limit writes nothing and reports its need (by a hook); a chunk
    shared by two chains is freed after both; the array reused with chains in
    flight.

### Part B, not proposed

Stock by need: the bound times the highest use-to-bound ratio read, times 1.25.
Tiger 2048 crossing falls to 31 MB [M]. A frame can then run short: 7 of 1,102
logged frames, all a scene's second; 803 others fit by need and not by bound [M].
The owner's policy: drop the frame and redo it with the exact need; the study's
section 3 has the frames in flight, the end of the road and the accounting.

- The blend is a direct dispatch, a group a damaged tile [R, model `blend.rs`]:
  it cannot be skipped through an indirect size as built. B would give it
  indirect arguments, as the long-list merges have, or a test of one word.
- **What A holds ready, and nothing more:** `ERR_SHORT` apart from a wrong bound;
  a short chain writes no block and still reports its whole need; a chain's inputs
  outlive the read of its totals.

### What decides it

- **The blend.** With one page a block's address is its index times 256, as with
  ranges. The cost is choosing among 8 bindings. t3 times the blend on the pan
  rows with the pool forced into 1 page and into 8. **If 8 pages take over 1.03
  of 1 page's blend time on any pan row, twice, the pool is one page** on Metal:
  growth then copies as D-140 has it, the rest of part A stands, and pages
  return at a port.
- **The raster part.** t2 times a chain with and without the read of `free[]`.
  Over 1.02, twice, goes to the owner.
- Nothing sends the design back to ranges: with one page every address is the
  one a range would give.

## Steps: what changes in design/034's

| Step | Loses | Gains | Lines [I, but t1c] |
|---|---|---|---|
| t1c (new, on `spinext-pt-model`, before its merge) | ranges, moves, `rebase` | chunks, the claim, the array, counts a chunk | 500 rewritten [R] |
| t2 | base and end in a chain's parameters | `next`, the array, `ERR_SHORT`, one totals word; the timing above | +60 |
| t3 | | the choice of page in the blend and the keys stage; a hook to force pages; the timing above | +80 |
| t4 | growth by copy, compaction, the move kernels, "the replay gives the computed capacities" | free list, pages, the join, release after totals; "capacity not above part A's column" | -150 |
| t5 | "within 0.02 of computed" | "not above part A's figure by more than 0.02" | 0 |
| t8 | | a chunk shared by chains released apart | +100 of tests |
| t9, t10, c1 | the row "old and new pool together" | capacities from the table above; Tiger 2048 crossing may read 1.32 | 0 |

t6 and t7 do not change.

## Portability notes

- All inside Spinext; the renderer boundary does not change.
- **Vulkan and phones (D-103).** A page of at most 128 MiB meets the least binding
  a driver must give (OQ-56). Robust access is off in timing runs, so the test of
  the array's index is the kernel's own. The claim is one 32-bit add a chain by
  one invocation: no contended atomic is added. Choosing a binding by a computed
  index needs a feature not every device has; a switch over 8 always works [I].
- **Metal** gives buffer atomics the relaxed order only [R, `metal_atomic` in the
  system compiler's headers]. The claim needs atomicity alone.

## Testing plan

Item 10 and the steps' table; mutations on the CPU model only (D-19). The model's
replay of the logged requests must give part A's column.

## Alternatives considered

- **Ranges with the unused end returned; one counter in a range:** holes, waits
  in mid-frame and copies of the live view, up to 3.4 GB over the logged frames [M].
- **A chunk a shape:** 3,263 MB lost on Paris [M]. **A claim a tile or a group:**
  up to 283,175 contended atomics a frame, for one prefix sum less.

## Questions for the owner

**Q1. Several buffers from the start.** (a) Yes; one buffer if t3's figure fails
(pick): growth copies nothing; the price is measured before anything rests on it.
(b) One buffer on Metal, pages at a port: growth copies up to 1,449 MB over a
scene's first frames, and the port finds the blend's cost late.

**Q2. Chunk size.** (a) 64 KB (pick): 16 ids a MiB. (b) 16 KB: a chunk of mixed
ages frees sooner; four times the ids. (c) 256 KB: the reverse. Not measured
(OQ-106).

**Q3. Stock.** (a) By the bound; part B only when a row asks (pick): no frame runs
short; Tiger 2048 crossing stays an exception at 1.30. (b) By need now: 0.45 on
that row; the redo and the accounting are built first.

**Q4. When.** (a) Before t2 (pick): one step on the model; t2 to t4 are built
once. (b) After the comparison: it judges ranges, and t2 to t4 are built twice.

## What approval covers

t1c; design/034's steps as the table amends them; D-140's exception read as 1.30
with 0.02; the two stop figures. Not covered: part B; any kernel before the rule's
merge.

## Open questions introduced

- **OQ-106 — Chunks held by rasters of mixed age:** how much memory half-used
  chunks keep in typing and scrolling, and whether the chunk size should follow.
- **OQ-107 — Stock by need (part B):** built only when a memory row asks.
