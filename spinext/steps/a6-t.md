# a6-t: tests and skeletons for design/020 step a6 (`text-baselines`: the pages drawn by Vello)

You are the test agent (D-19); a different agent builds. Branch
`spinext-020`, which holds a0 to a5. Design:
`design/020-spinext-application-blocks.md` (Approved, D-98):
**section 4 in full**, section 2 (`rel`), section 7, section 8 (0.5 s),
the Steps table's row a6: "section 4's check; a blank frame and a page
one line off fail it"; D-108 in `plan/decisions.md`.

The pattern is `spinext/steps/a5-t.md`, `a5.md` and `a4.md` with their
rulings; `workloads/baselines.rs` (the group `baselines`, whose timed
span and engines these blocks follow) and `workloads/app_text.rs`.

## The page's building, kept apart (main session, from D-108)

The rule for a bitmap glyph cache compares an atlas row of Vello with
Glyph `retained`, read on `frame_wall` less `build_wall`. So a Vello
block needs the like of `build_wall`, or the rule compares unlike
things. Two rows are added to section 4's `frame_wall` and `frame_cpu`:

- `build_wall`: turning the page's runs into what the renderer's
  interface takes (glyph ids and positions, in vectors made before any
  call). It is inside `frame_wall`, as on Spinext.
- `encode_wall`: the calls that put the glyphs into the renderer's
  scene, atlas lookups and strips included. This is the renderer's own
  work and is **not** subtracted by the rule; the row shows how much of
  a frame it is, so the report can give the reading both ways.

Making the vectors first costs a little over an iterator: the module
docs say so. Find where Spinext's `build_wall` starts and ends
(`app_text.rs`) and state in a table which work of each side falls in
which row; if you find the two still unlike, say how, with a proposal.

## Write

- Skeletons: the unit and its four pages in the lists and in `--blocks`
  (refused without the features, as its neighbours are); the five
  renderers and frames of section 4 in its order; the rows and items;
  the pairs of section 4's table as `ratio_pairs`, each side a real
  block's name; section 4's check. `todo!` bodies. No existing block,
  row or item changes.
- Tests, `#[ignore = "a6"]` where they fail today, on a small page of
  your own where one serves:
  - the check passes on a right page and fails on a blank one and on
    one a line off, for each renderer that can run in a test (say
    which cannot, and why);
  - an atlas renderer really uses its atlas, and one without does not:
    find what Vello's public interface shows of it, and where nothing
    does, say so instead of asserting it;
  - `scroll-frac`'s positions are `scroll-kept`'s;
  - block names in order for the four units; rows; items; pairs;
  - the timed span makes no layout; `build_wall` and `encode_wall`
    together are no more than `frame_wall`.
- For each test, the wrong implementation it catches, validated
  against a reference of your own in your scratch directory with
  mutations; then restore the skeletons (`cmp`).

Vello types stay behind the feature `baselines` (D-18). Read Vello's
source in cargo's checkout at the pinned revision; edit nothing there.
No download, no new dependency. No existing test is edited: if one
must change, stop and report it. No new test that runs a host block.
Where the design leaves something open that a test needs, stop and
report it with your proposal, or mark a `READING` where the text
supports one reading.

## Must pass

As a5-t: `TIMING_DEFAULT=1 FEATURES=baselines,app-blocks
spinext/scripts/check.sh fast OUT spinext-timing spinext-testkit`,
every stage 0 with the new tests ignored; and the ignored `a6` tests
run directly under the GPU lock: each fails at a skeleton or its
assertion, none from a compile error or a timeout.

## Report

As a5-t, with the table of which work falls in which row.
