# dm4: timing blocks for the bench scenes, the corpus found at run time, and a profile of Paris

Design: `design/013-spinext-demo.md` (approved, D-59, D-60), step
**dm4**; `design/009-spinext-timing-harness.md` for what a block
is, how it is checked and what it records. Benchmarking is allowed
again (the owner lifted the hold). Steps dm1 to dm3 are committed.
You do not commit. Three parts, in this order.

## Part A: harness blocks of scripted views on Tiger and Paris

A new block set `bench` in `spinext-timing` (not in the default
set; `--blocks bench`), built on the demo's frame builder
(`demo::frame`, the guarded builder with culling and clipping, so
the blocks time what the demo does). Scenes Tiger and Paris;
surface 1280 x 800 and 2048 x 2048 (the published size; design/013
"Limits"); `metal` in place, T16; back to back (b2b), warm, as the
other b2b blocks, with and without stage markers as the `damage`
blocks do if that costs little, else without only (say which).
One block per scene, size and frame kind:

- `move`: whole-pixel pans of the home view, alternating +3 and -3
  px in x (a move frame: no fill prepared);
- `zoom`: the view alternates between home and home times 1.01
  about the centre (a transform change: every fill in view
  prepared again);
- `rotate`: alternates between 0 and 1 degree about the centre;
- `fracpan`: alternates a pan of +0.5 and -0.5 px (fractional
  pans on);
- for Paris also `deep-move` and `deep-zoom`: the same two at
  1,000 times home about the scene's centre, where fills are
  clipped.

Rows: `frame_wall`, `frame_cpu`, `gpu_cb` as the other b2b blocks,
and `prepare_wall` (the CPU time from the view change to the
renderer's frame call returning: preparing, clipping, queueing,
releasing) so prepare's share of the frame is visible. Record per
block as run items: fills in view, fills prepared per frame, fills
clipped, segments prepared per frame, candidates if cheap to get.
Before timing, each block's frame is checked equal to a reference:
`cpu` for Tiger; for Paris `simd` (the `cpu` renderer takes about
10 s a Paris frame; `simd` equals `cpu` by R46 and its own
suites): state this in the block's notes item.

The scene files are outside git. Find them at run time: the
environment variable `SPINEXT_BENCH_SCENES` (a directory holding
`tiger/Ghostscript_Tiger.svg` and `paris/paris-30k.svg`) if set,
else the demo's existing lookup; never a path compiled into the
binary alone, because A/B binaries are built in a temporary
worktree that is removed (`spinext/scripts/build-rev.sh`). A
missing or altered file makes the block stop with the demo's
message (checksums as D-57); it is never silently skipped.

## Part B: the corpus found at run time

`spinext-testkit`'s `noto_sans()` and `corpus_tests_dir()` resolve
through `env!("CARGO_MANIFEST_DIR")`, so the `typing` blocks of a
`build-rev.sh` binary cannot find their font. Make both read an
environment variable first (`SPINEXT_CORPUS`: the directory that
is `spinext/corpus` in a checkout), falling back to the compiled
path, and make `spinext-timing compare` pass `SPINEXT_CORPUS` and
`SPINEXT_BENCH_SCENES` to the runs it starts, set from its own
working tree when they are unset and the directories exist (so
`compare` run from a checkout needs no setup). `corpus.rs` is not
a protected file, but its meaning for the corpus suites must not
change: with the variable unset every existing test behaves as
before. Record in `runs.tsv` (an item) which corpus directory a
run used only as "compiled" or "environment", never the path
(paths can hold a user name).

## Part C: where the CPU time of a Paris frame goes

The owner saw high CPU load panning Paris on `metal`. After parts
A and B pass, with nothing else running:

1. `target/release/spinext-timing run --out
   target/timing-data/dm4-first --blocks bench` once; report each
   block's `frame_wall`, `frame_cpu`, `gpu_cb`, `prepare_wall`
   medians and the items above. Label them one run, informal.
2. Profile Paris at 1280 x 800, `move` and `zoom` (and
   `deep-move` if its CPU time is as high): run the block long
   enough for `/usr/bin/sample <pid> 10 1 -file <scratch file>`
   (1 ms, as `spinext/reports/flattener-profile.md` did), by a
   hidden or test-only way to loop one block (say how), and
   attribute the samples of the render thread to: view to fills
   (culling, the cache lookup), `prepare` and the clipper,
   `rasterize_all` and its walks, release, frame validation and
   frame tables, place items, encoding, waiting for the GPU, the
   rest. Give shares and the top functions.
3. Write `spinext/reports/paris-profile.md`: what was run, the
   table, the shares per frame kind, what is not known. No tuning,
   no fix: findings only. If a cause is plain (for example a
   per-frame pass over all 50,620 instances that a move does not
   need), name the function and line and say what would have to be
   true for it to be skipped; do not change it.

Privacy (D-41): no process name but the harness's in any file you
write, in the report or in your reply; `sample`'s output names
only the harness's own process, keep it in the scratchpad. Run
data stays under `target/timing-data/`; export nothing.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- **Do not open a window**: never `spinext-timing demo` with a
  scene, `app`, or `open`. The blocks are offscreen.
- No change to a renderer crate, `spinext-core`, `SPEC.md`,
  `COUNTERS.md`, `design/`, `plan/`, any existing test, fixture,
  golden or protected testkit file (`exact_area.rs`, `compare.rs`,
  `goldens.rs`, `fixtures.rs`, `corpus-exceptions.txt`). No new
  kernel, no `.metal` change. The bench files are untrusted data:
  read only through the loader, never copied into a tracked file.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web.
- GPU and timing commands one at a time under the lock: `until
  mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. GPU tests only with `SPINEXT_REQUIRE_METAL=1`. A GPU
  case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/dm4/`.
  Finish every check before replying; leave no lock, no process,
  no scratch file in the tree.
- A separate test agent writes tests later; you add the unit tests
  you need (D-19: each with a mutation shown failing, restored
  with `cp`, `touch`, `cmp`), among them: the environment variable
  is read before the compiled path; a missing bench file stops the
  block with the message; a block's scripted views give the frame
  kinds named (move: no fill prepared; zoom: every fill in view).

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-timing -p spinext-testkit
--all-targets -- -D warnings`; `cargo doc --offline --no-deps -p
spinext-timing` without warnings; `SPINEXT_REQUIRE_CORPUS=1 cargo
test --offline --release --workspace` (no GPU; counts; nothing
existing changed); under the lock `SPINEXT_REQUIRE_METAL=1 cargo
test --offline --release -p spinext-timing`; the default block set
unchanged (`spinext-timing run` without `--blocks` lists the same
units as before); `git --no-pager diff --no-ext-diff --stat` and
new files.

## Reply (at most 350 words)

Files; the blocks and what each checks against; the first run's
table (medians, items); the profile's shares for a Paris move and
a Paris zoom, with the top functions and the plain causes found;
Must pass with counts; mutations; what is not known.
