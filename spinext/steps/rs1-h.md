# rs1-h: the `Preparer` as a wrapper, and the `prepare-reused` blocks

Design: `design/011-spinext-prepare-restructure.md`, approved (D-63).
Read its Summary, "The API before and after", "Measurement plan",
"Steps" and "What approval covers" first, then
`design/009-spinext-timing-harness.md` ("Measurement method"), then
the code you change. This step changes no behaviour: `prepare`'s
output, errors and allocations are as today. You do not commit.

## Part A: the API (`spinext/crates/spinext-core`)

- In `src/prepare.rs`, add `Preparer` exactly as design/011's "After"
  block gives it: `new()` (allocates nothing), `prepare(&mut self,
  &Fill) -> Result<PreparedFill, Error>`, `release_scratch(&mut
  self)`, `impl Default`. In this step it is a thin wrapper:
  `Preparer::prepare` runs today's code and `release_scratch` does
  nothing. Doc comments describe the contract design/011 states
  (reused scratch, `Send`, one per thread, nothing held that affects
  the output); one line may say the scratch arrives with rs1. No
  history in comments.
- Which calls which is yours to choose (the one-shot `prepare(fill)`
  as `Preparer::new().prepare(fill)`, or the wrapper calling today's
  function), provided the one-shot function's signature and doc are
  unchanged and no existing test in `prepare.rs` or anywhere else is
  edited.
- Re-export `Preparer` from `lib.rs` beside `prepare`. The crate stays
  `no_std`.
- A static check that `Preparer` is `Send`, and a unit test that
  `Preparer::prepare` equals the one-shot `prepare` (output and error)
  over a handful of fills including one error case, with one
  `Preparer` reused across them (D-19: one mutation, shown failing,
  restored with `cp`, `touch`, `cmp`).

## Part B: the blocks (`spinext/crates/spinext-timing`)

- Blocks `prepare-reused/glyph`, `prepare-reused/line`,
  `prepare-reused/paragraph`: as the existing `prepare` blocks
  (`src/workloads/prepare.rs`, unit `prepare` in `src/run.rs`), with
  one `Preparer` created at block setup, held for the block and used
  for every fill of every frame. Rows `prepare_wall`, `prepare_cpu`;
  the same items as the existing blocks, `outputs_sha256` included,
  and the hash must equal the matching `prepare/<scene>` block's
  (assert it in a test).
- They join the default set and the `prepare` unit, so that
  `--blocks prepare` runs all six. Say what one run of the three new
  blocks adds in seconds.
- Unit or integration tests for what you add, in new test functions
  (a new file under `tests/` or the workload's own test module); no
  existing test is edited. If an existing test pins the list of
  default blocks or their count and so fails, stop and report it
  instead of editing it. One mutation, shown failing, restored.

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
  `COUNTERS.md`, any existing test, fixture or golden, or any file
  outside the two crates (`Cargo.lock` only if unavoidable; say why).
- Never open a window: do not run `spinext-timing demo` with a scene,
  `spinext-timing app`, or `open`.
- Timing and GPU commands one at a time, only with
  `SPINEXT_REQUIRE_METAL=1`, under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. The harness's
  `run` takes the lock's place for no one: hold it for your one
  informal run too.
- macOS has no `timeout`; a foreground command is cut off after
  about 3 minutes: run long commands in the background writing to a
  log under `/private/tmp/claude-501/s/206079216828/scratchpad/rs1h/`
  and wait for them. Finish every check before replying; leave no
  lock directory and no harness process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply. Run files stay under `target/` or the scratchpad.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-core -p spinext-cpu -p spinext-simd
  -p spinext-timing --all-targets -- -D warnings` (if a crate of that
  list does not build for the target today, say so and drop it);
  `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p
  spinext-core -p spinext-timing`.
- `cargo test --offline -p spinext-core` (debug) and
  `SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release
  --workspace` (no GPU; conformance, goldens and corpus pass
  unchanged).
- Under the lock: `SPINEXT_REQUIRE_METAL=1 cargo test --offline
  --release -p spinext-timing`, then one informal `spinext-timing run`
  of the `prepare` unit into a scratch directory (report the medians
  of `prepare_wall` for the six blocks and that the hashes agree
  pairwise; this is not the A/A, which the main session runs after
  committing).
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  only files of the two crates.

## Reply (at most 300 words)

Which function calls which; the block and unit names; seconds one run
adds; the informal medians; Must pass with counts; your mutations and
what failed; anything in design/011 the code contradicts.
