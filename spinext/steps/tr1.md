# tr1: build steps t1a and t1b of design/021 (the recorder, `--trace`, the trace subcommands)

Design: `design/021-spinext-frame-tracing.md` (Approved, D-104). Read
it whole; this brief names its sections and does not restate them. You
are the builder. The test agent's work (`spinext/steps/tr1-t.md`) is
the commit your prompt names: read its tests, its skeletons' doc
comments and its report's "Fixed by the test step" first; do not read
the test agent's scratch directory. The design's steps are t1a and
t1b; these briefs are `tr1` because `spinext/steps/t1.md` is
design/009's.

## Where and under what rules

- Work **only in the worktree
  `/Users/josh/code/shapeland/.claude/worktrees/spinext-trace`** (branch
  `spinext-trace`, off `spinext` with the inlining fix `ab24a2c` in
  it). t1a and t1b are one branch, merged together.
- `spinext/steps/o1.md`, "Rules (also for steps o2 and o3)", binds you
  with this worktree's path in place of its `cd`, and logs under `tr1/`
  in the scratchpad directory those rules name. **You do not commit.**
- Side-worktree environment, on every check, test and run:
  `SPINEXT_CORPUS=/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`,
  `SPINEXT_BENCH_SCENES=/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`,
  and `GPU_LOCK` as your prompt gives it. Anything that uses the GPU or
  times anything runs under that lock, one command at a time.
- Protected, never edited: `spinext/SPEC.md`, `spinext/COUNTERS.md`,
  `design/`, `plan/`, the testkit, fixtures, goldens, every existing
  test, anything under `model/`, every kernel (`*.metal`).
- **Open points stop the work.** Where the design is open, or
  contradicts the code or a test, stop and report with file and line:
  do not choose. A test you believe wrong is left as it is and
  reported.

## May change

