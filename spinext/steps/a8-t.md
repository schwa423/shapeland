# a8-t: tests and skeletons for design/020 step a8 (`game`: the scenes, `whole`, `remade`)

You are the test agent (D-19); a different agent builds. Branch
`spinext-020`, which holds a0 to a7. Design:
`design/020-spinext-application-blocks.md` (Approved, D-98):
**section 6 in full** (the drive, the scene table, the policies),
section 7 (the hills pair, order), section 8 (0.7 s), the Steps table's
row a8: "section 6's equalities with `simd`; `whole` rasterizes 728
fills a frame; offsets as the table". `snap`, `phase` and the paced
blocks are a9's: leave room for them at the end of the lists, no more.

The pattern is `spinext/steps/a7-t.md`, `a7.md`, `a6.md` and `a5.md`
with their rulings; the drive is `workloads/flat_metal/gpuflat.rs`
(`frame-gpuflat-metal`); the Tiger is `load_unit`'s scene, which stays
in `target/bench-scenes` and is never copied into the tree.

**One test fails on this base and is not yours:**
`app_text_baselines::tests::app_counts_ratios_takes_the_pairs` counts
every pair of `ratio_pairs()` as a text pair. Its edit waits for the
owner. Do not touch it; name it in the report if it is still red. Your
own tests on pairs filter by the group's name, so that a later group's
pairs cannot break them.

## Audit first

From the code as it stands: the functions of `FlatRenderer` section 6
names, with lines; what design/019 (merged here) does to a frame that
calls `rasterize_placed_all` and then `render_in_place`; the counts of
the scene table (layers, instances, fills a frame) worked out by hand
from the text; the memory a unit needs. If section 6 cannot be
followed as the code stands, or its counts do not add up, stop there
and report it with a proposal.

## Write

- Skeletons: the group, its units and a8's blocks in the design's
  order, in the lists and in `--blocks`; the scene (offsets,
  characters' rotation, hills' outlines) as pure functions of the
  frame number; the two policies; rows, items, the hills pair.
  `todo!` bodies. No existing block, row or item changes.
- Tests, `#[ignore = "a8"]` where they fail today, on a small surface
  and a small scene of your own where one serves:
  - offsets, rotations and outlines as the table's formulas, at frames
    you work out by hand;
  - instances, fills and rasters made a frame, for each policy;
  - each policy's frames equal `simd`'s as section 6 says, over enough
    frames that every layer wraps at least once;
  - rasters held do not grow without bound; what a frame did not
    request is released as the policy says;
  - names in order, rows, items, the pair.
  Tests that need the Tiger skip, and say so, where it is absent.
- For each test, the wrong implementation it catches, validated
  against a reference of your own in your scratch directory with
  mutations; then restore the skeletons (`cmp`).

No existing test is edited: if one must change, stop and report it.
No renderer crate is edited. No new dependency, no download. Where the
design leaves something open that a test needs, stop and report it
with your proposal, or mark a `READING`.

## Must pass

As a7-t, but for the one failure named above: `TIMING_DEFAULT=1
FEATURES=baselines,app-blocks spinext/scripts/check.sh fast OUT
spinext-timing spinext-testkit`; and the ignored `a8` tests run
directly under the GPU lock: each fails at a skeleton or its assertion,
none from a compile error or a timeout.

## Report

As a7-t, with the audit's table.
