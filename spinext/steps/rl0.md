# rl0: `TimelineValue` in `spinext-core`, the `Intermediates` trait, `RasterBytes`

Design: `design/015-spinext-retention-layer.md`, approved (D-64).
Read its Summary, Terms, "Where each part lives", "The calls" (the
first code block and the two bullets under it), "Steps" (the rl0 row)
and "What approval covers" first; then `design/014-spinext-timeline.md`
"The public surface"; then the code you change. This step preserves
behaviour: every existing test passes unedited. Only `bytes` is new.
You do not commit. Tests of the new surface come from another agent
(step rl0-t); you add none beyond what a doc example needs.

## What you build

1. **`TimelineValue` moves to `spinext-core`** (a new module, public
   as `spinext_core::timeline::TimelineValue`, re-exported from the
   crate root if the crate re-exports its other handles there), with
   its derives, constants and methods exactly as they are in
   `spinext-metal/src/model/timeline.rs` today, docs included. Both
   old paths keep working by re-export
   (`spinext_metal::renderer::TimelineValue` and
   `spinext_metal::model::timeline::TimelineValue`), so
   `spinext-metal/tests/gpu_timeline.rs` and `timeline_model.rs`
   compile unedited. `Timeline<C>`, `Model` and `ScriptedQueue` stay
   where they are. `spinext-core` stays `no_std`. One addition and one
   test edit, decided by the owner (D-67): the type gains
   `pub const fn new(n: u64) -> Self` (its field stays private;
   `ZERO`, `next`, `get` stay public), and the unit-test helper `v` in
   `spinext-metal/src/model/timeline.rs` (`mod tests`) calls
   `TimelineValue::new(n)`. That one line is the only edit to any
   existing test.
   A slot that a flush has placed but whose size is not yet read back
   keeps its own upper bound for `bytes` in a new `SlotInfo` field set
   at the flush (bookkeeping only).
2. **`RasterBytes` and `Intermediates`** in `spinext-core`'s renderer
   module, as the design's code block gives them (`Intermediates:
   Renderer`; `completed`, `ready_at`, `wait_until`, `bytes`), with
   doc comments stating each call's contract from the design: nothing
   blocks except `wait_until`; `bytes` is the canonical size (16 bytes
   per entry, 4 per row start with rows + 1 starts, 32 for the header;
   the design cites `spinext-core/src/layout.rs`), `exact` once the
   renderer knows it, else an upper bound.
3. **Implementations.**
   - `metal`: `completed`, `ready_at`, `wait_until` delegate to the
     inherent methods; `bytes` is exact once the slot's entries and
     row words are learned, and before that an upper bound from the
     queued fill (the bound a flush adds to the pool's end). It never
     polls, waits or flushes. `UnknownRaster` as `ready_at` gives it.
     If the bound the design names cannot be computed without
     blocking, or is not an upper bound, stop and report.
   - `cpu`, `simd`: `completed()` is `TimelineValue::default()`;
     `ready_at` is `Some(default)` for a held raster and the same
     error as other calls for an unknown one; `wait_until` panics
     above the default, with a message shaped like `metal`'s; `bytes`
     is exact, O(1) if the stored raster allows it (say if it does
     not, and what it costs).
4. Nothing else changes: not the `Renderer` trait, not any `.metal`
   file, not any test, counter or log.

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
  `COUNTERS.md`, any existing test, fixture or golden, any `.metal`
  file, or `spinext-cpu/tests/counters.rs`. Never open a window.
- GPU commands one at a time, only with `SPINEXT_REQUIRE_METAL=1`,
  under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. A GPU case that
  times out twice stops the work.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rl0/` and
  wait for them. Finish every check before replying; leave no lock
  directory and no harness process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-core -p spinext-cpu -p spinext-simd
  -p spinext-metal -p spinext-timing --all-targets -- -D warnings`;
  `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p
  spinext-core -p spinext-cpu -p spinext-simd -p spinext-metal`.
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release
  --workspace` (no GPU).
- Under the lock: `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1
  cargo test --offline --release -p spinext-metal` (about 7 minutes),
  then `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-timing`.
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  no test file, no `.metal` file.

## Reply (at most 300 words)

Where each item lives and how the old paths are kept; how each
renderer computes `bytes` (and the bound on `metal`, with the lines it
comes from); whether `cpu`'s and `simd`'s is O(1); Must pass with
counts; anything in design/015 the code contradicts.
