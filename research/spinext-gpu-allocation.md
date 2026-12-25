# Per-tile: letting the GPU decide where coverage goes (study ra1)

2026-12-24. Reading and replays only; nothing built or timed. Answers
`spinext/steps/ra1.md`. Bears on OQ-56, OQ-83, D-140.

Marks: [M] counted or replayed from step pt0p's logged pool requests (1,878,
twelve rows) and the CPU model's per-shape lines; [R] read in source; [C] cited;
[I] inferred. The log has no use for each chain: a view's use is shared among
its chains by their bounds [I].

Terms. *Slot*: a 16 x 16 pixel tile of a shape's own grid. *Slot word*: 4 bytes
a slot: empty, solid, or the index of a *block* (256 coverage bytes). *Chain*:
the fixed run of dispatches that turns a batch of shapes into slot words and
blocks. *Bound*: the CPU's upper limit on a chain's blocks, made before the GPU
has placed the outline. *Use*: the blocks really written. *Stock*: free memory
the CPU hands the GPU before a frame.

## Summary

1. **The index already exists.** A slot word is the index: the CPU reserves a
   shape's slot words exactly (its box) and the chain's prefix sum picks each
   block as `block_base + rank` [R, model `per_tile/raster.rs`, `slots`]. Only
   `block_base` and `block_end` come from the CPU, sized by the bound.
2. **The sort-based path already works the way the owner proposes.** Its pool
   end lives in a GPU buffer that kernels advance; the CPU holds an upper
   bound, exact after a read that never waits (`batch.rs`: `PoolState`,
   `flushed`, `learn`) [R]. Per-tile dropped this for CPU ranges.
3. **Recommended: form (e), fixed chunks.** The pool is chunks of 256 blocks
   (64 KB). A chain, after its prefix sum has the exact count, advances one
   GPU counter of blocks once; block n lies in chunk `free[n >> 8]` at offset
   `n & 255`, `free` being a plain array of chunk ids the CPU fills. No range,
   no contiguity, so no compaction, no copy at growth, and OQ-56's pages by
   the same means.
4. **An index alone does not lower a zoom frame's peak.** Memory must be
   stocked before the GPU knows the use. Stocked by the bound, the peak is the
   old view's use plus the new view's bound, and a miss is impossible.
5. **Stocking by need gives up a guarantee the approved renderer has.** It
   never runs short in mid-frame: design/007 grows the pool before a batch whose
   bound might pass it, and ended design/006's doubling after an overflowed
   pass for the frame's key buffers [R]. With a pool of 1.25 times the most in use
   so far, 7 of 1,102 logged frames miss, all a scene's second frame; but
   every later zoom frame of placed shapes, 803, fits by need and not by
   bound (section 3).

Peak pool memory in a zoom frame (old and new view both held), MB [M]:

| Row (placed shapes) | Sort-based pool | Today, D-140 | (a) | (b) | (e) stocked by bound | (e) by need | In use |
|---|---|---|---|---|---|---|---|
| Tiger 1280 second zoom | 17 | 11 | 7 | 7 | 7 | 6 | 3 |
| Tiger 1280 crossing | 34 | 37 | 33 | 33 | 33 | 13 (31) | 7 |
| Tiger 2048 second zoom | 35 | 40 | 25 | 25 | 25 | 20 | 9 |
| Tiger 2048 crossing | 68 | 117 | 98 | 79 | 89 | 31 (85) | 19 |
| Paris 1280 second zoom | 281 | 179 | 214 | 166 | 144 | 126 | 112 |
| Paris 1280 crossing | 281 | 208 | 273 | 173 | 176 | 150 | 95 |
| Paris 2048 second zoom | 558 | 447 | 346 | 249 | 259 | 185 | 153 |
| Paris 2048 crossing | 556 | 541 | 539 | 249 | 349 | 220 (276) | 145 |

- Forms (c) and (d) have (e)'s figures at best: same stock, other bookkeeping [I].
- "By need": bound times the highest use-to-bound ratio read so far, times
  1.25. In brackets: the views met in the other order, one redo each [M].
- The replay of today's rule gives D-140's capacities on all eight rows (Tiger
  2048 crossing 1.70 against 1.71) [M].
- While a buffer is replaced, old and new are alive together: today 17, 42,
  59, 211, 322, 369, 804, 973 MB [C, open points section 2]. Chunks never
  replace a buffer.
- Tiger 2048 crossing by bound is 1.30 of the sort-based pool, still over
  1.25; by need 0.45.

## 1. What needs the size on the CPU today

- *Next chain's start* (`hold` returns a range) [R]: an index, the counter.
- *Growth* (bound against free ranges, before the chain): the bound still, or
  the need guessed, with a redo when short.
- *Release* (the range, whole): chunk ids, from two words read later (first
  index, count).
