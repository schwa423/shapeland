# g1-t: the tests of design/017, written first, on the side branch (D-83 item 3)

You are the test agent (D-19: tests come from a different agent
than the code). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-017`**
(branch `spinext-017`, cut from `spinext`); start every command
with `cd` to it. That branch is never merged before the owner
approves design/017; nothing you do touches `spinext`'s worktree.
You do not commit (the main session commits on the side branch).

Read `design/017-spinext-gpu-transform.md` in full (Draft; three
review passes in `spinext/reports/review-017.md`), above all "The
API", "Sizes without a readback", "Byte equality (R46)", "Steps"
(row g1-t and what each of g1 to g7 must pass) and "Testing plan".
Q4 is (a): the loose bound P; write nothing for P'. **The "Rules
(also for steps o2 and o3)" section of `spinext/steps/o1.md` binds
you too**, with this worktree's path in place of the other, logs
under `/private/tmp/claude-501/s/206079216828/scratchpad/g1t/`,
and `SPINEXT_BENCH_SCENES=/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`
for any test that reads Tiger or Paris (read only through the
harness's loader; never copy the files).

## What you write

The tests the design's "Testing plan" and step table name for g1
to g6, each `#[ignore = "g<N>"]` with the step that will switch
it on, plus the smallest API skeleton they need to compile: the
types, traits and function signatures of "The API", exactly as
the design gives them, with bodies `unimplemented!()` (or
`todo!()`), in the crates the design places them. No behaviour:
if a test could pass against your skeleton, it is not a test of
the step. Where the design leaves a signature or a name open,
stop and report the question; do not choose.

- **Core (g1)**: the by-hand cases for `validate_flat`,
  `validate_placed`, the figures, P and I (the design's worked
  cases, the square, a single short segment crossing one line of
  each axis, an axis-parallel segment, the empty path, a path of
  single-vertex subpaths, the extremes G6 admits); that `place`
  and `flatten` behave exactly as today (existing tests untouched);
  `cpu` equals `simd` through the new trait.
- **Model (g2)**: the model's segments equal `transform_flat`'s,
  its items equal `queue_walk_cell_runs`' on them, padding
  included; bounds at least actual, on seeded paths.
- **GPU stage (g3)**: stage equals model on seeded, corpus, Tiger
  and Paris paths; the clamps and the overflow word
  (`gpu_bounded_loops.rs`: a forced low capacity, every kernel in
  bounds, the overflow reported by the first poll after the flush
  completes, by move frames after it, and at drop); existing
  stage checks unchanged.
- **Renderer (g4)**: the three renderers byte-equal on seeded and
  mixed frames at every `Stages`; no wait and no commit at upload
  or release; compaction and arena growth with frames in flight;
  the fallbacks.
- **Layer (g6)**: the layer model's tests including a failing
  commit and its unwinding, `begin_frame`'s levels.
- For each test, a comment naming the mutation it is meant to
  catch (the builder's steps will run them).

Protected files stay untouched (the testkit's `exact_area.rs`,
`compare.rs`, `goldens.rs`, `fixtures.rs`, existing fixtures and
goldens, existing conformance checks, `SPEC.md`, `COUNTERS.md`,
`design/`, `plan/`): new files beside the old. Edit no existing
test.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings` and the android clippy of every
crate you touched (`--target aarch64-linux-android -p <crate>
--all-targets`); every existing suite as before: `cargo test
--offline --release --workspace --no-fail-fast` with 0 failed
(your tests ignored), and `SPINEXT_REQUIRE_METAL=1 cargo test
--offline --release -p spinext-metal -p spinext-timing -p
spinext-retain --no-fail-fast` under the lock, 0 failed. Run each
of your tests once with `--ignored` and confirm it fails at
`unimplemented!`/`todo!` and nowhere else; list any that fails
otherwise. The first build of this worktree takes several
minutes: run it in the background.

## Reply (at most 350 words)

The skeleton (crate, file, items); the tests by step with counts;
any signature or name the design left open; any test you could
not write and why; Must pass with counts; the protected files
untouched (confirm).
