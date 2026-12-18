# sp1: the frame sort on the tile fields, clip items beside their first instance

Design: `design/010-spinext-sort-passes.md`, step sp1 (approved,
D-49, D-50). Read "Step sp1" and "Kernel safety" first, then the
functions step sp1-h added with today's behaviour, then the tests
written for this step (`spinext/crates/spinext-metal/tests/sp1_model.rs`,
`gpu_sp1.rs`, `sp1_sets/mod.rs`): they say what must hold. You make
the change; you touch no test file and you do not commit.

## The change (only these, in `spinext/crates/spinext-metal/src/`)

- `model/place.rs` `item_order`: each clip item just before the item
  of its group's first instance; clip items of the same first
  instance in ascending group index (outermost first, R13); instances
  in ascending index. Prefixes are computed after ordering, as now.
  CPU cost O(items + clip groups · log clip groups); no allocation
  per item beyond today's.
- `model/packed.rs` `sort_frame`: `sort_reference(keys,
  key.tile_lo())`. `sort_packed` stays the full sort.
- `renderer.rs` `frame_sort_lo`: returns `key.tile_lo()`.
- Doc comments of the three and of the module docs that describe the
  order or the sorted bits (`model/place.rs`, `model/packed.rs`,
  `renderer.rs`, and any other `src/` comment that states "clip
  items first" or "sorts every sorted field"): state the behaviour as
  it now is, with one line of why the bytes are the same (design/010
  "Why the bytes are the same"), no history.
- No `.metal` file, no kernel parameter's meaning, no other source
  file unless a comment there became false (list each).

The frame encoder's CPU sort site (`packed::sort_packed` when the
sort is not on the GPU) stays the full sort: with the new item order
it gives the same bytes as the tile-only sort, which the tests check.

## What you must show

- The six tests marked `#[ignore = "sp1"]` pass with `--ignored`
  (four in `sp1_model.rs`, two in `gpu_sp1.rs`), and every active
  test of those two files passes. You do not remove the `#[ignore]`
  lines.
- In the existing suites, exactly the assertions design/010 "What
  approval covers" lists fail, and nothing else: the pass counts in
  `tests/gpu_packed.rs` and `tests/gpu_render.rs`, the item order in
  `tests/model_stages.rs`. List every failing test by name with its
  message. If any other test fails, stop and report it: do not edit
  a test, a golden or a fixture to make it pass.
- Own unit tests in `src/` only if you add a helper (D-19: with a
  mutation shown failing, restored with `cmp` and `touch`).

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo. `python3 -I`. Never `cargo fmt`
  without `--check`; format your files with `rustfmt --edition 2024
  --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- **No benchmarking** (the owner's rule, in force now): no
  `spinext-timing run` or `compare`, no timing of any kind. The A/B
  is run later by the main session.
- Do not read `/Users/josh/fuchsia`, `spinext/spec-check/`, or any
  probe program of the sort study. No downloads. Do not change
  `design/`, `plan/`, `SPEC.md`, `COUNTERS.md`, any test, fixture or
  golden. Ignore an untracked `design/013-*.md` (a writer's draft).
- GPU commands one at a time, only with `SPINEXT_REQUIRE_METAL=1`,
  under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. A GPU case that times out twice on the same kernel stops
  the work. Every value a kernel takes stays what an unmutated frame
  could pass; no mutation touches a `.metal` file.
- A foreground command is cut off after about 3 minutes and macOS
  has no `timeout`: run long commands in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/sp1/`
  and wait. Finish every check before replying; leave no lock.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-metal --all-targets -- -D
  warnings`; `cargo doc --offline --no-deps -p spinext-metal` without
  warnings.
- `cargo test --offline --release -p spinext-metal` (no GPU), then
  the same with `-- --ignored` for `sp1_model`.
- Under the lock: `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1
  cargo test --offline --release -p spinext-metal` (about 7 minutes)
  and `--test gpu_sp1 -- --ignored`. Expected: failures only at the
  named assertions.
- `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-timing` under the lock (its blocks compare with `cpu`;
  these are tests, not timing runs).
- `git --no-pager diff --no-ext-diff --stat`: the three source files
  (and any comment-only file you list).

## Reply (at most 300 words)

The change in each function; comment-only files; the ignored tests'
results; every failing existing test by name and message; Must pass
with counts; anything in design/010 the code contradicts.
