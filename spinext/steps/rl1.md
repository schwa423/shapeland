# rl1: the retention layer (`spinext-retain`)

Design: `design/015-spinext-retention-layer.md`, approved (D-64).
Read all of it; "The calls", "The policy", "The `Preparer`" and
"Steps" (row rl1) are the specification. The tree holds the crate's
skeleton and its model tests from the test agent
(`spinext/crates/spinext-retain/src/lib.rs`, bodies unimplemented;
`tests/layer_model.rs`, five tests `#[ignore = "rl1"]`, with the
design's undefined points marked `READING` in comments). You
implement the layer. You do not commit.

## What you build

- `spinext/crates/spinext-retain/src/` (split into modules as you see
  fit): `Layer<K, V, S>` with every method of the design's code block,
  its signatures and doc comments as they stand in the skeleton
  (improve a doc comment where the implementation makes it more
  precise; do not change a signature). The layer owns one
  `spinext_core::Preparer` and lends it to the miss closure; a hit
  calls no closure and prepares nothing.
- The policy as the design states it: a key requested twice in a
  frame is one want; `commit` makes one `rasterize_all` of the misses
  in request order, then retires every held key the frame did not
  request, tagged with the last value given to `issued`; on a refused
  commit or a failed request the layer and the renderer are as before
  the frame's first request; retirees are listed in the map's
  iteration order; `release_due` releases those whose tag is complete
  and never waits; `take_retired`, `take_all`, `forget_all`, `len`,
  `bytes_held` as documented.
- `WordBuild`: the word hasher of `spinext-timing/src/demo/frame.rs`
  (the lines the design cites, 171-228 at the design's base; find it
  by name), copied into this crate with its behaviour bit for bit, so
  that a `HashMap` with it iterates in the same order as the demo's
  map does today for the same insertion sequence (step rl3 then makes
  the demo use this one; do not edit the demo in this step). Unit
  tests pin a few hash values against the demo's hasher's: compute the
  expected numbers by running the demo's copy in a scratch test of
  your own, or by hand from its definition, and state which.
- Where the design is silent, the test file's `READING` comments are
  the readings to implement (duplicate request of a missed key calls
  no second closure; a commit with no requests retires every held
  key; the tag before any `issued` is the default value; `len` counts
  held rasters, not retirees; an empty `bytes_held` is 0 bytes, exact;
  and the others listed there). If a reading contradicts the design's
  text, stop and report it instead of following either.
- Remove the `#[ignore = "rl1"]` lines from `tests/layer_model.rs`;
  that is the only edit you make to that file. If a test there is
  wrong, stop and report it.
- Unit tests of your own (D-19) for what the model tests cannot see
  from outside (the hasher's values; that `request` allocates nothing
  on a hit if you can show it; the `Preparer`'s scratch kept across
  frames), each with a mutation shown failing and restored (`cp` from
  a copy made beforehand, `touch`, `cmp`).
- Repeat the design's four mutations against the real layer, each
  shown failing a test and restored: retiring a requested key;
  `release_due` ignoring the tag; `commit` keeping misses after a
  refusal; the closure called on a hit. Name the test and the
  invariant that caught each.
- Comments describe the code as it is: no history.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo, no new dependencies (the crate
  depends on `spinext-core` only). `python3 -I`. Never `cargo fmt`
  without `--check`; format your own files with `rustfmt --edition
  2024 --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. Change
  no file outside `spinext/crates/spinext-retain/` (and `Cargo.lock`
  only if cargo rewrites it). Touch no existing test other than the
  ignore lines named above, no fixture, golden, `.metal` file,
  `SPEC.md`, `COUNTERS.md`, `design/` or `plan/`.
- No GPU and no timing commands are needed; run none. Never open a
  window.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rl1/`
  (create it) and wait for them. Finish every check before replying;
  leave no cargo process.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `RUSTDOCFLAGS="-D warnings" cargo doc
  --offline --no-deps -p spinext-retain`.
- `cargo test --offline --release -p spinext-retain` and the same in
  debug: every test runs (none ignored) and passes; say how long.
- `cargo tree --offline -p spinext-retain`: only `spinext-core`
  beneath it.
- `cargo test --offline --release -p spinext-core -p spinext-timing`
  (unchanged, no GPU).
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  the crate's files only.

## Reply (at most 350 words)

The modules and the layer's data (map, frame list, misses, retirees);
how a failed request or refused commit restores the state; how the
hasher's equality with the demo's was established; your unit tests;
each mutation with the test and invariant that caught it and the
`cmp` result; Must pass with counts; every reading you had to make
beyond the test file's, and anything in design/015 the code
contradicts.
