# tr2: build step t2 of design/021 (CPU-side stage and batch slices in `spinext-metal`), and the replay

Design: `design/021-spinext-frame-tracing.md` (Approved, D-104). Read
it whole; this brief names its sections and does not restate them. You
are the builder. The test agent's work (`spinext/steps/tr2-t.md`) is
the commit your prompt names: read its tests and its report's site
list first; do not read the test agent's scratch directory. **No
behaviour changes: every pixel, every key and every log stays what it
is.**

## Where and under what rules

- Work **only in the worktree
  `/Users/josh/code/shapeland/.claude/worktrees/spinext-trace`** (branch
  `spinext-trace`; base: `spinext` holding t1a and t1b and the steps
  of design/019 your prompt names).
- `spinext/steps/o1.md`, "Rules (also for steps o2 and o3)", binds you
  with this worktree's path in place of its `cd`, and logs under `tr2/`
  in the scratchpad directory those rules name. **You do not commit.**
- Side-worktree environment, on every check, test and run:
  `SPINEXT_CORPUS=/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`,
  `SPINEXT_BENCH_SCENES=/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`,
  and `GPU_LOCK` as your prompt gives it. Anything that uses the GPU or
  times anything runs under that lock, one command at a time.
- Protected, never edited: `spinext/SPEC.md`, `spinext/COUNTERS.md`,
  `design/`, `plan/`, the testkit, fixtures, goldens, every existing
  test, anything under `model/`, every kernel (`*.metal`). **No kernel
  is edited, and none is run in a changed form**: this step is CPU
  code only. `spinext/steps/g3.md`, "Kernel safety", is the rule if
  you come to think a kernel must change: stop and report instead.
- **Open points stop the work.** Where the design or the site list is
  open, or contradicts the code or a test, stop and report with file
  and line: do not choose. The test agent's open points (a function
  with no path, a part of the flush with no name) get no site unless
  your prompt carries the main session's ruling.

## May change

- The source files of `spinext-metal/src/` that hold the functions of
  the site list (`renderer.rs`; another file only if a listed function
  lives there). Not `model/`, not a kernel, not the `testing` module's
  meaning.
- `spinext/TRACE.md`: the renderer's rows, equal to the site list.
- In the test files, only the lines `#[ignore = "t2"]` are removed.

## Build (row t2 of "Steps"; sections 1, 2, 5)

- One `scope!` or `span!` at each site of the list, enclosing the
  statements the list gives, named and nested as it says. `cat` is
  the crate.
