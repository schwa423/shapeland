# Review of design/037 (per-tile's coverage memory in chunks)

Reviewed: `design/037-spinext-coverage-chunks.md` at `899763f9` (Draft, 211 lines), by
`spinext/steps/r037.md`, against its brief, the study `research/spinext-gpu-allocation.md`, design/014,
030 and 034, D-84, D-140, and the CPU model on `spinext-pt-model` at `561d1b8f`. Reading, arithmetic
and one small model of the bookkeeping; nothing built, tested or timed. Marks: [R] checked in code or
in the named document, [C] computed here, [I] inferred, (memory) recalled and not checked.
"Line n" is the design's.

## Verdict

**The idea holds; the text is not ready to build from: 6 must fix, 9 should fix, 7 notes.** Under one
strict reading of items 2 to 5 no frame runs short and no chunk is handed out twice: 200 random
histories of 400 frames, 0 faults [C]. But the text allows other readings, and each broke the promise
in all 200. Two parts cannot work as written: the ninth growth, and the fallback to one page. The slot
words, half of what `pool.rs` keeps, are not mentioned.

## Must fix

### M1. The CPU needs two counts of `next`, and the text names one (lines 81 to 92)

Item 4 defines "the CPU's own count of `next` (advanced by bounds, corrected when totals are read)".
Item 5 frees a chunk when "`next` has left it", with no other count named.

**A chunk handed out twice.** Chunks of 256; the end last read is 100, in chunk c.

1. Chain 1 (blocks 0 to 99, in c) is read, its rasters are released, the release has completed: c's
   count is 0.
2. Chain 2 is committed with bound 300 and is not read. The CPU's count is now 400: it has "left" c.
3. c is free by the text and is appended to the array for chain 3.
4. Chain 2 runs and needs 50: blocks 100 to 149, in c. Chain 3, or a later one, reaches the entry that
   lists c a second time and writes over them.

**A frame that runs short.** Stock ends at 768; the end last read is 0.

1. Chains 1 and 2 are committed, bound 300 each. The count is 600.
2. Chain 1 is read: first 0, count 100. "Corrected" to 100, chain 2 is forgotten.
3. Chain 3, bound 600, passes the test (768 − 100 ≥ 600) and is encoded with limit 768.
4. Chain 2 uses 300, so chain 3 starts at 400 and needs 600: 1,000 is past 768.

In the model each reading failed in 200 of 200 histories [C]. "As the sort-based `learn` does" does not
settle it: `learn` reads one state word, and only when the *last* writer is complete [R, `batch.rs`].

**Proposed (item 4):** "The CPU keeps two counts. `low` is first + count of the last chain read.
`high` is `low` plus the bounds of every chain encoded and not yet read, in order; it is worked out
again at each read, never set to `low`. Invariant, tested before each chain: low ≤ `next` when the
chain runs ≤ high, and high + bound ≤ the stock's end, which is the chain's limit." **(Item 5):** "and
`low` is past its last block". Add: "A chunk goes to the free list once, however often its count
reaches 0" (in the model, listing it at each 0 gave a double hand-out in 118 of 200 histories [C]).

### M2. The counter wraps within minutes, and neither the array nor the test says how (lines 73 to 82)

`next` is 32 bits of blocks: 1 TiB of coverage. It counts all that was ever made, not what is held [C]:

| New coverage a frame | Example | Wraps after, at 60 frames a second |
|---|---|---|
| 4.5 MB | Tiger 2048, zoom | 68 minutes |
| 10 MB | Tiger 2048, the larger crossing view | 31 minutes |
| 75 MB | Paris 2048, zoom | 14,660 frames: 4 minutes, or about 8 at 30 a second |

`free[n >> 8]` has no wrap in the text, and "tests it before reading" as a plain `<` is wrong at the
wrap: the limit is a small number while n is large, so a full stock reads as short. In the model, with
a 12-bit counter, 200 of 200 histories ran short [C]. This is a frame with missing coverage after some
minutes of zooming, on an input that is not unusual.

**Proposed (item 3):** "The array is a ring of 2^15 entries (128 KB), made once and never replaced, so
that no chain in flight reads an old one. Its size divides 2^24, so `(n >> 8) & 32767` runs through the
wrap of `next`. The kernel tests `rank < limit − first`, in wrapping arithmetic, never `n < limit`.
The CPU keeps its counts in 64 bits. Test: the counter started 1,000 blocks below 2^32."

