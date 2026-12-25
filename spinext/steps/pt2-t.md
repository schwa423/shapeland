# pt2-t: tests for per-tile's raster part on the GPU (design/034 step t2, design/037)

You write the tests of step t2 before its builder starts (D-19). Your tree is
`../spinext-pt2`, branch `spinext-pt2`: the chunks model (`spinext-chunks`) joined
with the new coverage rule (`spinext-rule`). It merges into `spinext` only after the
rule has (step r5, Josh's word); nothing of yours goes there by itself.

**What t2 builds.** The kernels that turn prepared shapes into chains, slot words
and coverage blocks, run in order and waited for: counts, prefix sums, the claim of a
chain's blocks from `next`, the ring of chunk ids, `ERR_SHORT`, the totals word, the
rank a shape, the page chosen in `cover`; `Path::SortBased` or `Path::PerTile` at
creation; what per-tile cannot do yet answers with an `Error`; `SPEC.md` R47 item 2.

**The witness** is the CPU model (`src/model/`, its `per_tile` part), which equals
`cpu` byte for byte. The probe's kernels (branch `spinext-pt0`) show what the stages
look like, but not the chunks and not the rule as merged.

**Tests to write**, each with the mutation it must catch named beside it (D-164):

1. Each stage's output equals the model's: counts, sums, slot words by kind and by
   the 256 bytes they name (never by place), totals, ranks with "none" for a shape
   without a slot.
2. Sets: the fixtures, the rule's hand cases, the corpus and golden scenes the model
   suite uses, negative coordinates, a shape off the surface, an empty chain, one
   shape in several chains, a chain that ends a chunk exactly and one block past it.
3. Chunks: the counter started 1,000 blocks below 2^32; one page and eight; a chunk
   shared by two chains; a ring that wraps; `ERR_SHORT` with no block written and the
   whole need reported; both ways of freeing (D-173: by shape is the default).
4. Every kernel is dispatched twice on realistic input and compares its two outputs
   and the model, without shader validation (the last section of `pt0k.md`).
5. Bounds hold on every fill: blocks used never pass the bound.
6. Kernel source: no 64-bit integer, no subgroup operation, no `noinline`, no
   reciprocal by `mulhi`, at most 128 threads a group and 16 KB of shared memory.
7. The setting: default sort-based; per-tile refuses images, paints and a second
   render of a frame by an `Error`; `Error`, not a panic, for what the model panics on.
8. The time of a chain with and without ring and page choice, as a command to be run
   on a quiet machine (design/037, "What decides it"), its rule beside it.

Assumed names (types, functions, hooks) stand in one table at the top of one file, so
that the builder's names need one edit. GPU tests are `#[ignore]`d until the builder
arrives, or written so that the tree still compiles; say which.

**Now: writing only.** A timing run may be under way: no cargo, no rustc, no GPU.
`rustfmt --check` on one file is allowed. When I say so, compile with at most 3 jobs.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. No commit
but `wip` on your branch, by path. Hand back: files, cases, what the designs left
unclear (with the reading you took), and mutations expected.
