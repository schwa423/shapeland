# rl1-t: the retention layer's skeleton and its seeded model tests

Design: `design/015-spinext-retention-layer.md`, approved (D-64).
Read its Summary, Terms, "The calls" (all of it), "The policy", "The
`Preparer`", "Steps" (rows rl1-t and rl1) and "Testing plan" (the
"Model (rl1-t)" bullet is your specification). Then
`spinext-core/src/renderer.rs` (`Renderer`, `Intermediates`,
`RasterBytes`), `spinext-core/src/timeline.rs`, and
`spinext-core/src/prepare.rs` for `Preparer`'s public surface. You are
the test agent: you write the crate's skeleton (signatures only) and
its tests. A different agent implements the layer afterwards (step
rl1) and removes your `#[ignore]` lines. Do not read
`spinext-timing/src/demo/frame.rs` beyond the lines the design cites
for the key and the hasher's type; the layer's behaviour comes from
the design, not from the demo's code. You do not commit.

## What you write

1. **The skeleton**: a new crate `spinext/crates/spinext-retain`
   (workspace member; depends only on `spinext-core`; `std` allowed),
   with `Want`, `Committed<V>`, `Layer<K, V, S>` and `WordBuild`
   declared exactly as the design's code block gives them, every
   method present with the design's signature and doc comment, every
   body `unimplemented!()` (or the least that compiles). `WordBuild`
   is a public type implementing `BuildHasher + Default` with an
   unimplemented body; rl1 supplies it. No logic. `cargo tree -p
   spinext-retain` shows only `spinext-core` beneath it.
2. **The tests**, `spinext/crates/spinext-retain/tests/layer_model.rs`
   (dev-dependencies: only what the workspace already has; no new
   crate downloads): the design's model test.
   - A fake renderer implementing `Renderer` and `Intermediates`: ids
     never reused; a release of an unknown id is an error; fills
     refused on a scripted predicate (and `rasterize_all` retaining
     none on a refusal, as the trait documents); values issued per
     "render"; completions delivered in any order, with `completed`
     advancing only over a prefix; `bytes` scripted per raster.
   - Operations, seeded: request (hit or miss; the closure fails on a
     scripted key), duplicate request, commit (accepted or refused),
     abandon, issued, completions, `release_due`, `take_retired`,
     `take_all`, `forget_all`. 200 operations a run, 10,000 seeds (a
     smaller count in debug builds is fine; say what runs where).
   - A shadow: your own plain model of the contract (a `BTreeMap` from
     key to the fill it was made from, the last committed frame's key
     set, the retirees with their tags), written from the design.
   - Invariants after every operation, L1 to L7 as the design lists
     them, plus: the closure receives a usable `&mut Preparer` (it
     prepares the key's fill through it and the result equals the
     one-shot `prepare`); retirees come out in a deterministic order
     for a given seed (run each seed twice and compare the sequence of
     releases).
   - Every test that drives `Layer` is `#[ignore = "rl1"]`. So that
     your harness is exercised today, add tests that are **not**
     ignored and do not touch `Layer`: the fake renderer against its
     own contract (ids, refusal, completion prefix), and the
     generator, shadow and invariant checks run with the shadow
     standing in for the layer behind a small trait of your own, so
     the same harness later drives `Layer`. These must pass now.
   - The design's four mutations (retiring a requested key;
     `release_due` ignoring the tag; commit keeping misses after a
     refusal; the closure called on a hit) cannot be shown against a
     skeleton: show each failing against your shadow-as-layer instead
     (mutate the shadow, see your invariants catch it, restore), and
     list them for rl1's builder to repeat against the real layer.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash, branch
  switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo (no new downloads: if a crate is
  not already vendored or cached, do without it). `python3 -I`. Never
  `cargo fmt` without `--check`; format your own files with `rustfmt
  --edition 2024 --config skip_children=true`. No em-dash or Unicode
  ellipsis in code comments. Copyright header as other crates' files.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. Change
  no file but the new crate's, the workspace `Cargo.toml` (one member
  line, and a workspace dependency line if the workspace lists its
  crates that way) and `Cargo.lock` as cargo rewrites it for the new
  member. Touch no existing test, fixture, golden, `.metal` file,
  `SPEC.md`, `COUNTERS.md`, `design/` or `plan/`.
- No GPU and no timing commands; never open a window.
- macOS has no `timeout`; a foreground command is cut off after about
  3 minutes: run long commands in the background writing to a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/rl1t/`
  (create it) and wait for them. Finish every check before replying;
  leave no cargo process.

## Must pass (run all, report counts)

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `RUSTDOCFLAGS="-D warnings" cargo doc
  --offline --no-deps -p spinext-retain`.
- `cargo test --offline --release -p spinext-retain` (the not-ignored
  tests pass; the `rl1` ones are ignored and compile), and the same
  in debug.
- `cargo tree --offline -p spinext-retain` (only `spinext-core` and
  what it brings).
- `cargo test --offline --release -p spinext-core -p spinext-timing`
  (unchanged, no GPU).
- `git --no-pager diff --no-ext-diff --stat` and `git status --short`:
  the new crate, `Cargo.toml`, `Cargo.lock`.

## Reply (at most 350 words)

The files; the skeleton's public items; the tests by name, which are
ignored, and what each covers (seeds, operations); the shadow
mutations and what caught each; Must pass with counts and run times;
every place the design leaves the layer's behaviour undefined (list
them precisely: the builder and the owner need them).
