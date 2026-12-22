# tr1-t: tests and skeletons for steps t1a and t1b of design/021 (the recorder, `--trace`, the trace subcommands)

Design: `design/021-spinext-frame-tracing.md` (Approved, D-104). Read
it whole before anything else; this brief names its sections and does
not restate them. You are the test agent (D-19): skeletons and tests; a
different agent builds (`spinext/steps/tr1.md`). The design's steps are
named t1a and t1b; these briefs are `tr1` because `spinext/steps/t1.md`
is design/009's.

## Where and under what rules

- Work **only in the worktree
  `/Users/josh/code/shapeland/.claude/worktrees/spinext-trace`** (branch
  `spinext-trace`, off `spinext`). t1a and t1b are one branch, merged
  together (design, "Steps", Bases).
- `spinext/steps/o1.md`, "Rules (also for steps o2 and o3)", binds you
  with this worktree's path in place of its `cd`, and logs under `tr1/`
  in the scratchpad directory those rules name. Two differences, yours
  as the test agent: you add new test files and new source files with
  skeletons; you still edit no existing test and no existing test
  module.
- You do not commit; the main session commits your work after checking
  it.
- Side-worktree environment, on every check and every cargo test:
  `SPINEXT_CORPUS=/Users/josh/code/shapeland/.claude/worktrees/spinext/spinext/corpus`,
  `SPINEXT_BENCH_SCENES=/Users/josh/code/shapeland/.claude/worktrees/spinext/target/bench-scenes`,
  and `GPU_LOCK` as your prompt gives it. Anything that uses the GPU or
  times anything runs under that lock, one command at a time
  (`check.sh` takes it itself).
- Protected, never edited: `spinext/SPEC.md`, `spinext/COUNTERS.md`,
  `design/`, `plan/`, the testkit, fixtures, goldens, every existing
  test file (among them `spinext-metal/tests/gpu_bounded_loops.rs` and
  `spinext-timing/tests/compare.rs`), anything under `model/`, every
  kernel (`*.metal`). No kernel is touched by this step.
- **Open points stop the work.** Where the design gives no name for a
  thing a test needs (an option, a subcommand, a slice, a row, a flag),
  or contradicts the code you read, stop and report it: do not choose.
  The one exception is under "What you may fix" below.

## Check first (read-only)

- `git merge-base --is-ancestor ab24a2c HEAD` exits 0, and the cache
  key's `Hash::hash` in `spinext-timing/src/demo/frame.rs` carries
  `#[inline(always)]`. If not, stop: the base is wrong (design, "Steps",
  Bases).

## Skeletons

Bodies are `todo!()`, or return a harmless value where a `todo!()`
would break a test that passes today. Every existing test passes
unedited after your step.

1. The crate `spinext/crates/spinext-trace` (design sections 1 and 2):
   no dependency, `std` only, no Spinext type, no platform code; the
   workspace's package settings as the other Spinext crates use them; a
   line for it among the workspace dependencies in the root
   `Cargo.toml`. Its public surface is section 2's code block exactly:
   the macros `scope!` and `span!` (the guard `span!` returns has
   `arg`, at most four arguments, integers, floats or static strings),
   `clock::now`, `track_slice`, `counter`, `Session` with `start`,
   `record`, `name_thread`, `drain`, and the types `Track`, `Value`,
   `Busy`, `Drained`.
2. In `spinext-timing`: a dependency on `spinext-trace` and on
   `serde_json` (section 4; both must resolve `--offline`, and
   `Cargo.lock`'s diff must be the new path package and dependency
   lines only: if anything else changes, stop). Options of `run`:
   `--trace`, `--trace-discard`, `--trace-events N` (sections 3, 7, 8).
   Subcommands, with the arguments of section 8's block:
   `trace-summary`, `trace-diff`, `symbol-diff`, `trace-cost`. Pure
   functions behind them in new source files, so that tests need no
   process: the writer and the reader of the file (section 4), the
   clock bracket and the mapping (section 3, "The mapping"), the
   summary and the diff of traces (section 8), the diff of two symbol
   lists (section 8, `symbol-diff`), the scan of macro literals against
   `TRACE.md` (section 5, "Names"). The verdict `traced` (section 7).
3. `spinext/TRACE.md`: the file section 5 calls for, holding the rows
   of section 5's table that t1a builds, each with its crate (`cat`),
   path and arguments: the root `frame`; `timed_frame`'s stages
   (`build`, `render_call`, `wait`, `release`); the builder's paths
   under `frame/build/` (`shift`; `full` with `resolve`,
   `place_instances`, `place_groups`, `commit`, `assemble`; `commit`
   with `layer_commit` and `release_due`); the three counters. Not the
   renderer's rows (t2) and not the GPU tracks (t3).

### What you may fix, and must list

The design names these and does not spell them out. Fix the smallest
shape your tests need, say it in the skeleton's doc comment, and list
each under "Fixed by the test step" in your report:

- the fields of `Drained`, `Track`, `Value`, `Busy` and of the guard;
- the name of the recorder's test lock (section 3, "One session a
  process"; hidden from docs; it must survive a panic of a test that
  holds it, since your ignored tests panic at `todo!()`);
