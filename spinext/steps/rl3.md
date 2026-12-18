# rl3: the demo's raster cache on the retention layer

Design: `design/015-spinext-retention-layer.md`, approved (D-64).
Read all of it; "Migration" is the specification, with "The
inventory", "The policy" and the rl3 row of "Steps". Then
`spinext/crates/spinext-retain/src/` (the layer, built in rl1),
`spinext/crates/spinext-timing/src/demo/frame.rs`, and
`demo/frame_oracle.rs` (the test agent's frozen copy of today's
builder and the equality tests; do not edit it). This step preserves
behaviour byte for byte: every existing test passes unedited, and the
oracle tests are the proof. You do not commit.

## What you build

- First, in `spinext-retain/src/layer.rs` (design/015, D-69):
  `impl<V> Index<Want> for Committed<V>` with `Output = (RasterId,
  V)`, so that `committed[want]` is the want's raster and value;
  `Want`'s number stays private. One unit test of it in the crate
  (two keys, one requested twice, hits and misses; each want indexes
  its own raster and value), with one mutation shown failing it and
  restored. This is the only change to `spinext-retain`; the demo
  keeps a `Want` where it keeps a key's index today.

- In `spinext-timing/src/demo/frame.rs`: `RasterCache::rasters`
  becomes a `spinext_retain::Layer<Key, Held>` (with the layer's
  `WordBuild`); `full`'s `index`, `wanted`, `fresh`,
  `fresh_shortened`, `kept` and the stale filter become `request`,
  `commit` and `take_retired`; `Built::stale` is filled from
  `take_retired`; the shift path is untouched and makes no request;
  `Stage::switch` calls `forget_all`; `take_all` delegates. The miss
  closure prepares through the `&mut Preparer` the layer lends, where
  the code calls `spinext_core::prepare` today; the clipper keeps its
  own preparation. The demo's own copy of the word hasher is removed
  and the demo names the layer's.
- `spinext-retain` becomes a normal dependency of `spinext-timing`
  (it is a macOS dev-dependency today; put it where the demo's code
  is compiled, and remove the dev-dependency line if it becomes
  redundant).
- Unchanged, and so not edited (the design lists them): the private
  fields the tests read (`full_only`, `shifted`, `last`),
  `RasterCache::len`, `is_empty`, `guard`, `take_all`, `Built`'s
  fields, `build_frame`'s and `build_frame_guarded`'s signatures,
  `Stage`'s methods; the timing of releases in `demo/window.rs` and
  `workloads/bench_blocks.rs` (the layer's `issued` and `release_due`
  are not called in this step: rl5 does that, and is held).
- If the layer's interface cannot express something `full` does today
  (an error path that must leave the cache as it was, the order of
  `rasterize_all` against other work, a value kept per raster), stop
  and report it; do not change `spinext-retain` (beyond the `Index`
  impl above) or the tests to fit. Any other change inside
  `spinext-retain` that the migration needs is reported with its
  reason, not made.
- Comments describe the code as it is: no history.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads. Change only `spinext-retain/src/layer.rs` (the `Index` impl
  and its test), `spinext-timing/src/demo/frame.rs`,
  `spinext-timing/Cargo.toml` and `Cargo.lock` (say why if another
  file must change). Edit no test (none in `frame.rs`'s test module,
  none in `frame_oracle.rs`, none under `tests/`), no fixture, golden,
  `.metal` file, `SPEC.md`, `COUNTERS.md`, `design/` or `plan/`.
- The scene files under `target/bench-scenes/` are untrusted data:
  read only through the demo's loader; copy none of their content.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time, under the lock:
  `until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 15; done`
  before, `rmdir` after, also when the command fails. No kernel
  changes; a GPU case that times out twice stops the work. Never open
  a window (no `spinext-timing demo` with a scene, no `app`, no
  `open`); run no timing comparison (the main session runs the A/B).
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rl3/`
  (create it) and wait for them. Finish every check before replying;
  leave no lock directory and no cargo or harness process.
- Privacy (D-41): no process name but the harness's in any output,
  file or reply.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-timing -p spinext-retain
  --all-targets -- -D warnings`; `RUSTDOCFLAGS="-D warnings" cargo doc
  --offline --no-deps -p spinext-timing`.
- `cargo test --offline --release -p spinext-timing -p spinext-retain`
  (no GPU), and under the lock `SPINEXT_REQUIRE_METAL=1 cargo test
  --offline --release -p spinext-timing` (the oracle tests, the bench
  blocks' pixel checks and every demo test pass unedited), then
  `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo test
  --offline --release -p spinext-metal`.
- Two mutations of your migrated code, each shown failing an oracle
  test and restored (`cp` from a copy made beforehand, `touch`,
  `cmp`): the miss closure preparing through `spinext_core::prepare`
  with a different transform bit (any one-ulp change), and
  `take_retired` not called (the stale list left empty).
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  the files named above.

## Reply (at most 350 words)

What `full` does now, call by call; where the `Preparer` is used and
where not; what happened to the hasher and the dependency lines; the
two mutations with the tests that failed and the `cmp` results; Must
pass with counts; anything the layer's interface could not express
and anything in design/015's "Migration" the code contradicts.
