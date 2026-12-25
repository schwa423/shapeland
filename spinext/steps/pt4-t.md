# pt4-t: tests for per-tile's pool and chains (design/034 step t4 as design/037 amends it)

You write the tests of step t4 before its builder starts (D-19). Tree `../spinext-pt4`,
branch `spinext-pt4`, cut from `spinext-pt3` (steps t2 and t3 written; t3 not yet run:
its code may still change in detail, not in shape).

**What t4 builds** (design/037, part A, items 2 to 8 and 10): chains encoded early and not
waited for one by one (as design/019 does for the sort-based path); the stock by the bound
with `low` and `high`; the free list, release by shape; pages added, then a page enlarged
by a GPU copy under the same number; slot words in whole-raster runs, grown by a quarter or
compacted; I12 for ring entries; the spare as an argument at creation; `PoolFull` before a
chain is encoded; `recover()` as item 8 says, written so that it joins design/030's; a
timeline value for every command buffer. Not in t4: placed shapes and trimming (t5), long
lists (t6), images (t7), two frames in flight (t8).

**The witness**: `cpu` for every byte; the model's `SlotPool` (`src/model/per_tile/pool.rs`)
for every number of the books; its replay of the logged requests for capacities.

**Tests to write**, each with the mutation it must catch named beside it (D-164):

1. **The invariant** of item 5 before each chain, over seeded sequences of rasters and
   releases: low, next, high, the stock's end, equal to the model's after every frame, and
   the GPU's `next` equal to the books at each read. Counter started just below 2^32.
2. **Freeing**: a chunk comes back only when no live shape has a block in it and its chain
   is read; a shape released before its chain is read; a chain released in parts; a shape
   without a slot; nothing freed twice, nothing lost (after all is released, every chunk is
   free or in stock).
3. **I12**: no ring entry is written that an encoded chain may still read; provoked with
   the late queue the model's tests use (chains held back by an event).
4. **Growth**: pages added up to 8, cut at a page's size; then the smallest page replaced;
   coverage read before, during and after a growth is the same; the old buffer lives until
   its copy has finished; a growth in mid-frame between two chains.
5. **Capacity**: the replay of the logged requests gives design/037's two columns, page
   rule included, through the renderer's own books, not the model's.
6. **Slot words**: growth and compaction with rasters alive; `rebase` right after it.
7. **The spare**: 0, one chunk, more than a page; fewer growths with it; "stock by need"
   is refused at creation.
8. **Errors**: `PoolFull` at the limit (a small limit through the hook, not 1 GiB) leaves
   the frame before drawn and the books as they were; the next smaller scene draws; a
   raster id unknown or released is an `Error`; `ERR_SHORT` forced through the hook.
9. **Recovery**: after `recover()` counts, ring, free list and unread totals are empty and
   the same scene draws the same bytes.
10. **Early commits**: the same bytes with every split into chains and command buffers;
    timeline values rise by one a buffer; a frame's count of dispatches still does not
    follow the content.
11. **The existing suites** that `per_tile_suites.rs` puts under t4: name the commands; no
    existing test is edited; those that compare the sort-based pool's own numbers get a
    twin of their own here.
12. **The copy of a growth, timed**, as a command for a quiet machine.

Assumed names stand in one table at the top of one file. Tests that need the builder are
`#[ignore = "t4"]`; the tree compiles without it. A set a test counts on is asserted to be
there. Large pools only through the hook's limits: no test allocates over 256 MiB but one,
named, that adds the eighth page.

**Now: writing only**, a timing run is under way: no cargo, no rustc, no GPU; `rustfmt
--check` on one file is allowed.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. No commit but
`wip` on your branch, by path. Hand back: files, cases, what the designs left unclear (with
the reading you took), mutations expected.
