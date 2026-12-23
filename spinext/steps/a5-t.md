# a5-t: tests and skeletons for design/020 step a5 (`text`: `scroll`, `scroll-kept`, `scroll-blit`)

You are the test agent (D-19); a different agent builds. Branch
`spinext-020`, which holds a4 and a4b. Design:
`design/020-spinext-application-blocks.md` (Approved, D-98):
**section 3 in full** (the kinds' table; `scroll-blit`'s bullet with
its rows `blit_wall` and `strips_wall` and its item `image_bytes`;
which renderer runs which kind: 20 blocks a unit in all), section 7
(the pairs these kinds add), section 8, the Steps table's row a5:
"frames equal `cpu`'s; `scroll-blit`'s equal `scroll`'s;
`rasters_made` 1 for Line `scroll`; at most four y phases a line or
glyph".

How a4 was done is the pattern: `spinext/steps/a4-t.md`, `a4.md` (its
rulings hold here: the readings, `typing`'s untimed damage, the
ten-second run test that stays ignored) and `a4b.md`;
`workloads/app_text.rs` with its tests.

Write:
- Skeletons: the three `TextKind`s after `Typing`, their blocks in
  `text_blocks()` in the design's order, what `scroll-blit` needs (a
  renderer case for `metal` with the copy back, the row move, the two
  strips), its rows and item, the new pairs; `todo!` bodies. The four
  units' existing blocks, rows and items do not change.
- Tests, `#[ignore = "a5"]` where they fail today, on a small page of
  your own:
  - each kind's frames equal `cpu`'s byte for byte, over enough frames
    that tri(f) turns round at least once (use a page whose
    `extra_lines` is small, and say so);
  - `scroll-blit`'s frames equal `scroll`'s, both directions, with ink
    that reaches into the neighbouring line's slot (descenders, or a
    line height below the font's extent), so that a strip not widened
    to its instances' bounds fails, and so does a missing second strip;
  - `rasters_made`, `rasters_held` and the most y phases held at once,
    as the row and the table state, for both placements; a raster
    whose line (or glyph and x phase) left the page is released;
  - rows, items and block names on both renderers; `image_bytes`;
  - the pairs, and the whole list of 20 blocks a unit in order.
- For each test, the wrong implementation it catches, validated
  against a reference of your own in your scratch directory with
  mutations; then restore the skeletons (`cmp`).

**The a4 tests** skip names that contain ` scroll`; if one of them
must change all the same, stop and report it: no existing test is
edited. No renderer crate is edited. No new test that runs a host
block: the a4 one covers it, so say what it would need to cover these
kinds. Seconds: section 8 gives a5 1.0 s. Where the design leaves
something open that a test needs, stop and report it with your
proposal, or mark a `READING` where the text supports one reading.

## Must pass

As a4-t: `TIMING_DEFAULT=1 FEATURES=baselines,app-blocks
spinext/scripts/check.sh fast OUT spinext-timing spinext-testkit`,
every stage 0 with the new tests ignored; and the ignored `a5` tests
run directly under the GPU lock: each fails at a skeleton or its
assertion, none from a compile error or a timeout.

## Report

As a4-t.
