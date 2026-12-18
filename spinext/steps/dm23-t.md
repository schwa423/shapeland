# dm23-t: tests for the demo's second and third steps

Design: `design/013-spinext-demo.md` (approved, D-59 to D-62); read
it all, then its **Testing plan**. Steps dm2 and dm3 are committed
(`spinext dm2: ...`, `spinext dm3: ...`): in
`spinext/crates/spinext-timing/src/demo/` the shear, spin,
fractional pans, `Freedom`, `map_clip`, `Command`, `next_tile`,
`Stage` and `DemoRenderer`, `--size` (`parse_size`), the guard
rectangle (`Guard`), `build_frame_guarded`, and the clipper
`clip.rs` (`clip_fill`, `prepare_copy`, `copy_matches_prepare`,
`is_oversized`, `transformed_box`). dm1's tests exist
(`spinext-timing/tests/demo_*.rs`, `spinext-testkit/tests/demo_loader.rs`):
follow their form; do not edit them. You are the test agent: you
write tests from the design, not from the code's own tests, and you
change no source file. You do not commit.

## What to test

Expected values from the design and first principles (worked by
hand), never from the function under test.

**dm2**
1. View: the shear (L = z·R·H_s, |s| ≤ 1, the scene point at the
   window centre fixed, to 10⁻⁹ px); spin (1° per frame about the
   centre, stops on the second press); fractional pans on: a pan is
   a transform change and t moves by the exact delta; off again:
   moves and whole pixels; the key table's remaining rows (`,` `.`
   space `f` `1` to `5` `c` `s` `m` `t`); the tile cycle 16, 8, 4,
   16.
2. Multi-app scenes: rotation, shear and spin refused (the view
   unchanged); window rectangles mapped by zoom and pan and rounded
   to the nearest pixel (by hand, including a half-pixel case and a
   negative coordinate); exact under whole-pixel pans.
3. Frames equal to `cpu`: the snippet scene under the identity, a
   zoom of 1.7, a rotation of 30°, a shear of 0.3 and a fractional
   translation on `simd`, and with the GPU on `metal`, byte for
   byte; a zoomed multi-app frame (each of the three scenes) on
   `simd` and `metal`; a frame at a size other than the default.
4. Renderer and scene switches: after a switch no raster of the
   old renderer is used (the frame is a full redraw and equals
   `cpu`); `--size`: accepted and refused values per D-61 (256 to
   2048 a side), twice refused.

**dm3** (the Testing plan's "Clipper" bullet, all of it)
5. On small hand-written paths under views R17 accepts: the R18 to
   R20 copy equals `prepare`'s segments bit for bit; the frame of
   the clipped fill (G set around a small view) equals the frame of
   the unclipped fill on every pixel of the view, through `cpu`,
   for NonZero and EvenOdd: polygons and cubics crossing each of
   G's four edges, a path crossing a corner region diagonally, a
   path winding twice, a subpath wholly outside, a path enclosing
   the view entirely, self-intersecting and oppositely wound
   subpaths, a curve replaced by its chord; every vertex the
   clipper adds is on G's border; a long kept segment shortened by
   step 4 differs by at most 4 coverage levels on the pixels it
   crosses and by none when its new ends are lattice points (D-62).
6. The seeded generator (`spinext-testkit`'s `generate::fill`) runs
   the clipped-equals-unclipped equality on 10^4 fills and views
   (release build; if that takes more than about two minutes, say
   so and split it so the default run stays short, with the full
   count under an environment variable).
7. Culling on synthetic boxes (inside, outside, straddling G, on
   its border); G is made again exactly when the view comes near
   its edge and not before; an invalid fill (a non-finite point, a
   count over the limits) gives an error, not a panic; Paris's
   table entry with a missing and an altered temporary file gives
   the message (never the real file).

Not in this step: `bench` blocks (dm4), anything by hand.

## Where

New integration test files: `spinext/crates/spinext-timing/tests/`
(`demo_view2.rs`, `demo_frames2.rs`, `demo_clip.rs`, or names of
that kind). GPU tests follow `tests/demo_frames.rs`. If a function
you need is not public, do not change the source: list it as "not
reachable" with the one-line change that would expose it.

## If a test fails

A failing test that follows the design is a finding: keep it, mark
it `#[ignore = "dm23 finding"]` with the design's sentence and the
observed value, and report it. Do not edit source to make it pass.

## Mutations (each must fail at least one of your tests; restore with `cp`, `touch`, `cmp`)

Rust only, one at a time: shear not keeping the centre; |s| bound
removed; spin not stopping; a fractional pan classified a move;
rotation allowed on a multi-app scene; `map_clip` with `floor`;
a renderer switch keeping the rasters; `parse_size` accepting 4096;
the clipper dropping a corner of G; the projection clamping one
axis only; "meets the interior" treating a touching segment as
inside; the chord replacing a curve that enters G; culling by the
view where it should be by G; the guard never made again; the
oversized threshold doubled; the shortening rounding toward zero.
List for each the tests that failed. A mutation no test catches is
reported, with a new test if the design supports one.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- **Do not open a window**: never `spinext-timing demo` with a
  scene, `app` or `open`. **No timing runs** (`run`, `compare`).
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web. The files under `target/bench-scenes/` are
  not used in tests and never copied anywhere. Do not change
  `design/`, `plan/`, `SPEC.md`, any source file (except during a
  mutation, restored), any existing test, fixture or golden.
- GPU tests one command at a time, only with
  `SPINEXT_REQUIRE_METAL=1`, under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. A GPU case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/dm23t/`.
  Finish every check before replying; leave no lock, no process, no
  temporary file in the tree.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-timing -p spinext-testkit
--all-targets -- -D warnings`; `cargo test --offline --release -p
spinext-timing -p spinext-testkit` (counts); under the lock
`SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
spinext-timing` (counts); no source file in `git --no-pager diff
--no-ext-diff --stat`; the list of new files.

## Reply (at most 350 words)

New files and test counts per numbered part; findings (ignored
tests) with the design's sentence and the observed value; functions
not reachable; each mutation and the tests that caught it; Must
pass with counts; the generated run's time.
