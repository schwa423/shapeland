# a9-t: tests for design/020 step a9: `game`'s `snap`, `phase` and paced blocks (test agent)

Branch `spinext-020`, on a8's commit. Design:
`design/020-spinext-application-blocks.md` (Approved, D-98): section 6
(the policies' table, the block names, the items `snap_diff_px` and
`phases_held`, "Before timing"), sections 7 and 8, the Steps table's
row a9. Read `spinext/steps/a8-t.md` and `a8.md` with their rulings and
the built `workloads/game.rs`. The builder is another agent (D-19).

## Rulings on a8 (main session, 2026-12-22)

- The skip of a ratio pair is for two units of one group, as built; its
  test (`ratios_of_two_units_tests`) is in the tree.
- A scrolled raster is placed at its offset's fraction of a pixel, and
  its instances carry the whole pixels: `phase` rests on that.

## Tests, each named for what it catches

1. `phase` equals `remade` byte for byte, frames 0 and 1 as the design
   asks and enough more that every quarter and a layer's wrap are seen;
   it rasterizes the characters' 728 fills a frame and nothing else;
   at most four sets a layer, made at set-up, never one unused; its
   quarters are exact (say what the layers' speeds times 2.5 px give:
   if an offset is not a quarter, that contradicts the design: stop).
2. `snap`: whole offsets, the design's rounding stated and tested at
   its ties and at negative offsets; `snap_diff_px` equals a count made
   in the test from the two frames; nothing rasterized but the
   characters.
3. Paced blocks: names, order, 10 blocks a unit, frames after warm-up,
   the interval, `snap` back to back only; no test sleeps for a real
   paced run (small counts, or the plan alone).
4. The ratio pairs the design names over these blocks, if any.

Existing tests stay as they are. One that must change (a count of
blocks, a list of policies) is listed for the main session, not edited;
say whether design/020 names the change.

Skeletons compile with `todo!`; new tests carry `#[ignore = "a9"]`.
Mutate your own reference; then restore the skeletons. Keep the added
time to about a second.

## Must pass

`FEATURES=baselines,app-blocks spinext/scripts/check.sh fast OUT
spinext-timing spinext-testkit`: every stage 0 with the new tests
ignored; each ignored test fails at its `todo!` when run.

## Report

The audit (section 6 against the code); tests with what each catches;
every `READING`; mutations; existing tests that must change; what a9
and a10 should know; anything open.
