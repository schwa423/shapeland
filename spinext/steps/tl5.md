# tl5: the second staging set (design/014)

You are the builder. Read all of `design/014-spinext-timeline.md`
(approved, amended D-72): above all "The second staging set", the
table row for `flush_cbs`/`flushes` in the section listing what
each wait becomes, invariants I1 to I6, "The counters and existing
tests", and the tl5 row of the steps. Read the tests tl5-t wrote:
`spinext/crates/spinext-metal/tests/gpu_staging.rs` and the cases
it added to `tests/timeline_model.rs`; they state the rules you
implement. You do not commit.

## What you build

In `spinext/crates/spinext-metal/src/` (the renderer, `batch.rs`
and what they need; the model `model/timeline.rs` only if it does
not already express the rule):

- Two staging sets (the CPU-written buffers a flush's GPU pass
  reads: segments with their fill words, items, per-fill records).
  Each set records the timeline value until which it is busy.
- A flush takes the first free set by index (set 0 whenever the
  previous flush has completed); if both are busy it waits for the
  older, one counted wait.
- The second set's buffers are created or grown only when it is
  used; a caller that never queues while a flush is in flight
  creates none.
- Queued fills are staged into the set the next flush will take;
  a queued fill's release still drops it (tl4), wherever it is
  staged.
- The list of values `flushes` goes where the per-set busy-until
  values replace it, as the design's table says; if something else
  still needs it, keep it and say why.

No kernel or shader change: the kernels read whichever set's
buffers are bound. If you find one is needed, stop and report.

## Tests you may change (and only these)

- Remove the `#[ignore = "tl5"]` lines in `tests/gpu_staging.rs`
  and `tests/timeline_model.rs`. Change nothing else in them; if a
  test of tl5-t's is wrong against the design, stop and report it
  with the line and the reason.
- Unit tests of your own inside `src/` (D-19), each with a mutation.
- Any other existing test that fails is reported, not edited
  (design/014 expects every existing test to pass unchanged at tl5:
  "first free by index" keeps set 0 in use wherever a test waits
  between flushes).

## Rules

- Start every command with
  `cd /Users/josh/code/shapeland/.claude/worktrees/spinext`. No
  commit, push, stash, branch switch or `git add`.
  `--no-pager --no-ext-diff` on every `git diff`. `--offline` with
  cargo. `python3 -I`. Never `cargo fmt` without `--check`; format
  your own files with `rustfmt --edition 2024 --config
  skip_children=true`. No em-dash or Unicode ellipsis in code
  comments; comments describe the code as it is, no history.
- Protected, not to be touched: `exact_area.rs`, the testkit,
  fixtures, goldens, conformance checks, `spinext-cpu/tests/`,
  `SPEC.md`, `COUNTERS.md`, `design/`, `plan/`. If a counter's
  meaning in `COUNTERS.md` would change, stop and report.
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` of it after, also
  on failure. A GPU case that times out twice stops the work.
  Every mutation keeps buffer indices in bounds and loops bounded
  by CPU-written data: mutate which set is chosen or when a wait is
  made, never a length or an offset a kernel reads. Never open a
  window; no `spinext-timing demo`, `app` or `open`; no timing
  comparison.
- Long commands in the background with logs under
  `/private/tmp/claude-501/s/206079216828/scratchpad/tl5/`. Each
  mutation is restored with `cp` from a copy, `touch`, `cmp`.
  Finish every check before replying; leave no lock directory and
  no cargo process. No process name but the harness's in any output.

## Must pass

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-metal -p spinext-timing
  --all-targets -- -D warnings`; `RUSTDOCFLAGS="-D warnings" cargo
  doc --offline --no-deps -p spinext-metal`.
- `cargo test --offline --release -p spinext-metal` (no GPU).
- `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo test
  --offline --release -p spinext-metal`: 0 failed, no ignored test
  left with reason `tl5`.
- `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p
  spinext-timing` (1 ignored, `rl5: needs tl4`, stays).
- `tests/gpu_staging.rs`, `tests/gpu_release.rs` and
  `tests/gpu_batch.rs` three times each with the GPU: the same
  result each time.
- Two mutations shown failing and restored: sets alternated instead
  of first free by index; no wait when both sets are busy replaced
  by always waiting for the previous flush (the behaviour before
  this step).

## Reply (at most 400 words)

What changed, by file; where the busy-until values live and what
became of `flushes`; when the second set's buffers are created and
their size on Glyph; the ignores removed; any existing test that
failed and why; the mutations with the tests that caught them and
the `cmp` results; Must pass with counts; anything you could not do.
