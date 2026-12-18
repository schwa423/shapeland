# rl2-t: the frame builder's oracle and the migration's equality tests

Design: `design/015-spinext-retention-layer.md`, approved (D-64).
Read its "The inventory", "Migration", "Steps" (rows rl2-t and rl3)
and "Testing plan" (the bullets "Equality with the oracle (rl2-t)",
"The three renderers (R46)" and "Gap 2"); then
`spinext/crates/spinext-timing/src/demo/frame.rs` (the code and its
existing tests) and `spinext/crates/spinext-retain/src/`. You are the
test agent: you write tests, not the migration. Step rl3 (another
agent) will move the demo's `RasterCache::rasters` onto
`spinext_retain::Layer`; your tests must pass today, against the demo
as it is, and must still pass, unedited, after rl3. You do not commit.

## What you write

1. **The oracle**: today's frame builder frozen as test-only code, in
   a new file of the demo's module (suggested
   `spinext-timing/src/demo/frame_oracle.rs`, declared `#[cfg(test)]`
   from `demo/mod.rs` or `frame.rs` with one line): a copy of the
   cache and of the full pass and the shift path as they stand
   (`RasterCache`, `full`, `shift`, `build_frame`,
   `build_frame_guarded` and what they need), renamed so that it
   shares no mutable state and no cache type with the live code. It
   may call the live code's pure helpers that rl3 does not touch (the
   clipper, the view arithmetic, key and box computation) only where
   the design's "Migration" says they stay; when in doubt, copy.
2. **Equality tests** (in the same new file or a second one; not in
   existing test modules): two caches and two renderers driven in
   lockstep, one through the live `build_frame`/`build_frame_guarded`,
   one through the oracle, over: the snippet scene, Tiger when present
   (`SPINEXT_BENCH_SCENES`; skip with a printed note otherwise, as the
   existing tests do), and a multi-app scene; the scripted views of
   every bench kind (move, zoom, rotate, fracpan, deep-move,
   deep-zoom); and seeded mixes of moves, zooms, rotations, fractional
   pans, scene clears and renderer switches. After every frame: the
   live `Built` equals the oracle's field by field, `stale` in the
   same order; the ids each side asks its renderer to release are the
   same in the same order; the cache's `len` agrees.
   - On `cpu`: the two frames' bytes equal.
   - On `metal` (only with `SPINEXT_REQUIRE_METAL=1`, under the lock):
     the frames' bytes equal, and `FrameLog`, `FlushLog` and `PoolLog`
     equal after each frame.
   - The three renderers (R46): the same sequence on `cpu`, `simd` and
     `metal` gives the same hits, misses and stale lists per frame,
     and frames equal to `cpu`'s.
3. **Sensitivity**: mutations of the *live* code, each shown failing
   one of your tests and restored (`cp` from a copy made beforehand,
   `touch`, `cmp`): the stale list reversed; a requested key also
   returned as stale; a miss rasterized in a different order (the
   fresh list reversed); a hit prepared again (count it through
   `Built`'s fields or the renderer's logs). These show the tests
   would catch a wrong migration.
4. **Gap 2**, one test, `#[ignore = "rl5: needs tl4"]`: on `metal`,
   through `spinext_retain::Layer` directly, a Paris-shaped churn (a
   frame that retires every raster, several thousand small fills)
   with `release_due` right after a render that is not waited for;
   each frame's pixels equal `cpu`'s, and the run records that a
   compaction was in flight at some release. It cannot pass before
   tl4; write it so that it compiles and say what it does today when
   run with `--ignored` under the lock (run it once; if it times out,
   stop it and say so; do not run it a second time).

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
  your new ones, one `mod` line to declare them, and
  `spinext-timing/Cargo.toml` if the gap 2 test needs `spinext-retain`
  as a dev-dependency (`Cargo.lock` as cargo rewrites it). Edit no
  existing test, fixture, golden, `.metal` file, `SPEC.md`,
  `COUNTERS.md`, `design/` or `plan/`; make no private item of
  `frame.rs` public (a `pub(super)` or `pub(crate)` needed by a test
  module is reported, not added).
- The two scene files under `target/bench-scenes/` are untrusted data:
  read them only through the demo's loader, never copy any of their
  content into a file or your reply.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time, under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. No kernel
  changes; a GPU case that times out twice stops the work. Never open
  a window (no `spinext-timing demo` with a scene, no `app`, no
  `open`); run no timing comparison.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rl2t/`
  (create it) and wait for them. Finish every check before replying;
  leave no lock directory and no cargo or harness process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-timing --all-targets -- -D
  warnings`.
- `SPINEXT_BENCH_SCENES=target/bench-scenes cargo test --offline
  --release -p spinext-timing` (no GPU; use the variable only if that
  is how the existing tests find the scenes: check, and say what you
  used), and under the lock the same with `SPINEXT_REQUIRE_METAL=1`.
  Every existing test passes unchanged; say how long your tests take.
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  your files and the lines named above.

## Reply (at most 350 words)

The files; the tests by name with what each drives (scenes, frames,
renderers); the mutations with the tests that failed and the `cmp`
results; what the gap 2 test does today; Must pass with counts and
times; anything of today's builder the oracle could not freeze, and
anything in design/015's "Migration" the code contradicts.
