# t7b-t: tests and skeletons for the Vello baselines on the bench scenes (design/009 step t7's `baselines` feature, the part for Tiger and Paris; D-90)

You are the test agent (D-19: tests come from a different agent
than the implementation). You work **only in the worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext`** (branch
`spinext`); start every command with `cd` to it. You do not
commit. Another agent is working in a different worktree
(`.claude/worktrees/spinext-018`): do not touch it.

The owner asked how a full redraw compares with Vello on real
scenes (D-90). design/009 (approved) puts the baselines in the
harness behind a cargo feature (its goal 6, "Structure", the
dependency table's `baselines` row, step t7). This step builds
that feature for the bench scenes only; the old example programs
stay.

Read `design/009-spinext-timing-harness.md` (goal 6, "Structure",
"Measurement method", the dependency table, step t7), D-18, D-37
item 8, D-44, D-46, D-47 and D-41 in `plan/decisions.md`; the two
programs that time Vello today and how each translates a frame
and creates its device offscreen:
`spinext/crates/spinext-metal/examples/reference_timing.rs`
(`vello_hybrid`, the compute `vello`) and
`spinext/crates/spinext-simd/examples/timing.rs` (`vello_cpu`);
the bench group:
`spinext/crates/spinext-timing/src/workloads/bench.rs`,
`bench_blocks.rs` (`load_unit`, `bench_time`, `draw`),
`host.rs` (`Frames`, `block`), `src/demo/frame.rs` (`DemoScene`,
what a bench scene's fills, paths, colours, fill rules and
transforms are), `src/demo/view.rs` (`View`); the workspace
`Cargo.toml`'s Vello entries. **The "Rules (also for steps o2 and
o3)" section of `spinext/steps/o1.md` binds you**, logs under
`/private/tmp/claude-501/s/206079216828/scratchpad/t7b-t/`.
`SPINEXT_BENCH_SCENES` and `SPINEXT_CORPUS` as your prompt says.
Never read, `cat`, `head` or glob over a `names.local.tsv`.

## What the step is (the builder builds it after you)

- **Cargo feature `baselines`** of `spinext-timing`, off by
  default; under it optional dependencies on `vello_cpu`,
  `vello_hybrid`, `vello_common`, `vello`, `wgpu`, `pollster`
  (workspace entries, already in `Cargo.lock`: nothing is
  downloaded; `--offline` must keep working). Without the feature
  the crate's dependency graph holds no Vello crate.
- **Module `workloads/baselines.rs`** (macOS, feature
  `baselines`) and **group `baselines`** (`--blocks baselines` or
  `baselines:<unit>`, units as the `bench` group's:
  `tiger-1280x800`, `tiger-2048x2048`, `paris-1280x800`,
  `paris-2048x2048`). Without the feature, asking for the group
  is an error that says to build with `--features baselines`.
- **Blocks**, named `baselines/<unit>/<renderer>-<frame>`, each
  timing the bench's `zoom` views (`scripted_views(BenchKind::Zoom,
  ..)`, alternating as `bench_time` alternates them), rows
  `frame_wall` and `frame_cpu` (the measuring thread's), back to
  back (D-44):
  - renderers: `vello_cpu-t1` (one thread), `vello_cpu-t8` (eight
    worker threads, as `simd-timing` sets them), `vello_hybrid`,
    `vello` (the compute Vello); offscreen, no window, no
    read-back in the timed region; the GPU renderers timed to GPU
    completion as `reference_timing.rs` does;
  - frames: `full` (inside the timed region the scene is built
    from the bench scene's fills under the frame's view, every
    path encoded anew, and rendered: Vello's frame when every
    path is new) and, where the renderer's API allows it without
    re-encoding paths, `retransform` (the scene's content encoded
    once before timing in scene coordinates; per frame only the
    view's transform is applied and the frame rendered). A
    renderer with no such API has no `retransform` block, and the
    module's doc says so.
- **Translation**: one pure function from a `DemoScene` and a
  `View` to a plain list of drawing entries in paint order, which
  each renderer's adapter consumes: a fill (its path, fill rule,
  colour and the composed transform), and, for a group whose
  opacity is below 255, a layer pushed before the group's fills
  and popped after them with that opacity ("groups as layers",
  as `reference_timing.rs` 1111-1212 and `simd-timing` do; Paris
  has 2,437 such groups, Tiger none). No culling by the harness
  (the baselines are given the whole scene). A group clip in a
  scene is an error (the bench scenes have none).
- **`retransform`** exists for the compute `vello` only
  (`Scene::append(&other, Some(affine))`); `vello_cpu` and
  `vello_hybrid` record strips in device space and have no such
  block.
- **Check before timing** (not timed): each baseline's frame at
  view A is read back once and compared with `cpu`'s frame of the
  same scene and view (first preparation): items `diff_mean` (mean
  absolute difference per channel, 0 to 255) and
  `diff_share_over_32` (share of pixels with any channel
  differing by more than 32); the block fails when
  `diff_share_over_32` exceeds 0.05 (a wrong transform, fill rule
  or missing fills; antialiasing differences stay far below).
  Items also: `fills`, `paths`, `path_commands` given to the
  baseline, `threads`.

## What you write

1. **Skeletons**: the feature and optional dependencies in
   `spinext/crates/spinext-timing/Cargo.toml`; the module with
   the public names a test needs (the group's block names for a
   unit in order; the translation's renderer-independent part: a
   function from `DemoScene` and `View` to a plain list of
   (path commands in device coordinates or path plus affine, fill
   rule, RGBA colour) that each renderer's adapter consumes; the
   pixel difference function over two RGBA buffers); the group's
   registration and the error without the feature. Bodies
   `todo!()` or the least that compiles. The workspace builds and
   every existing test passes unchanged, with and without the
   feature.
2. **New test files** in
   `spinext/crates/spinext-timing/tests/`:
   `baselines_names.rs` (no feature needed: asking for the group
   without the feature is the error above; with the feature, the
   block names and order for a unit), `baselines_translate.rs`
   (feature `baselines`; no GPU: the plain list for the snippet
   scene under two views, by hand: count, order, colours, fill
   rules, the composed transform applied to a point of each path;
   the difference function on buffers built by hand: equal
   buffers 0 and 0; one channel of one pixel off by 33 counts in
   the share and by 32 does not; `vello_cpu`'s frame of the
   snippet scene against `cpu`'s within the check's bound, and
   with one fill dropped or the view's transform left out outside
   it), `gpu_baselines.rs` (feature `baselines`,
   `SPINEXT_REQUIRE_METAL=1`, under the lock: `vello_hybrid`'s
   and `vello`'s frame of the snippet scene against `cpu`'s
   within the bound; one small harness run of
   `baselines:tiger-1280x800` when Tiger's file is present: every
   block there, rows `frame_wall` and `frame_cpu`, the items
   above, exit 0). Each test marked `#[ignore = "t7b"]` where it
   needs the builder's code.
