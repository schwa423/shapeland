# fph: `prepare` blocks in the timing harness (design/009: a block added for a diagnosis)

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. Then
`spinext/reports/flattener-profile.md` (Result and Method),
`design/009-spinext-timing-harness.md` ("Measurement method" as
amended by D-44 to D-47), and `spinext/crates/spinext-timing`
(`workloads`, `run`, the `b2b-full` blocks as the model). You
commit nothing. No `.metal` change, nothing outside
`spinext/crates/spinext-timing`, no window.

## Build

1. Back-to-back CPU blocks `prepare/{scene}/...` for Glyph, Line
   and Paragraph at the harness's size: each timed frame calls
   `spinext_core::prepare` on every fill of the scene, in order, as
   a renderer's full redraw without retained paths does, and drops
   the results after the frame's end is taken. Rows `prepare_wall`
   and `prepare_cpu` (thread CPU time) per frame; items per block:
   fills, output segments, and a hash of the outputs (segments and
   rule of every fill, in order; say which hash, from what the
   crate already has, no new dependency), so that two builds'
   outputs can be compared from `runs.tsv` alone. Warm-up and 241
   timed frames as the `b2b-full` blocks; probes before and after;
   the per-sample items every block has (core at start and end).
   No GPU work in the block itself. They are back-to-back rows:
   judged by `compare`.
2. In the default block set, and selectable (`--blocks prepare`,
   `prepare:line`). Say what the three blocks add to a run in
   seconds.
3. `compare.tsv`'s header, or the printed table, says for each
   `prepare` block whether the two builds' output hashes are equal
   (`outputs equal` / `outputs differ`), from the items; a block
   whose hashes differ is listed first in the printed table. Pure,
   with a unit test and a mutation (D-19).

## Check to run

Under the GPU lock (`/private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock`,
`until mkdir <lock> 2>/dev/null; do sleep 15; done`, `rmdir`
after, also on failure), nothing else running, the working tree's
release binary copied to the scratchpad's `fph/bin/`, into
`fph/aa`: `compare` of the binary against itself, `--runs 16`,
`--blocks prepare` plus the `b2b-full` blocks. Report: the six
`prepare` rows' medians, ns per output segment, interval
`hi/lo`, verdicts (expected: none established), and
`outputs equal` on the three blocks. Do not tune.

## May change

Files under `spinext/crates/spinext-timing/src/`; existing tests of
the crate only where the default block list or a counts line they
pin changes, each named. Nothing else.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-timing`;
- `cargo test --offline --release -p spinext-timing`: 0 failed, 0 ignored;
- under the lock, `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p spinext-timing --test gpu_run --test gpu_compare`: 0 failed, 0 ignored;
- the check above complete (32 runs exit 0); `--summarize`
  reproduces its `compare.tsv` byte for byte; no name from a
  `names.local.tsv` in any other file (assert without printing);
- `git --no-pager diff --no-ext-diff --stat` shows only files under
  "May change".

## Reply

At most 200 words: the blocks and their cost; the hash; the check's
rows; tests edited; Must pass; `Friction:` lines.
