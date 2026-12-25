# pt3-t: tests for per-tile's frame part (design/034 step t3, design/037)

You write the tests of step t3 before its builder starts (D-19). Tree `../spinext-pt3`,
branch `spinext-pt3`, cut from `spinext-pt2` (step t2: the raster part, equal to the
model on every input tried). It merges after the coverage rule has (r5, Josh's word).

**What t3 builds.** The kernels that draw a whole frame from t2's slot words and
blocks, run in order and waited for: keys, lists, plain blend; damage, clips, even-odd,
open fills, tiles of 4, 8 and 16; the page chosen in the blend, and a hook that forces
the pool into 1 or 8 pages. A plain frame stops answering `Error::Unsupported`; images,
paints and what t4 to t8 bring still do.

**The witness** is `cpu`, byte for byte, and for each stage the CPU model
(`src/model/per_tile/frame.rs`, `blend.rs`, `long.rs`). The sort-based path is a second
witness, never a reason to accept a difference from `cpu`.

**Tests to write**, each with the mutation it must catch named beside it (D-164):

1. Each stage equals the model: keys, list bounds, lists in paint order, the blended
   tile. Compared by meaning, never by place in the pool.
2. Whole frames equal `cpu` at tiles of 4, 8 and 16: fixtures, corpus, golden scenes,
   Tiger and Paris at both sizes, the multi-app scenes.
3. Damage: a frame drawn over an older one equals a full redraw; empty damage touches
   nothing; damage that cuts tiles; tiles no shape reaches any more.
4. Pans by amounts that are no multiple of 16, negative ones too; shapes partly and
   wholly off the surface.
5. Clips, nested and empty; even-odd beside non-zero; open fills; opaque shapes that
   hide what lies below; fully covered slots against edge slots in one tile.
6. Lists at their limits as t3 has them: an empty tile, one key, the most keys before
   t6's long lists, and one more, which is an `Error` and leaves the target untouched.
7. Pages: the same frames with 1 and with 8 pages are the same bytes; a frame whose
   blocks lie on both sides of a page's end.
8. Every kernel is dispatched twice on realistic input, compared with itself and the
   model, with and without shader validation.
9. Dispatches do not follow the content: the same count for an empty frame, Tiger and
   Paris (D-84).
10. Kernel source: t2's source test covers the new file too.
11. The existing render suites under the cargo feature `per-tile-default`: list which
    ones must pass at t3 and which wait, each with the step that brings it; no existing
    test is edited.
12. The blend's time on the pan rows with 1 and with 8 pages, as a command for a quiet
    machine, its rule beside it: over 1.03 on any pan row, twice, means one page
    (design/037, "What decides it"). The same command takes chunks of 16 KB and 64 KB
    if the size is a constant that a hook can set (OQ-106); say what that would need.

Assumed names stand in one table at the top of one file, as in t2. Tests that need the
builder are `#[ignore = "t3"]`, and the tree compiles without it. A set that a test
counts on (a covered slot, a list of two pages) is asserted to be there: t2 had a guard
that none of its fixtures could meet.

**Now: writing only**, a timing run is under way or near: no cargo, no rustc, no GPU;
`rustfmt --check` on one file is allowed. I say when to compile.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section. No commit
but `wip` on your branch, by path. Hand back: files, cases, what the designs left
unclear (with the reading you took), mutations expected.