- `spinext/crates/spinext-trace/src/` (bodies of the skeleton).
- In `spinext/crates/spinext-timing/src/`: the skeleton's new files;
  the command line; `run.rs` (options, the flag `traced`, the item
  `trace`, the directory refusal); `compare.rs` (the refusal, then the
  verdict); `workloads/host.rs` (the session, recording around each
  timed frame, the drain and the write, the root `frame`);
  `workloads/bench_blocks.rs` (`timed_frame`'s stages); `demo/frame.rs`
  (the builder's slices and the counters).
- `spinext/TRACE.md` (a row changed against the test agent's is
  reported with its reason; design Q8).
- `.gitignore`: the line `*.trace.json` (section 7).
- `spinext/scripts/check.sh`: the one word `spinext-trace` in
  `ANDROID_DEFAULT` (section 1).
- In the test files, only the lines `#[ignore = "t1"]` and
  `#[ignore = "t1b"]` are removed.

Nothing in `spinext-metal`, `spinext-simd`, `spinext-retain`,
`spinext-core`, `spinext-cpu`: their sites are later steps', and
`spinext-core` and `spinext-retain` get none (section 1). The GPU
tracks, the stage placement, the flows and reading `InPlace::value`
are t3's.

## Build, t1a (row t1a of "Steps")

- **The recorder** (sections 2 and 3): a site not recording is one
  relaxed load of a static and a branch, and its arguments are
  evaluated only when recording; a guard reads the clock when made and
  when dropped and writes one complete slice to its thread's buffer of
  fixed capacity; a full buffer drops and counts; `Session::start`
  registers the calling thread and touches its whole buffer; no
  allocation while recording; one session a process; `clock::now` is
  `std::time::Instant` and the only place a platform could differ. The
  crate holds no platform code and builds for
  `aarch64-linux-android`.
- **The harness's session** (section 3): recording on around each
  timed frame only; the drain after each block's last probe; the clock
  bracket (eight reads, the tightest) and `clock_slack_ns`.
- **The file** (section 4): Chrome JSON in the object form, strict, one
  event a line, written by hand; read back with `serde_json`.
  `--trace` writes `DIR/run-N.trace.json`; `--trace-discard` records
  and drains and writes nothing; `--trace-events N` sets the capacity
  (default 2^18 a thread).
- **Sites** (section 5's table, the rows in `TRACE.md`): the root
  `frame`; `timed_frame`'s stages; the builder's slices, with
  `layer_commit` around the layer's `commit` or `commit_flat` and
  `release_due` around the commit closure's other renderer calls; the
  three counters, once a frame. A stage slice with `items`, never a
  slice an instance. Arguments are values the code already has: a site
  adds no work when nothing records.
- **Judged timing stays clean** (section 7): the flag and the item;
  the directory refusal; `compare` refuses a traced side with a
  message naming the flag (three lines; t1b replaces it; no test pins
  it, so quote its code in your report).
- **`trace-summary`** and **`symbol-diff`** (section 8).

The sites in `full()` are in the function that monomorphizes the
layer's map lookups (design, "Context"): keep each site a `scope!` or
`span!` at a stage boundary, outside every per-instance loop body.

**Checkpoint.** Remove the `#[ignore = "t1"]` lines and run the Must
pass below (the `t1b` tests stay ignored) before starting t1b. Note
the result for your report.

## Build, t1b (row t1b of "Steps")

- **`trace-diff`** with the reproduction line (section 8).
- **The verdict `traced`** in place of the refusal (section 7): first
  in design/009's order, before `probe`; the header item and the
  counts line's `, traced N` only when N is over 0, so that an untraced
  comparison's file and lines are byte for byte today's.
- **`trace-cost`** (section 6), and its two figures in
  `trace-summary`'s header.

## Mutations

Each of these, from the design's list, is made in your code (CPU side),
shown to fail a named test, and restored exactly (`cp`, `touch`,
`cmp`):

1. a child's time added to its parent's self time;
2. H taken as the bracket's later read plus its width;
3. the sign of `g * 10^9 - H` in the mapping;
4. a traced run without its flag;
5. a mixed directory accepted;
6. a full buffer that drops without counting;
7. a verdict left `established` on a traced side.

If no test catches one, say so: that is a finding for the test agent,
not something you fix by writing a test.

## Must pass

1. `spinext/scripts/check.sh fast OUT spinext-trace spinext-timing`
   with the environment above: every stage 0; no test ignored for `t1`
   or `t1b`; every test that passed before still passes, unedited.
2. `cargo build --offline` succeeds, and `Cargo.lock`'s diff against
   the base is the new path package and its dependency lines only.
3. **Symbols** (section 8; Predictions, "symbols"): build your tree
   (`cargo build --offline --release -p spinext-timing`) and run
   `spinext-timing symbol-diff BASE_BIN <your binary>`, where
   `BASE_BIN` is the base
   commit's binary, built by the main session, whose path your prompt
   gives (if it gives none, stop and ask). It must print nothing. A
   difference stops the step: report the names and what you think
   moved them; do not rearrange code until it passes without saying
   so.
4. `git check-ignore` accepts a `*.trace.json` name.

## Smoke runs (not judged; the main session judges at a gate)

Under the lock, one at a time; the machine may be on battery: give
each run's `power_source` and `power_mode` from its `runs.tsv`.

- One traced `run` of `bench-second:tiger-1280x800` and of
  `bench-second:paris-1280x800`, then `trace-summary`: the slices a
  frame of each block and the list of paths (budget: 300; prediction:
  30 to 100).
- `trace-cost`, three times: its two figures against 100 ns and 3 ns
  (section 6). Over either is a missed budget: report it with what in
  the recorder costs it, and stop; a per-platform clock read is the
  owner's decision (section 3).
- **The replay's traces at the stage level** (design, "The replay";
  Predictions, "the replay, slices"). Binary A is your tree's release
  build. Binary B is the same tree with `#[inline(never)]` in place of
  `#[inline(always)]` on the cache key's `hash` in
  `spinext-timing/src/demo/frame.rs`: one line, built, the binary
  copied to your scratch directory, the file restored exactly (`cp`,
  `touch`, `cmp`) and A rebuilt. Three traced runs a side of
  `bench-second:paris-1280x800`, alternated, each side into its own
  directory; then `trace-diff --a A_DIR --b B_DIR`. Report its top
  rows and the `frame_cpu` difference from the runs' own `summary.tsv`
  against the prediction: the difference lies in `place_instances` and
  `commit`, their sum at least half the `frame_cpu` difference;
  `render_call`, `wait` and `release` each rise by no more than a
  tenth of it (`wait` may fall). If it does not hold, report the
  figures and stop: do not move sites to make it hold.

No `compare`, no judged measurement, no `--judged`: the judged
comparison of section 6 (`spinext` before t1a against this branch
after t1b), `symbol-diff` on two `build-rev.sh` binaries, and the
replay with a judged table are the main session's gate.

## Report

Open with: `trace-cost`'s two figures against 100 and 3 ns; the slices
a frame and the list of paths; the replay's top rows. Then: files with
line counts; the checkpoint's and the final check's status lines and
totals; `symbol-diff`'s output; `Cargo.lock`'s diff; the refusal's
code as built at the checkpoint; each mutation, the test that caught
it and the proof it is restored; each smoke run's power state; every
open point, with file and line.

## Rulings at the t1a checkpoint (main session, 2026-12-22; D-106)

1. **The symbol check** (approved by the owner): both binaries are
   built as one codegen unit a crate
   (`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`, a target directory of its
   own). The base is `target/timing-bin/efd05ef-c1` of the `spinext`
   worktree, built by the changed `build-rev.sh`; it exists when the
   main session says so. The diff need not be empty: every line outside
   `spinext_timing::trace::` and the recorder crate is explained in the
   report by what put it there (a site, the harness code, a constant).
   `build_second` going out of line for the three renderers: say which
   scope does it; keep it if the function is called once a frame. A
   line in a renderer crate, or a function called for every instance,
   that you cannot explain is a stop.
2. **`TRACE_EVENTS` is 2^16** (approved). The main session changed the
   assertion in `trace/tests/commands.rs` to match; you change the
   constant and what the docs say. The design's 64 bytes an event is
   not met and need not be: give the size (248 bytes) in `TRACE.md`.
3. **`shift` and `full` both recorded** on a move whose offset leaves
   its range: accepted, with your change to `TRACE.md`.
4. **`flush_no_wait` without a slice** counts as `frame`'s own time:
   accepted for t1; `TRACE.md` says so. t2 places the renderer's
   slices.
5. **Traced rows are left out of `compare`'s interval lines**: do it in
   t1b, with no change to an untraced comparison's output.
6. The refusal in `compare.rs` is accepted as built.
7. The directory check's error names the directory again.
8. The replay and every smoke binary of t1b are built as one codegen
   unit too, both sides alike.

## Rulings at the end of tr1 (main session, 2026-12-22)

1. **The replay's prediction binds the block the design names**, the
   zoom of `bench-second:paris-1280x800`; it holds there. On
   `crossing-back-out` `wait` rose by 36% of the `frame_cpu`
   difference. That is reported, not explained, and t2's replay looks
   at that block again. No site was moved.
2. Where the two sides' ranges overlap, three runs a side place
   nothing; the report says so.
3. `trace-diff --judged` refuses a comparison that is itself traced:
   built in tr2, with its test.
4. `trace-cost`'s own buffer of 10^6 events (about 248 MB for a moment)
   is accepted.
