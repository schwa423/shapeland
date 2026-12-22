# Review of design/021 (nested-slice tracing of the Spinext frame loop)

Reviewed: `design/021-spinext-frame-tracing.md` at `f935019` (Status: Draft, 602 lines),
against the code at `f92bef3` (branch `spinext`), `spinext-019` where named, OQ-20, the
decisions it cites, `spinext/reports/data/f0-bench/compare.tsv` and Perfetto's public pages
and importer source. Read only: no cargo, no test, no GPU, nothing built.
Marks: [R] read at the place cited; [I] inferred here; [W] fetched 2026-12-22, URL given;
[mem] from memory.

**State of this review: interrupted (the app restarts). Items 1 to 6 of the brief are
done in substance; items 7 to 9 are partly done. See "Not yet checked" at the end.**

## (a) Verdict

**Ready after listed fixes (9 must-fix so far).** The structure holds: a recorder with no
dependency, stage sites in the two crates that are neither core-portable nor pure logic,
item sites by feature, traced runs flagged and never judged, no download. Nearly every
code citation is right. The faults are in what the design claims for its own purpose (the
motivating case lands in two paths, not one, and t1 alone cannot clear the renderer; no
step tests that the tool finds a known difference; the design's own risk to code
generation has no cheap detector) and in the flows, which as written would not bind.

## (b) Must fix

### M1. The motivating case: half the added time is under `commit`, and t1 alone does not clear the renderer

Evidence. Section 8 (lines 400-410): t1 "would have shown the rise inside
`place_instances` ... and so cleared the renderer and the release". The key's hash is
called four times a key on a frame that re-rasterizes, by the layer's code [R,
`spinext-retain/src/layer.rs`]:
- in the request (the placement loops): `self.index.entry(key)` (331, 550) and
  `self.held.get(&key)` (334, 553);
- in `finish`, called by `commit` and `commit_flat`: `kept.insert(key, held)` (418) and
  `held.contains_key(k)` over every old key (425).

So about half the rise is in `frame/build/full/commit`. At t1 that slice has no children
(the renderer's slices are t2's), and the closure it covers also holds `upload_checked`,
`rasterize_all`, `rasterize_checked_all` or `rasterize_placed_all`, `take_retired` and
`release_due_flat` (`demo/frame.rs` 690-720; `layer.rs` 630-727). Two traces of `990004b`
and `ba1dbe9` at t1 would have shown, on `bench-second` Paris 1280 zoom (+1,763 µs of
`prepare_wall`, +1,834 µs of `frame_cpu`, `f0-bench/compare.tsv` [R]): about +0.9 ms in
`place_instances` and about +0.9 ms in `commit` [I: an even split of four calls], nothing
in `render_call`, `wait`, `release`. A reader would have suspected the renderer's queueing
for the second half, which is what f0 changed. The conclusion "not the renderer" is right
only with t2, where `commit`'s self time is the layer's. Section 8's own reading rule ("a
difference spread evenly over paths names no stage") would also have read this result as
naming nothing, when two paths that share only the layer's maps is the finding.

Fix. Restate section 8 and the Context's "stage slices would have named the loop": t1
shows the rise in two paths and clears `render_call`, `wait` and `release`; t1 with t2
puts it in the placement loop and in the layer's part of `commit`, which share the map
lookups; the item level (t4) is expected to show `request` and the layer's commit loop.
Either give `commit` a t1-level split that needs no site in `spinext-retain` (not possible
for `finish` as the code stands), or say t1 and t2 together are the first useful unit.
Add to "Reading a result": several paths that share one callee is a finding.

### M2. No step tests that the tool finds a known difference

