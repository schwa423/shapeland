# t7b: the Vello baselines on the bench scenes (design/009 step t7's `baselines` feature, the part for Tiger and Paris; D-90)

You are the builder, in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext` (branch
`spinext`). Read `spinext/steps/t7b-t.md` ("What the step is":
that section is your specification), `design/009` (goal 6,
"Structure", "Measurement method", step t7), D-18, D-37 item 8,
D-41, D-44, D-46, D-47; the skeletons the test agent left
(`spinext/crates/spinext-timing/Cargo.toml`,
`src/workloads/baselines.rs`, `mod.rs`, `host.rs`, `src/run.rs`)
and its three test files (`tests/baselines_names.rs`,
`baselines_translate.rs`, `gpu_baselines.rs`, tests marked
`#[ignore = "t7b"]`); the two programs that time Vello today
(`spinext/crates/spinext-metal/examples/reference_timing.rs`,
`spinext/crates/spinext-simd/examples/timing.rs`): how each
creates its renderer offscreen, draws groups as layers, sets
thread counts, and times to GPU completion; the bench group
(`workloads/bench.rs`, `bench_blocks.rs`, `host.rs`). You do not
commit. **The Rules section of `spinext/steps/o1.md` binds this
step too.** Logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/t7b/`.

## What you build (in `spinext/crates/spinext-timing` only: `src/`, and `Cargo.toml` only if a feature flag of an optional dependency is missing)

The module as `t7b-t.md` specifies it, filling the skeletons:

- `translate`, the three renderers' frame functions, `pixel_diff`,
  `baselines_blocks`, `baselines_part`;
- per unit and renderer the check before timing (the baseline's
  frame at view A read back once, against `cpu`'s frame of the
  same scene and view under the first preparation; items
  `diff_mean`, `diff_share_over_32`, `fills`, `paths`,
  `path_commands`, `threads`; the block fails above
  `DIFF_BOUND`), then the timed block through the harness's
  `Frames` and `h.block` as the bench blocks do, back to back,
  rows `frame_wall` and `frame_cpu`, alternating the bench's
  `zoom` views as `bench_time` alternates them;
- `full`: inside the timed region the renderer's scene is built
  from the translated list under the frame's view (every path
  encoded anew) and rendered; `vello_hybrid` and `vello` to GPU
  completion with no read-back, as `reference_timing.rs` does;
  `vello_cpu` into its own pixmap. The translation to the plain
  list for the frame's view is inside the timed region too (it is
  what a caller does per frame);
- `retransform` (compute `vello` only): the scene encoded once
  before timing in scene coordinates; per frame a new `Scene`
  appends it under the view's affine and is rendered;
- the renderers' devices, textures and pixmaps are made before
  timing; nothing is presented, no window, no `wgpu` surface;
- the machine-state recording, sample files and names files are
  the harness's own, unchanged (D-41: no process name anywhere
  but `names.local.tsv`).

Then remove the `#[ignore = "t7b"]` lines, and nothing else, from
the three test files. If a test fails for a reason that is the
test's and not your code's, **stop and report it with the
assertion and values; do not edit the test and do not bend the
code to it**. Where the specification is open or a renderer's
API cannot do what a block asks, stop and report; do not choose.

Unit tests of your own only for helpers the test files cannot
reach, each with a mutation listed (mutations against tests that
need no GPU).

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline -p
spinext-timing --features baselines --all-targets -- -D
warnings`; android clippy of `spinext-timing`; `cargo test
--offline --release --workspace --no-fail-fast`; `cargo test
--offline --release -p spinext-timing --features baselines
--no-fail-fast` with `SPINEXT_REQUIRE_METAL=1` under the lock. 0
failed, 0 of the t7b tests ignored. `cargo tree --offline -p
spinext-timing -e normal` names no `vello` crate without the
feature. One small `run` (`--features baselines` build) of
`--blocks baselines:tiger-1280x800` and, if it completes within
a few minutes, of `baselines:paris-1280x800`, each with its
`--out` under your scratchpad directory: report every block's
check items and one median of `frame_wall` and `frame_cpu` per
block (unjudged, for orientation only), and how long each run
took.

## Reply (at most 300 words)

What you built by file; the test files' diff (ignore lines
only); your own tests and mutations; Must pass with counts; the
small runs' figures and durations; anything in a baseline's
frame that differs from `cpu`'s in a way a reader should know
(layers, colour space, antialiasing); anything you could not do
or had to stop on.
