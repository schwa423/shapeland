# tl4: the non-blocking release (design/014)

You are the builder. Read all of `design/014-spinext-timeline.md`
(approved, amended D-72; the hold on tl4 lifted, D-73): above all
"Release, fold and reuse", invariants I4 to I6, "The counters and
existing tests" with its list "Changes at tl4", and the tl4 row of
the steps. Read the tests tl4-t wrote (commit `31a5411`):
`spinext/crates/spinext-metal/tests/timeline_model.rs` and
`tests/gpu_release.rs`; they state the rules you implement. You do
not commit.

## What you build

In `spinext/crates/spinext-metal/src/` (renderer, `batch.rs`,
`model/timeline.rs` and what they need):

- `release` never waits and never commits GPU work.
  - A queued fill (not yet submitted) is dropped from the queue: its
    staged segments, items and record never reach a flush, and its
    slot enters the free list (I5: "by a fold or a drop").
  - A submitted raster whose size is not yet read back becomes a
    pending release; it folds (its space becomes a hole, its slot
    free) at the next fold point after its ready-at value completes.
  - Pending releases are settled before a compaction is encoded:
    one counted wait, made only when that value is not yet complete,
    then the folds oldest first, then the compaction.
- `raster_value` (reading a raster) waits only until
  max(ready-at, the pool's layout value), not for later flushes.
- The model (`model/timeline.rs`) follows the same rules:
  `Model::release` does not panic and makes no flush;
  `release_would_wait` and the unit test
  `a_release_whose_flush_would_wait_is_undefined` go (design-listed);
  `check_i5` counts a drop as the slot entering the free list; a
  drop emits no `Fold` event; a settled pending release's `Fold`
  comes before `Event::Compaction`.
- The test agent's five readings stand unless the design says
  otherwise (say so if it does): the compaction's wait is made only
  when its value is not complete; pending releases fold after it in
  one pass, oldest first; a drop is a fold point and its slot goes
  on the free list last, so it is the next one taken; in the reuse
  case R is learned before F; pool accounting is visible to tests
  through the pool's ends and compaction counts.

## Tests you may change (and only these)

- Remove the eleven `#[ignore = "tl4"]` lines in
  `tests/timeline_model.rs` (7) and `tests/gpu_release.rs` (4), and
  the ignore on `raster_value_after_a_later_flush` in
  `tests/gpu_timeline.rs`. Change nothing else in those files; if a
  test of tl4-t's is wrong against the design, stop and report it.
- In `tests/gpu_batch.rs`: delete the case
  `after_frame_second_release` (the design lists it; its
  replacement is `second_batch_release_drops_the_fill`) once the
  replacement passes. Nothing else there.
- Unit tests of your own inside `src/` are allowed (D-19), each
  with a mutation listed.
- Any other existing test that fails is reported, not edited.

## Rules

- Start every command with
  `cd /Users/josh/code/shapeland/.claude/worktrees/spinext`. No
  commit, push, stash, branch switch or `git add`.
  `--no-pager --no-ext-diff` on every `git diff`. `--offline` with
  cargo. `python3 -I`. Never `cargo fmt` without `--check`; format
  your own files with `rustfmt --edition 2024 --config
  skip_children=true`. No em-dash or Unicode ellipsis in code
  comments; comments describe the code as it is, no history.
- No kernel or shader changes: this step is CPU-side bookkeeping.
  If you find you need one, stop and report.
- Protected, not to be touched: `exact_area.rs`, the testkit's
  `compare.rs`, `goldens.rs`, `fixtures.rs`, fixtures, goldens,
  conformance checks, `spinext-cpu/tests/`, `SPEC.md`,
  `COUNTERS.md`, `design/`, `plan/`. If a counter's meaning in
  `COUNTERS.md` would change, stop and report.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` of it after, also
  on failure. A GPU case that times out twice stops the work.
  Never open a window; no `spinext-timing demo`, `app` or `open`;
  no timing comparison.
- Long commands in the background with logs under
  `/private/tmp/claude-501/s/206079216828/scratchpad/tl4/`. Each
  mutation is restored with `cp` from a copy, `touch`, `cmp`.
  Finish every check before replying; leave no lock directory and
  no cargo process. No process name but the harness's in any output.

## Must pass

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-metal -p spinext-timing
  --all-targets -- -D warnings`; `RUSTDOCFLAGS="-D warnings" cargo
  doc --offline --no-deps -p spinext-metal`.
- `cargo test --offline --release -p spinext-metal` (no GPU).
- `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo test
  --offline --release -p spinext-metal`: 0 failed, and no ignored
  test left with reason `tl4` or `tl3`.
- `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-timing` (1 ignored, `rl5: needs tl4`, stays: rl5 is a
  later step).
- `tests/gpu_release.rs` and `tests/gpu_timeline.rs` three times
  each with the GPU: same result each time.
- Two mutations shown failing and restored: a queued fill's release
  that keeps the fill in the queue; pending releases folded after
  the compaction instead of before.

## Reply (at most 400 words)

What changed, by file; how each of the five readings was treated;
the tests un-ignored and the case deleted; any existing test that
failed and why; counters: which waits a release can still cause
(expected none); the mutations with the tests that caught them and
the `cmp` results; Must pass with counts; anything you could not do.