Evidence. The Predictions table tests costs, counts and the clock; none tests the Goal
("this row moved between two builds: where"). For the real pair the design says the sites
are "a patch onto each side, not tried" (line 409), and patching sites into `full()` may
itself move the inlining on either side. A deterministic replay exists: the fix on
`spinext-inl` (`ab24a2c`, `#[inline(always)]` on `<Key as Hash>::hash`) against the same
tree with `#[inline(never)]` on it is two binaries with one known cause, about 2.5 ms on
`bench-second` Paris 1280 zoom (`spinext/PROGRESS.md`, 2026-12-22 07:51).

Fix. A Run in t1 (and again after t2, and at the item level in t4): build the two
binaries, one traced run a side of the Paris zoom unit, `trace-diff`. Predictions with
refuting figures: stage level, the difference lies in `place_instances` and `commit`
(after t2: `commit`'s self time) and their sum is at least half the `frame_cpu`
difference; item level, `request` and the layer's commit loop carry it, or the
reproduction line says the item build does not reproduce. Record the minutes from two
binaries to the answer; the bar is the bisection's hour. A design that fails this replay
stops for the owner.

### M3. The design's own risk to code generation has no cheap detector, and t1's base holds the unstable hash

Evidence.
- Q3 (line 526) calls it "a one-time risk to code generation, checked by a judged
  comparison at t1 and t2". The comparison is hours of GPU, sees only a row established
  slower (band 0.98 to 1.02, 16 runs), and a guard with a `Drop` in `full()` changes that
  function's size and unwind paths. It is not one-time: every site added, moved or
  renamed later is a change to hot code.
- t1 puts sites in `demo/frame.rs` `full()` (916-1246), the function that monomorphizes
  `Layer<Key, Held>`'s lookups beside `Key::hash` (270-279), where the flip happened.
- `spinext` at `f92bef3` does not hold the fix: `ab24a2c` is on `spinext-inl` and
  `spinext-019` only (`git merge-base --is-ancestor ab24a2c spinext`: no) [R]. A t1
  branched off today's `spinext` has a before/after comparison exposed to the known flip
  in either direction.
- The check that found the cause, the symbols, is deferred to OQ-49.

Fix. (1) t1 and t2 are built on a `spinext` that holds `ab24a2c`. (2) Must pass of t1 and
t2 gains a symbol check, seconds and no GPU: the functions of the workspace's crates that
are out of line in the before binary and not the after one, and the reverse (`nm` on the
two `build-rev.sh` binaries, names less their hashes); any difference other than the new
tracing functions is listed in the step's report, and one on the frame path stops the
step before the judged comparison is run. (3) Q3's text says "at every change of a site",
not "one-time". (4) Put to the owner whether that symbol diff is a subcommand of this
design (see (e)).

### M4. Flows as written would not bind, and would collide across blocks

Evidence, from Perfetto's importer [W:
https://raw.githubusercontent.com/google/perfetto/main/src/trace_processor/importers/json/json_trace_parser.cc,
.../importers/common/flow_tracker.cc]:
- A v1 flow (`s`, `t`, `f`) is keyed by `GetFlowIdForV1Event(id, cat, name)`. The pid is
  not in the key. The design's `cat` "is the crate" (line 290): the `s` is recorded in
  `spinext-metal`, the `f` is written by the harness, so the two ends differ in `cat` and
  do not join.
- A block is a `pid` and the id is the buffer's timeline value. Each block draws with a
  renderer of its own ("the block's renderer", `bench_blocks.rs` 30) [I: not traced to
  the constructor], whose timeline starts again, so the same id recurs in every block:
  `flow_duplicate_id`, or an arrow from one block to another.
- `s` binds to the topmost open slice of its track at its time (none: the stat
  `flow_no_enclosing_slice`, the flow dropped). `f` without `"bp":"e"` is deferred and
  bound to a later slice of its track, not the enclosing one, as the design's [mem] has
  it; with `"bp":"e"` it binds to the open slice. An `f` "at the start of its GPU slice"
  (line 251) has the slice's own timestamp, so which it binds to depends on event order.
- `pub fn flow(id, end)` records "at the current time on this thread" (line 160): it
  cannot place the `f` on a GPU track at `gpu_start`.
