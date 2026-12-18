# dm1: the demo's first step: Tiger in the window with pan, zoom and rotate

Design: `design/013-spinext-demo.md` (approved, D-59, D-60). Read
all of it first; build exactly its step **dm1** as its Steps table
and the sections it points to describe (the `demo` subcommand of
`spinext-timing`; `demo/view.rs` with the view, input mapping,
clamp, placement and frame kinds, built on every host; the loader's
tolerance and anchoring; the scene table with Tiger; window input on
`metal` only; the window-title readout). Nothing of dm2, dm3 or dm4.
You do not commit.

## Points the design leaves to this brief

- **Do not open a window.** The owner is using the screen. Do not
  run `spinext-timing demo`, `spinext-timing app`, `open`, or any
  command that shows a window or takes the foreground. The design's
  "by hand" checks are done later by the owner and the main session;
  say in your reply exactly how to start the demo and what to try.
  Everything you verify, you verify through tests without a window
  (the view logic from synthetic input events; the frame builder
  offscreen).
- **No benchmarking** (the owner's rule): no `spinext-timing run`
  or `compare`, no timing of any kind.
- Tiger is at `target/bench-scenes/tiger/Ghostscript_Tiger.svg`
  (D-57 gives its SHA-256; not in git; never copy its content into a
  tracked file; tests use small SVG snippets written for them, as the
  design says). When the file is absent or its checksum differs the
  demo prints the design's message and exits; test that path with a
  temporary file.
- If the loader the design reuses lives in a protected file
  (`spinext-testkit`'s `exact_area.rs`, `compare.rs`, `goldens.rs`,
  `fixtures.rs`, any existing fixture, golden or conformance check,
  `corpus-exceptions.txt`) or the step would change what the corpus
  suite loads, stop that part and report: do not edit a protected
  file. "The corpus suite unchanged" in the design's Must pass means
  its results, byte for byte.
- A separate test agent writes the step's tests after you (design/003).
  You add only the unit tests you need to build with confidence
  (D-19: each with a mutation shown failing, restored with `cmp` and
  `touch`), and you keep the pure logic (view matrix from events,
  frame kind, placement, anchoring) in functions a test can call
  without a window or a GPU.
- Privacy (D-41): the demo reads no process name and writes no
  file; no process name but the harness's appears anywhere.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo: no new crate may be downloaded
  (the design names none; if the build wants one, stop and report).
  `python3 -I`. Never `cargo fmt` without `--check`; format your
  files with `rustfmt --edition 2024 --config skip_children=true`.
  No em-dash or Unicode ellipsis in code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. Do not
  change `design/`, `plan/`, `SPEC.md`, `COUNTERS.md`, any existing
  test, fixture or golden.
- GPU commands (tests only) one at a time, only with
  `SPINEXT_REQUIRE_METAL=1`, under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. No new kernel or `.metal` change in this step; if you
  find one is needed, stop and report. A GPU case that times out
  twice stops the work.
- A foreground command is cut off after about 3 minutes and macOS
  has no `timeout`: run long commands in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/dm1/`
  and wait. Finish every check before replying; leave no lock and no
  process.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-timing -p spinext-testkit
  --all-targets -- -D warnings` (plus any other crate you touched);
  `cargo doc --offline --no-deps -p spinext-timing` without warnings.
- `cargo test --offline --release -p spinext-timing` and the tests
  of every other crate you touched; the corpus suite
  (`SPINEXT_REQUIRE_CORPUS=1`, the crates that run it) with the same
  counts as before your change (state both).
- Under the lock: the snippet scene through the demo's frame
  builder, `metal` equal to `cpu`; `SPINEXT_REQUIRE_METAL=1 cargo
  test --offline --release -p spinext-timing`.
- `git --no-pager diff --no-ext-diff --stat` and the list of new
  files.

## Reply (at most 300 words)

Files and what each holds; how to start the demo and the hand
checks to try (keys, gestures); what the loader's tolerance and
anchoring changed and that the corpus results are unchanged; Must
pass with counts; your mutations; anything in design/013 the code
contradicts or that you could not build as written.
