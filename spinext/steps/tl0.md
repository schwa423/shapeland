# tl0: the churn block (design/014, step tl0)

Design: `design/014-spinext-timeline.md` (approved, D-61), step
**tl0** and its section "What to measure, and when";
`design/009-spinext-timing-harness.md` for what a block is, how it
is checked and what it records. Benchmarking is allowed. Steps tl1
and later are other agents'. You do not commit.

## What to build

A new block set `churn` in `spinext-timing` (not in the default
set; `--blocks churn`), on **today's renderer, unchanged**: one
unit per scene, `churn:glyph` and `churn:line`; back to back,
warm, `metal` in place, 1280 x 800, T16, damage 640 x 400 by
`window_damage`, as the design's section says. Each frame:

1. rasterizes one fill of the scene again under a new id (so the
   frame has one queued fill to flush);
2. renders the frame naming it, in place (`render_in_place`);
3. releases the id the previous frame named;
4. waits for the previous frame's token and keeps this one (a
   double-buffered caller: one frame is always in flight when the
   next is built).

Rows, as the design lists them: `frame_wall`, `frame_cpu`,
`release_wall`, `render_wall` (the `render_in_place` call),
`waits` (the render's `FrameLog::waits`), `in_flight_at_release`
(1 when the current frame's token is not complete just before the
release: a status query, the same in every build). Say in the
block's note what a frame is. Follow the existing b2b blocks for
warm-up, samples, probes, flags and the runs.tsv items (look at
`workloads/` and how `bench_blocks.rs` was added in dm4).

The block's pixel check (design/009: every block is checked before
it is timed): after a sequence of its frames, every frame's pixels
equal `cpu`'s frame of the same scene with the same fills (a
released id's raster must never show in a later frame; a frame
must show its own).

If today's renderer cannot run this sequence as written (for
example it refuses a render while a token is unwaited, or the
release of an id a running frame names is an error), **stop and
report exactly what it refuses, with the line**: do not change the
renderer and do not bend the sequence to fit without saying so.
The nearest sequence the renderer accepts may then be built only
if it still leaves a frame in flight at the release; say which
you built.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- **Do not open a window**: never `spinext-timing demo` with a
  scene, `app`, or `open`.
- Changes only in `spinext/crates/spinext-timing/` (source and its
  own new tests). No change to a renderer crate, `spinext-core`,
  the testkit, `SPEC.md`, `COUNTERS.md`, `design/`, `plan/`, any
  existing test, fixture or golden. No kernel, no `.metal` change.
  If `spinext-metal/src/model/timeline.rs` exists in the tree, it
  is another step's: do not use or touch it.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web.
- GPU and timing commands one at a time under the lock: `until
  mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. GPU tests only with `SPINEXT_REQUIRE_METAL=1`. A GPU
  case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl0/`.
  Finish every check before replying; leave no lock, no process,
  no scratch file in the tree.
- Privacy (D-41): no process name but the harness's in any file
  you write or in your reply. Run data stays under
  `target/timing-data/`; export nothing.
- Tests (as dm4 did for its blocks): you add the unit tests the
  block needs, each with a mutation shown failing and restored
  with `cp`, `touch`, `cmp`, among them: the release in a frame is
  of the id the previous frame named (not this frame's, not none);
  each frame's fill has a new id; the pixel check fails when a
  frame shows a released id's raster.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-timing --all-targets -- -D
warnings`; `cargo doc --offline --no-deps -p spinext-timing` with
no warning; `cargo test --offline --release -p spinext-timing`;
under the lock `SPINEXT_REQUIRE_METAL=1 cargo test --offline
--release -p spinext-timing`; then, under the lock and with
nothing else running, once: `target/release/spinext-timing run
--out target/timing-data/tl0-first --blocks churn`.

## Reply (at most 250 words)

Files changed; what a frame of the block does, and anything the
renderer refused; the six rows' medians per scene from the one run
(labelled one run, informal), `in_flight_at_release` first, since
the design calls the piece pure groundwork when it is near 0; the
tests and their mutations; the counts of every Must pass command;
what is not known.