- *Compaction* (moves holdings, rewrites slot words): gone, chunks do not move.
- *Timeline values*: unchanged; a chunk returns after its releaser completes.
- *Errors*: `ERR_BLOCKS` means a wrong CPU bound and no input sets it; "stock
  ran out" is a second bit that input can set.
- *Counters*: read later, as the sort-based `learn`.

## 2. The forms

| Form | Dispatches | CPU waits | Steady zoom frames [M] |
|---|---|---|---|
| (a) bound, unused end returned after reading | none more | none | holes too small for the next bound: 258, 57, 116, 20 replacements on the Tiger rows, 15 on Paris 2048 second zoom; Paris 1280 worse than today |
| (b) one counter inside a range, bound | none more | a read in mid-frame when the range is full by the CPU's count: 28 to 150 on the Paris rows, 39 on Tiger 2048 crossing | copies of the live view: 380, 84, 481, 161, 0, 0, 1,628, 3,423 MB over the logged frames |
| (e) chunks from an array of ids | none more | none | no copy, no hole: free chunks serve any chain |

(c), free ranges on the GPU, fragments as (a) and needs a first-fit loop in a
kernel. (d), pages with a table: the slot word is already that table at one
block a page [I].

**Form (e) in detail.**

- *Bits.* Nothing changes: 2 bits of kind, 30 of block index. Offset is the
  low 8 bits, chunk id the 22 above, 256 GiB in all. With 16 KB chunks the
  split is 6 and 24, with 256 KB 10 and 20. design/034's page (2^19 blocks) is
  2^11 chunks, so the buffer is the id's high bits: no table, and the blend
  pays no lookup beyond OQ-56's choice of binding, none on Metal [I].
- *Waste at a chunk's end.* If the counter counts blocks and chunks belong to
  nobody, none: consecutive chains share a chunk, and the CPU counts holdings
  a chunk. A chunk a chain: under one chunk a chain, at most 5 chunks a view
  here. A chunk a shape: Paris has 50,618 shapes with blocks, 776 MB lost at
  16 KB and 3,263 MB at 64 KB [M]. Ruled out.
- *Grain of the claim*, Paris 1280 and 2048, a new view [M; groups assume blocks
  spread evenly in a shape, which overstates]:

| Claim | Atomics a frame | Blocks wasted | Prefix sum over needs |
|---|---|---|---|
| One a chain, after the sum | 3; 4 or 5 | none | stays |
| One a group of 64 slots, its own count of blocks | 5,490 to 9,499; 15,438 to 32,409 | none | goes, and with it one stage; places then differ run to run |
| One a group, whole chunks | the same | 35 to 85 MB; 165 to 373 MB at 16 KB, four to ten times that at 64 KB | goes |
| One a tile | 143,352 to 212,792; 235,510 to 283,175 | none | goes; all on one word |

  The first is picked: chains run in commit order on one queue, so places
  repeat and nothing contends. The second is for later, if a dispatch a
  chain is worth more than repeatable places.
- *The free array.* `id = free[next >> 8]`, `next` advanced by fetch-add: no
  list, no compare-and-swap. The counter runs past the stock, and a kernel
  checks its index before reading, so its final value is the exact shortfall.
  With several chains in flight this holds: each chain's claims are one run
  [first, first + count); chains after a short one are short too and redone.
  The CPU appends ids beyond what any committed chain may read (each carries
  its limit) and reuses entries below the last `next` it read [I]. The CPU
  pushes returned chunks after completion; what a chain did not use goes
  back whole.
- *Relaxed atomics.* All 80 atomic calls in the kernels are relaxed [R]; that
  Metal offers no other order is recalled, not verified. It suffices: a
  fetch-add's uniqueness needs atomicity only [I].

## 3. When it does not fit: the frame is dropped and done again

The owner's policy (2026-12-24): drop the frame, redo it with a larger
allowance; a bad hitch, survivable. Designed for here, all [I] unless marked.

- **How early.** A chain's exact need exists after its second prefix sum,
  before any record or coverage byte is written (`run_chain`: `scan`, then
  `slots`, `write`, `cover`) [R]. A short chain sets a pool-wide word, writes
  no block, and its coverage dispatches get zero groups through the indirect
  sizes it already makes. Later chains still count, so the redo knows the
  whole need, and skip the rest. Coverage is the larger part of raster time
  (3.26 and 4.45 ms of 4.83 and 7.36 on Paris [C, design/023]).
- **The old picture.** The frame's kernels read the same word and skip the
  blend. The target is one buffer drawn into at damaged tiles only [C,
  design/030], so untouched it is the last good frame. A present already
  queued shows that again. Rule to keep: nothing that is presented may be
  written before the word is known clear, or by a kernel that does not test
  it. The frame's damage is carried to the redo.
