# dm5: the demo's frame builder does on a frame only what the frame changes

Design: `design/013-spinext-demo.md` (approved), "What each
interaction does today": **a whole-pixel pan costs only a retained
render.** The code does not deliver that:
`spinext/reports/paris-profile.md` (read it all; "Plain causes"
names functions and lines) measured a Paris move frame at about 51
ms, 42 ms of it in `demo/frame.rs` `build`, against 6.5 ms of GPU
and about 1.5 ms of the renderer's own CPU work. This step fixes
that defect. It optimizes only: every frame's pixels, frame kind
and counts (fills in view, prepared, clipped, shortened) are
unchanged. You do not commit.

## What to change (in `spinext/crates/spinext-timing/src/demo/`)

1. **A move frame shifts the previous frame.** When the new view
   differs from the previous one by a whole-pixel translation only
   (L, shear and every phase bit-equal: `frame_kind` gives `Move`)
   and the guard rectangle still holds (not made again), every
   key, culling and clipping decision and raster is the previous
   frame's: produce the new frame by adding the pan to each
   instance's offset (and to whatever a clipped fill carries), with
   no hashing, no map rebuilt, no per-fill box or placement
   recomputed. Keep what is needed from the previous frame
   (instance list, view, guard) in the cache or `Stage`.
2. **A deep move does not walk every instance.** With L unchanged
   and G holding, the set that survived culling is the previous
   frame's: item 1 covers it. When G is made again, the full pass
   runs, as today.
3. **No per-instance string unless an error is reported**
   (`format!("instance {n}")`, line 449 in the report): make the
   name on the error path only.
4. **Fewer and cheaper hashes on the frames that do run the full
   pass** (a transform change; a move that remakes G): each
   instance's `Key` is hashed about six times with SipHash. Hash
   it once, or key by index: for example resolve each instance to
   a slot once and carry the slot; or a cheaper hasher written in
   the crate for these maps (no new dependency; the keys are the
   demo's own values, not untrusted input). Also the per-fill box
   map built twice on a transform change. Pick the simplest change
   that removes most of the cost and say what you chose and why.

Not in this step: `prepare`, `rasterize_all`, any renderer crate,
`spinext-core`, the clipper's arithmetic, kernels. The 29 ms of
`prepare` and 15 ms of `rasterize_all` on a Paris zoom are
design/012's pieces.

## How it is checked

- Every existing test passes unchanged: the demo's tests
  (`tests/demo_*.rs`; a test agent has just added the second and
  third steps' tests) and the `bench` blocks' own checks (each
  block's frames A, B, A equal to the reference before timing).
  Do not edit a test. If a test pins an internal that this step
  must change, report it with the test's name; do not change it.
- Add unit tests (D-19, each with a mutation shown failing,
  restored with `cp`, `touch`, `cmp`): a sequence of views (moves,
  a zoom, moves, a move that remakes G, a renderer switch, a scene
  switch, a tile change, fractional pans on) built by the fast
  path gives, frame for frame, the same instance list, offsets,
  rasters' identity where the design says they are kept, counts
  and pixels (`cpu`) as the same sequence built with the fast path
  disabled (keep a way to disable it for tests: a field or an
  argument, not an environment variable); a move after anything
  that invalidates the previous frame (switches, a tile change,
  an error frame) takes the full pass.
- Timing, after Must pass, with nothing else running, under the
  lock: `target/release/spinext-timing run --out
  target/timing-data/dm5-after --blocks bench` once, and report
  the same table as the profile report's for the blocks without
  markers, beside `target/timing-data/dm4-first`'s (the builder of
  dm4 left it; if it is gone, say so). One run, informal: the
  main session runs the A/B.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- **Do not open a window**: never `spinext-timing demo` with a
  scene, `app` or `open`.
- No change outside `spinext-timing/src/demo/` except what the
  `bench` blocks need to call the builder as before. No existing
  test, fixture, golden, protected testkit file, `design/`,
  `plan/`, `SPEC.md`, `COUNTERS.md`. No kernel, no `.metal`.
- The bench files are untrusted data: read only through the
  loader, never copied into a tracked file. No process name but
  the harness's in anything you write or reply. Do not tune the
  measurement: report what comes out.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web.
- GPU and timing commands one at a time under the lock: `until
  mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. GPU tests only with `SPINEXT_REQUIRE_METAL=1`. A GPU
  case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/dm5/`.
  Finish every check before replying; leave no lock, no process,
  no scratch file in the tree.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-timing -p spinext-testkit
--all-targets -- -D warnings`; `cargo doc --offline --no-deps -p
spinext-timing` without warnings; `cargo test --offline --release
-p spinext-timing -p spinext-testkit` (counts; nothing existing
changed); under the lock `SPINEXT_REQUIRE_METAL=1 cargo test
--offline --release -p spinext-timing`; `git --no-pager diff
--no-ext-diff --stat`.

## Reply (at most 300 words)

What you changed for each of items 1 to 4 and what you chose for
item 4; the table before and after (move, zoom, rotate, fracpan,
deep-move, deep-zoom; Tiger and Paris; both sizes): `frame_wall`,
`frame_cpu`, `gpu_cb_plain`, `prepare_wall`; Must pass with
counts; mutations; any test that pins an internal; what is not
known.
