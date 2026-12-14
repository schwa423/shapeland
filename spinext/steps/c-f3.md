# c-f3: fixes from the clip milestone's second review round

Read `spinext/steps/README.md` (binding). Ledger:
`/Users/josh/code/shapeland/private/reviews/spinext-clips/ledger.md`,
the round 2 items B9, B10, B11, C28, C29 and C30 (Sites, Problem,
Recommendation, Tests, Decision). The synthesizer's probes and the
reviewer's mutation files under
`/Users/josh/code/shapeland/private/reviews/spinext-clips/round2/scratch/`
may be read.

## Items

- **B9.** In check 14's clip coverage cases and their fault test: add a
  faulty compositor that is wrong only where 0 < c < 255 (it rounds a
  clip's coverage to 0 or 255 there), and a test that it fails a
  "clip coverage," case. For the even-odd half: use a polygon for
  which the two fill rules give different coverage (so a renderer
  that applies the wrong rule to a clip fails), if that is contained;
  otherwise drop the even-odd half and say so. Then check by mutation
  that loosening the per-edge bound tenfold (the reviewer's I1) fails
  a test.
- **B10.** The generator regression test asserts that it reaches its
  case: `steps[335]` is a ClipAdd and the scene before it has no fill
  in use.
- **B11.** A converter unit test with two clips on the root, expecting
  the nesting the ledger gives. Mutation: the reviewer's E2 (clip
  groups made siblings) must fail it without the corpus.
- **C28.** Move the regression test so the other test's doc comment
  sits on its own test again.
- **C29.** The off-by-one fault test runs check 14 once, and its bare
  assertions carry messages that print the report.
- **C30.** `close_group()`'s doc comment: a factor of 0 arises outside
  a clip, at opacity 0, and where c·o rounds to 0; rewrap.

## Rules

As step c-f1: no rendered byte changes; goldens, fixtures, the corpus
manifest and exceptions, `SPEC.md`, `COUNTERS.md`, `exact_area.rs`,
`compare.rs`, `goldens.rs`, `fixtures.rs`, `tests/counters.rs`,
`tests/compare.rs`, `spinext/reports/**` and every conformance check
file other than `conformance/clips.rs` are not edited. In
`conformance/clips.rs` only B9 and C29 are made: existing cases keep
their names, order and expected values, so the raster-id history that
the stale-release fault test depends on is unchanged (new cases go
after the existing ones). Existing tests are not weakened. For B9,
B10 and B11 make the named mutation, read the output, confirm the new
test fails, restore byte for byte (`cmp`) and `touch`.

## Must pass

- `SPINEXT_REQUIRE_CORPUS=1 scripts/presubmit.sh`
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --release --no-fail-fast -p spinext-core -p spinext-cpu -p spinext-testkit`
- `spinext/scripts/check-fixtures.sh`
- `git status --short spinext/reports` prints nothing
- `git --no-pager diff --no-ext-diff --stat HEAD` shows none of the
  protected files

Reply with: one line per item; each mutation and the test that failed;
the number of check 14 cases before and after; the Must pass results;
anything not done or not verified.
