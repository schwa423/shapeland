# tr2-t: the renderer's site list and tests for step t2 of design/021 (CPU-side stage and batch slices in `spinext-metal`)

Design: `design/021-spinext-frame-tracing.md` (Approved, D-104). Read
it whole before anything else; this brief names its sections and does
not restate them. You are the test agent (D-19): an audit that fixes
the renderer's site list, and tests; a different agent builds
(`spinext/steps/tr2.md`). The design's step is t2; these briefs are
`tr2` to sit beside `tr1`.

## Where and under what rules

- Work **only in the worktree
  `/Users/josh/code/shapeland/.claude/worktrees/spinext-trace`** (branch
  `spinext-trace`). Its base, by the design ("Steps", Bases): `spinext`
  holding t1a and t1b merged, and the steps of design/019 that the
  main session has merged; your prompt names them and the base commit.
- `spinext/steps/o1.md`, "Rules (also for steps o2 and o3)", binds you
  with this worktree's path in place of its `cd`, and logs under `tr2/`
  in the scratchpad directory those rules name. Two differences, yours
  as the test agent: you add new test files, and you add the
  dependency line below; you still edit no existing test.
- You do not commit; the main session commits your work after checking
  it.
- Side-worktree environment, on every check and every cargo test:
  `SPINEXT_CORPUS=/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`,
  `SPINEXT_BENCH_SCENES=/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`,
  and `GPU_LOCK` as your prompt gives it. GPU tests run with
  `SPINEXT_REQUIRE_METAL=1`, under that lock, one command at a time
  (`check.sh` does both itself).
- Protected, never edited: `spinext/SPEC.md`, `spinext/COUNTERS.md`,
  `design/`, `plan/`, the testkit, fixtures, goldens, every existing
  test file (among them `spinext-metal/tests/gpu_bounded_loops.rs`),
  anything under `model/`, every kernel (`*.metal`). **No kernel is
  edited or run in a changed form by this step or its builder**;
  `spinext/steps/g3.md`, "Kernel safety", is the rule if you come to
  think one must be: stop and report instead.
- **Open points stop the work.** Where the design gives no name or no
  place for a thing, or contradicts the code you read, do not choose:
  list it (Part 1 says how) or stop and report.

## Check first (read-only)

- The crate `spinext-trace` and `spinext/TRACE.md` exist with t1's
  rows, and no test is ignored for `t1` or `t1b`.
- `spinext-metal/src/renderer.rs` has `take_flush_times` (design/019's
  f0). Note which of `early_flush` and `early_guard` (f2) it has.
- The cache key's `Hash::hash` in `spinext-timing/src/demo/frame.rs`
  carries `#[inline(always)]`: the replay at the end of `tr2.md`
  depends on it. Give the line in your report.

If one of these fails, stop: the base is wrong.

## Part 1: the site list (the design leaves it to you)

Section 5, "The renderer's sites", says the renderer's sites follow
its functions as design/019's steps leave them and that this step
fixes each from the code it is built on. The line numbers the design
gives are of another commit: find the functions by name.

For every path of section 5's table that is the renderer's (the batch
calls `rasterize_all`, `rasterize_placed_all`, `rasterize_checked_all`;
`flush` with `plan`, `write_tables`, `encode` and `chain` under it, and
`commit`; under the harness's `render_call`: `frame_tables`, `encode`
and `pass` under it, `commit`), fix and write down:

- the function and the statements the slice encloses (open and close),
  so that children nest inside parents and names are unique along a
  path;
- its arguments and where each value comes from, already computed by
  the code (`flush`: `fills`, `chains`, `early`, `items`, the values
  `FlushLog` gets; `write_tables`: `bytes`; `chain`: `fills`; each
  `commit`: `value`, the timeline value of the command buffer it
  commits; `passes`). Where the table does not say which slice of a
  row carries an argument, it goes on the renderer's slice whose
  function computes it; say which;
- that it is made once a call, a chain or a pass, never once a fill.

The rules for what the design does not settle:

- A function the design names that the base does not have (an early
  flush, if f2 is not merged) gets no site; list it.
- The design lists `InPlace::wait` among the renderer's functions and
  gives it no path of its own (`frame/wait` is the harness's, built in
  t1a). Give it no site; list it as open.
- A part of the flush or of the render call that the table does not
  name gets no site from you; if it looks as though it takes time,
  list it as a question with the function and line.
- If the code's shape cannot carry a path the table gives (a `flush`
  that is under neither a batch call nor `render_call`, a `commit`
  that is not a leaf), stop and report.

The list goes in your report and, as data, in the new test file of
Part 2 (the expected paths with their arguments). **You do not edit
`spinext/TRACE.md`**: t1's test holds the code's literals to it both
ways and would fail before the builder; the builder adds the rows, and
your test holds them to your list.

