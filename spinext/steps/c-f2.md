# c-f2: two approved items from the clip review

Read `spinext/steps/README.md` (binding). Ledger:
`/Users/josh/code/shapeland/private/reviews/spinext-clips/ledger.md`,
items D4 and D7 (option 2).

## D4

In `spinext-testkit/src/fixtures.rs`, `with_rasters()` and
`FrameCase::frame_with()` substitute real raster ids for placeholders
in instances; make them do the same for each group's clip raster.
Josh approved exactly this edit to that protected file: change nothing
else in it. Add the tests the ledger names in a file that is not
protected, and show by mutation (the substitution removed) that they
fail.

## D7: counter `group_tiles_partial`

`spinext/COUNTERS.md` now defines it (read the "Group clips" section;
do not edit that file). Build it:

- `spinext-cpu/src/counters.rs`: the field and its count, in both the
  whole-frame and damage forms the other group-tile counters have.
- Tests: a hand-counted case in `tests/counters_clips.rs` (include a
  tile that a straight clip edge splits on a pixel boundary, which is
  isolated but not partial, and a tile with a fractional pixel); add
  the field to the brute-force cross-check in
  `tests/counters_clips_brute.rs`. Mutation: count every isolated tile
  as partial; the new test must fail.
- Measurement harness and `examples/measure.rs`: new columns in
  `clipped-frames.tsv` and `clipped-summary.tsv`, named like their
  neighbours. With the new columns cut away, both files must be byte
  for byte what they are now; `frames.tsv` and `summary.tsv` must not
  change at all.
- `spinext/reports/s2-data/tables.py`: show the new counter beside
  `group_tiles_isolated` in the clipped tables; the tables for the
  unclipped data must print exactly as now. Update the README there.

## Protected, not to be edited

As in the previous step: `SPEC.md`, `COUNTERS.md`, `spec-check/**`,
`exact_area.rs`, `compare.rs`, `goldens.rs`, `fixtures/**`,
`fixtures*/**` data, `goldens/**`, the corpus manifest and exceptions,
every conformance check file, `tests/counters.rs`, `tests/compare.rs`,
`spinext/reports/*.md`. `fixtures.rs` only as D4 says. No rendered
byte changes.

## Must pass

- `SPINEXT_REQUIRE_CORPUS=1 scripts/presubmit.sh`
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --release --no-fail-fast -p spinext-core -p spinext-cpu -p spinext-testkit`
- `spinext/scripts/check-fixtures.sh`
- `cargo run --release -p spinext-cpu --example measure`, then the
  column check above (say how you made it)
- `python3 -I spinext/reports/s2-data/tables.py` exits 0

Reply with: what you changed per item; the exact lines changed in
`fixtures.rs`; each mutation and the test that failed; the Must pass
results; the new counter beside `group_tiles_isolated` for frame 0 of
the rounded scene at tile sizes 4, 8 and 16 with per-line text, and
its range over the recordings; anything you could not verify.
