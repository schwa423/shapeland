# c-f1: fixes from the clip milestone's first review round (code and tests)

Read `spinext/steps/README.md` (binding). Then read the ledger,
`/Users/josh/code/shapeland/private/reviews/spinext-clips/ledger.md`:
every item whose `Decision:` line names "step c-f1" is yours. Each
item gives the sites, the problem, the recommendation (take the option
its Decision names) and, for tests, the test to add and the mutation
that must fail afterwards. Line numbers in the ledger are for commit
`db0fb96`; the tree has not changed in those files since. Evidence
paths under `round1/scratch/` may be read. Do not read `spinext/steps/`
other than this file and the README, `spinext/PROGRESS.md`, or anything
under `/Users/josh/fuchsia`.

Your items: B1, B2, B3, B4, B5, B6, B7, C1, C2, C3, C4, C5, C6, C7, C8,
C9, C10, C11, C12, C13 (the two code sites only), C14, C15, C16, C17,
C19, C20, C26, D1, D2, D4, D5, D6.

## Rules particular to this step

- **No rendered byte changes.** D2 (`close_group()` skips pixels whose
  factor is 0) and C16 must leave every golden, fixture, conformance
  and corpus result as it is. Goldens are frozen: `goldens.txt`, the
  golden images, `goldens.rs`, the fixtures and the corpus manifest and
  exceptions do not change in this step. If C4 (the order of the
  converter's checks) would change which corpus entries load or any
  corpus result, do not make that part and say so.
- **Protected files, not to be edited:** `spinext/SPEC.md`,
  `spinext/COUNTERS.md`, `spinext/spec-check/**`,
  `spinext-testkit/src/{exact_area.rs,compare.rs,goldens.rs,fixtures.rs}`,
  `spinext-testkit/src/fixtures/**`, `fixtures*/**`, `goldens/**`,
  `corpus-exceptions.txt`, `corpus-manifest.txt`,
  `spinext-testkit/src/conformance/frames.rs` and every other existing
  conformance check file except `conformance/clips.rs` (check 14, which
  this milestone added and you extend for B5 and B6),
  `spinext-cpu/tests/counters.rs`, `tests/compare.rs`,
  `spinext/reports/**`. If an item cannot be done without one of
  these, leave that item, and say which file it needed. D4 changes the
  helper code that substitutes raster ids (wherever `with_rasters()`
  and `FrameCase::frame_with()` live); if that is `fixtures.rs`, stop
  on D4 and report, since only the loader's clip fields were approved
  for edit there.
- **Existing tests are not weakened.** New tests are added; an existing
  assertion changes only where an item says so (C5's and C6's renames).
- **For every B item and for D1 and D4:** after the fix, make the
  mutation the ledger names (or the nearest one), read the test output,
  confirm the new test fails, and restore the file byte for byte
  (`cmp` against a saved copy, then `touch` it).
- The measurement data must regenerate byte for byte (`frames.tsv`,
  `summary.tsv`, `clipped-frames.tsv`, `clipped-summary.tsv`).

## May change

`spinext/crates/spinext-core/src/**`, `spinext/crates/spinext-cpu/src/**`,
`spinext/crates/spinext-cpu/tests/**` (not `counters.rs`, not
`compare.rs`), `spinext/crates/spinext-cpu/examples/**`,
`spinext/crates/spinext-testkit/src/**` and
`spinext/crates/spinext-testkit/tests/**` except the protected files
above.

## Must pass

- `SPINEXT_REQUIRE_CORPUS=1 scripts/presubmit.sh`
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --release --no-fail-fast -p spinext-core -p spinext-cpu -p spinext-testkit`
- `spinext/scripts/check-fixtures.sh`
- `cargo run --release -p spinext-cpu --example measure` leaves
  `spinext/reports` unchanged (`git status --short spinext/reports`
  prints nothing); it takes about four minutes
- `git --no-pager diff --no-ext-diff --stat HEAD` shows none of the
  protected files

Reply with: one line per item (done, done differently and how, or not
done and why); the mutation and failing test for each B item, D1 and
D4; the "Must pass" results; D2's effect on
`cargo run --release -p spinext-cpu --example timing` rounded rows
(state the machine's load); anything you could not verify.