- module and file names; the columns of `trace-summary`'s and
  `trace-diff`'s tables beyond the ones section 8 names; the format of
  `TRACE.md`;
- how `symbol-diff` reads names "demangled" and "hashes removed"
  (section 8): no demangler is in `Cargo.lock`, and none may be added.
  Run `nm` (read-only) on a release `spinext-timing` binary that
  already exists under the main worktree's `target/` to see the
  mangling this toolchain emits, and state the rule on the mangled
  names (which part is a path component, which is the hash). If the
  comparison cannot be made without a demangler, stop and report.

## Tests

Tag every test that cannot pass before the builder: `#[ignore = "t1"]`
for t1a's, `#[ignore = "t1b"]` for t1b's. Say which pass today. Tests
are deterministic except where they read a clock, and those assert
order and loose bounds only. No test opens a window. Tests that start a
session take the recorder's test lock and assert only on tracks of
threads they named.

### A. `spinext-trace`: one new test executable (section 9)

Tag `t1`. From the row t1a of "Steps" and sections 2, 3, 6:

- slices nest by guard order: `scope!` and `span!` nested three deep;
  each child's interval inside its parent's; a later `arg` is on the
  slice; a fifth argument is refused as the skeleton's doc says;
- two threads, two tracks: a thread named through `name_thread` has
  its own track with that name; one that records without it is
  `thread-N` and its first event is a slice `register`;
- no session, and a session with recording off: no event and no
  allocation; an argument expression with a side effect is not
  evaluated (section 2, conclusion);
- recording on: no allocation in 10^4 slices on the measuring thread
  (a counting allocator as this executable's global allocator,
  counting only while a thread-local switch is on), and under 1 µs a
  slice as a loose bound (section 6, "A recorded slice");
- a full buffer drops and counts: a session of 8 events a thread, 20
  slices, 8 drained, 12 dropped (section 3, "Events");
- `Session::start` is `Err` while another session lives (section 3);
- `clock::now` never goes back, and a slice's start and end lie
  between two reads of it taken around the slice;
- `track_slice` and `counter` come out of `drain` as given.

### B. `spinext-timing`: unit tests in the new source files

Tag `t1` unless marked.

- **Writer** (section 4): the output parses as strict JSON
  (`serde_json`); the object form; one event a line; `X`, `M` and `C`
  events; a block is a process with its ordinal as `pid` and its name
  as `process_name`; the measuring thread is `tid` 1, named `measure`;
  `ts` and `dur` in microseconds with three decimals; `cat` is the
  crate; the `metadata` object holds the format version, the build,
  the level, `clock_slack_ns`, the dropped count and the run's
  `params`. Section 7, D-41: every string in the file is one the test
  gave the writer (no path, host, user or date).
- **Reader**: a written trace reads back equal to the nanosecond (row
  t1a).
- **The mapping** (section 3): of eight hand-made triples the tightest
  bracket is kept; H is its midpoint through the timebase;
  `clock_slack_ns` is its width; a recorded event's host time lies
  between two `now_ticks()` reads taken around it; on a real session
  `clock_slack_ns` is at most 5 µs; a GPU time `g` maps to
  `c + g * 10^9 - H`.
- **`trace-summary`** (section 8) on hand-made traces: a row per
  block, track and path; frames; slices a frame; inclusive and self
  time as medians over frames; `items` and nanoseconds an item; self
  time is the duration less the children's; with `--out`, the header
  records the SHA-256 and size of each trace and no path (section 7).
  Tag `t1b`: the header carries `trace-cost`'s two figures.
- **`symbol-diff`** (section 8) on two hand-made symbol lists: only
  names that contain a workspace crate's name count, a generic of
  another crate instantiated with a workspace type among them;
  `spinext_trace::` names do not; hashes are removed, so two lists
  that differ only in hashes give nothing; the names in one list and
  not the other are printed, each side marked; names only.
- **`TRACE.md`** (section 5, "Names"): the literals of every `scope!`
  and `span!` in the sources of the crates that depend on
  `spinext-trace`, scanned from the source text, equal `TRACE.md`'s
  names for that crate, both ways; names are lower-case and unique
  along a path. Written so that a crate with no site and no row
  passes.
- **`trace-diff`**, tag `t1b` (section 8) on hand-made traces: rows
  joined by block, track and path; each side's self time, the
  difference, the ratio, the difference an item; largest difference
  first; several runs a side are medians of run medians; where the
  leading difference lies in a slice with `items`, the block to sample
  and the `symbol-diff` command are printed. The reproduction line:
  with `--judged` and three traced runs a side, the `frame_cpu`
  difference comes from the traced runs' own `summary.tsv`, is set
  beside the judged table's with the traced runs' range, and reads
  `reproduced` at half the judged difference or more and
  `not reproduced` below; with two runs a side no line is printed; the
  root's `host_cpu_us` is never used. With `--out`, the header records
  the SHA-256 and size of the traces and of the judged table, no path.