- Arguments are values the code has already computed (the ones
  `FlushLog` gets, the bytes `write_tables` returns, a chain's fills,
  the committed command buffer's timeline value): a site adds no work
  when nothing records, and its arguments are evaluated only when
  recording (section 2). Where a value is known only after the slice
  opens, use the guard's `arg`.
- A site is made once a call, a chain or a pass, never once a fill
  (section 6: 300 slices a frame, a count that does not follow
  instances).
- Nothing in `Renderer`, `FlatRenderer` or `Intermediates` changes
  (section 1): tracing is not something a drop-in renderer implements.
- The renderer's GPU times stay what `testing` returns; the GPU
  tracks, the flows and the stage placement are t3's.
- No loop bound, index, clamp, buffer size, buffer write or encoding
  order changes: only guards are added around statements that exist.

## Mutations

Four, in your code (CPU side), each shown to fail a named test and
restored exactly (`cp`, `touch`, `cmp`): the `chain` slice opened
around the loop and not inside it; `flush`'s `chains` taken from the
wrong count; a slice made once a fill; a batch call's slice closed
before the flush it holds. If no test catches one, say so.

## Must pass

1. `spinext/scripts/check.sh fast OUT spinext-metal spinext-timing`
   with the environment above: every stage 0; no test ignored for
   `t2`; every test that passed before still passes, unedited.
2. **Symbols** (section 8; Predictions, "symbols"): build your tree
   (`cargo build --offline --release -p spinext-timing`) and run
   `spinext-timing symbol-diff BASE_BIN <your binary>`, where
   `BASE_BIN` is the base commit's binary, built by the main session,
   whose path your prompt gives (if it gives none, stop and ask). It
   must print nothing. A difference stops the step before any GPU
   time is spent on smoke runs: report the names.

## Smoke runs (not judged; the main session judges at a gate)

Under the lock, one at a time; the machine may be on battery: give
each run's `power_source` and `power_mode` from its `runs.tsv`. No
`compare`, no `--judged`.

**Slices a frame** (section 6): one traced `run` of
`bench:tiger-1280x800,bench:paris-1280x800,bench-second:tiger-1280x800,bench-second:paris-1280x800`,
then `trace-summary`: the slices a frame of every block, the largest
against 300 (prediction: 30 to 100). Every `bench` and `bench-second`
block is the gate's.

**The replay** (design, "The replay"; Predictions, three rows). It is
the first unit's acceptance; your run of it is the smoke, the gate's
is the one of record.

1. Binary A is your tree's release build, copied to your scratch
   directory. Binary B is the same tree with `#[inline(never)]` in
   place of `#[inline(always)]` on the cache key's `hash` in
   `spinext-timing/src/demo/frame.rs` (one line outside "May change",
   allowed as a mutation only): build, copy B to scratch, restore the
   file exactly (`cp`, `touch`, `cmp`), rebuild. Note the time when
   both binaries exist: the minutes count from here.
2. Three traced runs a side of `bench-second:paris-1280x800`,
   alternated, each side into its own directory; then
   `trace-diff --a A_DIR --b B_DIR`.
3. `symbol-diff A B`.
4. One sample of each binary on the block `trace-diff` names: start
   `run` on that block in the background with enough samples to last,
   and take `/usr/bin/sample PID 10 1` once its timed frames are
   running, by the method of `spinext/reports/paris-profile-2.md`
   (lines 33 to 38). The sampler's output stays in your scratch
   directory, is never copied into the tree, and nothing of it is
   quoted but the names of the workspace's own functions and their
   sample counts (D-41).
5. Note the time when you can name the function.

What each link must show:

| Link | Prediction | If not |
|---|---|---|
| `trace-diff` | the difference lies in `place_instances` and `commit`, their sum at least half the `frame_cpu` difference between the sides (from the runs' own `summary.tsv`; about 2.5 ms is expected); `render_call`, `wait` and `release` each rise by no more than a tenth of it (`wait` may fall: section 8, "Reading a result"); `commit`'s part is `layer_commit`'s self time, with none in the renderer's slices under it | report the rows and stop: the stage level did not find a known cause |
| `symbol-diff` | it lists the cache key's `hash` and nothing else | report the list and stop |
| the samples | B's holds that function with samples of its own; A's has no such function | report both and stop |
| time | under 20 minutes from two binaries to the function's name | 20 to 60: the prediction is false, report it; over 60: stop |

A link that fails is a result for the owner (design Q4), not something
to repair: do not move a site, rerun until it passes, or change a
threshold.

Left to the main session's gate: the replay on two committed builds
(`build-rev.sh` of the step's commit and of a scratch-branch commit
with the one-line patch, never merged), with a judged table of the two
and `trace-diff --judged` (the reproduction line must read
`reproduced`), on a quiet machine; the judged comparison of section 6
(`spinext` against this branch); `symbol-diff` on two `build-rev.sh`
binaries; the slices a frame of every block.

## Report

Open with: the function the replay named and its minutes; then the
replay's top rows, `symbol-diff A B`'s output and the two sample
counts, each against its prediction. Then: files with line counts; the
sites as built against the list (any difference is an open point);
the argument, in a paragraph, that no loop bound, index, buffer write
or encoding order changed; the check's status lines and totals;
`symbol-diff`'s output against the base; the slices a frame of each
block; each mutation, the test that caught it and the proof it is
restored; each run's power state; every open point, with file and
line.

## Added 2026-12-22 (after tr1; D-106)

- Both sets of rulings at the end of `tr1.md` hold. Base binary of the
  symbol check: `target/timing-bin/34cb92d-c1` in the `spinext`
  worktree; yours is built the same way (one codegen unit a crate).
- `trace-diff --judged` refuses a traced comparison (its test is the
  test step's).
- The replay also reports `crossing-back-out`: which slice now holds
  the rise that tr1 saw in `wait`.

- D-110 and the rulings at the end of `tr2-t.md` hold: the renderer's
  leaf is `submit`; the new names; the rows directly under `frame`.
- The site list is `spinext/steps/tr2-sites.md`; the rulings on it are
  at the end of `tr2-t.md` (both parts). The step's commit of tests is
  `df7ceea`; it changes no source, so the base binary stays
  `34cb92d-c1`.
- The timing tests that this step un-ignores add about 17 s to the
  fast tier: report the measured figure.
