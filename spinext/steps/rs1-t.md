# rs1-t: the oracle and the tests for the `prepare` restructure

Design: `design/011-spinext-prepare-restructure.md`, approved (D-63).
Read its Summary, "Step rs1: what changes", "The API before and
after", "Why the output is bit-identical" and "Testing plan" first.
You are the test agent: you write tests and the oracle, not the
restructure. The tree holds rs1-h: `Preparer` exists as a thin wrapper
around today's code. Your tests must pass against it (run with
`--ignored`) and are committed ignored; step rs1's builder removes the
`#[ignore]` lines. You do not commit.

## What you write

1. **The oracle**, `spinext_testkit::prepare_reference(fill: &Fill) ->
   Result<PreparedFill, Error>`: a new file
   `spinext/crates/spinext-testkit/src/prepare_reference.rs` holding
   today's one-shot algorithm of
   `spinext/crates/spinext-core/src/prepare.rs` copied (not called),
   with `f64::sqrt`, `floor` and `ceil` from `std` where the crate
   uses its own, and one `pub mod` line plus a re-export in the
   testkit's `lib.rs`. It never calls `spinext_core::prepare` or
   `Preparer`. If a private item of `spinext-core` cannot be copied
   or constructed from outside the crate (a private constructor of
   `PreparedFill`, say), stop and report exactly what is missing
   instead of changing `spinext-core`.
2. **The tests**, in a new file
   `spinext/crates/spinext-testkit/tests/prepare_restructure.rs`
   (and, only if a check needs crate-private access, nothing: say so
   in the reply and leave it to the builder under D-19). Every test
   `#[ignore = "rs1"]`. They cover the design's Testing plan:
   - Inputs: the multi-app scene at Glyph, Line and Paragraph, plain
     and rounded, transforms scaled by 1, 4 and 16; 200 seeded fills
     of 20 random cubics and 20 random quadratics each, control points
     anywhere in ±30,000 px; generated scenes of `testkit::generate`
     at several seeds; every fill of the corpus when
     `SPINEXT_REQUIRE_CORPUS=1` (skip with a printed note otherwise,
     as the existing corpus tests do); every error case of
     conformance check 1; fills that fail R21 midway through a
     subpath.
   - Paths compared with the oracle, output and error bit for bit:
     the one-shot `prepare`; one `Preparer` over all inputs in order,
     reversed, and shuffled (seeded); the same with a failing fill
     before each good one; after `release_scratch`.
   - Capacity, on success: capacity ≥ length, and < 2 × length unless
     length is 0. If `PreparedFill` does not expose its segment
     storage's capacity, report that and leave this check to the
     builder; do not add an accessor. This test is expected to fail
     against rs1-h (today's lists grow by doubling from a minimum
     size): say what it does today.
   - Print the totals each test covered (fills, segments, errors) so
     that a run shows the reach.
3. **Two mutations against today's code**, each applied to
   `spinext-core/src/prepare.rs`, shown failing your tests, then
   restored with `cp` from a copy made beforehand, `touch`, and `cmp`
   (report the `cmp` result): (a) the closing segment of a subpath
   dropped; (b) one transformed point stored as `f32` and back. The
   design's other mutations need the restructure and are the
   builder's.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads. Apart from the two mutations (restored), change no file
  but the two new ones and the testkit's `lib.rs` (two lines). Do not
  touch the testkit's `compare.rs`, `goldens.rs`, `fixtures.rs`,
  `exact_area.rs`, any fixture, golden, existing test, `SPEC.md`,
  `COUNTERS.md`, `design/` or `plan/`.
- No GPU and no timing commands are needed; run none. Never open a
  window.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rs1t/` and
  wait for them. Finish every check before replying.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`.
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release -p
  spinext-testkit --test prepare_restructure -- --ignored` (every test
  but the capacity one passes; say how long it takes), and the same
  without `--ignored` (0 run, all ignored).
- `cargo test --offline --release -p spinext-testkit -p spinext-core`
  (existing tests unchanged).
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  only your three files.

## Reply (at most 300 words)

The files; the tests by name with the totals each covered; the
capacity test's state; the two mutations, which tests failed, the
`cmp` results; Must pass with counts and the run time; anything in
design/011 the code contradicts or that you could not test from
outside the crate.
