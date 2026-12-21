# h0-t: tests and skeletons for the crossing blocks per frame kind (design/018 step h0; side branch, D-83 item 3)

You are the test agent (D-19: tests come from a different agent
than the implementation). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-018`**
(branch `spinext-018`); start every command with `cd` to it. That
branch is never merged before the owner approves design/018. You
do not commit.

Read `design/018-spinext-level-crossing.md` in full (Draft), above
all section 5 ("How the crossing is measured"), the steps table's
row h0, "Expected per block" and the testing plan;
`design/017-spinext-gpu-transform.md` on the `bench-second` group
and "Levels in the layer"; the code:
`spinext/crates/spinext-timing/src/workloads/bench.rs`,
`bench_second.rs`, `bench_blocks.rs`, `host.rs` (`Frames`,
`setup`, `observe`, `block`), `stages.rs` (`plain_measures`),
`src/demo/frame.rs` (`Stage`, `SecondBuilt`, `draw_into`,
`clear`, `release`), and the existing tests
`tests/bench_second.rs`, `demo_second.rs`, `gpu_demo_second.rs`.
**The "Rules (also for steps o2 and o3)" section of
`spinext/steps/o1.md` binds you**, with this worktree's path,
logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/h0-t/`, and
for every test run `SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES`
set to
`/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`
and
`/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`.
Two more rules: never read, `cat`, `head` or glob over a
`names.local.tsv` (give every harness run its `--out` under your
scratchpad directory and list files by exact name); a mutation of
what feeds a kernel (a base, a length, an index, buffer contents)
runs only against CPU-side tests, never a GPU test.

## What you write

1. **Skeletons** in `spinext/crates/spinext-timing/src/` of every
   name section 5 gives: the four `SecondKind` variants with
   their block names (`crossing-in`, `crossing-out`,
   `crossing-back-in`, `crossing-back-out`), the public module
   `workloads/crossing.rs` with `crossing_setup` (exact
   signature), `SetupFrames` in `bench_second.rs`, and whatever
   the `_T` rehearsal needs to be named from a test. Bodies
   `todo!()` or the least that compiles, so that the workspace
   builds, clippy is clean, **every existing test passes
   unchanged**, and the existing `bench-second` blocks
   (`crossing` included) keep their names, rows, items and
   values. A variant added to `SecondKind` must not break an
   existing exhaustive match in a test: check, and if one breaks,
   stop and report.
2. **New test files** (no existing test file is edited):
   `spinext/crates/spinext-timing/tests/crossing_kinds.rs` (no
   GPU: on `cpu`, and `simd` where it costs nothing) and
   `tests/gpu_crossing_kinds.rs` (`SPINEXT_REQUIRE_METAL=1`,
   under the lock, the harness the crate's GPU tests use). Each
   test marked `#[ignore = "h0"]` where it needs h0's code. They
   pin, as the document states them:
   - the four kinds' block names and that the group lists them
     after the existing blocks, the existing ones unchanged;
   - for every kind, `crossing_setup` followed by the timed view:
     the level before and after is the pair section 5's table
     gives; the timed frame's `paths_uploaded` equals its fills in
     view (levels kept 1: a back kind equals its cold kind
     without the clear, so state what the document says and test
     that); the cold kinds start from a cleared stage (nothing
     held before the set-up view);
   - that `crossing_setup` leaves no render time behind for the
     timed frame's rows when used through `SetupFrames` on
     `metal` (after `setup`, `take_render_times` is empty), and
     that a timed frame after `setup` yields exactly the rows
     `bench_time` yields (`frame_wall`, `frame_cpu`,
     `prepare_wall`, `gpu_cb_plain`);
   - the `_T` items: present for each new kind with the suffix
     the document gives, equal across two runs, and equal to what
     the `cpu` rehearsal of the same kind gives; the existing
     `_A`, `_B`, `_A2` items of each block unchanged in name;
   - pixels: for each new kind the block's check before timing
     passes on `metal` against the reference (bytes equal), with
     small scenes and sizes so the file runs in well under a
     minute.
   Use the smallest scene and size that make the level pair
   differ (see how `tests/bench_second.rs` and `demo_second.rs`
   do it); Tiger or Paris only if their file is present, skipping
   otherwise as the existing tests do.
3. Run the new tests once with `--ignored` against the skeletons
   and report what each hits: each must fail at a `todo!()` or a
   stub's wrong value, not at a mistake of the test.
4. For each by-hand figure (levels of each view, fills in view)
   the arithmetic you checked it with. A figure of the document's
   that your arithmetic or the code does not reproduce is a
   finding: stop and report it.

## Rules of this step

- New test files only; no existing test file is edited; no
  protected file; nothing outside `spinext-timing`. Skeletons
  only in `spinext-timing/src/`.
- Where the document is open, or contradicts the code or itself,
  **stop and report the exact point with file and line; do not
  choose**.
- Never `compare`, never a window, never `demo` with a scene.
  Check the existing `bench-second` `crossing` block's item names
  and values before and after your skeletons with one small `run`
  (its `--out` under your scratchpad directory).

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
counts; that existing tests, blocks and protected files are
untouched.