- `RenderTimes` has no value (`renderer.rs` 5030-5053: `gpu_seconds`, `gpu_start`,
  `gpu_end`, `in_place`, `keys`, `marks`; the same on `spinext-019`) [R], though section
  5's table gives `frame_cb` the arguments "`value`, `keys` (`RenderTimes`)". The value
  exists on the CPU side where the design needs it: `issue` (3001-3004, `timeline.commit`),
  `committed` (2343-2347) for a flush's own buffer, `InPlace::value` (993). The harness
  can pair `token.value()` with the frame's one `RenderTimes` (`render_measures` insists
  on one, `stages.rs` 284-287), but `timed_frame` drops the token (523) before it reads
  the times, and `plain_measures` sums any number of entries (308-315).

Fix. Flow events carry one fixed `cat` and `name` on both ends; `id` = block ordinal ×
2^32 + value; the `f` is written by the writer from a GPU slice's `value` argument, with
`"bp":"e"`, at a time strictly inside the slice (its midpoint); the `s` inside the open
`commit` slice. State the pairing rule (one `RenderTimes` a timed frame, value from the
token; a frame with no damaged tile has no buffer and no flow, since `InPlace::value`
then returns an earlier buffer's value, 986-993). t3's Must pass: with Q5 (a), the
`stats` rows `flow_no_enclosing_slice`, `flow_duplicate_id`, `flow_end_without_start`,
`slice_spill_overlapping_complete_event` and `json_parser_failure` are 0 on a traced
block and `flow` has a row a commit; without Q5 (a), say that flows are unverified until
the owner looks.

### M5. Stage slices: the placement rule is underdetermined, and wrong for a render of several passes

Evidence.
- Section 3 (lines 214-218) gives each stage "its rows'" duration and puts "the last
  marker's end" at `gpu_end`. It does not say where the other three start. Stage i runs
  between marker i's end and marker i+1's start (`renderer.rs` 5002-5007); the markers
  themselves take time, so stages laid end to end are misplaced by the markers'
  durations. t3's Must pass (line 443) pins only durations and the last end.
- "Whether the time outside the markers is before or after them is not known": the
  committed data bounds it. `bench/paris-1280x800/zoom ... sampled`: `gpu_cb` 16,001 µs,
  `span` 15,994 µs, `cb_outside_span` 6.7 µs, `tick_ratio` 1.0; the Tiger move frame's
  `cb_outside_span` is 0.00004 µs (`f0-bench/compare.tsv`) [R]. The error of the anchor
  is at most `cb_outside_span`, a row the block already reports.
- The markers are of the render's first pass only (`renderer.rs` 5080-5084). A render
  cut into bands has later passes after the last marker; anchoring that marker's end at
  `gpu_end` then misplaces all four by the later passes' time.
- If `span` exceeds the buffer's time (`tick_ratio` over 1), the first stage starts
  before `gpu_start`, outside its `frame_cb`.

Fix. Stage i is placed by its own markers' ticks: start = `gpu_end` less (last marker's
end less marker i's end), in ns. Each stage slice carries `cb_outside_span_us` (its
position's bound). Stage slices are written only for a render of one pass (else a counter
or an argument says how many passes were not drawn); a start before `gpu_start` is
clamped and flagged. t3's test asserts each stage's start, not only durations.

### M6. The reproduction line compares two different quantities, on one trace a side

Evidence. `trace-diff` sets the difference in `frame`'s `cpu_us` beside the `frame_cpu`
difference of a `compare.tsv` (lines 378-383). `frame` is the host's slice (`host.rs`
252-287): its CPU read (263-268) spans `frames.frame()`, which holds `render_measures`
(the counter resolve) and the busy loop after the row's reads. `frame_cpu` is read inside
`timed_frame` (`bench_blocks.rs` 511, 532) and leaves them out. The two also differ in
weight: one traced run a side against 16; runs differ by about 3% (D-44), 0.6 ms on a
20.7 ms frame, and "half of the judged" for the motivating case is 0.9 ms. The line's
output is a decision ("suspect code generation").

