# tl4-t: tests of the non-blocking release (before its build)

Design: `design/014-spinext-timeline.md`, approved as amended (D-61,
D-71, D-72, D-73). Read all of it; for this step "Release, fold and
reuse", invariants I4 to I6, "The counters and existing tests" (the
bullet "Changes at tl4" lists, by test and line, every existing
expectation that changes), the tl4 row of "Steps" and the testing
plan's bullets "Model (tl1)", "GPU, release and reuse (tl4)" and
"GPU, drop and compaction (tl4)". You are the test agent: you write
and change tests so that they state tl4's rules; the builder of tl4
(another agent) changes the renderer and the model in
`spinext-metal/src/` afterwards and removes your `#[ignore = "tl4"]`
lines. You do not change `spinext-metal/src/`. You do not commit.

tl4's rules, in short: `release` never waits; releasing a queued fill
drops it from the queue (nothing submitted, its id unknown, its slot
free at once); a held raster whose size is known or learnable without
waiting folds at once, otherwise the release is pending and folds
later; pending releases are settled before a compaction is encoded;
`raster_value` waits only until the later of the raster's ready-at
and the layout value.

## What you write

1. **`spinext-metal/tests/timeline_model.rs`** (yours from tl1-t): the
   shadow and the seeded runs state the new rules. The shadow's
   release of a queued fill drops it and flushes nothing; the
   generator no longer skips a release whose flush would wait, and
   the assertion that such skips occur goes; the two `gap1_*_panics`
   cases become cases of a drop with no wait and no command buffer;
   `gap2_a_release_pending_across_a_compaction` expects the fold
   before the compaction; the mutation list of the testing plan gains
   its two new entries (a queued fill's release committing a flush; a
   compaction encoded with a release pending). The model in
   `src/model/timeline.rs` still has the old rule until tl4 is built:
   every test of yours that the old model fails carries
   `#[ignore = "tl4"]`, and every test that still holds runs. Say for
   each test which it is. If the model's public interface cannot
   express a rule (for example it panics inside `release`), write the
   test to the interface as it stands and say what the builder must
   keep or add.
2. **New GPU cases** in a new file
   `spinext-metal/tests/gpu_release.rs`, in the manner of
   `gpu_timeline.rs` (cases run in a child process, skip line without
   a device), each `#[ignore = "tl4"]` unless it passes today:
   - release and reuse (the testing plan's case, on Glyph and Line,
     recording through `InPlace::is_complete` whether the frame was
     still running at the release and failing if it never was over
     its repetitions);
   - a release after an unwaited frame makes no `Tally` wait and no
     blocking wait;
   - a queued fill released after an unwaited frame: no command
     buffer committed, no `Tally` wait, `queued_fills()` one less,
     its slot the next fill's, every other raster's value `cpu`'s;
   - a raster released unlearned and still pending when a compacting
     flush is encoded: every held raster's value `cpu`'s afterwards,
     and the pool's accounting as the model's;
   - `raster_value` after `wait_until(ready_at(R))` with a later
     flush in flight makes no blocking wait (the case
     `raster_value_after_a_later_flush` of `gpu_timeline.rs` stays
     where it is, ignored; do not edit that file).
   Run each ignored case once with `--ignored` under the lock and say
   what it does today (fails as expected, passes, or times out: a
   case that times out is stopped and not run again).
3. **The `gpu_batch.rs` case the design names**
   (`after_frame_second_release`, `after_frame_second_batch(true)`):
   do not edit it. Write its replacement as a new case in
   `gpu_release.rs`, ignored `tl4`: after the release of a queued
   fill of the second batch, `queued_fills()` is the second batch
   less one, and after a flush the pool equals the model's pool of
   the first batch and the second without that fill. The builder
   deletes the old case when the new one passes.
4. **Sensitivity** of the tests that run today: at least two
   mutations of your own shadow or of a test's expectation shown
   failing and restored (`cp` from a copy made beforehand, `touch`,
   `cmp`).

Where the design is silent, do not choose silently: mark the place
with a `READING` comment and list each in your reply.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. Change
  only `spinext-metal/tests/timeline_model.rs` and the new
  `spinext-metal/tests/gpu_release.rs`. Edit no other test, no source
  file, no `.metal` file, fixture, golden, `SPEC.md`, `COUNTERS.md`,
  `design/` or `plan/`. A test hook you need and do not find is
  reported, not added.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time, under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. No kernel
  changes; a GPU case that times out twice stops the work. Never open
  a window; run no timing comparison.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl4t/`
  (create it) and wait for them. Finish every check before replying;
  leave no lock directory and no cargo process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-metal --all-targets -- -D
  warnings`.
- `cargo test --offline --release -p spinext-metal` (no GPU); under
  the lock `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo
  test --offline --release -p spinext-metal`. Every test not ignored
  passes; list the ignored ones with their reason.
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  the two files.

## Reply (at most 400 words)

`timeline_model.rs`: each changed test, running or ignored. The GPU
cases by name with what each does today. The replacement of the
`gpu_batch` case. Your mutations with the tests that failed and the
`cmp` results. Every `READING`. What the builder must keep or add in
the model's interface or the test hooks. Must pass with counts.
