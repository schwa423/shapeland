# tl6: a release polls only when it can fold or must learn (design/014, D-81)

You are the builder. Read D-81 (end of `plan/decisions.md`), the
section "rl5 as a reorder (D-80): measured, slower in CPU time,
reverted" of `spinext/reports/retention-layer.md`, and
design/014 (`design/014-spinext-timeline.md`), "Release, fold and
reuse". You do not commit.

## The finding

`MetalRenderer::release` (`spinext/crates/spinext-metal/src/
renderer.rs`) is a fold point on every call: `poll_flushes`,
`learn_complete`, `fold_pending`, then the release itself. With a
command buffer in flight the poll asks its status: about 0.55 µs a
release. A frame of the demo's Paris scene releases up to 50,620
rasters; released while the frame's render is in flight they take
the GPU's whole time (17 to 27 ms) where they take almost nothing
after it.

## What the design says

- "A held, learned raster folds at once: its size is in
  `SlotInfo`."
- "A held raster not learned: `release` first learns, without
  waiting, every unlearned slot whose ready-at and the layout value
  are complete ...; then folds if this one was learned, else
  records it pending."
- "Pending releases fold at the next `release`, `raster_value` or
  `flush()`, and before a compaction is encoded."
- A queued fill is dropped from the queue.

So only two cases need to know what is complete: a pending release
exists, or the raster released is held and not learned.

## What you build

In `spinext/crates/spinext-metal/src/renderer.rs` (and `batch.rs`
for a query of the pool's state, if one is missing): `release`
polls, learns and folds the pending releases only when the pool
holds a pending release or the raster released is held and
unlearned. Releasing a queued fill, or a held and learned raster
with no pending release, touches neither the timeline nor the
command buffers: it drops or folds at once. `release`'s doc
comment says this. Nothing else changes: `raster_value`, `flush`,
`render`, the compaction's settling and every other fold point
stay as they are.

A unit test of your own (D-19) with a mutation listed, if you can
observe the difference without a GPU (for example through the
thread's `metal::tally`, or a counter that already exists); do not
add a public counter for it without saying so.

## The existing tests decide what happens next

The model (`spinext-metal/src/model/timeline.rs`, `Model::release`)
learns and folds on every release, and tests compare the renderer
with it. **Do not change the model, any test, or any file under
`tests/`.** Run the suites and report:

- every test that fails with your change, with the assertion that
  failed and the two values, grouped by cause (for example: the
  model learned a slot at a release where the renderer now learns
  it at the next fold point);
- whether any failure is other than that timing of learning.

If tests fail, leave your change in the tree uncommitted and say
so; the main session takes it to Josh. If none fails, say that
plainly.

Then, with your change in the tree and no file changed for it, run
the ignored test
`cargo test --offline --release -p spinext-timing --lib
gpu_gap2_releases_across_a_compaction -- --ignored --nocapture`
(with `SPINEXT_REQUIRE_METAL=1`, under the lock) and report its
printed line and whether it passes.

## Rules

- Start every command with
  `cd /Users/josh/code/shapeland/.claude/worktrees/spinext`. No
  commit, push, stash, branch switch or `git add`.
  `--no-pager --no-ext-diff` on every `git diff`. `--offline` with
  cargo. `python3 -I`. Never `cargo fmt` without `--check`; format
  your own files with `rustfmt --edition 2024 --config
  skip_children=true`. No em-dash or Unicode ellipsis in code
  comments; comments describe the code as it is, no history.
- No kernel or shader changes. Do not read `/Users/josh/fuchsia`
  or `spinext/spec-check/`. Protected files as always (the model,
  every test, the testkit, fixtures, goldens, `SPEC.md`,
  `COUNTERS.md`, `design/`, `plan/`).
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time under the lock (`until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done`, `rmdir` after, also on
  failure). A GPU case that times out twice stops the work. Never
  open a window; no `compare`, no judged measurement.
- No process name but the harness's own in any output or reply.
- macOS has no `timeout` and a foreground command is cut off after
  about 3 minutes: long commands in the background with logs under
  `/private/tmp/claude-501/s/206079216828/scratchpad/tl6/`; suites
  with `--no-fail-fast`. Each mutation is restored with `cp` from a
  copy, `touch`, `cmp`. Finish every check before replying; leave
  no lock directory and no cargo process.

## Must run (pass or reported failing as above)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-metal -p spinext-timing
  --all-targets -- -D warnings`; `RUSTDOCFLAGS="-D warnings" cargo
  doc --offline --no-deps -p spinext-metal`.
- `cargo test --offline --release -p spinext-metal
  --no-fail-fast`; the same with `SPINEXT_REQUIRE_METAL=1
  SPINEXT_REQUIRE_CORPUS=1` (about 8 minutes, under the lock);
  `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-timing -p spinext-retain --no-fail-fast` (under the
  lock).

## Reply (at most 300 words)

`release` as it now reads (the condition and what each branch
does); your test and mutation, or why none; the suites' counts;
the failing tests grouped by cause with the values, or that none
fails; the gap 2 test's line and outcome; anything you could not
do.
