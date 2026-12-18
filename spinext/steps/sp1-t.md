# sp1-t: tests for sort step 1, written before the change

You are a test agent. Design: `design/010-spinext-sort-passes.md`,
step sp1 (approved, D-49, D-50). Read "Step sp1", "Testing plan"
(the sp1 paragraph and "Suites by reach") and "What approval covers"
first. The functions sp1 changes already exist with today's
behaviour (step sp1-h): `model::place::item_order` (clip items
first), `model::packed::sort_frame` (sorts on `key.lo()`),
`renderer::frame_sort_lo` (returns `key.lo()`), the test hook
`run_sort_frame`, and `KeyPass::sort_passes` computed from
`frame_sort_lo`. A builder will change `item_order` (each clip item
just before its first instance's item, ties in group order) and
`frame_sort_lo` / `sort_frame` (`key.tile_lo()`) after you. You
write the tests that pin that change. You change no source file
under `src/` and you do not commit.

## Visit 1 (now): new tests

New test files in `spinext/crates/spinext-metal/tests/` (suggested:
`sp1_model.rs` without the GPU, `gpu_sp1.rs` with it, following the
conventions of the existing `model_*.rs` and `gpu_*.rs` files,
including how GPU tests are skipped or required by
`SPINEXT_REQUIRE_METAL`). They implement every sp1 check of the
Testing plan:

- On the model, over the corpus, generated sequences, multi-app
  plain and rounded, and the per-stage scenes, at T4, T8 and T16,
  whole damage and banded passes: `sort_frame(placed.keys, key)`
  equals `sort_packed(placed.keys, key)` byte for byte on every
  pass, and the stage's `lo` is `key.tile_lo()`.
- Against today's order, kept in the test as its own function (clip
  items first): sorted fields, record contents in sorted order,
  counts and pixels equal; record indices allowed to differ, and
  only on passes with clip items.
- The item order itself: each clip item just before its first
  instance's item; nested clipped groups that start at the same
  instance keep outermost first (the "tied clip keys" scene of
  `model_stages.rs`, and a generated case).
- On the GPU: `run_sort_frame` equals `sort_reference(keys,
  key.lo())` on the same corpus's placed keys; the key log's
  `sort_passes` is ⌈tile bits / 8⌉ (the bits from `tile_lo` up).
- A check that can fail: the input reversed.

A test that fails on today's behaviour is marked
`#[ignore = "sp1"]`; a test that already passes today stays active.
For each ignored test, show that it fails today for the reason it
should (run it with `--ignored`; today's behaviour is the mutations
"clip items left first" and "the renderer still at `key.lo()`").
Do not flip the source to try the tests. If a check cannot be
written against the functions as they are (a missing accessor, a
hook that does not expose what the check needs), stop that check and
report exactly what is missing; do not add it under `src/`.

Note for the tests: the frame encoder has a third sort site, the
CPU path `packed::sort_packed` used when the sort is not on the GPU;
it sorts on the full `lo` and must give the same bytes as the GPU
path after sp1. Cover the stage selections the existing tests use.

## Visit 2 (later, when asked): with the builder's change in the tree

Remove every `#[ignore = "sp1"]`; make exactly the edits to existing
tests that design/010 "What approval covers" lists
(`gpu_packed.rs`, `gpu_render.rs`, `model_stages.rs`) and no other;
run the Testing plan's mutations on the change (clip items left
first; tied clip items in reverse group order; the sort at
`tile_lo + column_bits`; the renderer at `key.lo()`; the input
reversed), each shown failing and restored with `cmp` and `touch`.
Mutations change Rust only, never a `.metal` file, and keep every
value the kernels take within what an unmutated frame could pass.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your files with `rustfmt --edition 2024
  --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`, nor the
  sort study's probe program if one is in the tree (write the checks
  from the design). No downloads.
- You change only test files of `spinext-metal` (new ones in visit
  1; the three named existing ones in visit 2). Nothing under
  `src/`, `design/`, `plan/`, no fixture, golden, `SPEC.md`,
  `COUNTERS.md`.
- GPU commands one at a time, only with `SPINEXT_REQUIRE_METAL=1`,
  under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. A GPU case that times out twice stops the work.
- A foreground command is cut off after about 3 minutes and macOS
  has no `timeout`: run long commands in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/sp1t/`
  and wait. Finish every check before replying; leave no lock.

## Must pass, visit 1

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo test --offline --release -p
spinext-metal` (no GPU): every active test passes; under the lock,
your GPU file's active tests pass; each ignored test fails with
`--ignored` for its stated reason.

## Reply (at most 300 words)

Files and test names; which are ignored and the failure each shows
today; coverage counts (passes, frames, clipped passes checked);
checks you could not write and what they need; Must pass with
counts.
