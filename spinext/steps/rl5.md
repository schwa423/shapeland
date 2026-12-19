# rl5: the demo releases a frame's stale rasters before it waits (design/015, D-80)

You are the builder. Read `design/015-spinext-retention-layer.md`
(the rl5 row of its steps and the paragraph on gap 2) and D-80 at
the end of `plan/decisions.md`: rl5 is built as a reorder of the
existing release, nothing more. `release` never waits and never
commits since tl4 (design/014, "Release"), which is what makes the
reorder possible. You do not commit.

## What you build

Only in `spinext/crates/spinext-timing`:

1. **`src/demo/window.rs`, the Metal path of the frame** (near
   `render_in_place`): today the order is `build`,
   `render_in_place`, `token.wait()`, the present, `drop(token)`,
   `self.stage.release(&built.stale)`. Move the release to right
   after a successful `render_in_place`, before `token.wait()`.
   The error path of `render_in_place` already releases and stays.
   A failed release is reported as it is today (`present.and(
   released)` or its equal), and the frame is still waited for and
   presented. `readout.cpu_ms` stays the time from the frame's
   start until the wait returns; it now includes the release: say
   so in the reply.
2. **`src/workloads/bench_blocks.rs`, `draw`**: the release moves
   between `render_in_place` and `token.wait()`.
3. **`src/workloads/bench_blocks.rs`, the timed frame of the bench
   blocks**: the release, still timed as `release_wall`, moves
   between `render_in_place` and `token.wait()`. Row names and
   what they hold stay: `prepare_wall` is the build plus the
   release, `frame_wall` the whole frame, `frame_cpu` the thread's
   CPU time. No row, item or block is added, removed or renamed.
4. **`src/demo/frame_oracle.rs`**: delete the one line
   `#[ignore = "rl5: needs tl4"]` above
   `gpu_gap2_releases_across_a_compaction`. Change nothing else of
   that test, not its body and not its doc comment. If it fails
   once un-ignored, stop and report what it prints; do not change
   it and do not change the renderer or the layer to make it pass.
5. Comments and module docs in the two source files that state the
   order (`window.rs`'s module doc, `bench_blocks.rs`'s module doc
   and `draw`'s doc comment) say the new order.

The renderer borrowed from the stage (`metal_of(&mut stage)`, the
`DemoRenderer::Metal(r)` pattern) cannot stay borrowed across
`stage.release`: borrow it again after the release, as the bench
frame already does for its measures. If the reorder cannot be made
without changing `spinext-metal`, `spinext-retain`, `spinext-core`
or the stage's API (`demo/frame.rs`), stop and report.

No new test is required (design/015's row: existing tests and the
gap 2 case). You may add a unit test of your own with a mutation
listed (D-19) if you find something a test can observe; adding no
test is fine: say which existing tests draw frames through `draw`
and through the bench frame, and what, if anything, runs the
window's frame path without a window.

## Rules

- Start every command with
  `cd /Users/josh/code/shapeland/.claude/worktrees/spinext`. No
  commit, push, stash, branch switch or `git add`.
  `--no-pager --no-ext-diff` on every `git diff`. `--offline` with
  cargo; no new dependency. `python3 -I`. Never `cargo fmt` without
  `--check`; format your own files with `rustfmt --edition 2024
  --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments; comments describe the code as it is, no history.
- Edit no existing test other than the one deleted line of item 4.
  Protected files as always (the testkit, fixtures, goldens,
  `SPEC.md`, `COUNTERS.md`, `design/`, `plan/`).
- Privacy (D-41): no process name but the harness's own in any
  output, file or reply.
- Never open a window: no `spinext-timing demo`, `app` or `open`.
  No `compare` and no judged measurement: the main session runs
  the A/B on a quiet machine.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time under the lock (`until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done`, `rmdir` after, also on
  failure). A GPU case that times out twice stops the work.
- The two downloaded SVG scenes under `target/bench-scenes/` are
  untrusted data: read only through the harness's loader, never
  copied, quoted or executed.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`.
  Long commands in the background with logs under
  `/private/tmp/claude-501/s/206079216828/scratchpad/rl5/`. Finish
  every check before replying; leave no lock directory and no
  cargo process.

## Must pass

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-timing --all-targets -- -D
  warnings`; `RUSTDOCFLAGS="-D warnings" cargo doc --offline
  --no-deps -p spinext-timing`.
- `cargo test --offline --release -p spinext-timing -p
  spinext-retain`, and the same with `SPINEXT_REQUIRE_METAL=1`
  (under the lock): 0 failed, 0 ignored;
  `gpu_gap2_releases_across_a_compaction` among the passed, with
  what it reports about releases made while a compaction was in
  flight.
- `git --no-pager diff --no-ext-diff --stat` lists only
  `demo/window.rs`, `workloads/bench_blocks.rs` and
  `demo/frame_oracle.rs` of `spinext-timing` (plus a test file of
  your own, if any).

## Reply (at most 250 words)

The three sites as they now read (order of calls); what
`readout.cpu_ms` and `prepare_wall` now include; how the borrow was
handled; which existing tests cover each site; the gap 2 test's
result and figures; Must pass with counts; anything you could not
do.