3. Run the new tests once with `--ignored` against the skeletons
   and report what each hits.
4. Check and report: `cargo tree --offline -p spinext-timing -e
   normal` names no `vello` crate without the feature, and names
   them with `--features baselines`; `Cargo.lock`'s diff (no new
   package may appear; if one would, stop and report).

## Rules of this step

- New test files only; no existing test file edited; no
  protected file; no renderer crate's source, no kernel; nothing
  under `design/` or `plan/`. Skeletons only in
  `spinext-timing` (its `Cargo.toml` and `src/`).
- No download of any kind. No window (`demo`, `app`, `open`), no
  `compare`. The scene files are untrusted data, read only
  through the harness's loader.
- Where design/009, this brief and the code disagree, or a
  renderer's API at the pinned revision cannot do what a block
  asks, **stop and report the exact point; do not choose**.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline -p
spinext-timing --features baselines --all-targets -- -D
warnings`; android clippy of `spinext-timing`; `cargo test
--offline --release --workspace --no-fail-fast` 0 failed; `cargo
test --offline --release -p spinext-timing --features baselines
--no-fail-fast` 0 failed; the same with
`SPINEXT_REQUIRE_METAL=1` under the lock, 0 failed; the new
tests ignored and, run with `--ignored`, none passing by
accident.

## Reply (at most 350 words)

The skeletons by file; the tests by file and name with what each
pins; what each hits under `--ignored`; the `cargo tree` and
`Cargo.lock` findings; which renderers can have a `retransform`
block at the pinned revision; anything open or contradictory;
Must pass with counts.