- **From design/030, reused:** the `Result` path up through the crate, the
  token that reports itself lost, the test hook that forces the case.
  **Different:** nothing failed, so nothing is reset: ids, rasters, images
  and the timeline stay; no `recover()`, no `forget_all()`, no full damage.
  The error words must be read here, where design/030 reads none. The
  renderer redoes by itself; the app sees a late frame.
- **Frames in flight behind it** named the short rasters and are short
  themselves, since the counter is past the end. The word is sticky: they
  skip their blends too. The redo is committed after them, clears the word in
  queue order, and they are done again in order, at most two (design/025).
- **A steady zoom.** One redo always fits, since the need is exact. After it
  the allowance is at least 1.25 times the most read in use and does not
  shrink while the scene lives; chains are stocked by bound times the highest
  use-to-bound ratio read, times 1.25, or by the bound where that fits. The
  count below has no miss after a scene's second frame [M].
- **The end of the road.** If the allowance cannot grow (a set limit, the
  device refusing memory, OQ-97), the redo is refused before it runs: an
  `Error` as `PoolFull` today, the old picture stays, the app must ask for
  less. Never a second redo of one frame.
- **Accounting.** A fill's blocks are the difference of two ranks the chain
  already holds; a kernel writes 4 bytes a fill, no dispatch more, and the
  CPU reads them with the totals. The layer above sums by client, since it
  knows whose each raster is. Which chain meets the limit follows commit
  order and names nobody. Named instead: first the client whose use grew most
  since the last good frame, then the largest share. As design/035: use says
  what others draw, so it goes to the display's owner only; a client learns
  its own figure against its limit, and limits are set on the bound, which
  follows from the scene alone.
- *Stock, and how often it bites.* If the new bound fits the free chunks, no
  miss is possible. Counted with a pool of 1.25 times the most (old use + new
  use) read so far, never shrinking, the first frame stocked by its bound [M]:

| Kind of frame | Fits by bound | Fits by need only | Misses |
|---|---|---|---|
| A scene's first frame | 12 | 0 | 0 |
| Its second (two views held for the first time) | 0 | 5 | 7 |
| Zoom at one level, prepared shapes | 275 | 0 | 0 |
| Zoom at one level, placed shapes | 0 | 467 | 0 |
| Crossing a level, placed | 0 | 336 | 0 |

  At 2 times: 6 misses, and 240 of the 803 placed frames fit by bound. A pan
  inside the guard makes no chain; pans that leave it are not in the log. So
  misses come when content first grows, and placed shapes gamble every zoom
  frame unless the pool holds old use plus new bound (the table's column).

## 4. Order and equality

Places repeat under the picked grain unless a stock decision follows a poll's
timing. Tests that pin places [R]: the pool's move test, `assert_marks`, the
two growth and compaction tests of `per_tile_from_design.rs`, the chain test
of bytes outside its range. They would compare through the index: each slot's
kind and the 256 bytes its word names.

## 5. Vulkan and phones

- Robust access is off in timing runs (design/026) [C]: the index check
  belongs in the kernel.
- One 32-bit add a chain by one invocation meets design/026's rule on atomics.
  The group and tile grains add contended atomics, which design/023 section 7
  assumes fast on Apple only and Arm advises against [C]; unmeasured.
- Indirect sizes come from the chain's totals as today. Chunks in several
  buffers meet a 128 MiB binding.

## 6. Recommendation, and what design/034 must keep open

Build t2 to t10 as approved; adopt (e) after the comparison, or in t4 if the
owner prefers: first stocked by bound (no miss, every row below today), by
need only where memory then decides. Lines that would make it harder:

- "Kept for a port": add that no code may assume a chain's or shape's blocks
  contiguous or ascending.
- t4 "the replay of the probe's log gives the computed capacities" and t5 "all
  twelve rows' capacity within 0.02 of computed": make both "not above".
- Section 6, "running out is an `Error`": keep "stock ran out" apart from a
  wrong bound.
- t4, t8: a chain's inputs must outlive the read of its totals.
- Section 5, recovery: "return its ranges" becomes holdings of any shape.

## Prior art: Vello (revision 9f56470) [R]

- `vello_shaders/shader/shared/bump.wgsl`: atomic counters and a `failed` mask.
- `coarse.wgsl`, `alloc_cmd`: a tile's command list claims 256 words by
  `atomicAdd` and links them with `CMD_JUMP`; past the buffer it sets the mask
  and writes at 0. No free list.
- `vello_encoding/src/config.rs`: sizes "hand picked". `vello/src/lib.rs`: the
  counters are read back only under a debug feature; the rerun is a note to do.

## Not known

This file is about 2,450 words against a limit of 1,600: four additions came
after the first limit. A copy's time; a redo's time; whether an untouched buffer costs resident
memory on Apple GPUs; use for each chain; scrolling and typing, where holdings
of mixed age keep chunks half used.
