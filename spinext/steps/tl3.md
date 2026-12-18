# tl3: the timeline's queries made public (design/014, step tl3)

Design: `design/014-spinext-timeline.md` (approved, D-61), step
**tl3** and "The public surface": read all of the design. tl2 is
committed: the renderer keeps its command buffers' completion on a
`Timeline`. Steps tl4 and tl5 are **held: build none of them**.
You do not commit.

## What to build

Exactly the design's public surface, nothing more:

- `spinext_metal::renderer::TimelineValue` (with `get`), as the
  design's code block gives it (derive list included);
- `MetalRenderer::completed(&self) -> TimelineValue` (polls, never
  blocks, panics on a failed command buffer);
- `MetalRenderer::ready_at(&self, RasterId) ->
  Result<Option<TimelineValue>, Error>` (`None` while the fill is
  queued; `UnknownRaster` if not held);
- `MetalRenderer::wait_until(&self, TimelineValue)` (the one
  blocking call; panics above issued or on a failure);
- `InPlace::value(&self) -> TimelineValue` (its render's value, or
  issued at its return when nothing was rendered).

Docs on each say what the design says, with the panics. Behaviour
of everything existing is unchanged: same bytes, same counters,
every existing test unedited. State in the docs what `wait_until`
counts (`Tally`), so a caller's frame log is not surprised.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate. `python3 -I`.
  Never `cargo fmt` without `--check`; format your files with
  `rustfmt --edition 2024 --config skip_children=true`. No em-dash
  or Unicode ellipsis in code comments.
- Changes only in `spinext/crates/spinext-metal/src/`. No `.metal`
  file, no kernel, no existing test, fixture, golden, `SPEC.md`,
  `COUNTERS.md`, `design/`, `plan/`, no other crate (the
  `Renderer` trait in `spinext-core` is not touched: the design
  says it needs nothing).
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web, no window, no benchmarking.
- GPU commands one at a time under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. GPU tests only with `SPINEXT_REQUIRE_METAL=1`. A GPU
  case that times out twice stops the work.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl3/`.
  Finish every check before replying; leave no lock, no process.
- A separate test agent writes the GPU cases of the queries. You
  add only the unit tests you need (D-19), each with a mutation
  shown failing and restored with `cp`, `touch`, `cmp`.

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-metal -p spinext-timing
--all-targets -- -D warnings`; `cargo doc --offline --no-deps -p
spinext-metal` without warnings; `cargo test --offline --release
-p spinext-metal`; under the lock `SPINEXT_REQUIRE_METAL=1
SPINEXT_REQUIRE_CORPUS=1 cargo test --offline --release -p
spinext-metal` (counts; 0 ignored); `git --no-pager diff
--no-ext-diff --stat`.

## Reply (at most 200 words)

The surface as built, with any difference from the design's code
block; what each query does on a fresh renderer, on a queued fill,
after a flush, after a release; your mutations; Must pass with
counts.
