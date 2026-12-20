# g2-t: the second test pass of design/017 (model, GPU stage, `metal`), on the side branch

You are the test agent (D-19). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-017`**
(branch `spinext-017`); start every command with `cd` to it. That
branch is never merged before the owner approves design/017. You
do not commit.

Read `design/017-spinext-gpu-transform.md` in full (Draft), above
all "The model", "Test surfaces", "Sizes without a readback", the
overflow report, "Byte equality (R46)", the step table's rows
g2-t, g2, g3, g4 and "Testing plan". **The "Rules (also for steps
o2 and o3)" section of `spinext/steps/o1.md` binds you**, with
this worktree's path, logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/g2t/`, and for
every test run
`SPINEXT_CORPUS=/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`
and
`SPINEXT_BENCH_SCENES=/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`.
g1-t's tests and g1's code (core, `cpu`, `simd`) are committed on
this branch: read them, change neither.

## What you write

Exactly row g2-t: `model_flat.rs` (g2); `gpu_flat_stage.rs`,
`gpu_flat_bounds.rs`, `gpu_flat_scenes.rs` (g3, g4);
`gpu_flat_renderer.rs` (g4: revise the first-pass file you wrote,
now calling the testkit's shared cases with `metal`, a twin and a
reference, at every `Stages`); and the skeletons of "Test
surfaces" (the model's types and functions, the hooks, the
overflow count, `bench_flat_fills`) with `todo!` or
`unimplemented!` bodies, in the files the document names. Each
test `#[ignore = "g<N>"]` for the step that switches it on, with
a comment naming the mutation it is meant to catch.

- **The model's tests carry the weight**: the worked example of
  the document copied exactly (every table, base and length);
  model segments equal `transform_flat`'s and model items equal
  `segment_items` on them, padding included, on seeded paths, the
  by-hand shapes, more than one chain, a chain that fills
  exactly, an empty fill between others; bounds equal the by-hand
  values and are at least the actual counts; the model's clamps:
  with a reserve forced low in the MODEL, nothing is written past
  it, the guard words stay, and the overflow count is what the
  document says.
- **Stage and bounds tests on the GPU** compare with the model
  word for word, through the hooks only. **No test asks for a
  kernel with a clamp removed or weakened, nor changes where a
  loop length or index comes from** (D-21): a kernel mutation in
  a test comment must keep every index in bounds and every loop
  bounded by CPU-written data; clamps are mutated in the model
  only. The overflow tests: a forced reserve, the count read at
  the poll after the flush completes, after `flush()`, on move
  frames after it, and at drop; one test that fails if nothing
  reads the words (the document names it).
- **Renderer tests**: the shared cases on `metal`; no wait and no
  commit at upload or release; compaction and arena growth with
  frames in flight; the over-capacity fallback; mixed chains of
  flat and other fills.
- Where the document is open or self-contradictory, **stop there
  and report; do not choose**.
- No behaviour: a test that passes against your skeleton is not a
  test of the step. No kernel or shader is written or run by you
  beyond what the existing suites run.
- Protected files and existing tests untouched
  (`gpu_bounded_loops.rs` included: the new overflow tests live in
  `gpu_flat_bounds.rs`).

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; android clippy of every crate you
touched; `cargo test --offline --release --workspace
--no-fail-fast` 0 failed; `SPINEXT_REQUIRE_METAL=1 cargo test
--offline --release -p spinext-metal -p spinext-timing -p
spinext-retain --no-fail-fast` under the lock, 0 failed; each of
your tests once with `--ignored`: it fails at a skeleton body and
nowhere else (GPU tests under the lock; a skeleton body must
panic before any encoder or kernel is touched).

## Reply (at most 350 words)

Skeleton by file; tests by file with counts and what each group
catches; anything the document left open; any test you could not
write and why; Must pass with counts; protected files untouched.
