# tl2: the renderer on the timeline (design/014, step tl2)

Design: `design/014-spinext-timeline.md` (approved, D-61), step
**tl2**: read all of it. Committed before you: the model
`spinext/crates/spinext-metal/src/model/timeline.rs` (tl1) and its
tests `tests/timeline_model.rs`. Steps tl4 and tl5 (non-blocking
release, pending folds, the second staging set) are **held: build
none of them**. You do not commit, except the `wip` rule below,
which does not apply here (no kernel changes).

## What to build

`MetalRenderer` keeps its command buffers' completion on one
timeline, as the design's "The counter" and "Per-buffer state"
say, **with every wait where it is today**:

- Every valued commit goes through `Timeline::commit` (the model's
  `Timeline<C>` with a `Completion` over real command buffers; the
  status classifier and the failure panic in one place, with
  today's panic texts). The command buffers the design says need
  no value get none.
- The holders carry values in place of command buffers or flags:
  `FrameSlot::busy_until`, the staging set's busy-until, the
  compaction table's, `SlotInfo::ready_at`, the pool's `layout_at`
  and `last_writer`, the target's ready-at shared with `InPlace`
  (replacing `Writers`), as the design's table lists them.
- Every place that waits today waits through `wait_until` of the
  value that stands for the command buffer it waits for today
  (`release` and the staging write still wait: `wait_until` of the
  last flush), counting in `Tally` and `FrameLog::waits` exactly
  what is counted today.
- I1, I2 and I3 asserted in debug builds at the CPU writes and
  reads they name.
- Nothing new is public in this step (the queries are tl3's);
  `TimelineValue` may be re-exported where the design's "The
  public surface" puts it only if tl2 needs it.

**Behaviour-preserving is the whole contract:** the same bytes,
the same counters (`FrameLog`, `FlushLog`, `PoolLog`, `Tally`),
the same number of command buffers, the same panics. Every
existing test passes **unedited**. If a test cannot pass without
an edit, or a counter must move, stop that part and report the
test, the line and the design's sentence: do not edit the test
and do not change what is counted.

Where the model and the renderer must differ (the model is the
end state with tl4 and tl5; the renderer here still waits), say
where and why in the renderer's docs. The model's two known gaps
(releasing a queued fill whose flush would wait; a release pending
across a compaction) cannot arise in tl2, since `release` still
waits: say so where it is true, and report it if you find it is
not.

## Rules

- Work only in `/Users/josh/code/shapeland/.claude/worktrees/spinext`;
  start every command with `cd` to it. No commit, push, stash,
  branch switch or `git add`. `--no-pager --no-ext-diff` on every
  `git diff`. `--offline` with cargo; no new crate, no new feature
  of an existing crate. `python3 -I`. Never `cargo fmt` without
  `--check`; format your files with `rustfmt --edition 2024
  --config skip_children=true`. No em-dash or Unicode ellipsis in
  code comments.
- Changes only in `spinext/crates/spinext-metal/src/` (not
  `model/timeline.rs` unless the renderer needs something of it
  that is missing: then the smallest addition, reported, with the
  model's tests still passing unedited). **No `.metal` file, no
  kernel, no shader string, no change to what any kernel is
  given.** No existing test, fixture, golden, `SPEC.md`,
  `COUNTERS.md`, `design/`, `plan/`, no other crate. Comments in
  tests are tests: not edited either.
- No thread, no completion handler (the design's pick (A): poll on
  the renderer's thread).
- Do not read `/Users/josh/fuchsia` or `spinext/spec-check/`. No
  downloads, no web. No window (`spinext-timing demo` with a
  scene, `app`, `open`); no benchmarking (`spinext-timing run`,
  `compare`).
- GPU commands one at a time under the lock: `until mkdir
  /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock
  2>/dev/null; do sleep 15; done` before, `rmdir` after, also on
  failure. GPU tests only with `SPINEXT_REQUIRE_METAL=1`. A GPU
  case that times out twice stops the work: report it, do not
  retry a third time.
- Foreground commands are cut off after about 3 minutes and macOS
  has no `timeout`: long commands run in the background with a log
  under `/private/tmp/claude-501/s/206079216828/scratchpad/tl2/`.
  Finish every check before replying; leave no lock, no process.
- Tests come from another agent in tl3. You add only the unit
  tests you need (D-19), each with a mutation shown failing and
  restored with `cp`, `touch`, `cmp`. Besides, show these three
  mutations failing **existing** tests (name the test), since the
  step's proof is the existing suite: a staging write that does
  not wait for its busy-until; a slot's header read before its
  ready-at is complete; a frame slot written before `reclaim`.
  Each must keep every buffer index in bounds and every loop
  bounded (they are CPU-side waits, not kernels).

## Must pass

`cargo fmt --check`; `cargo clippy --offline --workspace
--all-targets -- -D warnings`; `cargo clippy --offline --target
aarch64-linux-android -p spinext-metal -p spinext-timing
--all-targets -- -D warnings`; `cargo doc --offline --no-deps -p
spinext-metal` without warnings; `cargo test --offline --release
-p spinext-metal` (no GPU); under the lock
`SPINEXT_REQUIRE_METAL=1 SPINEXT_REQUIRE_CORPUS=1 cargo test
--offline --release -p spinext-metal` (about 7 minutes; counts;
0 ignored) and `SPINEXT_REQUIRE_METAL=1 cargo test --offline
--release -p spinext-timing`; `git --no-pager diff --no-ext-diff
--stat` (source files of `spinext-metal/src/` only).

## Reply (at most 300 words)

What holds a value now and what it replaced; where each wait of
today goes through `wait_until`; where I1 to I3 are asserted; any
place the renderer could not follow the design, with the sentence;
the three mutations and the existing test each failed, and your
own; Must pass with counts; what is not known.
