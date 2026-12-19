# tl5-t: tests of the second staging set (design/014)

You are the test agent. Read all of
`design/014-spinext-timeline.md` (approved, amended D-72): above all
"The second staging set", the tl5 row of the steps, the test plan's
"GPU, staging (tl5)", and "The counters and existing tests". The
step before this one (tl4, the non-blocking release) is built and
committed; read its tests (`spinext-metal/tests/gpu_release.rs`,
`tests/timeline_model.rs`) and `tests/gpu_batch.rs`'s
`after_frame_second_batch` for the hooks and the style. You write
tests only; you do not commit.

The rule under test: there are two staging sets (the CPU-written
buffers a flush's GPU pass reads). A flush takes the first free set
by index; if both are busy it waits for the older, one counted
wait. The second set's buffers are created or grown only when it is
used.

## What you write

A new file `spinext/crates/spinext-metal/tests/gpu_staging.rs`
(GPU cases, run only with `SPINEXT_REQUIRE_METAL=1`, following the
existing files' skip pattern), and, if the model
(`src/model/timeline.rs`) already expresses the two sets and
`tests/timeline_model.rs` lacks a case for a rule above, new cases
there (add only; change no existing case). Cases:

- Queued fills after an unwaited flushing frame make no wait: frame
  1 flushes and is not waited for; new fills are queued and frame 2
  renders; the frame log shows no blocking wait; every raster's
  value equals `cpu`'s.
- Three batches with no waits between them (as
  `after_frame_second_batch`, one batch more): every raster's value
  is `cpu`'s; the log shows a wait only where both sets were busy,
  and exactly one there. State in the test how it knows both were
  busy (a hook or a counter); if completion timing can make the
  case vacuous, count how often the condition held over repetitions
  and assert it held at least once.
- First free by index: when the previous flush has completed before
  the next, set 0 is used again and the second set's buffers are
  not created (the buffer-creation counter the existing tests use,
  `tests/gpu_frame_cost.rs` 489, `tests/gpu_batch.rs` 1439-1455).
- The second set is grown only when used: a run that never queues
  while a flush is in flight creates no second-set buffer.
- Release and staging together: a fill queued into the second set
  and released before its flush is dropped (tl4's rule) and its
  staged data never reaches the GPU (pool ends as the model's).

Every case the current code fails is marked `#[ignore = "tl5"]`;
say for each whether it fails today and how. A case that passes
today stays running. Where the design is silent, mark the place
`READING` and list each. A test hook you need and do not find is
reported, not added: change nothing under `src/`.

## Rules

- Start every command with
  `cd /Users/josh/code/shapeland/.claude/worktrees/spinext`. No
  commit, push, stash, branch switch or `git add`.
  `--no-pager --no-ext-diff` on every `git diff`. `--offline` with
  cargo. `python3 -I`. Never `cargo fmt` without `--check`; format
  your own files with `rustfmt --edition 2024 --config
  skip_children=true`. No em-dash or Unicode ellipsis in code
  comments.
- Change only `tests/gpu_staging.rs` (new) and, by addition only,
  `tests/timeline_model.rs`. Do not read `/Users/josh/fuchsia` or
  `spinext/spec-check/`.
- GPU tests only with `SPINEXT_REQUIRE_METAL=1`, one command at a
  time under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` of it after, also
  on failure. No kernel changes. A GPU case that times out is
  stopped and not run a second time. Never open a window; no timing
  comparison.
- Long commands in the background with logs under
  `/private/tmp/claude-501/s/206079216828/scratchpad/tl5t/`. Each
  mutation is restored with `cp` from a copy, `touch`, `cmp`.
  Finish every check before replying; leave no lock directory and
  no cargo process. No process name but the harness's in any output.

## Must pass

- `cargo fmt --check`; `cargo clippy --offline --workspace
  --all-targets -- -D warnings`; `cargo clippy --offline --target
  aarch64-linux-android -p spinext-metal --all-targets -- -D
  warnings`.
- `cargo test --offline --release -p spinext-metal` and the same
  with `SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1`: 0 failed;
  ignored tests listed by reason.
- Each `tl5`-ignored case run once with `--ignored`: it fails for
  the stated reason and does not time out.
- Two mutations of a test's expectation shown failing and restored.

## Reply (at most 350 words)

The cases, running or ignored, and how each ignored one fails
today; how "both sets busy" is observed and how often it held; the
`READING` places; hooks missing; what the builder must keep or add;
the mutations; Must pass with counts.
