# p3-t1b: the second preparation's tests against the adopted text

`spinext/SPEC.md` now holds R19b as adopted (D-76 in
`plan/decisions.md`; commit `4ce6cdc`). p3-t1's reference, fixtures
and tests (commit `df37568`) were written from the proposed text and
marked nine `READING`s. You are the test agent: bring those files in
line with the adopted text, and nothing else. You do not commit.

## What you do

- Read R19b, R21's addition, R47 item 1 and example 9.10 in
  `spinext/SPEC.md`, D-76, and your files:
  `spinext-testkit/src/flat_reference.rs`, `src/flat.rs`,
  `fixtures/flatten.json`, `tests/flat_reference.rs`,
  `tests/flat_vs_x12a.rs`, `spinext-core/tests/flatten.rs`.
- For each `READING`: where the adopted text now says it, replace
  the marker by a citation of the sentence and make the code follow
  the text. The one known difference: a prepared fill's segments are
  compared in order (R19b, R47 item 1), not as a multiset
  (`flat.rs` near line 1271); the reference emits them in the
  stated order (subpaths in path order; v_0 → v_1, ..., v_{k−2} →
  v_{k−1}, then v_{k−1} → v_0). Check the other eight against the
  text and report any where your reading and the text differ.
- If the fixture file changes, regenerate it by your own writer and
  say what changed; `flatten_fixture_is_reproducible` must pass.
- One mutation shown failing and restored (`cp` from a copy made
  beforehand, `touch`, `cmp`): the reference emitting a subpath's
  closing segment first.

## Rules

- Start every command with
  `cd /Users/josh/code/shapeland/.claude/worktrees/spinext`. No
  commit, push, stash, branch switch or `git add`.
  `--no-pager --no-ext-diff` on every `git diff`. `--offline` with
  cargo. `python3 -I`. Never `cargo fmt` without `--check`; format
  your own files with `rustfmt --edition 2024 --config
  skip_children=true`. No em-dash or Unicode ellipsis in code
  comments; comments describe the code as it is, with no history.
- Change only the six files named above. Do not read
  `/Users/josh/fuchsia` or `spinext/spec-check/`. No GPU or timing
  command, no window. Long commands in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/p3t1b/`.
  Finish every check before replying; leave no cargo process.

## Must pass

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-core -p spinext-testkit
  --all-targets -- -D warnings`.
- `SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release -p
  spinext-core -p spinext-testkit -p spinext-cpu -p spinext-simd`:
  counts, and the ignored tests by step (p3-1: 3, p3-2: 4 unless you
  say why not).

## Reply (at most 250 words)

Each `READING` and what became of it; the ordered comparison; the
fixture, changed or not; the mutation, the tests that failed, the
`cmp` result; Must pass with counts.
