# dm3: the demo's third step: Paris-30k, the guard rectangle and the clipper

Design: `design/013-spinext-demo.md` (approved, D-59, D-60; Q7:
only oversized fills are clipped; Q8: a kept segment longer than
the vertex range is shortened). Read all of it, "Clipping oversized
fills", "From a view to a frame" (culling), "Limits" and "Scenes
and files outside git" with care; build exactly its step **dm3**:
Paris in the scene table (key `5`, `--scene paris`); the guard
rectangle G and culling against it; `demo/clip.rs` (the copy of
R18 to R20, keep, project, range) used in place of `prepare` for
oversized fills; re-clipping when the view nears G's edge; the
counter in the title; the error and missing-file paths. Steps dm1
and dm2 are committed, with dm1's tests. Nothing of dm4. You do not
commit.

## Points the design leaves to this brief

- **Do not open a window.** The owner is using the screen. Never
  run `spinext-timing demo` with a scene (refused arguments and
  `--help` exit before a window and are fine), `spinext-timing
  app`, or `open`. The hand checks are the owner's; say in your
  reply what to try on Paris.
- **No benchmarking**: no `spinext-timing run` or `compare`, no
  timing. (A wall-clock note of how long Paris takes to load and to
  prepare its home frame through the frame builder, taken once in a
  test or a scratch run, is allowed and wanted: label it informal.)
- Paris is at `target/bench-scenes/paris/paris-30k.svg` (D-57
  gives its size and SHA-256; 14 MB; not in git; untrusted data:
  read only through the loader, never copied into a tracked file).
  You may load it through the demo's loader and frame builder
  without a window (offscreen, `cpu` or `metal` under the lock) to
  confirm it loads, how many fills it gives, that its home frame
  renders without error at 1280 x 800 and 2048 x 2048 at each tile
  size the Limits table says fits, and that views far past R17's
  limit render through the clipper without an error. Report the
  counts. Tests in the tree use only small paths written for them.
- The clipper is the demo's, in `spinext-timing`: no change to
  `spinext-core`, a renderer, the SPEC, the harness's workloads, or
  the testkit's protected files. Its copy of R18 to R20 must equal
  `prepare`'s segments bit for bit: build that comparison as a
  function a test can call. If `prepare`'s pieces cannot be reached
  to compare against without changing `spinext-core`, report it;
  do not change the crate.
- Keep the clipper pure (no window, no GPU): inputs a path, a
  rule, the view's L and the shift, and G; output a prepared fill
  or an error. An invalid fill gives an error, never a panic.
- Do not edit any existing test. If the design requires behaviour
  an existing demo test contradicts, report it with the design's
  sentence.
- A separate test agent writes the step's tests (the Testing
  plan's "Clipper" bullet). You add only the unit tests you need
  (D-19: each with a mutation shown failing, restored with `cp`,
  `touch`, `cmp`).
- Privacy (D-41): the demo reads no process name, writes no file.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web.
- GPU commands one at a time, only with `SPINEXT_REQUIRE_METAL=1`
  (or your offscreen Paris check), under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. No new kernel and no `.metal` change: if one is needed,
  stop and report. A GPU case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/dm3/`.
  Finish every check before replying; leave no lock, no process, no
  scratch file in the tree.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-timing -p spinext-testkit
  --all-targets -- -D warnings`; `cargo doc --offline --no-deps -p
  spinext-timing` without warnings.
- `cargo test --offline --release -p spinext-timing -p
  spinext-testkit`: every existing test passes unchanged.
- Under the lock: `SPINEXT_REQUIRE_METAL=1 cargo test --offline
  --release -p spinext-timing`.
- Your own: the R18 to R20 copy equal to `prepare` bit for bit on
  hand-written paths; a clipped fill's frame equal to the unclipped
  fill's on every pixel of the view (`cpu`, both rules) for at
  least a polygon and a cubic crossing G; culling on synthetic
  boxes; an invalid fill gives an error; the Paris checks above.
- `git --no-pager diff --no-ext-diff --stat` and new files.

## Reply (at most 300 words)

Files and what each holds; Paris: fills, load and first-frame
times (informal), which sizes and tile sizes rendered, how far the
zoom went without error; what to try by hand; Must pass with
counts; your mutations; anything in design/013 the code
contradicts or that you could not build as written.
