# pt6-t: tests for per-tile's long lists (design/034 step t6, design/037 part A)

You write the tests of step t6 before its builder starts (D-19). Tree `../spinext-pt6`,
branch `spinext-pt6`, cut from `spinext-pt5` (t4 and t5 written, not compiled: their code
may still change in detail).

**What t6 builds** (design/034 section 6 and row t6; design/037's row t6): (a) a frame in
which a tile has more than 2,048 keys: sorted runs, merged by three further dispatches,
none in a frame without such a tile; (b) a slot with more than 4,096 records: one item for
each 4,096, sums added atomically in scratch, the page chosen in `resolve`; (c) a shape too
large for one chain, split over chains with its runs one a chain; (d) the counter of keys
skipped under an opaque shape. With it go the refusals of t2 to t5: the CPU's count of
crowded slots, `Unsupported` for long tiles and split shapes. Settle first, from the
designs, exactly what t6 covers, and say it at the top of your hand-back.

**The witness**: `cpu` for every byte; the CPU model, which has long lists already, for
runs, merges, items and sums.

**Tests to write**, each with the mutation it must catch named beside it:

1. **Long tiles**: 2,048 and 2,049 keys, 4,096, 4,097, runs that end on every boundary of
   the merge; one long tile among short ones, all tiles long, the last tile; equal to
   `cpu` and to the model after each merge step; order kept among equal keys.
2. **2^20 shapes over one tile** equal `cpu`; its time against the sort-based path's as a
   command for a quiet machine (limit: twice), not a test.
3. **Under an opaque shape** only what is above it is drawn, by the skipped-key counter.
4. **Crowded slots**: 4,096 and 4,097 records, 2^20 equal segments in one slot, opposite
   windings that cancel, sums near the 32-bit limits (say what the largest sum can be and
   why it fits), many crowded slots in one chain, a crowded slot on each page; prepared and
   placed fills.
5. **Split shapes**: over chains by slots, by records and by blocks, at the exact limits
   and one past; released before and after they are read; in a full pool (refused whole).
6. **Dispatches** are the same number whatever the scene holds (D-84), but for the three of
   a frame with a long tile; no kernel's loop is longer than its stated limit; every loop's
   bound is in the source (extend the loop audit's list, not its rule).
7. **What was refused is drawn**: name each existing test that expects a refusal t6
   removes, and write its twin; no existing test is edited by you.
8. **The limits that stay**: what is still an `Error`, at the limit and one past.

Assumed names stand in one table at the top of one file. Tests that need the builder are
`#[ignore = "t6"]`; the tree compiles without it. A test asserts that its set holds the
case it is for, from the inputs. A GPU test must stay far below the GPU's time limit (about
2 s a command buffer): state the work of the largest. None allocates over 256 MiB but one,
named, if 2^20 needs it.

**Now: writing only**, a timing run is under way: no cargo, no rustc, no GPU; `rustfmt
--check` on one file is allowed.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. No commit but
`wip t6-t: ...` on this branch, by path. Hand back: files, cases, what the designs leave
unclear (with the reading you took), the commands to run in order, and which cases are
likeliest to find a fault.
