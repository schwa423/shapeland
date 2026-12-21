# h1-t: tests and skeletons for the kept level (design/018 step h1; side branch, D-83 item 3)

You are the test agent (D-19: tests come from a different agent
than the implementation). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-018`**
(branch `spinext-018`); start every command with `cd` to it. That
branch is never merged before the owner approves design/018. You
do not commit.

Read `design/018-spinext-level-crossing.md` in full (Draft), above
all section 2 (a) ("Keep the level left behind": the rule, why
the two conditions, the worst case, what is held, when released,
the layer, the demo), section 5's table (levels kept per block),
the steps table's row h1, "Expected per block" and the testing
plan; `design/017-spinext-gpu-transform.md` "Levels in the
layer"; the code: `spinext/crates/spinext-retain/src/layer.rs`
(`begin_frame`, `request_flat`, `commit_flat`, `finish`,
`release_due_flat`, `take_all_flats`, `forget_all`,
`flats_held`, `flat_bytes_held`),
`spinext/crates/spinext-timing/src/demo/frame.rs` (`Stage`,
`level`, `second`), `src/workloads/bench_second.rs`,
`crossing.rs`, and the existing tests
`spinext-retain/tests/flat_layer.rs`,
`spinext-timing/tests/demo_second.rs`, `crossing_kinds.rs`,
`gpu_crossing_kinds.rs`. **The "Rules (also for steps o2 and
o3)" section of `spinext/steps/o1.md` binds you**, with this
worktree's path, logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/h1-t/`, and
for every test run `SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES`
set as your prompt says. Two more rules: never read, `cat`,
`head` or glob over a `names.local.tsv`; a mutation of what
feeds a kernel runs only against CPU-side tests.

## What you write

1. **Skeletons** of every name section 2 (a) gives, with exact
   signatures: in `spinext-retain`, `Layer::set_levels_kept`,
   `levels_kept`, `flat_held`; in `spinext-timing`,
   `Stage::set_levels_kept` (and a reader if the document names
   one). Bodies `todo!()` or the least that compiles (default 1
   must already behave as today, so `levels_kept()` may return 1
   and `set_levels_kept(1)` may do nothing), so that the
   workspace builds, clippy is clean and **every existing test
   passes unchanged**.
2. **New test files** (no existing test file is edited):
   `spinext/crates/spinext-retain/tests/flat_layer_kept.rs` and
   `spinext/crates/spinext-timing/tests/demo_second_kept.rs`
   (plus `gpu_demo_second_kept.rs` for what needs `metal`, under
   the lock), each test marked `#[ignore = "h1"]` where it needs
   h1's code. They pin the cases the steps table's row h1 lists,
   each as the document states it:
   - the rule at each band's ends (ℓ fits for norms in (ℓ/4, ℓ];
     the kept level taken only if it fits and is the fresh level
     or 2ℓ or ℓ/2; else the fresh level);
   - the sequences 6, 1.9, 2.1, 1.9, 2.1 (levels 8, 2, 4, 4, 4)
     and 0.6, 2.1, 1.9, 2.1 (1, 4, 4, 4), with which level is
     kept after each frame;
   - a 2×-apart swap and its return; a 4×-apart pair that swaps
     because the kept level is the fresh one (the bench's 2 and
     8, norms 1.065 and 4.26);
   - a swap retires nothing and uploads nothing for paths held at
     the level returned to; a third level retires the kept one,
     its flats released by the next `release_due_flat` with the
     tag the document gives, in the order it gives;
   - `set_levels_kept(1)` while a kept level is held retires it
     (counted by the next `release_due_flat`);
     `set_levels_kept(2)` with none kept changes nothing held;
     any other value panics;
   - `flats_held` and `flat_bytes_held` count both levels;
     `take_all_flats` returns current, kept, then retirees;
     `forget_all` and a failed commit leave what the document
     says;
   - with levels kept 1, every sequence above gives exactly
     today's levels, ids, release order and counts (run the same
     sequence on a layer that never calls `set_levels_kept` and
     on one that calls `set_levels_kept(1)`);
   - in the demo: levels and `SecondBuilt` counts over a zoom
     that crosses and returns with levels kept 2; `cpu` = `simd`
     byte for byte; frames with levels kept 2 equal, pixel for
     pixel, a fresh stage drawing the same view (the kept level
     changes no pixel beyond what the level itself changes: state
     exactly what the document claims and test that); the back
     kinds' timed frame uploading nothing when the block's stage
     has levels kept 2; the `crossing` block and the cold kinds
     unchanged (their stage stays at 1);
   - on `metal`: the back kinds' `_T` items with levels kept 2
     (`paths_uploaded_T` 0), bytes equal to the reference, the
     renderer's held flats after a swap and after a third level
     (no leak: what `flats_held` says against what the renderer
     holds, as `second_releases_the_rasters_it_no_longer_draws`
     does for rasters).
3. Run the new tests once with `--ignored` against the skeletons
   and report what each hits (a `todo!()` or a stub's wrong
   value, not a mistake of the test).
4. For each by-hand figure the arithmetic you checked it with. A
   figure of the document's that your arithmetic or the code does
   not reproduce is a finding: stop and report it.

## Rules of this step

- New test files only; no existing test file is edited; no
  protected file; no renderer crate, no kernel. Skeletons only in
  `spinext-retain/src/` and `spinext-timing/src/`.
- Where the document is open, or contradicts the code or itself,
  **stop and report the exact point with file and line; do not
  choose**.
- Never `compare`, never a window, never `demo` with a scene.

## Must pass

`cargo fmt --check`; workspace clippy `-D warnings`; android
clippy of `spinext-retain` and `spinext-timing`; `cargo test
--offline --release --workspace --no-fail-fast` 0 failed;
`SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
spinext-metal -p spinext-timing -p spinext-retain
--no-fail-fast` under the lock, 0 failed; the new tests ignored
and, run with `--ignored`, none passing by accident.

## Reply (at most 350 words)

The skeletons by file; the tests by file and name with what each
pins; what each hits under `--ignored`; the arithmetic checks;
anything open or contradictory in the document; Must pass with
counts; that existing tests and protected files are untouched.
