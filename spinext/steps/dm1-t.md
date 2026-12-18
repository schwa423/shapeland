# dm1-t: tests for the demo's first step

Design: `design/013-spinext-demo.md` (approved, D-59, D-60); read it
all, then its **Testing plan**. Step dm1 is built and committed
(`spinext dm1: ...`): `spinext/crates/spinext-timing/src/demo/`
(`mod.rs`, `view.rs`, `scenes.rs`, `frame.rs`, `window.rs`), and in
`spinext-testkit` `corpus.rs` (`load_svg_str_with_tolerance`) and
`scene.rs` (`anchor_fills`). You are the test agent: you write tests
from the design, not from the code's own tests, and you change no
source file. You do not commit.

## What to test (the Testing plan's parts that dm1 covers)

Write the expected values from the design and from first principles
(areas by hand, positions by hand), never by calling the function
under test to get the expectation.

1. **Loader, on SVG snippets you write** (never the files under
   `target/bench-scenes/`): every case of the Testing plan's first
   bullet: a filled rectangle; fill and stroke on one path (two fills
   in paint order); a straight stroke of width w and length l with
   butt caps (outline area l·w within the tolerance); each join and
   cap; `fill-opacity` and `opacity`; a `matrix` on a path and a y
   flip on a group; an arc against its ellipse; anchoring (each
   path's box centred on the origin, and the anchored fill placed at
   its anchor reproduces the original points); a gradient refused
   with `Unsupported`; the tolerance parameter changes the segment
   count in the right direction and existing callers are unchanged.
2. **View logic, without a window** (`demo/view.rs`): zoom and
   rotation keep the point under the cursor fixed (to 10⁻⁹ px); a
   whole-pixel pan is classified a move and changes only offsets
   (every fill's transform and phase bit for bit); fractional pans,
   zooms and rotations are transform changes; snapping's carried
   remainders sum to the input; placement reproduces L·p + t to
   10⁻⁹ px; reset gives home; the clamp holds over seeded random
   event sequences (your own small generator with a fixed seed; no
   new crate); equal event sequences give equal views; the key and
   gesture mapping the design's input table gives; the title's
   fields.
3. **Frames equal to `cpu`** (GPU; macOS): a snippet scene of fills,
   strokes and an opacity group through the demo's frame builder
   under the identity, a zoom of 1.7, a rotation of 30° and a
   fractional translation, `metal` equal to `cpu` byte for byte.
   (`simd`, shear and multi-app scenes are dm2's: leave them out.)
4. **Files:** an absent file and an altered file (a temporary copy
   you write, of a snippet, checked against a checksum you compute)
   give the design's message and no panic.

Not in this step: the clipper, the guard rectangle, Paris, culling
(dm3); anything by hand.

## Where

New integration test files under
`spinext/crates/spinext-timing/tests/` (names starting `demo_`) and,
for the loader, under `spinext/crates/spinext-testkit/tests/` (a new
file; do not touch `tests/compare.rs` or any existing test). GPU
tests follow the crate's existing pattern for `SPINEXT_REQUIRE_METAL`
(see `tests/gpu_run.rs`): skipped without it, required with it. If a
function you need is not public, do not change the source: list it
in your reply as "not reachable" with the one-line change that would
expose it.

## If a test fails

A failing test that follows the design is a finding, not something
to weaken: keep it, mark it `#[ignore = "dm1 finding"]` with a
comment that states the design's sentence and the observed value,
and report it. Do not edit source to make it pass.

## Mutations (each must fail at least one of your tests; restore with `cp`, `touch`, `cmp`)

At least these, on the source, one at a time, Rust only (no kernel,
no `.metal`): zoom about the wrong point (drop the cursor term);
rotation sign flipped; whole-pixel pan classified as a transform
change; carried remainder dropped; `place()` using `floor` in place
of `round`; anchoring by the box's corner in place of its centre;
stroke tolerance ignored; paint order of fill and stroke swapped;
`fill-opacity` ignored; the checksum comparison always true; the y
flip of a group ignored. List for each the tests that failed. A
mutation no test catches is reported, with a new test if the design
supports one.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- **Do not open a window or take the foreground**: never run
  `spinext-timing demo`, `spinext-timing app` or `open`. **No
  benchmarking**: no `spinext-timing run` or `compare`, no timing.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web. Do not change `design/`, `plan/`, `SPEC.md`,
  any source file (except during a mutation, restored), any existing
  test, fixture or golden.
- GPU tests one command at a time, only with
  `SPINEXT_REQUIRE_METAL=1`, under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. A GPU case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/dm1t/`.
  Finish every check before replying; leave no lock, no process, no
  temporary file in the tree.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-timing -p spinext-testkit
--all-targets -- -D warnings`; `cargo test --offline --release -p
spinext-timing -p spinext-testkit` (counts); under the lock
`SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
spinext-timing` (counts); the source files byte-identical to the
commit (`git --no-pager diff --no-ext-diff --stat` shows no source
file); the list of new files.

## Reply (at most 300 words)

New files and test counts per part; findings (ignored tests) with
the design's sentence and the observed value; functions not
reachable; each mutation and the tests that caught it; Must pass
with counts.