## Part 2: tests

`spinext-metal` gains a dependency on `spinext-trace` (section 1):
add that line to its `Cargo.toml` (`Cargo.lock`'s diff must be that
dependency line only; else stop). No source file of `spinext-metal` is
edited by you.

One new test executable in `spinext-metal/tests/` (section 9), Metal
required, through the renderer's public interface and its `testing`
hooks, on small scenes of your own (a few fills in one chain; enough
fills for two chains; a frame of one pass). Tests that start a session
take the recorder's test lock and assert only on the measuring
thread's track. Tag `#[ignore = "t2"]` only what fails today, and say
which pass today. From the row t2 of "Steps":

- with a session recording and without one: equal pixels, `FlushLog`,
  `FrameLog` and `KeyLog` (this passes today and must keep passing);
- a session with recording off, and no session: the renderer records
  nothing;
- the recorded paths on the measuring thread are exactly your list for
  the scene, each child inside its parent, `commit` slices leaves;
- `flush`'s `chains` equals `FlushLog`'s and the number of `chain`
  slices under it; `fills` equals the log's and the sum of the
  chains' `fills`; `early` and `items` equal the log's;
  `write_tables`'s `bytes` equals what the function returns; each
  `commit`'s `value` equals the timeline value the renderer reports
  for that command buffer (the render's through `InPlace::value`; a
  flush's through `take_flush_times`);
- counts independent of instances at equal chains: N fills and 4N
  fills in one chain record the same number of slices;
- `spinext/TRACE.md`'s rows for this crate equal your list, paths and
  arguments.

One new test file in `spinext-timing/tests/`, Metal required, tag
`t2`: on a traced `run` of the block t1's test executable uses, the
batch calls are children of `layer_commit`; every `flush` lies under a
batch call or under `render_call`; `render_call`'s children are your
list's; the slices a frame are at most 300 (section 6).

## Show that the tests bite

For at least three tests, a wrong value in the test's expected data or
a stand-in of your own (CPU side only; no renderer source is edited)
fails the test; restore each file exactly (`cp`, `touch`, `cmp`).

## Must pass

`spinext/scripts/check.sh fast OUT spinext-metal spinext-timing` with
the environment above and
`IGNORED="-p spinext-metal -p spinext-timing"`: fmt, clippy, android
and gpu 0; the ignored run fails only at your assertions, never from a
compile error, a poisoned lock or a timeout.

## Report

The site list (path, function, enclosed statements, arguments and
their sources); what the base lacks; every open point and question
with file and line; files added; tests by name, what each pins,
whether it passes today; the check's status lines and totals; seconds
added to the fast tier; the line of the `#[inline(always)]`.

## Added 2026-12-22 (after tr1; D-106)

- The branch holds t1a and t1b at `34cb92d`. Read the rulings at the
  end of `tr1.md` (both sets).
- The symbol check is as D-106 has it: both binaries built as one
  codegen unit a crate; lines are explained, not absent.
- One more test: `trace-diff --judged` refuses a comparison whose
  verdict is `traced`, with a message that says so.

## Rulings on the audit (main session, 2026-12-22; D-110)

1. The renderer's leaf is **`submit`**, under `flush` and `render_call`.
   `TRACE.md` and design/021's flows read `submit` for it.
2. You edit the three tests D-110 names, and nothing else in them:
   what they assert today, they assert of slices whose category is
   `timing`. In `a_traced_runs_files` the summary's line for a block is
   compared with the count of slices in its own file.
3. **New names**, all children of the function that runs them:
   `settle` (`settle_for_compaction`), `clear` (the queues' clearing
   after `encode_and_commit`), `place_items` (`place_items_from_bounds`
   and its candidates), `validate` (`validate_frame`). `write_tables`
   covers `write_flat_tables` too, `bytes` summed.
4. **Renderer slices directly under `frame`** (`render:glyph`,
   `churn:glyph`, `flush_no_wait`) get rows in `TRACE.md` under that
   parent; no `render_call` is added to those blocks.
5. Your readings are confirmed: `passes` on `render_call/encode`;
   `early` 0 or 1 a flush; `plan` covers `plan_flush` and `plan_flat`.
   `TRACE.md` says that `items` is 0 on a flat flush and that a chunked
   fill has no `submit` slice.
6. `trace-diff --judged` refuses a traced comparison: its test is still
   yours.

## Rulings on Part 2 (main session, 2026-12-22)

1. `validate` also covers `validate_render` in `render()`: confirmed.
2. `place_items` is one slice a render, the per-band calls inside it:
   confirmed.
3. `frame/rasterize_checked_all` gets no row: confirmed; no block
   makes that call outside the layer.
4. `render_call/flush/submit` keeps its row, and `TRACE.md` says that
   no block of the harness reaches it.
