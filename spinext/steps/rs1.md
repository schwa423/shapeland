# rs1: `prepare` restructured: counts in their own pass, reused scratch

Design: `design/011-spinext-prepare-restructure.md`, approved (D-63).
Read all of it; "Step rs1: what changes", "The API before and after"
and "Why the output is bit-identical" are the specification. The tree
holds rs1-h (`Preparer` as a thin wrapper) and rs1-t (the oracle
`spinext_testkit::prepare_reference` and the ignored tests in
`spinext-testkit/tests/prepare_restructure.rs`). You build the
restructure. The output must be bit-identical: every f64 expression
of R17 to R20 evaluated on the same inputs in the same order; errors
the same values in the same order. You do not commit.

## What you build

- In `spinext/crates/spinext-core/src/prepare.rs` only (and nothing
  else in the crate unless the design names it): the three passes,
  the scratch held in `Preparer` (commands, counts, the vertex list
  lent to the `Builder`), the output reserved at min(B, 2^20 + 1),
  the closing loop without `%`, the shrink rule (Q3 (a): shrink to
  fit when the length is under half the capacity), `release_scratch`
  freeing the scratch, and the one-shot `prepare(fill)` as
  `Preparer::new().prepare(fill)` with its signature and doc
  unchanged.
- The private names the existing unit tests use keep their
  signatures (the design lists them); no existing test is edited.
  The crate stays `no_std`.
- Remove the `#[ignore = "rs1"]` lines from
  `spinext-testkit/tests/prepare_restructure.rs`; that is the only
  edit you make to a test file, and you change nothing else in it. If
  a test there is wrong, stop and report it instead of changing it.
- Unit tests of your own (D-19) for what the outside cannot see: the
  bound B and the reserve's cap (never above 2^20 + 1), the scratch
  cleared after an error, capacity kept across fills and dropped by
  `release_scratch`. Each with a mutation, shown failing, restored
  with `cp` from a copy made beforehand, `touch`, `cmp`.
- The design's mutations, each shown failing some test and restored:
  the closing pair (k − 1, 0) dropped; scratch not cleared after an
  error; pass 3 reading the count of the next curve; the reserve not
  capped; the shrink rule inverted. Name the test that failed for
  each. A mutation no test catches is a finding: report it, and add a
  unit test of your own for it if it is inside the crate.
- Comments describe the code as it is: no history, no "previously".
  The doc line that says the scratch arrives with rs1 goes.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads. Do not change `design/`, `plan/`, `SPEC.md`,
  `COUNTERS.md`, any fixture or golden, any existing test other than
  the `#[ignore]` lines named above, the oracle
  (`spinext-testkit/src/prepare_reference.rs`), or any file outside
  `spinext-core/src/prepare.rs` and that one test file. If `lib.rs`
  or another file must change, say why.
- Do not run timing comparisons (`spinext-timing compare`); the main
  session runs the A/B after committing. Never open a window.
- GPU commands one at a time, only with `SPINEXT_REQUIRE_METAL=1`,
  under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. No kernel
  changes here; a GPU case that times out twice stops the work.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rs1/` and
  wait for them. Finish every check before replying; leave no lock
  directory and no harness process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-core -p spinext-cpu -p spinext-simd
  -p spinext-timing --all-targets -- -D warnings`;
  `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p
  spinext-core`.
- `cargo test --offline -p spinext-core` (debug) and
  `SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release
  --workspace` (conformance, goldens and corpus unchanged by a byte;
  `prepare_restructure` runs un-ignored and passes, capacity test
  included).
- Under the lock: `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1
  cargo test --offline --release -p spinext-metal` (about 7 minutes),
  then `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-timing`.
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  `prepare.rs` and the one test file.

## Reply (at most 350 words)

What each pass does and where the scratch lives; the bound and the
shrink rule as built; your unit tests; each mutation with the test
that failed and the `cmp` result; Must pass with counts; anything in
design/011 the code contradicts or that you had to decide.
