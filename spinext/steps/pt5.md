# pt5: per-tile's placed shapes and trimming (design/034 step t5) - builder

Tree `../spinext-pt5`, branch `spinext-pt5` (t4's code and tests, uncompiled, then the t5
tests 2654a9c4 and f53822bc by another agent, brief `pt5-t.md`). You turn on the calls in
`tests/per_tile_placed/names.rs`, mend names there, remove `#[ignore = "t5"]`, change no
assertion; a test you think wrong is reported with evidence. Allowed edits elsewhere: the
two rows for the new suites in `tests/per_tile_suites.rs`, and in it the split of the
`gpu_flat*` suites as `per_tile_suites_t5.rs` states it.

**Build**: uploads, placements and releases of outlines on the per-tile path; design/017's
GPU transform ahead of the per-tile chain, in the same command buffer; the box, the record
count P and the block bound from the placement; a trim per fill; early units; errors in
`cpu`'s order.

**Rulings on what the tests' author found open** (readings 1, 2, 4 to 9 accepted):

- **Over 4,096 records in one slot (reading 3).** A refusal found only by the GPU would lose
  all that is held, so it is found before: an outline of more than 4,096 segments is
  transformed and counted by the CPU, with the same integer transform `cpu` uses, and
  refused before anything is encoded. It costs time on such outlines alone and goes at t6,
  as t4's count for prepared fills does. One function does both.
- **The block bound** as the tests state it: 4 a subpath and 4 * floor((32 * pixels + 2n) /
  512), capped by the box. Show in a comment why it holds, not only that it did.
- **A trim is a promise of the caller** not to draw outside it; the call's docs say so.
  Segments left of the trimmed box still count for the winding.

**Kernel safety**: `g3.md`; `pt0k.md`'s last section: no real calls, each kernel's test
dispatches twice, negative coordinates, shader validation off as well as on. Any change of
the transform kernel's form for this path leaves the sort-based path's compiled code as it
is.

**Now: writing only** while a timing run is under way: no cargo, rustc, xcrun or GPU.
Commit `wip t5: ...` by path when written and read through once; hand back. t4 is compiled
first, in its own tree: you merge its fixes before you compile. Rules: `o1.md` "Rules".