Fix. The traced run writes its rows as any run does: `trace-diff --judged` reads
`frame_cpu` from each traced run's own `summary.tsv`, like for like. Print the line only
from three or more traces a side, or with the spread of the traced runs beside it. The
header of `trace-diff.tsv` records the judged table's SHA-256 and size, not its path.

### M7. How a budget is read, and when, is not stated

Evidence (section 6).
- 1.02 and 1.10: "`compare BIN BIN --b-arg --trace --b-arg auto`, 16 runs a side, rows
  reported under the verdict `traced`". `--b-arg` exists (`compare.rs` 29-31, 332) [R].
  But the verdict `traced` replaces the judgement, and 1.02 is the harness's own band
  (`established_band_hi: 1.02`). Whether the budget is read on `ratio`, `ci_lo` or
  `ci_hi`, and on which blocks (every `bench` and `bench-second` row of 2 ms or more, or
  Paris zoom), is not said, so the budget cannot be said to be missed.
- "The judged binary: ... after t1 and after t2": not said that the comparison is of
  `spinext`'s tip against the branch's tip, 16 runs a side, before the merge. The run's
  rule (a slowdown that repeats reverts the step, D-66) needs it before.
- 300 slices a frame: the test is on a small scene (N and 4N instances). Paris frames
  have 2 to 5 chains (design/019, line 37), so the figure is safe, but no test or Run
  reads it on the frames the budget is about.

Fix. One line each: a traced budget is missed when the row's `ci_lo` is over 1.02 (1.10),
on any `frame_cpu` row of the named units; the judged comparisons are run on the branch
against `spinext`'s tip before the merge, and their second run (D-66) too; t2's Run
records `trace-summary`'s slices a frame for every `bench` and `bench-second` block, the
largest at most 300.

### M8. t2 and t3 edit the code that f0 rewrites, and the order is not stated

Evidence. `FlushTimes` and `take_flush_times` are only on `spinext-019` (5474, 4358
there; absent from `spinext`, `spinext-020`, `spinext-h3`, `spinext-inl`, `spinext-n3`,
`master`) [R]: the draft's claim holds, and t3 and t5 say what waits ("once `spinext`
holds f0", "when h3 is in"). But t2 puts sites in `flush_queue` (1647),
`encode_and_commit` (1936) and `render_stages` (2586), which f0 changes (early flushes,
the flush's own buffers), and section 5 already gives `flush` two parents ("under those
or under `render_call`"), which is f0's shape. Built before f0 merges, t2's sites,
`TRACE.md` and judged comparison are redone at the merge.

Fix. Say: t1 is built on a `spinext` holding the inlining fix (M3); t2 and t3 on a
`spinext` holding f0 (as design/020 says for its timed steps), or t2 is approved to be
redone at f0's merge. t5 as written.

### M9. `compare`: an existing test asserts the counts line, and design/009 is amended without saying so

Evidence. Section 7 keeps an untraced `compare.tsv` byte for byte by adding the header
item only when traced. `report_lines`' counts line ends "... drift {}, probe {}, paced
{}" (`compare.rs` 1430-1432) and existing tests assert it whole (`compare.rs` 2217-2220,
1395, 1990; `tests/compare.rs` 545-552) [R]. A `traced N` added there fails them, against
"No existing test is believed to need an edit". The verdict list, its order ("the first
that applies of"), `run`'s flags and options are design/009's, an approved design.

Fix. `traced N` is printed in the counts line only when N is over 0; say where `traced`
stands in the order (first, before `probe`). The header and "What approval covers" say
that 021 amends design/009's verdict list and `run`'s flags and options.

## (c) Should fix

- **S1. The clock's tick and the item level.** The machine is arm64 [R, `uname -m`]; the
  Mach tick there is 125/3 ns, about 42 ns [mem; the read was interrupted]. Item slices
  (`box`, `clip`, `request`) are of that order, and a recorded slice costs 40 to 100 ns,
  so a sampled item of six slices takes two to three times its real time [I: 20.7 ms /
  50,620 = 409 ns an instance]. Differences between two traces survive (the cost is in
  both); absolute item-level times and `trace-summary`'s "times 64" do not. Say so, print
  `trace-cost`'s figure in the summary's header, and state that item rows are sums over a
  frame, never medians of single slices.
- **S2. How an inner site knows its item is sampled.** "The slices inside the other 63
  record nothing" needs per-thread state or a global set by `item!`. A `thread_local!`
  read on macOS is a call, not a load; the 3 ns a site and "50,620 × 5 sites at 3 ns"
  depend on which. State the mechanism, and what it means on lent threads (t5).
- **S3. Buffers.** "A timed frame never allocates", but threads "register at their first
  event", which is inside a timed frame, and a 16 MB buffer is first touched page by page
  as it fills (about 22 pages a frame at the item level [I]). Register the measuring
  thread and pre-touch the buffer at `Session::start`; say what a worker's first event
  costs. A counting allocator does not see page faults.
- **S4. A process-wide session in a test binary.** Tests of one binary run on threads;
  while one records, sites run by other tests record too. "Hold a lock, as the GPU cases
  do": those locks are one `static GPU: Mutex` a test file (`tests/gpu_run.rs` 66 and
  four more), and CPU-only tests of `demo/frame.rs` take none. Say that assertions read
  the measuring thread's track only, or that recording is per thread.