2^15 is enough. At most 2^14 chunks exist (8 pages of 2^11), and from `low` to the stock's end no chunk
is listed twice [I]. With the draft's rule, entries reusable only below the last *first*, a chunk can be
there twice and up to twice the entries are needed. Use `low`.

### M3. The ninth growth cannot be built as described (line 94)

- **Too large.** A page is at most 128 MiB, and the word has 19 bits for a block in its page. Eight
  joined pages are usually more. By the draft's rule (a page is the larger of what is missing and a
  quarter), content growing in small steps from 0.5 MB joins at 2.9, 14.1, 67.6 and **323 MB** [C].
  The fourth has no name in the word and breaks the binding limit. Paris 2048 needs 349 MB. From 80 MB
  the same content ends at exactly 8 pages.
- **The array.** Entries already stocked hold old ids. A chain in flight may be reading them, so the
  CPU may not write them (item 3), and it does not know which are used. A chain after the join would
  read ids of pages that are gone, or that name another chunk now: both promises fail.
- **The claim** "no copy at growth, no second pool alive beside the first" (line 18) is untrue here.

**Proposed (item 6):** "At a ninth growth no pages are joined. The smallest page's buffer is replaced
by a larger one *under the same page number*: a GPU copy, chunks at the same offsets. No word, id or
array entry changes, so chains in flight are unaffected; the old buffer lives until the copy's value
completes. What does not fit under 128 MiB goes to the next smallest page. This always succeeds up to
8 × 128 MiB." It needs no kernel that rewrites words. "No copy" becomes "no copy before the ninth
growth, then one page at most."

### M4. Slot words have no place in the design (lines 18, 68 to 95, 153)

A holding has two ranges: words and blocks. `hold`, `make_room` and `give` serve both, and a raster's
words must lie together (`word_base + row × w`) [R, `pool.rs`, `frame.rs`]. The draft replaces
`pool.rs`, drops "growth by copy, compaction, the move kernels" from t4 and promises no copy and no
compaction, all argued for blocks alone. Words are 5.1 MB of Tiger 2048's crossing and 46.8 MB of
Paris 2048's [R, `spinext-per-tile-open-points.md`; `spinext-per-tile-slots.md`]; they are inside part
A's column (view A's use + view B's bound + both views' words = 88.7 MB, the draft's 89) [C].

**Proposed, new item:** "**Slot words.** Their number is exact before a chain is encoded, so they stay
ranges handed out by the CPU, in a buffer of their own, in whole-raster runs. When no run fits, the
buffer grows by a quarter, or is compacted, by today's copy (`move_words` with delta 0; `rebase`
stays)." Then: t4 keeps one copy kernel, t1c keeps `rebase`, and lines 18 and 153 say "for blocks".

### M5. The one-page fallback has nowhere to put Paris (lines 71, 137, 143)

With `BLOCK_BITS` 19, one page is 128 MiB (134 MB). Part A needs 144 to 349 MB on the Paris rows. If
t3's figure fails, "the pool is one page" cannot hold them, so the stop figure leads nowhere.

**Proposed (line 71):** "`BLOCK_BITS` is 19 with pages and stays 24 (4 GiB) in the one-page form; it is
one constant, compiled in." And at line 139: "growth then copies the whole buffer; ids and words do not
change".

### M6. What a frame that is too large does is not said (line 65)

Eight pages are 1 GiB; today's model allows 4 GiB (2^24 blocks) [R]. That is four times less, and one
chain's bound alone can be 256 MiB, two pages [C]. Paris at 2048 × 2048 is at 349 MB; twice the pixels
and two frames in flight may pass 1 GiB [I].

**Proposed (item 6):** "A chain whose bound does not fit eight full pages is refused before it is
encoded: `PoolFull`, nothing changed, as today. The largest pool is 1 GiB (today 4). One growth may add
several pages." Say it to the owner in Q1: it is a price of the pick.

## Should fix

### S1. The memory column holds only if each frame is waited for (lines 95 to 102)

"The old view's use plus the new view's bound" assumes the frame before has been read. With two frames
in flight it has not: the peak is **use(n−1) + bound(n) + bound(n+1)**.

| Tiger 2048 | Waited for | Two in flight [C] | Sort-based pool |
|---|---|---|---|
| Second zoom | 25 MB, 0.72 | about 45 MB, 1.3 | 35 MB |
| Crossing, the next frame going back | 89 MB, 1.30 | 108 MB, 1.59 | 68 MB |

