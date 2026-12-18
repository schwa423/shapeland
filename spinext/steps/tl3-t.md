# tl3-t: GPU cases of the timeline's queries (design/014, step tl3)

Design: `design/014-spinext-timeline.md` (approved, D-61),
"Testing plan", item **Queries (tl3)**, and "The public surface".
The surface is committed in `spinext-metal` (tl3):
`MetalRenderer::completed`, `ready_at`, `wait_until`,
`InPlace::value`, `TimelineValue`. You did not write it. You write
tests only, in a new file
`spinext/crates/spinext-metal/tests/gpu_timeline.rs`, following
the existing GPU test files for how a case skips without
`SPINEXT_REQUIRE_METAL=1` and fails loudly with it (`tests/common`
if there is one; read two existing `gpu_*.rs` files first). You do
not commit.

## What to write

Test against the design's text, not the implementation:

- `ready_at` is `None` while a fill is queued, then `Some(v)` with
  v ≤ issued after the flush that wrote it (by `flush()`, by a
  render that joined the flush, and for a chunked fill if a test
  hook reaches that path); `UnknownRaster` for an id never given
  and for a released one.
- After `wait_until(v)` of a raster's ready-at: `completed()` ≥ v,
  and `raster_value` of it makes no blocking wait (read the
  counters the existing tests read for waits).
- `completed()` never decreases over a sequence of frames and
  never exceeds the newest `InPlace::value()`; a fresh renderer's
  `completed()` equals its issued (nothing in flight).
- `InPlace::value()`: strictly increasing over frames that render;
  for a frame where nothing is rendered (if the renderer has such
  a path: say how you reached it or that you could not) it is
  issued at its return; `wait_until(token.value())` then
  `token.is_complete()` is true.
- `wait_until` above issued panics (`#[should_panic]` with the
  message's stable part); `wait_until` of a completed value
  returns without blocking and counts what the docs say.
- `completed()` never blocks: called right after an unwaited
  in-place render of a long frame (Line) it returns a value below
  the token's at least once over repetitions, else the case
  reports that it could not observe a frame in flight (fail, so it
  cannot pass vacuously), as the design's tl4 case does.
- Pixels unchanged: one case renders a scene with the queries
  called between every step and compares with `cpu` byte for byte.
- **Mutations** (applied to `spinext-metal/src/`, shown failing a
  test of yours, restored with `cp`, `touch`, `cmp`): `ready_at`
  returning `Some` for a queued fill; `completed` returning
  issued; `wait_until` returning without waiting; `InPlace::value`
  returning the previous frame's value; two of your own. A
  mutation must only change CPU-side bookkeeping: never a kernel,
  a buffer size, an index or a loop bound given to the GPU. If a
  mutated run hangs or a case times out, restore at once and
  report it.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your file with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- No source change (only while a mutation is applied), no existing
  test changed. If the surface is wrong against the design, report
  it with the design's sentence and leave the failing test marked
  `#[ignore = "tl3: ..."]`; do not fix the source.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web, no window, no benchmarking.
- GPU commands one at a time under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. GPU tests only with `SPINEXT_REQUIRE_METAL=1`. A GPU
  case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl3t/`.
  Finish every check before replying; leave no lock, no process.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-metal --all-targets -- -D
warnings`; `cargo test --offline --release -p spinext-metal` (no
GPU: your cases skip); under the lock `SPINEXT_REQUIRE_METAL=1
cargo test --offline --release -p spinext-metal --test
gpu_timeline` (counts, 0 ignored) run three times (the in-flight
case must not be flaky: say how many of its repetitions saw a
frame in flight each time); `git status --short` showing only your
new file.

## Reply (at most 250 words)

The cases by name with what each pins; the in-flight counts of
the three runs; the six mutations and the test each failed; any
difference between surface and design; counts.