- **The verdict `traced`**, tag `t1b` (section 7), in a new test file
  (`tests/compare.rs` is not edited; read how it builds its inputs): a
  side with any traced run gives every row the verdict `traced`, with
  figures, ratio and interval as usual; `traced` wins over `probe` and
  `paced`; the header gains the item `traced`; the counts line ends
  `, traced N`. An untraced comparison's file and lines are today's:
  say which existing tests pin that (they must pass unedited before
  and after).
- **`trace-cost`**, tag `t1b` (section 6): it prints two figures,
  nanoseconds a recorded slice and nanoseconds a site not recording
  (10^6 sites, median of 5), each finite and positive; the test bounds
  only 1 µs a slice.

t1a builds `compare` refusing a traced side, and t1b replaces the
refusal with the verdict on the same branch: no test pins the refusal.

### C. `spinext-timing`: one new test executable, Metal required (section 9)

Tag `t1`. A traced `run` of the cheapest block that goes through
`timed_frame` on the Glyph scene, 2 samples (read `run.rs`'s module
docs for the unit syntax; if no such block exists, stop and report):

- `DIR/run-N.trace.json` is written beside the run's samples and reads
  back; the run's own check of its pixels against the reference passes
  (row t1a, "pixels equal the reference's");
- 2 `frame` slices on `measure`, with `sample`, `host_wall_us`,
  `host_cpu_us`; under each, every stage once (`build`, `render_call`,
  `wait`, `release`); every child inside its parent; no slice outside a
  `frame` (section 3, "Recording": warm-up, set-up and probes record
  nothing);
- the builder's paths and arguments as `TRACE.md` lists them (section
  5): `full` with `instances`, `culled`, `clipped`; `commit` with
  `prepared`, `segments`, `placed`, `uploaded`; `layer_commit` and
  `release_due` under `commit`; each loop's `items`; `shift` on a
  frame that shifts, if the block has one;
- the three counters once a frame;
- `runs.tsv`: the flag `traced`, the item `trace` with `events`,
  `dropped`, the file's bytes and SHA-256, and no path; with
  `--trace-discard` the flag, the item without bytes and SHA-256, and
  no file; a run with neither option has neither flag nor item
  (section 7);
- `run` refuses an output directory whose earlier runs differ from it
  in the flag, both ways (section 7, "Directories");
- equal slice counts for N and 4N instances (section 6, "Slices a
  frame"): through the demo's frame builder on a scene of your own
  with N and 4N instances of one path, wherever the builder is
  reachable; if only inside the crate, in a new test module file of
  its own.

## Show that the tests bite

For at least four tests, a wrong stand-in in your skeleton (CPU side
only) fails the test; restore each file exactly (`cp`, `touch`, `cmp`).

## Must pass

`spinext/scripts/check.sh fast OUT spinext-trace spinext-timing` with
the environment above and
`IGNORED="-p spinext-trace -p spinext-timing"`: fmt, clippy, android,
test and gpu 0; the ignored run fails only at your `todo!()`s or
assertions, never from a compile error, a poisoned lock or a timeout.
`cargo build --offline` succeeds.

## Report

Files added and the skeleton's signatures; "Fixed by the test step",
each item with its reason; tests by name, what each pins, its section,
its tag, and whether it passes today; the check's status lines and
totals; seconds added to the fast tier; the stand-ins shown to fail;
`Cargo.lock`'s diff; every point where the design was open or
contradicted the code, with file and line.

## Rulings (main session, 2026-12-22)

The test agent stopped at section C: no timing block runs `timed_frame`
on the Glyph scene. Rulings, for it and for tr1's builder:

1. **Section C is two tests.** A test module inside `spinext-timing`
   drives `timed_frame` on the Glyph scene (second preparation, two
   samples, pixels against `cpu`) for the slices, paths, arguments and
   counters. A child `run --blocks render:glyph --samples 2 --trace`
   covers the files, `runs.tsv` and the directory refusal. No new timing
   unit or scene file.
2. **`items`.** None on `wait`, which has no loop; the count of stale
   things released on `release`; instances on `shift`. Section 5's table
   lists `items` for `wait` and `release` in one row; `wait` is the one
   departure, to be told to the owner.
3. **The traced runs' range** is smallest to largest of the run medians,
   as the word says. The difference comes from `summary.tsv` (section 8);
   the range comes from the run medians in the `samples.tsv` beside it.
   Without that file the line says the range is not available. Quartiles
   are not printed as a range.
4. **Largest difference first** is by magnitude; the sign is printed.
5. Accepted: `cat` is the crate's name less `spinext-`; `pid` is 1; a
   path absent from a frame counts as 0 in medians; `placed`, `uploaded`
   and the flat counters are 0 under the first preparation.
6. Not pinned by a test: the size of an event in memory. The builder
   reports it if 64 bytes do not hold the design's arguments.
7. `--trace-discard` goes through `--b-arg`, as `compare` parses today.
8. **The seconds of `gpu_trace`**: accepted at about 10 s. One child run
   of `render:glyph` alone takes 8 to 11 s, nearly all of it the
   harness's own set-up and probes, so the test's three runs side by
   side cost no more than one. Design/021 section 9 estimated 2 s.