- **S5. Disk.** The overhead comparison is 16 traced runs of up to 80 blocks at up to
  1 MB: about 1.3 GB at the stage level; an item-level Paris block is about 19 MB a
  block a run [I: 791 × 6 × 31 × 130 bytes]. State it, or give `--trace` a form that
  records and writes nothing for overhead runs.
- **S6. t1 is not small.** It holds the recorder, the file's writer and reader, `run`'s
  options, flags, refusals and item, `compare`'s verdict, the sites, the counters, three
  subcommands, `TRACE.md` and two GPU comparisons, in "about 2,000 lines"; one count
  command in the tree is 1,229 lines (review-020, L8). Split: t1a the recorder,
  `--trace`, the flag, the writer and reader, the sites, `trace-summary`, `compare`
  refusing a traced side; t1b `trace-diff`, the verdict `traced`, `trace-cost`. The
  replay of M2 then follows t1b and t2.
- **S7. The test cycle.** Section 9 counts `spinext-trace` and `spinext-timing` only: add
  t2's, t3's and t5's GPU tests, and the new crate's own test executable (about 2 s each,
  `test-cycle.md`). `check.sh` names its android crates (`ANDROID_DEFAULT`, line 79): the
  new crate is compiled for android as a dependency but not clippied there unless the
  script changes, which the design excludes; say so. Propose that the main session's
  full tier before a merge sets `FEATURES=...,trace-items` (D-98's precedent for
  `baselines,app-blocks`), else the feature code rots as section 9 admits.
- **S8. `Cargo.lock`.** "No download" holds: `serde_json` 1.0.157 is a workspace
  dependency (`Cargo.toml` 79) already used by `spinext-testkit` (`Cargo.toml` 22), which
  `spinext-timing` depends on, and its source is in the local registry [R]. But the lock
  gains a path package (`spinext-trace`) and dependency lines, so a `--locked` build
  fails once. Must pass of t1: `cargo build --offline` succeeds and the lock's diff is
  those lines only.
- **S9. Two [mem] marks can be [W].** The unit: the cited other-formats page says "`ts`
  (timestamp in microseconds)". The decimals: the tokenizer converts a fractional value
  with `llround(value * 1000.0)` and `dur` by the same path [W:
  .../importers/json/json_trace_tokenizer.cc]; trailing commas and a bare array are
  accepted. Remove both from "Not known".
