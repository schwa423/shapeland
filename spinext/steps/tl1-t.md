# tl1-t: the timeline model's tests (design/014, step tl1)

Design: `design/014-spinext-timeline.md` (approved, D-61), "Testing
plan", item **Model (tl1)**, and "Per-buffer state" for the
invariants I1 to I8. The model is committed:
`spinext/crates/spinext-metal/src/model/timeline.rs` (read its
docs, not only its code: test against what the design says, and
report where the model's behaviour differs from the design's
text). You write tests only, in a new file
`spinext/crates/spinext-metal/tests/timeline_model.rs` (no GPU,
runs on every host). You do not commit.

## What to write

- **Seeded state-machine runs**, as the design's item says: a run
  is 200 operations from a fixed seed over queue, flush, render
  (in place or not, with and without growth), release, the fold
  points, `raster_value`, compaction, `wait_until`, poll, and
  completions delivered in any order the model's queue allows;
  10,000 seeds per test; after every operation I1 to I8 are
  checked against **a shadow of your own** (which values have
  finished, which slot is in which state, what each holder's
  busy-until and ready-at must be), not only by calling the
  model's `check()`: a test that only calls the model's own
  checks proves nothing about a model that is wrong. Keep the
  generator your own small one (no new crate); name the seed in
  every failure message.
- **By-hand cases** with literal expected values, worked from the
  design's text: at least the counter (issued, completed, a gap
  not skipped), a raster's ready-at through queue, flush and
  completion, release of a held learned raster, of a held
  unlearned one (pending, then folded at the next fold point once
  its values complete), reuse order of the free list, the staging
  choice (first free by index; both busy: one wait for the
  older), a compaction that waits for unlearned held rasters, a
  failed command buffer.
- **Two places where the design does not hold together are known;
  do not paper over them and do not make the tests depend on
  either reading:** (1) releasing a queued fill when the flush it
  causes would have to wait (older staging set busy, or a due
  compaction with unlearned rasters) contradicts I4; the model
  panics there and `release_would_wait` predicts it: your runs
  skip such a release (count how often, and assert the count is
  not zero and not most of them), and one by-hand case pins the
  panic's message; (2) a release pending across a compaction: the
  model follows the design's text; steer the seeded runs' checks
  so that they state what they assume here, and report what the
  model does in a by-hand case without asserting it is right.
  Report any third gap you find the same way.
- **Mutations** (each applied to the model's source, shown
  failing a test of yours, restored with `cp`, `touch`, `cmp`;
  never left in): the design's four (completed advancing past a
  gap; a fold before ready-at; choosing a busy staging set;
  `release` calling `wait_until`) and four of your own choosing
  in other operations. A mutation that survives is a finding:
  add the test that catches it, or say why none can.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your file with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- No source change (the model's file only while a mutation is
  applied), no existing test changed, no `design/`, `plan/`,
  `SPEC.md`, `COUNTERS.md`. If the model is wrong against the
  design, report it with the design's sentence and leave the
  failing test in place marked `#[ignore = "tl1: ..."]` with the
  reason; do not fix the model.
- No GPU command, no benchmarking, no window (`spinext-timing
  run`, `compare`, `demo`, `app`, `open`). Do not read
  `/Users/josh/fuchsia` or `spinext/spec-check/`. No downloads.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl1t/`.
  The whole file should run in well under a minute in release;
  say how long it takes. Finish every check before replying;
  leave no process.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-metal --all-targets -- -D
warnings`; `cargo test --offline --release -p spinext-metal`
(counts); `git --no-pager diff --no-ext-diff --stat` empty and
`git status --short` showing only your new file.

## Reply (at most 250 words)

The tests by name with what each pins; how the shadow is kept;
how often a run skipped a release for gap 1; the eight mutations
and the test each failed; any difference between model and
design, any third gap; counts and the file's run time.
