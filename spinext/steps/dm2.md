# dm2: the demo's second step: the other renderers, the multi-app scenes, the remaining keys

Design: `design/013-spinext-demo.md` (approved, D-59, D-60). Read
all of it first; build exactly its step **dm2** as its Steps table
and the sections it points to describe: `cpu` and `simd` with the
copy into a shared buffer of the demo's before the same present;
the multi-app scenes (Glyph, Line, Paragraph: keys `1` to `3`; pan
and zoom, no rotation and no shear, window rectangles mapped and
rounded to the nearest pixel); switching scene and renderer (a
switch drops the old renderer with its rasters and makes every
raster again); fractional pans (`f`); spin (`space`); shear (`,`
and `.`); tile size (`t`: 16, 8, 4). Nothing of dm3 (Paris, the
guard rectangle, the clipper, culling beyond what dm1 built) or dm4.
Step dm1 is committed (`spinext/crates/spinext-timing/src/demo/`);
its tests are under `spinext-timing/tests/demo_*.rs` and
`spinext-testkit/tests/`. You do not commit.

## Points the design leaves to this brief

- **Do not open a window.** The owner is using the screen. Never
  run `spinext-timing demo`, `spinext-timing app`, `open`, or any
  command that shows a window or takes the foreground. The hand
  checks are done later by the owner; say in your reply exactly
  which keys to try and what each should show. Everything you
  verify, you verify through tests without a window.
- **No benchmarking** (the owner's rule): no `spinext-timing run`
  or `compare`, no timing of any kind.
- Keep new logic in functions a test can call without a window:
  the multi-app view mapping (rectangles mapped and rounded), the
  refusal of rotation and shear on those scenes, the shear's effect
  on the view (L = z·R·H, |s| ≤ 1, the window centre fixed), the
  spin step, the tile-size cycle, the renderer switch's effect on
  the kept rasters, the frame builder for `cpu` and `simd`.
- Do not change dm1's behaviour that its tests pin; if a dm1 test
  must change because the design requires different behaviour in
  dm2, do not edit the test: report it, with the design's sentence.
- No protected file (`spinext-testkit`'s `exact_area.rs`,
  `compare.rs`, `goldens.rs`, `fixtures.rs`, existing fixtures,
  goldens and conformance checks, `corpus-exceptions.txt`), no
  existing test, no `design/`, `plan/`, `SPEC.md`, `COUNTERS.md`.
- A separate test agent writes the step's tests after you. You add
  only the unit tests you need (D-19: each with a mutation shown
  failing, restored with `cp`, `touch`, `cmp`).
- Privacy (D-41): the demo reads no process name and writes no
  file.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo: no new crate (if the build
  wants one, stop and report). `python3 -I`. Never `cargo fmt`
  without `--check`; format your files with `rustfmt --edition 2024
  --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web. The files under `target/bench-scenes/` are
  untrusted data, not in git: read only through the loader, never
  copied into a tracked file.
- GPU commands (tests only) one at a time, only with
  `SPINEXT_REQUIRE_METAL=1`, under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. No new kernel and no `.metal` change: if one is needed,
  stop and report. A GPU case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/dm2/`.
  Finish every check before replying; leave no lock and no process.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-timing -p spinext-testkit
  --all-targets -- -D warnings` (plus any other crate you touched);
  `cargo doc --offline --no-deps -p spinext-timing` without warnings.
- `cargo test --offline --release -p spinext-timing -p
  spinext-testkit`: every existing test passes unchanged (dm1's
  included).
- The snippet scene through the frame builder: `simd` equal to
  `cpu` under the identity, a zoom of 1.7, a rotation of 30°, a
  shear of 0.3 and a fractional translation; a zoomed multi-app
  frame equal to `cpu` on `simd`, and under the lock on `metal`;
  `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-timing` under the lock.
- `git --no-pager diff --no-ext-diff --stat` and the list of new
  files.

## Reply (at most 300 words)

Files and what each holds; the keys to try by hand and what each
should show; Must pass with counts; your mutations; anything in
design/013 the code contradicts or that you could not build as
written; any dm1 test the design would require changing.
