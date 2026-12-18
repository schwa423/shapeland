# rl0-t: tests of `Intermediates` and `bytes` on the three renderers

Design: `design/015-spinext-retention-layer.md`, approved (D-64,
D-67). Read its "The calls" (the first code block and the two bullets
under it), "Steps" (the rl0 and rl0-t rows) and "Testing plan"; then
`spinext-core/src/renderer.rs` (`Intermediates`, `RasterBytes`) and
`spinext-core/src/timeline.rs`. You are the test agent: you write
tests, not renderer code. Step rl0 is in the tree (committed). Read
the implementations only as far as you need to call them; derive what
you expect from the design and the trait's doc comments, not from the
implementations. You do not commit.

## What you write

New test files only (suggested: `spinext-cpu/tests/intermediates.rs`,
`spinext-simd/tests/intermediates.rs`,
`spinext-metal/tests/gpu_intermediates.rs`; a shared helper may live
in a new file of `spinext-testkit/src/` if two of them need it, with
one `pub mod` line in the testkit's `lib.rs`).

1. **`bytes`, exact.** For every fill of the multi-app Glyph scene and
   every fill of the corpus (`SPINEXT_REQUIRE_CORPUS=1`; skip with a
   printed note otherwise, as the existing corpus tests do), on each
   renderer: after the raster's value is known to the renderer
   (`raster_value` read, or for `cpu`/`simd` at once), `bytes` is
   `exact` and equals the formula applied to the raster's
   `RasterValue`: 16 per entry (its `len()`), 4 per row start with
   rows + 1 starts where rows is the span from the first row holding
   an entry to the last (0 for an empty raster), 32 for the header.
   Compute the formula yourself from the `RasterValue`; do not call
   `RasterBytes::size` for the expectation (test that helper
   separately against hand numbers).
   The rl0 builder noted that `metal` takes its row count from the
   fill's row bound, which may exceed that span when edge rows hold no
   entry. So on `metal`, write the equality as the design states it,
   and if it fails: do not weaken it silently. Split it into (a) the
   entry term equal and `bytes` ≥ the formula, not ignored, and (b)
   full equality, `#[ignore = "rl0: metal rows"]`; and report how many
   fills differ, by how many bytes at most and in total, for Glyph and
   for the corpus. The same split applies to `cpu` or `simd` if either
   differs (not expected).
2. **`bytes`, bound (`metal`).** While a fill is queued (rasterized,
   not flushed) and again after a flush has placed it but before its
   size is read back (if a test can reach that state without sleeping
   on timing; say if it cannot), `bytes` is not `exact` and is ≥ the
   exact size read afterwards. Cover a chunked fill (one large enough
   to be split; see how `gpu_timeline.rs`'s `ready_at_of_a_chunked_fill`
   makes one) and a chained one. `bytes` never waits: assert the
   renderer's wait tally (as `gpu_timeline.rs` reads it) does not move
   across the calls.
3. **The trait against the inherent methods (`metal`).** Through a
   sequence of rasterize, flush, render in place and release:
   `Intermediates::completed`, `ready_at` and `wait_until` give what
   the inherent methods give at the same points; `ready_at` and
   `bytes` of a released or never-issued id fail with
   `Error::UnknownRaster`.
4. **`cpu` and `simd`.** `completed()` is `TimelineValue::default()`
   before and after any call; `ready_at` of a held raster is
   `Some(default)`; of an unknown one `UnknownRaster`;
   `wait_until(default)` returns; `wait_until(TimelineValue::new(1))`
   panics (`#[should_panic]`); `bytes` of an unknown id fails with
   `UnknownRaster`; an empty raster's `bytes` is 32 + 4 (one row
   start) if the design's formula gives that for rows = 0, exact.
5. **`TimelineValue`.** `new(n).get() == n`, `ZERO == default() ==
   new(0)`, `next`, ordering; `spinext_metal::renderer::TimelineValue`
   and `spinext_metal::model::timeline::TimelineValue` are the core
   type (a function taking one accepts the other).
6. **Mutations**, each applied to a renderer source file, shown
   failing a test of yours, restored with `cp` from a copy made
   beforehand, `touch`, `cmp` (report the `cmp` results): `cpu`'s
   `bytes` counting one row start too few; `simd`'s `bytes` dropping
   one tile's entries; `metal`'s bound for a queued fill halved (an
   arithmetic change to a CPU-side number only; touch no `.metal`
   file, no index, no loop bound); `metal`'s `bytes` claiming `exact`
   while queued.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads. Apart from the restored mutations, change no file but
  your new ones (and one line of the testkit's `lib.rs` if you add a
  helper module). Do not touch any existing test, fixture, golden,
  `.metal` file, `SPEC.md`, `COUNTERS.md`, `design/` or `plan/`. If
  something cannot be tested from outside a crate, report it; do not
  add accessors.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time, under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. Without the
  variable a GPU test skips with a printed note, as the existing ones
  do. A GPU case that times out twice stops the work. Never open a
  window; run no timing command.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rl0t/`
  (create it) and wait for them. Finish every check before replying;
  leave no lock directory and no cargo process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-cpu -p spinext-simd -p
  spinext-metal --all-targets -- -D warnings`.
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release -p
  spinext-core -p spinext-cpu -p spinext-simd -p spinext-testkit`, and
  `-p spinext-metal` without the GPU (your GPU tests skip).
- Under the lock: `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1
  cargo test --offline --release -p spinext-metal --test
  gpu_intermediates` (or your file's name), run twice.
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  only your new files (and the one `lib.rs` line, if any).

## Reply (at most 350 words)

The files and tests by name with what each covered (fills, rasters);
whether `metal`'s exact size equals the formula, with the counts if
not; whether the placed-but-not-read state was reached; the mutations,
which tests failed, the `cmp` results; Must pass with counts; anything
the design or the doc comments leave undefined.
