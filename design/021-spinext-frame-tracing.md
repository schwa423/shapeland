# 021 — Spinext: nested-slice tracing of the frame loop, with the GPU's times on the same timeline
Status: Draft
Answers: OQ-20 (the part for the Spinext frame loop: the facade, CPU
slices, the GPU's existing times on the same timeline, the trace file and
a query path; the Shapeland crates, wgpu-profiler, Tracy, os_signpost and
the Perfetto UI's assistant stay open). Raises OQ-48, OQ-49.

## Summary

**A new crate with no dependencies, `spinext-trace`, records nested
slices per thread; `spinext-timing run --trace FILE` writes them, with the
GPU times the renderer's testing hooks already give, as a Chrome JSON
trace that the Perfetto UI opens; `spinext-timing trace-diff A B` prints
which slices' times differ between two traces. Stage slices (tens a
frame, never one an instance) are always compiled in `spinext-timing` and
`spinext-metal` and cost one load a site while nothing records, so a
trace is of the very binary a comparison judged.
Per-instance work is sampled 1 in 64, behind a cargo feature, and is the
only tracing code `spinext-core` and `spinext-retain` ever hold. A traced
run is flagged and never judged. No download. No `SPEC.md`, `COUNTERS.md`,
`Renderer` trait, protected test or approved design changes.**

| Question | Pick | Section |
|---|---|---|
| Facade | in-house: `spinext-trace` and three macros (`scope!`, `span!`, `item!`); not `tracing`, not `profiling` (Q1) | 2 |
| File | Chrome JSON, written by hand, one event a line; a Perfetto protobuf writer can follow behind the same recorder (Q2) | 4 |
| Compiled in | stage sites always, item sites behind `trace-items` (Q3) | 2, 6 |
| Finest slice | a stage or a batch (chain, pass); per-instance work as counts on its stage slice and, at the item level, 1 instance in 64 (Q4) | 5 |
| Budgets | 100 ns a slice; 3 ns a site not recording; `frame_cpu` traced at most 1.02 of untraced at the stage level, 1.10 at the item level (Q7) | 6 |
| Judged data | flag `traced`, verdict `traced` on every row, no mixing in a directory; trace files are never committed (Q6) | 7 |
| Query | `trace-summary`, `trace-diff`; Perfetto's SQL where the owner allows the prebuilt on this machine (Q5) | 8 |
| Test cycle | about 5 s on the default tiers; the item level only under `FEATURES=trace-items` | 9 |

## Terms

- **Slice**: a named interval on one track, with up to four arguments.
  **Track**: one thread, or one kind of GPU work. **Site**: a place in
  the code that can record a slice. **Path**: a slice's name after its
  ancestors', joined by `/`.
- **Stage slice**: one per call of a stage of a frame. **Batch slice**:
  one per rasterize chain, flush, render pass or thread range. Their
  number does not depend on the frame's instances.
- **Item scope**: one iteration of a per-instance loop. At the **item
  level** 1 iteration in 64 is recorded with the slices inside it; the
  slices inside the other 63 record nothing.
- **Session**: the recorder's state for one run; **recording** is on only
  inside a block's timed frames.
- **Self time**: a slice's duration less its children's.
- **Host time**: Mach absolute time, as nanoseconds or seconds.
- Marks: [R] read, file and line in `spinext/crates/` at `f92bef3`; [M]
  measured, committed; [I] inferred; [W] an outside fact, its URL beside
  it, read 2026-12-22; [mem] from memory, unchecked. **°** marks a
  threshold this design sets.

## Context

Spinext has fixed rows per frame (`frame_wall`, `frame_cpu`,
`prepare_wall`; `workloads/bench_blocks.rs` 22-28 [R]), sampling
(`spinext/reports/paris-profile-2.md`) and GPU markers
(`spinext-metal/src/renderer.rs` 5002-5108 [R]). It has no nested
slices. Tracing sits in M5 (`plan/roadmap.md`) under OQ-20, whose
direction (Perfetto as the sink, a facade the core-portable crates take
only by feature or shim, names and arguments an LLM can query) binds
this design.

The case that moved it up: gate 3 found design/019's f0 and design/018's
h3b each adding 1.8 to 4 ms to `prepare_wall` on Paris frames that
re-rasterize, 35 to 80 ns an instance
(`spinext/reports/data/{f0,h3b}-bench/compare.tsv` [M]), and the rows
could not say where. f0's cause has since been found by an investigator
and checked with `nm`: the raster-cache key's `Hash::hash`
(`demo/frame.rs` 270-279 [R]) is inlined into the retention layer's map
lookups in the fast binaries and is a function of its own in the slow
ones, h3b's among them (`spinext/PROGRESS.md`, 2026-12-22 07:51; h3b's
own test of it is pending there). Two lessons shape the design. The time
was in a per-instance step inside one loop, so stage slices would have
named the loop and only item slices the step. And it was code
generation, so a trace made by a differently built binary might not have
shown it at all (sections 2 and 8).