The sort-based figures are also for frames waited for [I]. That pool grows with frames in flight too, by how
much is not known, and so would today's ranges (three bounds: 123 MB on the crossing). With S2's change
the first term goes: about 41 and 104 MB. **Add** the formula, "the table is for frames waited for", and
a paced row to t8 and c1.

### S2. "The releasing command buffer" does not exist (line 91)

A release gets no value and no command buffer; design/014 reuses a released raster's memory at once,
since later work on the one queue is ordered after every render that named it [R, "Release, fold and
reuse"]. The condition is safe but costs stock. **Propose:** "It is free when its count is 0 and `low`
has passed it; the reusing chain is committed after every render that could name the raster, so no wait
is needed (design/014)." If the wait is kept, name it: "the value issued at the release".

### S3. The free array is a new kind of CPU write under design/014 (lines 78 to 82)

Its I2 lets the CPU write a buffer only when the whole of it is idle. This one is written while chains
read it. **Add:** "I12 (or the next free number): the CPU writes an array entry only at or past the
largest limit of any encoded chain, and only over an entry below `low`; both are checked at each write.
Written before the commit of the chain that may read it." On Vulkan a write before the submit is
visible to it; the other entries are not touched (memory).

### S4. Mixed ages: there is no upper limit, and "none is wasted" says otherwise (lines 90, 209)

One live block holds 64 KB, 256 times its size. Today a compaction bounds this; part A removes it.
Worst case [C]: 20 short-lived blocks a frame, and one 1-block shape kept from each chunk:

| At 60 frames a second | Held | In use |
|---|---|---|
| 1 minute | 18 MiB | 0.07 MB |
| 10 minutes | 176 MiB | 0.7 MB |
| 1 hour | 1 GiB: the pool is full | 4.3 MB |

A typical case is far below this [I], but the end is an error, not a slow frame. **Propose:** count
"blocks held in chunks" beside "blocks in use" from t1c on; and state the repair now, built when a row
asks: when held passes twice the use and 16 MiB, the rasters of the emptiest chunks are made again, or
a kernel copies them out. Move the table's last line into the text of OQ-106.

### S5. A holding is not always one chain (lines 36, 88)

A shape split into parts is one holding made by several chains [R, `make_unit`], each with its own
first and count. **Add:** "A holding lists one (first, count) a chain that made it; it is free when all
are read." Also, a chain's blocks go back only when its *last* raster is released [R, `drop_raster`]:
true today too, but worth a sentence in S4's place.

### S6. Where the claim runs, and what it adds (line 73)

- The need's word also carries the crowded items in its upper 12 bits [R, `NEED_BITS`]: the claim adds
  the low 20 bits only.
- It must run between the second sum and `slots`. No new dispatch is needed: `args` reads only the
  totals [R] and can move before `slots` and make the claim. **Say so**, for D-84.
- A chain with a wrong bound (`ERR_BLOCKS`) still counts its whole need [R, `kinds`, `slots`], so it
  would push the *next* chains past their limits. **Propose:** the claim adds min(need, bound); the
  whole need stays in the totals. Then `ERR_SHORT` in part A can only mean a fault in the CPU's books.

### S7. Recovery must reset the claim (absent)

After a failed command buffer nobody knows whether `next` advanced. design/030's `recover()` makes the
pool new. If `next` is not zeroed on the GPU together with the CPU's books, new stock is read at the
wrong place. **Add to t1c's or the later step's text:** "`recover()` empties array, counts, free list
and unread totals, and sets `next` to 0 before the next chain." design/034's row "return its ranges"
becomes "its holdings, and its bound leaves `high`".

### S8. The steps' table

- **t2** must write through the choice of page: `cover` and `resolve` write blocks [R]. The page is the
  same for a whole group, since a group writes one block. Its timing "with and without `free[]`" must
  include it.
- **t3**: the keys stage reads slot words, never blocks [R, `FrameInputs`]. Remove "and the keys stage".
- **t6 does change**: `resolve` is its kernel, and split shapes are its holdings of several chains (S5).
  t7 does not, if the blend's two forms share one function that reads a byte; it adds seven bindings.
- **t4's gate**, "capacity not above part A's column", can fail on correct code: the column is the need
  at the peak (88.7 MB exactly on the crossing), while a page of a quarter may exceed it [I]. Gate on
  the replayed capacity, page rule included.
- **t5** speaks of twelve rows; the table and the study have eight. The four `bench` rows have no part A
  figure, so "every measured row needs less memory than today" is shown for eight.
- **t1c**: the model runs each chain at once, so no totals are ever unread. The new tests (two frames
  in flight, release before the read) need a queue that runs late. The renderer's timeline model has
  one [R, `model/timeline.rs`]. Not in the 500 lines [I]. Its changed tests are another agent's
  (design/034: the builder may not edit them): say who writes them.

### S9. Tests that pin places: the list is short (line 110)

Also affected [R]: `slots_of` (page 0, block under capacity, index into one array), used by the split
tests; `a_split_shape_asks_for_no_more_blocks` (compares capacities, now in pages);
`no_order_of_a_large_shapes_segments_is_refused` and the refusal in the growth test (both rest on
2^24 blocks); `replaced` in the panning test; two places in `per_tile_model_equals_cpu.rs` (capacities
asked, `replaced > 3`).

## Notes

- **N1. Bindings.** The blend reads and writes about 13 buffers, 16 with images [R, the model's
  inputs]; eight pages make 20 and 23. Metal allows 31 a kernel (memory). Vulkan's core promises
  only 4 a stage, its 2022 roadmap profile 30 [R, design/026]. Without pages the blend already needs
  more than 4, so pages add no new kind of problem, but line 163 should give this count beside the size.
- **N2. Choosing a page by a differing value.** A switch over constant bindings is legal on both. An
  index that differs between threads needs an optional feature on Vulkan; on Metal it needs an argument
  buffer (memory). The draft's statement is right. Compiling the number of pages in (1, 2, 4, 8) would
  let a one-page pool pay nothing.
- **N3. Atomicity.** With one invocation a claim, what matters is not the atomic but that chain k+1 sees
  chain k's sum: a barrier, or Metal's own tracking. Vulkan tracks nothing, so say it at line 165. That
  Metal offers only the relaxed order I could not check; the study calls it recalled, the draft [R].
- **N4. Overlap.** `next` is the first word that orders one chain after another in the per-tile path
  (`research/spinext-overlap.md`: "no cursor on the GPU"). Running chains side by side was dropped, so
  nothing is lost today.
- **N5. Part B's 31 MB** (line 121) is the better order of views; the study gives 85 in the other order,
  with one redo. Give both.
- **N6. `FrameParams.blocks`** is one capacity; with pages it is one a page, or goes.
- **N7. The poll.** Item 4 should poll before it decides to add a page, or it adds one for stock that is
  already readable.

## Checked and right

- **The promise, strictly read** [C]. 200 histories: 1 to 4 chains a frame, up to 8 unread, needs from 0
  to the full bound, releases in any order and before the read, reads at any moment. No short chain,
  no chunk twice. Also tried without a fault: chains sharing a chunk and released apart; a chain of
  0 blocks; the stock ending exactly at a chunk's end; several chains in one command buffer; a batch cut
  by D-84 (each chain is tested by itself). With M1's two counts the proof is one line: high never falls
  below `next`, since need ≤ bound for every chain.
- **A raster kept for thousands of frames** is safe: the array's entries are read only when its chain
  runs; afterwards its words name the blocks themselves [R].
- **Bits**: 2 + 19 + 11 = 32; 2^19 blocks are 128 MiB and 2^11 chunks; the model's decoder carries both
  fields and its round trip holds at 19 [R, C]. Eight pages use 3 of the 11 page bits.
- **Base + rank**, the exact need before any byte is written, and `ERR_BLOCKS` as a wrong bound [R].
- **Numbers against the study**: all 16 pairs of the table; 1.30 and 0.45; 7 of 1,102 and 803; 3,263 MB;
  283,175; 3.4 GB; 973 and 1,449 MB. The pool's test section is 209 lines, the model 4,001; `pool.rs`
  is 228 and 83 (the draft: 229 and 81); six other files do name ranges, moves or pages. "43 lines"
  was not counted by the same rule: a looser search gives 60.
- **D-84**: one claim a chain, no dispatch that follows the content.

**Not checked:** the replay behind the study's columns (its log is not in the repo); any time; the
cost of the switch in the blend; what the sort-based pool reaches with two frames in flight.
