# tl3a: `ready_at` answers with the layout value too

Design: `design/014-spinext-timeline.md`, approved as amended (D-61,
D-72). Read its "Public surface" (the `ready_at` paragraph), "The
counters and existing tests" (the bullet "Changes at tl3a"), the tl3a
row of "Steps" and the testing plan's "Ready-at and the layout
(tl3a)". This is a small fixing step (D-19): you write the change and
the one test edit the design names. You do not commit.

## What you build

- `MetalRenderer::ready_at` (and so `Intermediates::ready_at` for
  `metal`, which delegates) returns, for a held raster, the later of
  its writer's value and the pool's layout value as they stand at the
  call; `None` for a queued fill and `UnknownRaster` for an id not
  held, as today. Nothing else changes: no wait, poll, flush or read
  is added or removed; `raster_value`, `release`, `flush` and
  `render` behave as before (what `raster_value` waits for changes
  only at tl4, which is held).
- In `spinext-metal/tests/gpu_timeline.rs`, exactly what the design
  lists: the `#[ignore]` line of `raster_value_after_a_compaction`
  goes, and in its probe the expectation of R's ready-at asked after
  the compacting frame becomes that frame's value (the design gives
  the two assertions). `raster_value_after_a_later_flush` stays
  ignored. If the probe's other branch (`raster_value_probe(false)`)
  fails because the later flush grows the pool, stop and report: the
  design marks that as not checked.
- Doc comments of `ready_at` (renderer and `GpuPool`) say what it
  answers now; comments describe the code as it is, with no history.
- Mutations, each shown failing a test and restored (`cp` from a copy
  made beforehand, `touch`, `cmp`): `ready_at` answering the writer's
  value alone (today's rule); answering the layout value alone.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. Change
  only files under `spinext-metal/src/` (no `.metal` file) and the
  one test file as above. Edit no other test, fixture, golden,
  `SPEC.md`, `COUNTERS.md`, `design/` or `plan/`.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time, under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. No kernel
  changes; a GPU case that times out twice stops the work. Never open
  a window; run no timing comparison.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl3a/`
  (create it) and wait for them. Finish every check before replying;
  leave no lock directory and no cargo process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-metal -p spinext-timing
  --all-targets -- -D warnings`; `RUSTDOCFLAGS="-D warnings" cargo doc
  --offline --no-deps -p spinext-metal`.
- `cargo test --offline --release -p spinext-metal` (no GPU); under
  the lock `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-metal --test gpu_timeline` three times (the compaction case
  passes each time), then `SPINEXT_REQUIRE_METAL=1
  SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release -p
  spinext-metal` and `SPINEXT_REQUIRE_METAL=1 cargo test --offline
  --release -p spinext-timing` (the demo's oracle tests and the
  retention layer's GPU cases pass unedited).
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  the files named above.

## Reply (at most 300 words)

What `ready_at` computes and from which fields; the test edit, line
by line; the two mutations with the tests that failed and the `cmp`
results; Must pass with counts; anything the design's text
contradicts.