## Goals / Non-goals

Goals: a question of the form "this row moved between two builds: where"
answered from two traces; the CPU's slices and the GPU's command buffers
on one timeline; judged timing untouched; a query path with no tool
beyond the tree.

Non-goals: traces of the Shapeland crates or across processes; a
protobuf writer; Tracy, os_signpost, Instruments; wgpu-profiler (`metal`
uses `objc2-metal`, not wgpu; it stays for the Vello path); a judged
verdict from a trace (OQ-49); an evaluation of the Perfetto UI's
assistant (OQ-20's research item).

## Where the inputs disagree

- **`FlushTimes` is not in `spinext`.** It and `take_flush_times` are on
  `spinext-019` (`renderer.rs` 5474, 4358 there [R]); `spinext` has
  `RenderTimes` only. The flush track waits for f0 (step t3).
- **Lent threads are not in `spinext`** (design/018's h3 is on
  `spinext-h3`, unmerged). The recorder gives every thread a track; the
  slices on lent threads are t5's, when h3 is in.
- **Stage markers are GPU ticks with no offset to host time.** The
  harness reads them at 1 tick a nanosecond (`workloads/stages.rs`
  266-279 [R]) and checks only the ratio `tick_ratio`. Section 3 places
  them by an assumption and says so (OQ-48).
- **OQ-20 leans on trace_processor's SQL; none is installed.** No
  `trace_processor` is on the path. A prebuilt `trace_processor_shell`
  (12.7 MB, dated 12 September) sits in `~/.local/share/perfetto/prebuilts`,
  the cache the Perfetto wrapper script fills [W:
  https://perfetto.dev/docs/analysis/trace-processor]. Its version is
  not known and nothing below depends on it (Q5).
- **Perfetto's pages differ on JSON.** One lists what it imports (below);
  the FAQ calls JSON "a legacy trace format ... supported on a
  best-effort basis" and recommends TrackEvent [W:
  https://perfetto.dev/docs/faq].

## Design

### 1. Scope

**Conclusion: always-compiled stage sites in the two crates that are
neither core-portable nor pure logic; everything else by feature.**

| Crate | Gets | How |
|---|---|---|
| `spinext-trace` (new, `spinext/crates/`) | the recorder | no dependency, `std` only, no Spinext type |
| `spinext-timing` | the session, `--trace`, the writer and reader, the root `frame` slice (`workloads/host.rs` 252-287), `timed_frame`'s stages (`bench_blocks.rs` 504-545), the frame builder's (`demo/frame.rs` 768 on) | dependency; its item scopes under `trace-items` |
| `spinext-metal` | CPU-side stage and batch slices (`rasterize_all`, the flush, the render call, waits); its GPU times stay what `testing` returns | dependency; nothing in `Renderer`, `FlatRenderer` or `Intermediates` |
| `spinext-retain`, `spinext-core` | item-level slices only (the layer's request and commit loops; `prepare`, `flatten`, `place`) | optional dependency, feature `trace-items`; default builds unchanged |
| `spinext-simd` | stage slices on its worker threads (t5) | as `spinext-retain` |
| `spinext-cpu`, `spinext-sort`, `spinext-testkit` | nothing | |

At the stage level the layer's time is the self time of the builder's
`commit` slice, whose children are the renderer's slices, so
`spinext-retain` needs no site there. The demo window's own loop
(`demo/window.rs`) is left for later (Q8); the builder it shares with the
bench blocks is covered.

**Later, for Shapeland.** `spinext-trace` names nothing of Spinext's, so
`shapeland-frameloop` can take it the same way (optional in the
core-portable crates), under whatever name it then has. Sessions across
processes need process tracks and so the protobuf writer. Neither is
designed here.

### 2. The facade

**Conclusion: three macros over a recorder of our own. A site not
recording is one relaxed load and a branch.**

```rust
// spinext-trace. A site names itself with a literal; arguments are
// integers, floats or static strings, never formatted text.
scope!("flush", fills = n, chains = c);  // a slice to the end of the block
let s = span!("commit");                 // a slice until `s` drops
s.arg("prepared", built.prepared);       // a value known later; at most 4
item!(i, "instance");                    // an item scope: i % 64 == 0 records
pub fn enabled() -> bool;                // the load a stage site makes
pub fn track_slice(track: Track, name: &'static str, host_s: (f64, f64),
                   args: &[(&'static str, Value)]);  // the harness's, for GPU work
pub fn flow(id: u64, end: FlowEnd);      // at the current time on this thread
impl Session {
    pub fn start(clock: HostClock, events_per_thread: usize) -> Session;
    pub fn record(&self, on: bool);
    pub fn name_thread(name: &'static str);
    pub fn drain(&self) -> Drained;      // every thread's events, and the dropped count
}
```

In a crate that takes the recorder by feature, a 12-line module defines
the same macros to expand to nothing without it.

| Option | In `Cargo.lock` | Why not, or why |
|---|---|---|
| (a) in-house (pick) | nothing needed | a 64-byte event into a per-thread buffer; one track per thread; fixed arguments; sampling by index built in; the shim keeps call sites unchanged if the back end is ever swapped |
| (b) `tracing` 0.1.44 | yes, through `winit`, without default features (`Cargo.lock` 2769-2782; `winit-0.30.13/Cargo.toml` 201-203 [R]); `std` adds `once_cell`, also locked (1722) | no subscriber or writer crate is locked or in the registry (`tracing-subscriber`, `tracing-chrome`: absent [R]), so both would be written here anyway, behind a dynamic `Subscriber` and field visitors; its cost a span is not known and not expected under ours |
| (c) `profiling` 1.0.18 | yes, through `wgpu`, with no back end: its macros are empty (`profiling-1.0.18/src/empty_impl.rs` [R]) | one string argument, no counters, no flows; every back end but `tracing` is a download |

**Always compiled, or by feature.** A trace is worth most when it is of
the binary that was judged: the motivating case was a change in code
generation, which a separately built binary need not share. So the stage
sites are always compiled, where their cost is bounded (section 6), and
only the sites inside per-instance code are a feature. The other choices
are in Q3.

### 3. The recorder and the clock

**Conclusion: a slice's time is `std::time::Instant`; GPU times are
placed on it through one bracketed read at the session's start. Both are
Mach absolute time, as the harness already assumes and tests.**

- **Events.** A guard reads the clock when made and when dropped and
  writes one complete slice (site, start, duration, arguments) to its
  thread's buffer. Buffers have a fixed capacity (`--trace-events`,
  default 2^18 a thread, 16 MB); a full buffer drops and counts, so a
  timed frame never allocates. Threads register at their first event and
  are named only through `name_thread`; any other is `thread-N`.
- **Recording** is turned on by the host around each timed frame
  (`host.rs` 266) and off after it; warm-up, set-up and probes record
  nothing. The host drains after a block's last probe and writes then.
- **The mapping.** At the start the harness reads `now_ticks()`, then
  `Instant::now()` (the epoch E), then `now_ticks()`. E's host time H is
  the midpoint of the two, through the timebase; their difference is
  written to the file as `clock_slack_ns`. A CPU slice is at its
  `Instant` less E; a GPU time `g` (host seconds) is at `g · 10^9 − H`.
- **Why that is exact.** Rust's `Instant` on Apple reads
  `CLOCK_UPTIME_RAW`, which its source says "is identical to the result
  of mach_absolute_time()" (`library/std/src/sys/time/unix.rs` 55-67 of
  toolchain 1.100.1 [R]). `GPUStartTime` and `GPUEndTime` are host
  seconds on that clock (`renderer.rs` 5030-5043 [R]). The harness
  converts ticks with the timebase (`workloads/mod.rs` 1276-1279) and
  `tests/gpu_run.rs` 221-249 asserts, on real runs, that every GPU span
  lies inside its frame's wall span [R]. A `f64` of host seconds resolves
  1 ns up to 52 days of uptime (2^-52 of the value).
- **The stages.** A sampled render's four stage durations are its rows'
  (marker ticks at 1 a nanosecond). Their position is assumed: the last
  marker's end is put at the command buffer's `gpu_end`, and each slice
  carries `anchor = "cb_end"`. Whether the time outside the markers
  (`cb_outside_span`) is before or after them is not known.

### 4. The trace file

**Conclusion: Chrome JSON, strict, one event a line, written by hand and
read back by `serde_json` (locked, `Cargo.lock` 2260).**

What is relied on, each from Perfetto's page on other formats [W:
https://perfetto.dev/docs/getting-started/other-formats]: `X` (complete)
events are slices; `C` events are counter tracks; `M` events name
processes and threads; `s`, `t`, `f` events are flow arrows; `I` events
are instants; the events load into the `slice`, `thread`, `process`,
`counter` and `args` tables; duration events must nest, and ones that
overlap go to an overflow track.

```json
{"ph":"M","pid":3,"name":"process_name","args":{"name":"bench-second/paris-1280x800/zoom; ..."}},
{"ph":"X","pid":3,"tid":1,"ts":1203.250,"dur":32351.792,"cat":"timing","name":"frame","args":{"sample":0}},
{"ph":"X","pid":3,"tid":1,"ts":1203.400,"dur":16322.875,"cat":"timing","name":"build","args":{}},
```

- A block is a process (`pid` its ordinal, `process_name` its name). Its
  threads are `tid` 1 (`measure`) upward; its GPU tracks are `tid` 101
  (`gpu frame cb`), 102 upward (`gpu flush cb`; a slice that overlaps the
  one before it takes the next), 111 (`gpu stages`).
- `ts` and `dur` are microseconds with three decimals [mem: the unit; a
  comment in Perfetto's importer says so too, per a search result, not
  read]. Our reader recovers nanoseconds exactly. Whether Perfetto keeps
  the decimals is not known.
- The first event is an instant `trace_info` whose arguments are the
  format version (1), the build, the level, `clock_slack_ns` and the
  run's `params`.
- A flow is an `s` inside the CPU slice that commits a command buffer and
  an `f` at the start of its GPU slice, `id` the buffer's timeline value
  (`InPlace::value`, `renderer.rs` 986-993; `FlushTimes::value`) [mem:
  that `s` and `f` bind to the enclosing slice of their thread and time].

| Option | For | Against |
|---|---|---|
| (a) Chrome JSON (pick) | text an LLM or `python3 -I` reads with nothing installed; our own reader is trivial; every feature used is on Perfetto's list | "legacy, best effort"; microseconds; about 130 bytes a slice |
| (b) Perfetto protobuf TrackEvent, by hand | the recommended format; nanoseconds; named tracks, explicit flows and counters with units [W: https://perfetto.dev/docs/getting-started/converting, https://perfetto.dev/docs/reference/synthetic-track-event] | binary: nothing reads it without trace_processor; the field numbers must come from Perfetto's `.proto` files, a fetch to approve; the pages' own examples write it with a Python package |
| (c) Fuchsia's FXT | binary, 8-byte records, typed arguments, the port's own format [W: https://fuchsia.dev/fuchsia-src/reference/tracing/trace-format]; Perfetto opens it | Perfetto recommends TrackEvent for use outside Fuchsia [W: the other-formats page]; no named tracks for GPU work |
| (d) a crate | none to write | `perfetto-sdk` 1 wraps the C SDK and needs a C++17 compiler; `tracing-perfetto-sdk` 1 and `tracing-chrome` 0.7.2 need `tracing-subscriber` [W: https://perfetto.dev/docs/getting-started/rust-sdk, https://docs.rs/crate/tracing-chrome/latest]: all downloads |

The recorder's events are format-neutral; (b) is a second writer when
cross-process traces need it.

### 5. What is recorded

**Conclusion: stage and batch slices with counts as arguments; three
counter tracks; GPU command buffers and stages; flows from commit to
command buffer. The names live in a new file, `spinext/TRACE.md`, and a
test holds the code to it.**

| Track | Paths | Arguments |
|---|---|---|
| `measure` | `frame` | `sample`, `wall_us`, `cpu_us` (the host's reads) |
| | `frame/build/shift`, or `frame/build/full/` with `resolve`, `place_instances`, `place_groups`, `commit`, `assemble` | `full`: `instances`, `culled`, `clipped`; `commit`: `prepared`, `segments`, `placed`, `uploaded` (`Built`, `SecondBuilt`, `demo/frame.rs` 521-552, 627-660); each loop: `items` |
| | under `commit`: `rasterize_all`, `rasterize_placed_all`; under those or under `render_call`: `flush/` with `plan`, `write_tables`, `encode/chain`, `commit` | `flush`: `fills`, `chains`, `items`, `value` (`FlushLog`, `batch_hooks.rs` 50-109); `write_tables`: `bytes`; `chain`: `fills`, `pieces` (its bound) |
| | `frame/render_call/` with `frame_tables`, `encode/pass`, `commit` | `passes`, `value` |
| | `frame/wait`, `frame/release` | `value`; `items` |
| `gpu frame cb` | `frame_cb` | `value`, `keys` (`RenderTimes`) |
| `gpu flush cb` | `flush_cb` (with f0) | `value`, `early` |
| `gpu stages` | `place`, `sort`, `segment`, `composite` (sampled blocks, first pass) | `anchor` |
| counters | `rasters_held`, `flats_held`, `flat_bytes_held`, once a frame | |

The renderer's names follow its functions (`flush_queue` 1647,
`plan_flush` 728, `write_tables` 1778, `encode_and_commit` 1936,
`render_in_place` 1351, `render_stages` 2586, `InPlace::wait` 1015 [R]);
the step fixes each in `TRACE.md` before it is built.

- **Names** are lower-case literals, unique along a path, never built at
  run time; `cat` is the crate. A renamed slice is a diff of `TRACE.md`.
- **A stage slice with `items`** is the "N items in T" form:
  `trace-summary` prints its nanoseconds an item. That is the finest
  view at the stage level: `place_instances` over 50,620 instances, not
  50,620 slices.
- **The item level** (`--trace-items`, a `trace-items` build): in
  `place_instances`, the layer's request and commit loops and the
  renderer's per-fill queueing, iteration `i` is recorded when
  `i % 64 == 0`, with the slices inside it (`place`, `box`, `clip`,
  `request`, and in `spinext-core` `flatten`, `prepare`, `place`). Two
  traces sample the same instances, so their difference is paired. The
  cache key's hash would have shown as `request`.
- **Slices are wall time.** Off-CPU time shows in the slice it falls in;
  the root's `wall_us` and `cpu_us` say whether a frame had any.
- **Threads.** Lent threads and `simd`'s workers each get a track and one
  batch slice a range (t5).

### 6. Granularity and overhead

**Conclusion: the budgets below are promises; a step that misses one
stops for the owner.**

| What | Budget | How it is known |
|---|---|---|
| A site, nothing recording | 3 ns°; at most 300° stage sites run a frame, so under 1 µs a frame | `spinext-timing trace-cost` (10^6 sites, median of 5); a test that a frame's stage slices are equal in number for N and 4N instances and at most 300 |
| The judged binary | no `frame_wall` or `frame_cpu` row established slower | `compare`, the commit before against after, `bench,bench-second`, after t1 and after t2; a slower row that repeats is fixed or the step reverted (D-66) |
| A recorded slice | 100 ns° | `trace-cost`; a test with a counting allocator: no allocation in 10^4 slices; a test bound of 1 µs only (a loaded machine must not fail the check) |
| A traced frame, stage level | `frame_cpu` at most 1.02° of untraced where that is 2 ms or more; at most 30 µs° more below | `compare BIN BIN --b-arg --trace --b-arg auto`, 16 runs a side, rows reported under the verdict `traced` |
| A traced frame, item level | at most 1.10° of the same build untraced, Paris zoom | the same, on a `trace-items` build |

Recording every instance is not offered: 50,620 instances of about six
slices at 100 ns is 30 ms on a 20.7 ms frame [M, `f0-bench`, side A].

### 7. Judged timing stays clean

**Conclusion: nothing judged ever comes from a traced run, by flag, by
verdict and by directory; a trace file cannot be committed by accident.**

- **Flags and items.** A run with `--trace` gains the flag `traced` and
  the item `trace` (`level`, `events`, `dropped`, the file's bytes and
  SHA-256; never its path), as `--busy-loop` gains its own (`run.rs`
  431-447, 792-799 [R]). A `trace-items` build's every run gains
  `trace-items-build`.
- **`compare`.** When any run of either side carries one of those flags,
  every row's verdict is `traced`: figures, ratio and interval as usual,
  no judgement, as `paced` (D-44; `compare.rs` 392-414 [R]). The header
  gains an item `traced` only then, as `outputs` appears only when it has
  something to say (`compare.rs` 1153 [R]), so an untraced comparison's
  file is byte for byte today's.
- **Directories.** `run` refuses an output directory whose earlier runs
  differ from it in either flag, so no `summary.tsv` mixes them.
- **Gates and check tiers.** A session exists only under `--trace`, which
  no gate and no existing test passes. Tests that start one hold a lock,
  as the GPU cases do.
- **D-41.** A trace holds the name `spinext-timing`, block names, thread
  names given through `name_thread`, site names, numbers, the build and
  the run's `params`. It holds no other process's name, no path, no host
  or user name, no date; times start at the session's epoch.
- **D-46, D-47.** `FILE` must end in `.trace.json` and must not exist;
  `--trace auto` names it `DIR/run-N.trace.json`, for runs `compare`
  starts. `.gitignore` gains `*.trace.json`, and `compare --export`
  copies only its five tables. What a report may commit is
  `trace-summary.tsv` or `trace-diff.tsv`, each header recording the
  SHA-256 and size of the traces it came from, exported under the names
  check the timing tables pass.

### 8. How it is used

**Conclusion: one flag to record, two subcommands to read, the UI by
hand. No test or agent opens a window.**

```text
spinext-timing run --out DIR --blocks UNIT --trace FILE.trace.json|auto
    [--trace-items] [--trace-events N]
spinext-timing trace-summary FILE... [--out TSV]
spinext-timing trace-diff --a FILE... --b FILE... [--judged COMPARE.TSV]
    [--top N] [--out TSV]
spinext-timing trace-cost
```

- **`trace-summary`**: a row per block, track and path: frames, slices a
  frame, inclusive and self time (medians over frames, in µs, upper
  convention as `stats`), `items`, nanoseconds an item; item scopes also
  times 64.
- **`trace-diff`**: the rows of both sides joined by block, track and
  path, with each side's self time, the difference, the ratio and the
  difference an item, largest difference first. Several files a side are
  medians of file medians. It establishes nothing (OQ-49).
- **The reproduction line.** `trace-diff` first prints each block's
  difference in `frame`'s `cpu_us`. With `--judged` it sets it beside
  that block's `frame_cpu` difference in a `compare.tsv` and says
  `reproduced` when the traced one is at least half° of the judged, else `not
  reproduced: suspect code generation`, the case in which the next step
  is the symbols of the two binaries (OQ-49), not the trace.
- **Reading a result.** The self-time differences sum to the frame's. One
  path holding most of it names the stage; a difference spread evenly
  over paths names no stage.
- **The UI.** The owner opens the file at ui.perfetto.dev with "Open
  trace file" [W: https://perfetto.dev/docs/visualization/perfetto-ui];
  the page runs its trace processor in the browser [W:
  https://perfetto.dev/docs/visualization/large-traces].
- **SQL.** With Q5 (a), a step may run the prebuilt on a file it wrote:
  `query -f FILE.sql TRACE` is the documented form, the older flags are
  kept [W: https://perfetto.dev/docs/reference/trace-processor-cli];
  slices are `slice(ts, dur, name, depth, parent_id, track_id,
  arg_set_id)` with `args(arg_set_id, key, int_value, string_value,
  real_value)` and `flow(slice_out, slice_in)` [W:
  https://perfetto.dev/docs/analysis/sql-tables]. `TRACE.md` then gains
  the query that reproduces `trace-summary`.

**What the first step alone answers.** t1 touches only `spinext-timing`
and the new crate. For any `bench` or `bench-second` frame it splits
`frame_wall` into build, render call, wait and release, and the build
into the placement loop, the group loop, the commit and the assembling,
each with its instances. For gate 3's case it would have shown the rise
inside `place_instances`, the loop that makes the layer's lookups
(`demo/frame.rs` 1058, 1097, 1128 [R]), and so cleared the renderer and
the release: the loop, not yet the hash. That holds for two commits that
both carry t1's sites. For a pair that predates t1 the sites are a patch
onto each side, not tried, and the reproduction line says whether the
patched pair still differs.

### 9. The test cycle

**Conclusion: about 5 s° more on the default tiers; the item level is
compiled and tested only when asked.**

- **Default tiers** gain `spinext-trace` (about 600 lines with tests) and
  about 1,400 lines in `spinext-timing` (writer, reader, the two
  subcommands, tests): 2 to 3 s of build [I: design/020's 32,000 lines in
  22 to 35 s] and 2 s of tests, one of them a traced block of two samples
  on the Glyph scene under the GPU lock.
- **`FEATURES=trace-items spinext/scripts/check.sh`** clippies and tests
  `spinext-timing` with the feature, by the script's existing switch, and
  so compiles the feature code of `spinext-core`, `spinext-retain`,
  `spinext-metal` and `spinext-simd`. It does not clippy those crates'
  own feature code: each step's report records
  `cargo clippy --offline -p CRATE --features trace-items --all-targets
  -- -D warnings` for each (Q9). Without that run the feature code can
  break unseen, as `baselines` can.
- Tests are on the Glyph scene, the demo's snippet and hand-made traces.
  None opens a window.

## Steps

Each built step follows a test step by a different agent (D-19), on a
branch off `spinext`, merged after approval (D-83 item 3); t6 has no test
step. "Run" is a one-off the step's report records.

| Step | Builds | Must pass |
|---|---|---|
| t1 | `spinext-trace`; in `spinext-timing`: `--trace`, the flags, the verdict, the writer and reader, `frame`, `timed_frame`'s and the builder's stage slices, the counters, `trace-summary`, `trace-diff`, `trace-cost`; `TRACE.md`; the `.gitignore` line | slices nest by guard order; two threads, two tracks; no session or recording off: no event, no allocation; a full buffer drops and counts; an event's time lies between two `now_ticks()` reads around it; the file is strict JSON and reads back equal to the nanosecond; a traced block of 2 samples has 2 `frame` slices, each stage once, children inside parents, pixels equal the reference's; equal slice counts for N and 4N instances; the flag, the item, the refusals of section 7; every row `traced`; an untraced `compare.tsv` has no `traced` item; `trace-diff` on hand-made traces: self times, order, both reproduction lines; code names equal `TRACE.md`'s. Run: `trace-cost`; the judged comparison of section 6 |
| t2 | `spinext-metal`'s CPU-side stage and batch slices | with a session and without: equal pixels, `FlushLog`, `FrameLog`, `KeyLog`; `flush`'s `chains` equals the log's and the `chain` slices'; counts independent of instances at equal chains. Run: the judged comparison |
| t3 | the GPU tracks and flows; `flush_cb` once `spinext` holds f0 | a `frame_cb` a render, its start and duration `RenderTimes`' to 1 ns, inside its `frame`; the four stage durations equal the rows', the last ending at `gpu_end`; an `s` and an `f` a commit with the buffer's value; with f0, a `flush_cb` an entry |
| t4 | the feature `trace-items` in five crates, `--trace-items`, item scopes and the slices inside them; `build-rev.sh` reads `FEATURES` (Q9) | `cargo tree` of a default build of `spinext-core` and `spinext-retain` shows no `spinext-trace`; recorded iterations are those with `i % 64 == 0`, in two runs alike; the other iterations record nothing; pixels and logs equal; the flag `trace-items-build` |
| t5 | `spinext-simd`'s stage slices; a batch slice a range on lent threads, when h3 is in `spinext` | a track a thread; equal pixels at 1, 2 and 3 threads |
| t6 | the overhead comparisons of section 6; report `spinext/reports/tracing.md` with every prediction against its figure; `plan/` updated | |

Mutations, run and restored (D-19): a child's time added to its parent's
self time; the epoch read before the first tick read; an item scope that
records `i % 64 == 1`; a traced run without its flag; a verdict left
`established` on a traced side.

## Predictions

| Part | Figure | False if |
|---|---|---|
| recorder | a recorded slice 40 to 100 ns [I: two clock reads and a 64-byte write]; a site not recording about 1 ns [I] | over 100 ns°; over 3 ns° |
| stage level | 30 to 100 slices on a `bench` or `bench-second` frame [I] | over 300°, or a count that follows instances |
| judged rows | t1 and t2, before against after: no `frame_wall` or `frame_cpu` row established slower | one that repeats (D-66) |
| traced, stage | Paris zoom `frame_cpu` within 1.01 [I: 100 slices at 0.1 µs of 20.7 ms] | over 1.02° |
| traced, item | Paris zoom within 1.03 to 1.08 [I: 791 items of six slices, and 50,620 × 5 sites at 3 ns, of 20.7 ms] | over 1.10° |
| clock | every GPU slice inside its frame's `frame` slice | one outside: section 3's mapping, or the driver's clock, is not as read |
| one binary twice | no path's self time differs by over 0.5 ms° on Paris zoom [I: runs differ by about 3%, D-44] | larger: one trace a side cannot place 1.8 ms, and several a side are the rule |
| file | at most 1 MB° a block of 31 frames at the stage level [I: 100 × 31 × 130 bytes] | over |
| check | the default full tier at most 6 s° longer | over |

## Testing plan

Unit tests in `spinext-trace` and `spinext-timing`, and one GPU test
(`SPINEXT_REQUIRE_METAL=1`), written before each step by another agent
to its Must pass. No existing test is believed to need an edit; if the
test step finds one failing unedited, it stops for the owner (D-16).

## Portability notes

`spinext-trace` is plain Rust on `std`. `spinext-core` and
`spinext-retain` gain an optional dependency and nothing by default, as
OQ-20 requires. Nothing crosses the renderer boundary: a drop-in renderer
implements no tracing, and its time shows as the caller's slice. The GPU
tracks are built by the harness from Metal's times and do not carry to
another renderer; the facade, the file and the tools do.

## Alternatives considered

- **Everything behind a feature.** The judged binary holds no tracing
  code, and a trace comes from another binary: the case that prompted
  this design might not have reproduced in it (Q3).
- **Item sites always compiled too.** About 250,000 loads on a Paris
  frame, 0.25 ms of 20.7 [I], in every judged frame, and a dependency in
  `spinext-core`.
- **A `trace` subcommand that writes no `runs.tsv`.** Loses the machine
  state and the rows beside the trace; the flag and the verdict already
  keep it out of judgement.
- **Begin and end events instead of complete ones.** Twice the lines; the
  guard has the whole slice when it drops.

## Open questions introduced

- **OQ-48 — Where a GPU stage's ticks sit in host time.** `MTLDevice`
  has `sampleTimestamps:gpuTimestamp:` (present in `objc2-metal` 0.3.2's
  bindings [R]; that it returns a matched pair of host and GPU times is
  [mem]). One more `testing` hook would place stage slices exactly and
  test the 1 tick a nanosecond reading.
- **OQ-49 — From a located difference to an established cause.**
  `trace-diff` reports with no rule of when a slice's difference is
  established; and a row that moves under a change of no behaviour wants
  a first check that is not a trace: the functions out of line in one
  binary and not the other, as the investigator made by hand.

## Questions for the owner

**Q1. The facade.** (a) In-house, `spinext-trace` (pick): no download,
the smallest cost a slice, call sites that survive a later change of back
end. (b) `tracing` 0.1.44, already locked: the ecosystem's macros, a
subscriber and writer still written here, a cost a span not known. (c)
`profiling`: not suited (section 2).

**Q2. The file.** (a) Chrome JSON by hand (pick). (b) Perfetto protobuf
by hand: the recommended format, binary, and its `.proto` files are a
fetch for you to approve. (c) JSON now and (b) as a second writer when
cross-process traces need it: what the pick grows into. (d) FXT.

**Q3. Compiled in, or a feature.** (a) Stage sites always compiled in
`spinext-timing` and `spinext-metal`, item sites by feature (pick): any
judged binary can be traced as it is; the cost is one load at up to 300
sites a frame and a one-time risk to code generation, checked by a
judged comparison at t1 and t2. (b) Everything by feature: judged
binaries hold nothing; every trace is of a second build, and
`trace-diff`'s reproduction line is then needed on every use. (c)
Everything always compiled: one binary at both levels; 0.25 ms on a
judged Paris frame and a hard dependency in `spinext-core`, against
OQ-20.

**Q4. Per-instance work.** (a) Counts and "N items in T" only: names the
loop, never the step. (b) Also 1 in 64, in a `trace-items` build (pick).
(c) Also a level that records every instance: 30 ms on a 20 ms frame.

**Q5. The prebuilt `trace_processor_shell` on this machine.** (a) Steps
may run it, offline, on trace files they wrote, to check that a file
loads and to record the SQL beside `trace-summary` (pick): OQ-20's query
surface at no download; its version is not known and may lack the `query`
subcommand. (b) Not used: the two subcommands are the query path and the
UI check is yours by hand. (c) Fetch the current one: a download.

**Q6. A traced side in `compare`.** (a) The verdict `traced` on every
row (pick): the overhead is measured by the harness's own method and can
never read as a judgement. (b) `compare` refuses a traced side: simpler,
and the overhead is then measured by hand.

**Q7. The budgets.** 100 ns a slice, 3 ns a site, 300 slices a frame,
1.02 and 1.10 on `frame_cpu`, half for `reproduced`. (a) As stated
(pick). (b) Your figures, before t1.

**Q8. The demo window.** (a) Deferred (pick): its builder is traced; its
own loop (display link, present) is not, and no agent can run it. (b)
`demo --trace FILE` in t6, written when the window closes, run by you.

**Q9. Scripts.** (a) `build-rev.sh` reads `FEATURES` and writes
`target/timing-bin/REV+FEATURES` (pick; t4): two revisions' item-level
binaries by the usual route. `check.sh` unchanged; the feature clippy is
a recorded run. (b) Also a `check.sh` switch that clippies and tests each
instrumented crate with its feature. (c) No script change: item-level
binaries by a hand-run command in the report.

**Q10. Gating.** (a) t1 to t6 approved, run in order, a missed budget
stopping for you (pick). (b) t1 only, the rest after its measured costs.

## What approval covers

This design with its picks; the crate `spinext-trace` and its row in the
understanding ledger; a dependency on it in `spinext-timing` and
`spinext-metal`, and `serde_json` in `spinext-timing`; the feature
`trace-items` in `spinext-core`, `spinext-retain`, `spinext-metal`,
`spinext-simd` and `spinext-timing`; `run`'s three options and the three
subcommands; the flags `traced` and `trace-items-build`, the item
`trace`, the verdict `traced`; `spinext/TRACE.md`; the `.gitignore` line;
`build-rev.sh` reading `FEATURES`; steps t1 to t6 on branches off
`spinext`; `trace-summary.tsv` and `trace-diff.tsv` as committed tables
under D-47; OQ-48 and OQ-49 entered in `plan/open-questions.md`, OQ-20
amended and the roadmap's M5 item moved; about 4 hours alone on the GPU
(two judged comparisons, two overhead comparisons) [I: gate 3's five
comparisons and a probe took 8 hours]. No `SPEC.md`, `COUNTERS.md`,
protected file, existing test, trait, default block set or `check.sh`
change.

## Not known

- A slice's and a site's real cost, and so every figure of section 6;
  the new code's size.
- Whether Perfetto keeps a JSON time's decimals; how it names JSON
  arguments in `args.key`; whether the flow events bind as [mem] says.
  The Trace Event Format document itself could not be read.
- The prebuilt's version, and whether it has the `query` subcommand.
- Where a command buffer's time outside the markers sits; whether a flush
  buffer's GPU span can overlap a frame buffer's or another flush's.
- Whether a `trace-items` build reproduces a difference the judged
  binaries show: the reproduction line reports it, case by case.
- Whether the always-compiled sites move any function's inlining (t1's
  and t2's comparisons); what a `FEATURES` run of `spinext-timing`'s
  tests costs today.
- The renderer's exact site list, fixed by t2's test step from the code;
  the lent threads' shape once h3 is merged.
