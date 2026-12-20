# g7-t: tests and skeletons for the demo under the second preparation (side branch, D-83 item 3)

You are the test agent (D-19: tests come from a different agent
than the implementation). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-017`**
(branch `spinext-017`); start every command with `cd` to it. That
branch is never merged before the owner approves design/017. You
do not commit.

Read `design/017-spinext-gpu-transform.md` in full (Draft), above
all "The demo under the second preparation (g7)" in "The API",
the g7 parts of "Test surfaces", "Culling and clipping", "Levels
in the layer", the steps table's row g7 and the testing plan;
`design/013-spinext-demo.md` (the demo as approved); the demo's
code (`spinext/crates/spinext-timing/src/demo/`), the bench
blocks (`src/workloads/bench.rs`, `bench_blocks.rs`), g5's unit
(`src/workloads/flat_metal/gpuflat.rs`), the layer
(`spinext/crates/spinext-retain/src/layer.rs`, built at g6) and
the existing demo tests (`tests/demo_frames.rs`,
`demo_frames2.rs`, `demo_clip.rs`, and the frame oracle).
**The "Rules (also for steps o2 and o3)" section of
`spinext/steps/o1.md` binds you**, with this worktree's path,
logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/g7-t/`, and
for every test run `SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES`
set to
`/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`
and `.../spinext/target/bench-scenes`.

## What you write

1. **Skeletons** in `spinext/crates/spinext-timing/src/` of
   every name the document gives for g7 (`Preparation`,
   `Stage::with_preparation`, `preparation`, `set_preparation`,
   `second`, `level`, the hidden `refuse_fills`,
   `DemoScene::control_boxes`, `Key::level`, `SecondBuilt`,
   `build_frame_second`, `Unit::BenchSecond`, `SecondKind`,
   `crossing_views`, `CROSS_ZOOM`, `bench_second_block`, the
   `--preparation` flag's parsing with `First` as its default for
   now), with the exact signatures, bodies `todo!()` or the
   least that compiles, so that the workspace builds, clippy is
   clean, and **every existing test passes unchanged**. A field
   added to an existing type must not break an existing test that
   builds the type by a struct literal or matches it
   exhaustively: the document lists which types it checked; if
   you find one it missed, stop and report.
2. **The new test files the document names**
   (`spinext/crates/spinext-timing/tests/demo_second.rs`,
   `gpu_demo_second.rs`, `bench_second.rs`), each test as the
   document describes it, marked `#[ignore = "g7"]` where it
   needs g7's code, so the suite stays 0 failed. Each test you
   write must fail for the right reason when the ignore is
   removed against the skeletons (at a `todo!()` or a wrong
   value from a stub), not at a mistake of the test: run them
   once with `--ignored` and report what each hits.
3. For each test, one sentence in your reply on what it pins, and
   for the by-hand cases (the level sequence's levels, the
   crossing's norms and levels, a fill kept by the control box
   with no pixel, the oversized rule on both sides of 2^14 px)
   the arithmetic you checked the document's figures with. A
   figure of the document's that your arithmetic does not
   reproduce is a finding: stop and report it.

## Rules of this step

- New test files only; no existing test file is edited; no
  protected file; no renderer crate, no `spinext-retain`, no
  kernel. Skeletons only in `spinext-timing/src/`.
- Where the document is open, or contradicts the code, the layer
  as built or itself, **stop and report the exact point with
  file and line; do not choose**.
- The existing `bench` group, the `demo` subcommand's behaviour
  and every existing unit's names, rows, items and hashes stay
  as they are: check `--blocks bench` hash items of one unit
  before and after with small parameters (never `compare`; never
  a window; never `demo` with a scene).
- GPU tests follow the harness the existing GPU tests of the
  crate use, with `SPINEXT_REQUIRE_METAL=1` under the lock.

## Must pass

`cargo fmt --check`; workspace clippy `-D warnings`; android
clippy of `spinext-timing`; `cargo test --offline --release
--workspace --no-fail-fast` 0 failed; `SPINEXT_REQUIRE_METAL=1
cargo test --offline --release -p spinext-timing --no-fail-fast`
under the lock, 0 failed; the new tests ignored and, run with
`--ignored`, none passing by accident.

## Reply (at most 350 words)

The skeletons by file; the tests by file and name with what each
pins; what each hits under `--ignored`; the arithmetic checks;
anything open or contradictory in the document; Must pass with
counts; that existing tests, units and protected files are
untouched.