- **S10. `trace_info`.** A JSON instant with no scope needs a `tid` and becomes a
  zero-length slice on that thread; scope `g` or `p` goes to other tracks (parser
  source). Give it a `tid` and say so, or put the items in the top-level `metadata`
  object, which the importer stores as `json_metadata.*`.
- **S11. Q5.** Say the step runs the binary itself and never the wrapper script, which
  fetches. The `query` subcommand and `-f` are as the draft says [W:
  https://perfetto.dev/docs/reference/trace-processor-cli]; the page gives no version.
- **S12. The epoch.** One bracketed read can be preempted; take the tightest of several
  and bound `clock_slack_ns` in the test. The alternative of recording raw Mach ticks
  (exact mapping, a cheaper read, one `extern` in the recorder) is not among the
  alternatives.
- **S13. Names.** `frame`'s `wall_us` is not the row `frame_wall` (M6); name the
  arguments `host_wall_us`, `host_cpu_us`, or put the root in `timed_frame`. Say that a
  site's arguments are evaluated only when recording.
- **S14. "Code names equal `TRACE.md`'s".** Say how: paths observed in a traced block
  cover only what ran; a scan of the macro literals covers all.

## (d) Claims checked

Hold [R]:
- `workloads/bench_blocks.rs` 22-28 (rows), 504-545 (`timed_frame`).
- `workloads/host.rs` 252-287 (`observe`), 266 (`frames.frame()`).
- `demo/frame.rs` 270-279 (`impl Hash for Key`, no inline attribute on `spinext`), 521
  and 627 (`Built`, `SecondBuilt`, with the fields section 5 names), 768 (`build_with`),
  1058, 1097, 1128 (the two requests and the instance loop); the stages `resolve`,
  `place_instances`, `place_groups`, `commit`, `assemble` match `full()`.
- `workloads/stages.rs` 266-279 (1 tick a nanosecond), 300 (`tick_ratio`);
  `workloads/mod.rs` 1276-1279 (`ticks_to_seconds`); `tests/gpu_run.rs` 221-249
  (`check_gpu_spans`).
- `renderer.rs`: 5002-5108 (markers, `RenderTimes`, `Probe`), 5030-5043, 986-993
  (`InPlace::value`), 1015 (`wait`), 728, 1351, 1647, 1778, 1936, 2586.
- `run.rs` 431-447 (`run_flags`), 792-799 (`busy-loop`); `compare.rs` 392-414 (the
  verdicts, `Paced`), 1153 (`outputs` only when present); `--b-arg`; `--export` copies
  five tables.
- `Cargo.lock`: `tracing` 0.1.44 at 2769-2782, `once_cell` 1722, `serde_json` 2260,
  `profiling` 1.0.18 present; `winit-0.30.13/Cargo.toml` 200-202 (`tracing`, no default
  features); `profiling-1.0.18/src/empty_impl.rs` exists; `tracing-subscriber` and
  `tracing-chrome` are in neither the lock nor the local registry.
- `rustc` 1.100.1; `library/std/src/sys/time/unix.rs` 55-67: `CLOCK_UPTIME_RAW`, with
  the sentence quoted.
- `objc2-metal-0.3.2`: `sampleTimestamps:gpuTimestamp:` bound (`MTLDevice.rs` 1773).
- `FlushTimes` only on `spinext-019` (5474, 4358), with `value`, `early`, `gpu_start`,
  `gpu_end`.
- `check.sh`'s `FEATURES` switch clippies and tests `spinext-timing` only (124-129);
  `build-rev.sh` takes no feature today.
- `.gitignore` has `*.local.tsv` and no trace pattern; OQ-48 and OQ-49 are free numbers.
- D-41, D-44, D-46, D-47, D-66, D-83 item 3 as cited.
- Perfetto [W]: other-formats page (X, B/E, I, C, M, s/t/f; nesting; overflow track;
  tables); FAQ ("legacy ... best-effort", TrackEvent recommended); converting page (the
  Python package in its examples).

Do not hold, or hold in part:
- Section 8, the motivating case (M1).
- `frame_cb`'s `value` from `RenderTimes` (M4).
- [mem] "`s` and `f` bind to the enclosing slice": true of `s`; of `f` only with
  `"bp":"e"` (M4).
- "Whether the time outside the markers is before or after them is not known": bounded
  by committed data (M5).
- "No existing test is believed to need an edit": at risk at the counts line (M9).
- D-19 is cited for "a test step by a different agent"; D-19 is the exception to that
  rule (design/003 states the rule). The same wording is in 019 and 020, so house form.

Privacy (D-41), as far as read: the recorder reads no machine state, names are literals,
the path is never written, `FILE` must end in `.trace.json` and `.gitignore` gains the
pattern, so "not committed" is enforced against an ordinary `git add`, and the committed
tables can hold only site, block and thread literals and numbers. The "names check" for
exported tables is the main session's procedure, not code.

## (e) Questions to add for the owner

- **The symbol check (M3).** (a) A symbol diff of two binaries is part of this design, in
  t1, and is the first check when a row moves under a change of no behaviour (pick: it
  is what found the cause, costs seconds, and guards this design's own sites). (b) It
  stays OQ-49; the judged comparison is the only guard.
- **The first unit (M1, S6).** (a) t1a, t1b and t2 approved together as the first useful
  unit, the replay of M2 its acceptance (pick). (b) t1 alone, knowing it cannot split
  `commit`.
- **The feature in the pre-merge full tier (S7).** (a) `trace-items` joins the main
  session's `FEATURES` before a merge (pick). (b) Only when a step touches an
  instrumented loop.
- Q3 should say "at every change of a site", not "one-time". Q2 (c) is what the pick
  grows into, not a separate choice; Q1 (c) is said to be unsuited and is not an option.
  Q7 names its five figures, which is answerable; add how each is read (M7).

For the main session to decide: the base of t1 (after `ab24a2c` reaches `spinext`) and
of t2 and t3 (after f0), M8; whether D-83 item 3 ("designs that the profile's numbers
directly support") covers building 021 on a branch before approval, not checked here.

## Not yet checked

- The Mach timebase on this machine (S1's 125/3) and that `nm` is on the path: the read
  was interrupted; both are [mem].
- `spinext-metal/src/batch_hooks.rs` 50-109: `FlushLog`'s fields against section 5's
  arguments (`fills`, `chains`, `items`); `FrameLog`, `KeyLog` in t2's Must pass.
- That each block makes a renderer of its own (M4's collision rests on it; inferred from
  the module's text only).
- Which caller resolves a deferred `f` (`ClosePendingEventsOnTrack`'s caller, in
  `slice_tracker`): [mem] that it is the next slice to begin on the track.
- The [W] pages not fetched: large-traces, perfetto-ui, sql-tables,
  synthetic-track-event, rust-sdk, docs.rs `tracing-chrome`, Fuchsia's FXT page. Apple's
  page for `sampleTimestamps` did not load; the design depends on it only in OQ-48.
- Item 7 in full: each question's options and argument one by one (Q4, Q6, Q8, Q9, Q10
  read once, no fault found, not tested against the code).
- Item 8 in full: the five mutations against their tests; t4's `cargo tree` test and the
  12-line shim (unused-variable warnings with the macros empty); t5; whether any existing
  test lists `run`'s flags or `runs.tsv`'s items.
- Item 9: length (what can be cut), narration (none seen so far), the Predictions
  table's arithmetic (791 items, 1 MB a block, 0.25 ms for always-compiled item sites).
- `spinext/reports/paris-profile-2.md`, `plan/roadmap.md`'s M5 item, `demo/window.rs`
  (Q8), the size and date of the prebuilt (Q5; not to be run).
