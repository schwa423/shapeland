# 021 — Spinext: nested-slice tracing of the frame loop, with the GPU's times on the same timeline
Status: Draft
Answers: OQ-20 (the part for the Spinext frame loop: the facade, CPU
slices, the GPU's existing times on the same timeline, the trace file and
a query path; the Shapeland crates, wgpu-profiler, Tracy, os_signpost and
the Perfetto UI's assistant stay open). Amends design/009 (the verdict
list, `compare`'s counts line, `run`'s flags and options). Raises OQ-48,
OQ-49.

## Summary

**A new crate with no dependencies, `spinext-trace`, records nested
slices per thread; `spinext-timing run --trace` writes them, with the GPU
times the renderer's testing hooks already give, as a Chrome JSON trace
that the Perfetto UI opens; `spinext-timing trace-diff` prints which
slices' times differ between two builds' traces. Stage slices (tens a
frame, never one an instance) are always compiled in `spinext-timing` and
`spinext-metal` and cost one load a site while nothing records, so a
trace is of the very binary a comparison judged. A trace names the block
and the loop; inside a per-instance loop the function is named by a
sampling profile of the two judged binaries and by their symbols, not by
slices: an item level (1 instance in 64, by feature) is designed and held
back. A traced run is flagged and never judged. No download. No
`SPEC.md`, `COUNTERS.md`, `Renderer` trait or protected test changes.**

| Question | Pick | Section |
|---|---|---|
| Facade | in-house: `spinext-trace` and two macros, `scope!` and `span!`; not `tracing`, not `profiling` (Q1, Q14) | 2 |
| File | Chrome JSON, written by hand, one event a line; a Perfetto protobuf writer can follow behind the same recorder (Q2) | 4 |
| Compiled in | stage sites always (Q3) | 2, 6 |
| Finest slice | a stage or a batch (chain, pass), with its count of items; below that a sample of each judged binary (Q4) | 5, 8 |
| Code generation | `symbol-diff` of two binaries, in the first step (Q11) | 8 |
| Judged data | flag `traced`, verdict `traced` on every row, no mixing in a directory; trace files are never committed (Q6) | 7 |
| Query | `trace-summary`, `trace-diff`; Perfetto's SQL where the owner allows the prebuilt on this machine (Q5) | 8 |
| First unit | t1a, t1b and t2, accepted by a replay of a known difference (Q12) | Steps |

## Terms

- **Slice**: a named interval on one track, with up to four arguments.
  **Track**: one thread, or one kind of GPU work. **Site**: a place in
  the code that can record a slice. **Path**: a slice's name after its
  ancestors', joined by `/`.
- **Stage slice**: one per call of a stage of a frame. **Batch slice**:
  one per rasterize chain, flush, render pass or thread range. Neither
  is made per instance.
- **Session**: the recorder's state for one run; **recording** is on only
  inside a block's timed frames.
- **Self time**: a slice's duration less its children's.
- **Host time**: Mach absolute time, as nanoseconds or seconds. A
  **tick** of it is 125/3 ns, 41.67 ns, on this machine
  (`spinext-timing/tests/workloads.rs` 44-47 [R]).
- **The replay**: two binaries of one tree, the cache key's hash forced
  inline in one and out of line in the other (Steps).
- Marks: [R] read, file and line in `spinext/crates/` at `f92bef3`, or
  where said at `cd5aab8` on `spinext-019`; [M] measured, committed; [I]
  inferred; [W] an outside fact, its URL beside it, read 2026-12-22;
  [mem] from memory, unchecked. **°** marks a threshold this design sets.

## Context

Spinext has fixed rows per frame (`frame_wall`, `frame_cpu`,
`prepare_wall`; `workloads/bench_blocks.rs` 22-28 [R]), sampling
(`/usr/bin/sample` at 1 ms on the release binary,
`spinext/reports/paris-profile-2.md` 33-38 [R]) and GPU markers
(`spinext-metal/src/renderer.rs` 5002-5108 [R]). It has no nested
slices. Tracing sits in M5 (`plan/roadmap.md`) under OQ-20, whose
direction (Perfetto as the sink, a facade the core-portable crates take
only by feature or shim, names and arguments an LLM can query) binds
this design.

The case that moved it up: gate 3 found design/019's f0 and design/018's
h3b each adding 1.8 to 4 ms to `prepare_wall` on Paris frames that
re-rasterize, 35 to 80 ns an instance
(`spinext/reports/data/{f0,h3b}-bench/compare.tsv` [M]), and the rows
could not say where. f0's cause was then found by an investigator and
checked with `nm`: the raster-cache key's `Hash::hash` (`demo/frame.rs`
270-279 [R]) is inlined into the retention layer's map lookups in the
fast binaries and is a function of its own in the slow ones, h3b's among
them (`spinext/PROGRESS.md`, 2026-12-22 07:51). The fix, one attribute,
is `ab24a2c`, not yet in `spinext`.

What that case asks of a tool, and what each method gives:

- **The hash is called four times a key, in two stages.** Twice in the
  request, inside the placement loops (`spinext-retain/src/layer.rs` 331,
  334; 550, 553 [R]); twice in `finish`, under the commit (418, 425 [R]).
  Stage slices would have shown the rise in two paths,
  `place_instances` and `commit`, about half each [I], and none in the
  render call, the wait or the release. With the renderer's own slices
  under `commit`, its self time is the layer's, and the two paths share
  only the layer's maps: that is as far as slices at this level go.
- **A sample of each judged binary names the function.** A function of
  its own collects its own samples and an inlined one has none [I]; the
  symbols say the same in seconds. Neither needs a site or a second
  build.
- **It was code generation**, so a trace from a differently built binary
  might not have shown it at all, and sites added to the function that
  monomorphizes those lookups (`full()`, `demo/frame.rs` 916 on) are
  themselves a risk of the same kind.

So the design traces the judged binary at the stage level, hands the
question inside a loop to the sampler and the symbols, guards its own
sites with a symbol check, and proves itself on that case replayed.

## Goals / Non-goals

Goals: a question of the form "this row moved between two builds: where"
narrowed, from traces of the two judged binaries, to a block, a stage
and a loop, in minutes; the CPU's slices and the GPU's command buffers
on one timeline; judged timing untouched; a query path with no tool
beyond the tree.

Non-goals: traces of the Shapeland crates or across processes; a
protobuf writer; Tracy, os_signpost, Instruments' traces; wgpu-profiler
(`metal` uses `objc2-metal`, not wgpu; it stays for the Vello path); a
judged verdict from a trace (OQ-49); an evaluation of the Perfetto UI's
assistant (OQ-20's research item).

## Where the inputs disagree

- **`FlushTimes` is not in `spinext`.** It and `take_flush_times` are on
  `spinext-019` (`renderer.rs` 5474, 4358 there [R]); f0 also rewrites
  the flush that t2 puts sites in. t2 and t3 are built after f0 is in
  `spinext` (Steps).
- **Lent threads are not in `spinext`** (design/018's h3 is on
  `spinext-h3`). The recorder gives every thread a track; the slices on
  lent threads are t5's, when h3 is in.
- **Stage markers are GPU ticks with no offset to host time**, read at 1
  tick a nanosecond (`workloads/stages.rs` 266-279 [R]). Section 3 places
  them from the command buffer's end, within a bound the block already
  reports (OQ-48).
- **OQ-20 leans on trace_processor's SQL; none is installed.** A prebuilt
  `trace_processor_shell` (12.7 MB, dated 12 September) sits on this
  machine in the cache that Perfetto's wrapper script fills [W:
  https://perfetto.dev/docs/analysis/trace-processor]. Its version is
  not known and nothing below depends on it (Q5).
- **Perfetto's pages differ on JSON.** One lists what it imports (section
  4); the FAQ calls JSON "a legacy trace format ... supported on a
  best-effort basis" and recommends TrackEvent [W:
  https://perfetto.dev/docs/faq].

## Design

### 1. Scope

**Conclusion: always-compiled stage sites in the two crates that are
neither core-portable nor pure logic. `spinext-core` and
`spinext-retain` get nothing unless the item level is built.**

| Crate | Gets | How |
|---|---|---|
| `spinext-trace` (new, `spinext/crates/`) | the recorder | no dependency, `std` only, no Spinext type, no platform code |
| `spinext-timing` | the session, `--trace`, the writer and reader, the subcommands, the root `frame` slice (`workloads/host.rs` 252-287), `timed_frame`'s stages (`bench_blocks.rs` 504-545), the frame builder's (`demo/frame.rs` 768 on) | dependency |
| `spinext-metal` | CPU-side stage and batch slices (the batch calls, the flush, the render call, waits); its GPU times stay what `testing` returns | dependency; nothing in `Renderer`, `FlatRenderer` or `Intermediates` |
| `spinext-simd` | stage slices, a batch slice a range on its workers (t5) | dependency |
| `spinext-core`, `spinext-retain` | nothing; with the item level, the slices inside an item | then an optional dependency, feature `trace-items` |
| `spinext-cpu`, `spinext-sort`, `spinext-testkit` | nothing | |

The layer's time is the self time of the builder's `commit` slice once
the renderer's slices are its children (t2), so `spinext-retain` needs no
site. The demo window's own loop (`demo/window.rs`) is left for later
(Q8); the builder it shares with the bench blocks is covered.

### 2. The facade

**Conclusion: two macros over a recorder of our own. A site not
recording is one relaxed load of a static and a branch; its arguments
are evaluated only when recording.**

```rust
// spinext-trace. A site names itself with a literal; arguments are
// integers, floats or static strings, never formatted text.
scope!("flush", fills = n, chains = c);  // a slice to the end of the block
let s = span!("commit");                 // a slice until `s` drops
s.arg("value", value);                   // a value known later; at most 4
pub fn track_slice(track: Track, name: &'static str, host_s: (f64, f64),
                   args: &[(&'static str, Value)]);  // the harness's, for GPU work
pub fn counter(name: &'static str, value: u64);
impl Session {
    pub fn start(clock: HostClock, events_per_thread: usize) -> Result<Session, Busy>;
    pub fn record(&self, on: bool);
    pub fn name_thread(name: &'static str);  // registers the calling thread
    pub fn drain(&self) -> Drained;          // every thread's events, and the dropped count
}
```

| Option | In `Cargo.lock` | Why not, or why |
|---|---|---|
| (a) in-house (pick) | nothing needed | a 64-byte event into a per-thread buffer; one track per thread; fixed arguments; if the back end is ever swapped, the macros are the only place that changes |
| (b) `tracing` 0.1.44 | yes, through `winit`, without default features (`Cargo.lock` 2769-2782; `winit-0.30.13/Cargo.toml` 200-202 [R]); `std` adds `once_cell`, also locked (1722) | no subscriber or writer crate is locked or in the registry (`tracing-subscriber`, `tracing-chrome`: absent [R]), so both would be written here anyway, behind a dynamic `Subscriber` and field visitors; its cost a span is not known and not expected under ours |

`profiling` 1.0.18 is locked through `wgpu` with no back end, so its
macros are empty (`profiling-1.0.18/src/empty_impl.rs` [R]); it takes one
string argument and every back end but `tracing` is a download.

**Always compiled, or by feature.** A trace is worth most when it is of
the binary that was judged. So the stage sites are always compiled,
where their cost is bounded (section 6). The price is that every site
added, moved or removed changes hot code and can move its inlining: the
symbol check (section 8) is run at each such change. The other choices
are in Q3.

### 3. The recorder and the clock

**Conclusion: a slice's time is `std::time::Instant`, behind one
function; GPU times are placed on it through a bracketed read at the
session's start. Both are Mach absolute time, as the harness already
assumes and tests.**

- **Events.** A guard reads the clock when made and when dropped and
  writes one complete slice (site, start, duration, arguments) to its
  thread's buffer. Times are multiples of a tick; stage slices are
  microseconds and more. Buffers have a fixed capacity (`--trace-events`,
  default 2^18 a thread, 16 MB); a full buffer drops and counts.
- **No allocation and no first touch in a timed frame.** `Session::start`
  registers the measuring thread and touches its whole buffer. Any other
  thread registers through `name_thread`, called where it is spawned; one
  that records without it is `thread-N` and pays its registration (an
  allocation and the buffer's pages) at its first event, shown as a
  slice `register` on its track.
- **Recording** is turned on by the host around each timed frame
  (`host.rs` 266) and off after it; warm-up, set-up and probes record
  nothing. The host drains after a block's last probe and writes then.
- **One session a process.** `Session::start` fails while another lives.
  Recording is process-wide: a site run by another thread while one test
  records lands on that thread's own track, so a test takes the crate's
  test lock and asserts only on tracks of threads it named.
- **The mapping.** At the start the harness reads `now_ticks()`,
  `clock::now()` (the epoch E) and `now_ticks()`, eight times, and keeps
  the tightest bracket. E's host time H is its midpoint, through the
  timebase; its width is written to the file as `clock_slack_ns`. A CPU
  slice is at its time less E; a GPU time `g` (host seconds) is at
  `g · 10^9 − H`.
- **Why that is exact.** Rust's `Instant` on Apple reads
  `CLOCK_UPTIME_RAW`, which its source says "is identical to the result
  of mach_absolute_time()" (`library/std/src/sys/time/unix.rs` 55-67 of
  toolchain 1.100.1 [R]). `GPUStartTime` and `GPUEndTime` are host
  seconds on that clock (`renderer.rs` 5030-5043 [R]). The harness
  converts ticks with the timebase (`workloads/mod.rs` 1276-1279) and
  `tests/gpu_run.rs` 221-249 asserts, on real runs, that every GPU span
  lies inside its frame's wall span [R]. A `f64` of host seconds resolves
  1 ns up to 52 days of uptime.
- **The stages.** They are drawn only for a sampled render of one pass:
  the markers are the first pass's (`renderer.rs` 5078-5082 [R]), and a
  render of several passes carries `passes` on its `frame_cb` and no
  stage slice. Stage i runs from marker i's end to marker i+1's start
  (5002-5007 [R]); with e the last marker's end, it is placed at
  `gpu_end` less (e less marker i's end), in ticks at 1 a nanosecond,
  with the duration its row has. Each carries `cb_outside_span_us`, the
  bound on that placement: 6.7 µs of 16,001 on the sampled Paris zoom,
  0.00004 µs on Tiger's move [M, `f0-bench`]. A start before `gpu_start`
  is clamped and carries `clamped`.

### 4. The trace file

**Conclusion: Chrome JSON in its object form, strict, one event a line,
written by hand and read back by `serde_json` (locked, `Cargo.lock` 2260;
already a dependency of `spinext-testkit`).**

What is relied on. From Perfetto's page on other formats [W:
https://perfetto.dev/docs/getting-started/other-formats]: `ts` is in
microseconds; `X` (complete) events are slices; `C` events are counter
tracks; `M` events name processes and threads; `s` and `f` events are
flow arrows; the events load into the `slice`, `thread`, `process`,
`counter` and `args` tables; duration events must nest, and ones that
overlap go to an overflow track. From its importer [W:
https://raw.githubusercontent.com/google/perfetto/main/src/trace_processor/importers/json/json_trace_tokenizer.cc,
.../json/json_trace_parser.cc, .../common/flow_tracker.cc]: a fractional
`ts` or `dur` becomes `llround(value * 1000.0)` nanoseconds; a top-level
`metadata` object is stored as `json_metadata.*`; arguments are stored
under the prefix `args`; a flow is keyed by its `id`, `cat` and `name`
and not by `pid`; an `s` binds to the topmost open slice of its thread
at its time, an `f` does so only with `"bp":"e"`, and one that finds no
open slice is dropped and counted.

```json
{"traceEvents":[
{"ph":"M","pid":3,"name":"process_name","args":{"name":"bench-second/paris-1280x800/zoom; ..."}},
{"ph":"X","pid":3,"tid":1,"ts":1203.250,"dur":32351.792,"cat":"timing","name":"frame","args":{"sample":0}},
{"ph":"X","pid":3,"tid":1,"ts":1203.417,"dur":16322.875,"cat":"timing","name":"build","args":{}}
],"metadata":{"format":1,"level":"stage","clock_slack_ns":42}}
```

- A block is a process (`pid` its ordinal, `process_name` its name). Its
  threads are `tid` 1 (`measure`) upward; its GPU tracks are invented
  threads: `tid` 101 (`gpu frame cb`), 102 upward (`gpu flush cb`; a
  slice that overlaps the one before it takes the next), 111 (`gpu
  stages`).
- `ts` and `dur` carry three decimals; the `metadata` object holds the
  format version, the build, the level, `clock_slack_ns`, the dropped
  count and the run's `params`.
- **Flows are made by the writer, not recorded.** For a GPU slice that
  carries `value`, and the renderer's CPU `commit` slice (a leaf) of the
  same block with the same `value`, it writes an `s` at the midpoint of the CPU slice and an
  `f` with `"bp":"e"` at the midpoint of the GPU slice, both `cat`
  `flow` and `name` `commit`, `id` the block's ordinal × 2^32 + the
  value (each block makes its own renderer, whose timeline starts again:
  `bench_blocks.rs` 313 [R]).

| Option | For | Against |
|---|---|---|
| (a) Chrome JSON (pick) | text an LLM or `python3 -I` reads with nothing installed; our own reader is trivial; every feature used is on Perfetto's list | "legacy, best effort"; no track construct, so GPU work sits on invented threads; about 130 bytes a slice |
| (b) Perfetto protobuf TrackEvent, by hand | the recommended format; named tracks and counters with units [W: https://perfetto.dev/docs/reference/synthetic-track-event]; nanoseconds and flow ids [W: https://perfetto.dev/docs/getting-started/converting] | binary: nothing reads it without trace_processor; the field numbers must come from Perfetto's `.proto` files, a fetch to approve |
| (c) Fuchsia's FXT | the port's own format, binary, 8-byte words, typed arguments [W: https://fuchsia.dev/fuchsia-src/reference/tracing/trace-format]; Perfetto opens it | binary, the same; no track construct either; Perfetto recommends TrackEvent outside Fuchsia [W: the other-formats page] |

A crate is no shortcut: `perfetto-sdk` 1 wraps the C SDK and needs a
C++17 compiler, and `tracing-perfetto-sdk` 1 and `tracing-chrome` 0.7.2
need `tracing-subscriber` [W:
https://perfetto.dev/docs/getting-started/rust-sdk,
https://docs.rs/crate/tracing-chrome/latest]: all downloads. The
recorder's events are format-neutral; (b) is a second writer when
cross-process traces need it.

### 5. What is recorded

**Conclusion: stage and batch slices with counts as arguments; three
counter tracks; GPU command buffers and stages; flows from commit to
command buffer. The names live in a new file, `spinext/TRACE.md`, and a
test holds the code to it.**

| Track | Paths | Arguments |
|---|---|---|
| `measure` | `frame` | `sample`, `host_wall_us`, `host_cpu_us` (the host's reads, which span more than the rows `frame_wall` and `frame_cpu`: section 8) |
| | `frame/build/shift`, or `frame/build/full/` with `resolve`, `place_instances`, `place_groups`, `commit`, `assemble` | `full`: `instances`, `culled`, `clipped`; `commit`: `prepared`, `segments`, `placed`, `uploaded` (`Built`, `SecondBuilt`, `demo/frame.rs` 521-552, 627-660); each loop: `items` |
| | under the builder's `commit`: the batch calls (`rasterize_all`, `rasterize_placed_all`, `rasterize_checked_all`), and under them or under `render_call`: `flush/` with `plan`, `write_tables`, `encode/chain`, `commit` | `flush`: `fills`, `chains`, `early`, `items` (`FlushLog`); `write_tables`: `bytes`; `chain`: `fills`; `commit`: `value` |
| | `frame/render_call/` with `frame_tables`, `encode/pass`, `commit` | `passes`; `commit`: `value` |
| | `frame/wait`, `frame/release` | `items` |
| `gpu frame cb` | `frame_cb` | `value`, `keys`, `passes` |
| `gpu flush cb` | `flush_cb` | `value`, `early` (`FlushTimes`) |
| `gpu stages` | `place`, `sort`, `segment`, `composite` | `cb_outside_span_us`, `clamped` |
| counters | `rasters_held`, `flats_held`, `flat_bytes_held`, once a frame | |

- **The renderer's sites** follow its functions as f0 leaves them
  (`flush_queue` 1785, `early_flush` 1806, `plan_flush` 742,
  `write_tables` 2057, `encode_and_commit` 2223, `render_in_place` 1457,
  `render_stages` 2879, `issue` 3015, `InPlace::wait` 1084 [R, at
  `cd5aab8`]); t2's test step fixes each in `TRACE.md` from the code it
  is built on.
- **A GPU slice's `value`.** `RenderTimes` has none (`renderer.rs`
  5030-5053 [R]). `timed_frame` reads `InPlace::value` (986-993) from the
  token before it drops it and gives it to the frame's `frame_cb` when
  the frame recorded exactly one render. A frame with no damaged tile
  has no command buffer, no `frame_cb` and no flow. A `flush_cb` takes
  `FlushTimes::value`.
- **Names** are lower-case literals, unique along a path, never built at
  run time; `cat` is the crate. A renamed slice is a diff of `TRACE.md`
  (Q13). The test scans the sources for the macros' literals, so it
  covers sites no test runs.
- **A stage slice with `items`** is the "N items in T" form:
  `trace-summary` prints its nanoseconds an item. That is the finest
  slice: `place_instances` over 50,620 instances, not 50,620 slices.
- **Slices are wall time.** Off-CPU time shows in the slice it falls in;
  the root's two arguments say whether a frame had any.
- **Threads.** Lent threads and `simd`'s workers each get a track and one
  batch slice a range (t5).

**The item level, designed and not built (Q4).** A third macro,
`item!(i, "instance")`, opens an item scope; iteration `i` records, with
the slices inside it (`place`, `box`, `clip`, `request`; in the layer's
commit loop; in `spinext-core` `flatten`, `prepare`, `place`), when
`i % 64 == 0`, the same instances in both traces. What stands against
building it now:

- An item's steps are of the order of a tick and of their own recording:
  409 ns an instance on Paris zoom [M: 20.7 ms over 50,620] against 42 ns
  a tick and 40 to 100 ns a slice [I]. Differences between two traces
  survive, as sums over a frame; absolute times do not.
- An inner site must know whether its item is sampled: per-thread state,
  which on macOS is a call, not a load [mem]. With the level on, about
  250,000 such reads a Paris frame.
- It needs a feature in five crates, an optional dependency in
  `spinext-core` and `spinext-retain`, and a second build whose sites
  surround the very lookups that flipped.

What it gives that a sample does not: paired instances, arguments, and
steps inside one function with no symbol of their own.

### 6. Granularity and overhead

**Conclusion: the budgets below are promises; a step that misses one
stops for the owner.**

| What | Budget | How it is read |
|---|---|---|
| A site, nothing recording | 3 ns° | `spinext-timing trace-cost` (10^6 sites, median of 5) |
| Slices a frame | 300° | t2's Run: `trace-summary`'s slices a frame for every `bench` and `bench-second` block, the largest; a test that the count is equal for N and 4N instances |
| The judged binary | no `frame_wall` or `frame_cpu` row established slower | `symbol-diff` first (section 8); then `compare`, `spinext`'s tip against the branch's, 16 runs a side, `bench,bench-second`, before t1b's merge and before t2's; a slower row is run again (D-66), and one that repeats is fixed or the step is not merged |
| A recorded slice | 100 ns° | `trace-cost`; a test with a counting allocator: no allocation in 10^4 slices; a test bound of 1 µs only (a loaded machine must not fail the check) |
| A traced frame | `frame_cpu` at most 1.02° of untraced where that is 2 ms or more; at most 30 µs° more below | `compare BIN BIN --b-arg --trace-discard`, 16 runs a side, `bench:paris-1280x800`, `bench-second:paris-1280x800`, `bench-second:tiger-1280x800`. Missed when a `frame_cpu` row's `ci_lo` is over 1.02, or, under 2 ms, when `median_b` less `median_a` is over 30 µs |

The item level, if built: a traced Paris zoom at most 1.15° of the same
build untraced, read the same way. Recording every instance is not
offered at all: 50,620 instances of about six slices at 100 ns is 30 ms
on a 20.7 ms frame [M, `f0-bench`, side A].

### 7. Judged timing stays clean

**Conclusion: nothing judged ever comes from a traced run, by flag, by
verdict and by directory; a trace file cannot be committed by accident.**

- **Flags and items.** A run with `--trace` or `--trace-discard` gains
  the flag `traced` and the item `trace` (`level`, `events`, `dropped`,
  the file's bytes and SHA-256; never a path), as `--busy-loop` gains its
  own (`run.rs` 431-447, 792-799 [R]).
- **`compare`.** When any run of either side is `traced`, every row's
  verdict is `traced`, the first in design/009's order, before `probe`:
  figures, ratio and interval as usual, no judgement, as `paced` (D-44;
  `compare.rs` 392-414 [R]). The header gains an item `traced`, and the
  counts line `, traced N`, only when N is over 0, as `outputs` appears
  only when it has something to say (1153 [R]). So an untraced
  comparison's file and lines are byte for byte today's, and the tests
  that assert the counts line whole stand (`compare.rs` 1990, 2220;
  `tests/compare.rs` 545-552 [R]).
- **Directories.** `run` refuses an output directory whose earlier runs
  differ from it in the flag, so no `summary.tsv` mixes them.
- **Gates and check tiers.** A session exists only under the two
  options, which no gate and no existing test passes.
- **D-41.** A trace holds the name `spinext-timing`, block names, thread
  names given through `name_thread`, site names, numbers, the build and
  the run's `params`. It holds no other process's name, no path, no host
  or user name, no date; times start at the session's epoch.
- **D-46, D-47.** `--trace` writes `DIR/run-N.trace.json` beside the
  run's samples; `.gitignore` gains `*.trace.json`, and `compare
  --export` copies only its five tables. `--trace-discard` records and
  writes nothing, for the overhead comparisons: at up to 1 MB a block,
  16 traced runs of `bench,bench-second` would be about 1.3 GB [I].
  What a report may commit is `trace-summary.tsv` or `trace-diff.tsv`,
  each header recording the SHA-256 and size of the traces (and of the
  judged table) it came from, never a path, exported under the names
  check the timing tables pass. A sampler's output holds paths and is
  never committed.

### 8. How it is used

**Conclusion: one option to record, three subcommands to read, the
sampler and the symbols below a loop, the UI by hand. No test or agent
opens a window.**

```text
spinext-timing run --out DIR --blocks UNIT --trace [--trace-events N]
spinext-timing trace-summary DIR|FILE... [--out TSV]
spinext-timing trace-diff --a DIR... --b DIR... [--judged COMPARE.TSV]
    [--top N] [--out TSV]
spinext-timing symbol-diff BIN_A BIN_B
spinext-timing trace-cost
```

- **`trace-summary`**: a row per block, track and path: frames, slices a
  frame, inclusive and self time (medians over frames, in µs, upper
  convention as `stats`), `items`, nanoseconds an item. Its header
  carries `trace-cost`'s two figures.
- **`trace-diff`**: the rows of both sides joined by block, track and
  path, with each side's self time, the difference, the ratio and the
  difference an item, largest difference first. Several runs a side are
  medians of run medians. It establishes nothing (OQ-49). Where a
  leading difference lies in a slice with `items`, it prints the block to
  sample and the `symbol-diff` command.
- **The reproduction line.** The traced run writes its rows as any run
  does. With `--judged` and three or more traced runs a side,
  `trace-diff` sets each block's difference in the row `frame_cpu`, from
  the traced runs' own `summary.tsv`, beside the judged table's, with
  the traced runs' range, and says `reproduced` when the traced
  difference is at least half° of the judged, else `not reproduced`. The
  root's `host_cpu_us` is not used: the host's read spans the counter
  resolve and more, which `timed_frame`'s own reads leave out (`host.rs`
  264-268; `bench_blocks.rs` 512, 531 [R]).
- **Reading a result.** The self-time differences sum to the frame's. One
  path holding most of it names the stage. Several paths that share one
  callee is a finding too: it names the callee's owner. A difference
  spread evenly over every path names no stage.
- **`symbol-diff`**: the functions of the workspace's crates that are
  out of line in one binary and not in the other, from `nm`, names less
  their hashes. It is the first check when a row moves under a change of
  no behaviour, and at every change of a site.
- **Below a loop.** `spinext-timing run --blocks UNIT --samples N` on
  each judged binary under `/usr/bin/sample PID 10 1`, as
  `paris-profile-2.md` does: the trace says which block and loop, the
  two samples which function.
- **The UI.** The owner opens the file at ui.perfetto.dev with "Open
  trace file" [W: https://perfetto.dev/docs/visualization/perfetto-ui];
  the UI can use "the built-in WebAssembly runtime that runs in the
  browser" [W: https://perfetto.dev/docs/visualization/large-traces].
  Neither page says where the file goes; the trace holds no name.
- **SQL.** With Q5 (a), a step may run the prebuilt binary itself, never
  the wrapper script (which fetches), on a file it wrote: `query -f
  FILE.sql TRACE` is the documented form [W:
  https://perfetto.dev/docs/reference/trace-processor-cli]; slices are
  `slice(ts, dur, name, depth, parent_id, track_id, arg_set_id)` with
  `args(arg_set_id, key, int_value, string_value, real_value)` and
  `flow(slice_out, slice_in)` [W:
  https://perfetto.dev/docs/analysis/sql-tables]. `TRACE.md` then gains
  the query that reproduces `trace-summary` and one that reads an
  argument by key.

### 9. The test cycle

**Conclusion: about 10 s° more on the default full tier over t1 to t3;
nothing is behind a feature unless the item level is built.**

- `spinext-trace` (about 600 lines with tests) and about 1,600 lines in
  `spinext-timing`: 2 to 3 s of build [I: design/020's 32,000 lines in 22
  to 35 s]. One new test executable in each of `spinext-trace`,
  `spinext-timing` (GPU: a traced block of two samples on the Glyph
  scene, and t3's) and `spinext-metal` (t2), about 2 s each with their
  runs [I: `spinext/reports/test-cycle.md`]; the rest are unit tests in
  executables that exist.
- **Android.** The recorder is clippied for `aarch64-linux-android` in
  every fast tier that names it [I]; the full tier's list is fixed in
  `check.sh` (line 79 [R]) and gains it under Q9 (a).
- Tests are on the Glyph scene, the demo's snippet and hand-made traces.
  None opens a window.

## Steps

Each built step follows a test step by a different agent (D-19), on a
branch off `spinext`. A reviewed draft may be built on such a branch
before approval and is never merged until the owner approves (D-83 item
3). **Bases: t1a and t1b on `spinext` after the inlining fix `ab24a2c`
is merged, so that their comparisons are not exposed to that flip; t2
and t3 after design/019's f0 is in `spinext`, whose flush they
instrument.** "Run" is a one-off the step's report records; each report
opens with the result named last.

| Step | Builds | Must pass |
|---|---|---|
| t1a | `spinext-trace`; in `spinext-timing`: `--trace`, `--trace-discard`, the flag and item, the directory refusal, `compare` refusing a traced side, the writer and reader, `frame`, `timed_frame`'s and the builder's stage slices, the counters, `trace-summary`, `symbol-diff`; `TRACE.md`; the `.gitignore` line | slices nest by guard order; two threads, two tracks; no session, or recording off: no event, no allocation; a full buffer drops and counts; an event's time lies between two `now_ticks()` reads around it, and `clock_slack_ns` is at most 5 µs°; the file is strict JSON and reads back equal to the nanosecond; a traced block of 2 samples has 2 `frame` slices, each stage once, children inside parents, pixels equal the reference's; equal slice counts for N and 4N instances; the macros' literals equal `TRACE.md`'s; `symbol-diff` on two hand-made symbol lists; `cargo build --offline` succeeds and `Cargo.lock`'s diff is the new path package and its dependency lines. Run: `symbol-diff` of `spinext`'s tip and the branch's, any function of the frame path stopping the step. Opens with: the slices a frame, and that list |
| t1b | `trace-diff`, the verdict `traced` in place of the refusal, `trace-cost` | every row `traced` and the counts line's `traced N`; an untraced `compare.tsv` and its lines unchanged; `trace-diff` on hand-made traces: self times, order, both reproduction lines, none under three runs a side. Run: `trace-cost`; the replay at the stage level; the judged comparison of section 6. Opens with: `trace-cost`'s two figures against 100 and 3 ns, and the replay's top rows |
| t2 | `spinext-metal`'s CPU-side stage and batch slices | with a session and without: equal pixels, `FlushLog`, `FrameLog`, `KeyLog`; `flush`'s `chains` equals the log's and the `chain` slices'; counts independent of instances at equal chains. Run: `symbol-diff`; the replay; section 6's slices a frame; the judged comparison. Opens with: the replay's top rows and its minutes |
| t3 | the GPU tracks, the stage placement, the flows | a `frame_cb` a render, its start and duration `RenderTimes`' to 1 ns, inside its `frame`; a `flush_cb` an entry of `take_flush_times`; each stage's start and duration as section 3 gives them; no stage slice on a render of two passes; an `s` and an `f` a commit, ids distinct across two blocks. With Q5 (a): the `stats` rows `flow_no_enclosing_slice`, `flow_duplicate_id`, `flow_end_without_start`, `slice_spill_overlapping_complete_event` and `json_parser_failure` are 0 on a traced block and `flow` has a row a commit; without it the flows are unverified until the owner looks. Opens with: flows bound over commits |
| t4 | only on the owner's word (Q4): the item level of section 5 | `cargo tree` of a default build of `spinext-core` and `spinext-retain` shows no `spinext-trace`; recorded iterations are those with `i % 64 == 0`, in two runs alike, the others record nothing; a crate's empty macros still use the index; pixels and logs equal. Run: the replay at the item level. Opens with: its ratio against 1.15 |
| t5 | `spinext-simd`'s stage slices; a batch slice a range on lent threads, when h3 is in `spinext` | a batch slice a range on each worker's track; equal pixels at 1, 2 and 3 threads |
| t6 | the overhead comparisons of section 6; report `spinext/reports/tracing.md` with every prediction against its figure; `plan/` updated | a missed budget stops for the owner |

**The replay.** Two binaries of the step's tree: as it is (`ab24a2c`
forces the hash inline) and with `#[inline(never)]` on it, a one-line
patch on a scratch branch that is never merged. One known cause, about
2.5 ms of `frame_cpu` on `bench-second` Paris 1280 zoom (`PROGRESS.md`,
2026-12-22 07:51). Three traced runs a side of
`bench-second:paris-1280x800`, then `trace-diff`. The report records the
minutes from two binaries to the answer.

Mutations, run and restored (D-19): a child's time added to its parent's
self time; H taken as the bracket's later read plus its width; the sign
of `g · 10^9 − H`; stages laid end to end from `gpu_start`; a flow id
without the block; a traced run without its flag; a mixed directory
accepted; a full buffer that drops without counting; a verdict left
`established` on a traced side.

## Predictions

| Part | Figure | False if |
|---|---|---|
| recorder | a recorded slice 40 to 100 ns [I: two clock reads and a 64-byte write]; a site not recording about 1 ns [I] | over 100 ns°; over 3 ns° |
| stage level | 30 to 100 slices on a `bench` or `bench-second` frame [I: Paris makes 2 to 5 chains, design/019] | over 300°, or a count that follows instances |
| symbols | t1a's and t2's sites move no function of the frame path in or out of line | one does: the step stops before any GPU time is spent |
| judged rows | before against after: no `frame_wall` or `frame_cpu` row established slower | one that repeats (D-66) |
| the replay, t1b | the difference lies in `place_instances` and `commit`, their sum at least half° the `frame_cpu` difference; `render_call`, `wait` and `release` each under a tenth° of it | otherwise: the stage level does not find a known per-instance cause, and the design stops for the owner |
| the replay, t2 | the same, with `commit`'s part in its self time and none in the renderer's slices under it; the reproduction line says `reproduced`; under 20 minutes° from two binaries to the answer [I: two builds, six runs of one unit] | otherwise, the same; over an hour, the bisection's time, the tool is no gain |
| traced | Paris zoom `frame_cpu` within 1.01 [I: 100 slices at 0.1 µs of 20.7 ms] | `ci_lo` over 1.02° |
| clock | every GPU slice inside its frame's `frame` slice | one outside: section 3's mapping, or the driver's clock, is not as read |
| one binary twice | no path's self time differs by over 0.5 ms° on Paris zoom, three runs a side [I: runs differ by about 3%, D-44] | larger: three a side cannot place 1.8 ms |
| file | at most 1 MB° a block of 31 frames [I: 100 × 31 × 130 bytes] | over |
| check | the default full tier at most 10 s° longer after t3 | over |

How the replay splits between the two paths is not predicted beyond
that: four call sites suggest halves, no more.

## Testing plan

As Steps. Tests that start a session take the recorder's test lock. No
existing test is believed to need an edit; if a test step finds one
failing unedited, it stops for the owner (D-16).

## Portability notes

Android on Vulkan is a target (D-103). **Not Apple's:** the recorder
(plain `std`; its clock is `Instant` behind one function, `clock::now`,
the only place a platform would differ), the macros, the file, the
writer and reader, `trace-summary`, `trace-diff`, the stage sites.
**Apple's, all outside the recorder:** the mapping of that clock to
Mach host time and so to Metal's command-buffer times; the stage markers
(Metal counter sampling); `symbol-diff`'s `nm` as invoked and the
sampler. On Vulkan the GPU tracks would need timestamp queries and their
calibration to the CPU's clock [mem: the calibrated-timestamps
extension]; that is not designed. `spinext-core` and `spinext-retain`
gain nothing, as OQ-20 requires, and `shapeland-frameloop` could take
the recorder as they would: by feature. Nothing crosses the renderer
boundary: a drop-in renderer implements no tracing, and its time shows
as the caller's slice.

## Alternatives considered

- **Everything behind a feature.** The judged binary holds no tracing
  code, and a trace comes from another binary: the case that prompted
  this design might not have reproduced in it (Q3).
- **The item level always compiled.** About 250,000 loads on a Paris
  frame: 0.25 ms of 20.7 at 1 ns, 0.76 ms at the 3 ns budget [I], in
  every judged frame, and a dependency in `spinext-core`.
- **Raw Mach ticks as the recorder's clock.** An exact mapping and a
  cheaper read, for one `extern` and Apple-only code inside the recorder,
  against D-103.
- **A `trace` subcommand that writes no `runs.tsv`.** Loses the machine
  state and the rows beside the trace, which the reproduction line needs.
- **Begin and end events instead of complete ones.** Twice the lines; the
  guard has the whole slice when it drops.

## Open questions introduced

- **OQ-48 — Where a GPU stage's ticks sit in host time.** `MTLDevice`
  has `sampleTimestamps:gpuTimestamp:` (bound in `objc2-metal` 0.3.2
  [R]; that it returns a matched pair of host and GPU times is [mem]).
  One more `testing` hook would place stage slices exactly and test the
  1 tick a nanosecond reading.
- **OQ-49 — When a located difference is established.** `trace-diff` and
  two samples report with no rule of when a slice's or a function's
  difference is established, as OQ-46 for two blocks of one build.

## Questions for the owner

Each pick is (a).

**Q1. The facade.** (a) In-house, `spinext-trace`: no download, the
smallest cost a slice, and call sites that survive a change of back end.
(b) `tracing` 0.1.44, already locked: the ecosystem's macros and a path
to its Perfetto bridge later; a subscriber and writer are still written
here, and its cost a span is not known.

**Q2. The file.** (a) Chrome JSON by hand: text, read by anything, with
Perfetto's importer supporting it on a best-effort basis. (b) Perfetto
protobuf by hand: the recommended format, but binary, and its `.proto`
files are a fetch for you to approve. (c) FXT: the port's format, also
binary, with no reader here but Perfetto. Under (a), (b) can be added as
a second writer when cross-process traces need it.

**Q3. Compiled in, or a feature.** (a) Stage sites always compiled in
`spinext-timing` and `spinext-metal`: any judged binary can be traced as
it is; the cost is one load at up to 300 sites a frame, and a risk to
code generation at every change of a site, met by `symbol-diff` and a
judged comparison. (b) Everything by feature: judged binaries hold
nothing; every trace is of a second build, which may not show what the
judged one does.

**Q4. Work inside a per-instance loop.** (a) The trace stops at the loop
and its nanoseconds an item; the function is named by a sample of each
judged binary and by `symbol-diff`; the item level (t4) is built only
when a case arises that those cannot split, on your word then. Costs no
code in `spinext-core` or `spinext-retain`. (b) The item level built
now: also gives paired instances, arguments and steps with no symbol,
for a feature in five crates, a second build that may not reproduce the
judged one, and times near the clock's tick. (c) Neither: counts only,
and the next such case is bisected as this one was.

**Q5. The prebuilt `trace_processor_shell` on this machine.** (a) Steps
may run that binary, offline, on trace files they wrote, to check that a
file loads, that flows bind, and to record the SQL beside
`trace-summary`: OQ-20's query surface at no download; its version is
not known and may lack the `query` subcommand. (b) Not used: the
subcommands are the only query path, and whether a file loads and its
flows bind is yours to see in the UI. (c) Fetch the current one: a
download.

**Q6. A traced side in `compare`.** (a) The verdict `traced` on every
row, from t1b: the overhead is measured by the harness's own method and
can never read as a judgement. (b) `compare` refuses a traced side, as
t1a leaves it: simpler, and the overhead is then measured by hand.

**Q7. The budgets.** 100 ns a slice, 3 ns a site, 300 slices a frame,
1.02 on `frame_cpu` read on `ci_lo` (30 µs under 2 ms), half for
`reproduced` and for the replay. (a) As stated. (b) Your figures, before t1a.

**Q8. The demo window.** (a) Deferred: its builder is traced; its own
loop (display link, present) is not, and no agent can run it. (b) `demo
--trace` in t6, written when the window closes, run by you.

**Q9. Scripts.** (a) `check.sh`'s Android list gains `spinext-trace`,
one word, so that the full tier holds the recorder to building for
Android (D-103). (b) No script change: it is clippied for Android only
in fast tiers that name it.

**Q10. Gating.** (a) t1a to t3, t5 and t6 approved, run in order, a
missed budget or a failed replay stopping for you. (b) The first unit
only (Q12), the rest after its report. Either costs little time: a
reviewed draft may be built on a side branch meanwhile and is not merged
before you approve (D-83 item 3).

**Q11. The symbol check.** (a) `symbol-diff` is part of this design, in
t1a: it is what confirmed the cause, takes seconds and no GPU, and guards
this design's own sites. (b) It stays a hand-run `nm`; the judged
comparison, hours of GPU, is the only guard.

**Q12. The first unit.** (a) t1a, t1b and t2 together, accepted by the
replay after t2: t1 alone shows the rise in two paths and cannot say
that the half under `commit` is not the renderer's. (b) t1a and t1b
alone, knowing that.

**Q13. `TRACE.md`'s standing.** (a) Not protected: a renamed slice is a
step's diff, reported; cheap while the names are young. (b) Protected
once t2 is merged, as `COUNTERS.md` became (D-16): names then change only
with your approval, and committed tables stay comparable.

**Q14. The macros' names.** (a) `scope!` and `span!` as here: a site
gives a name only (the category is the crate), so the form differs from
Fuchsia's anyway, and a later rename is mechanical. (b) Names and
argument form after Fuchsia's Rust tracing macros (`duration!`,
`counter!`, `flow_begin!` [mem]; you would give them, since agents do
not read that tree): the habits OQ-20 wants carried to the port.

**Q15. If the item level is built: its feature in the full tier before a
merge.** (a) `trace-items` joins the `FEATURES` of that tier, as
`baselines,app-blocks` do: the feature code cannot rot unseen, for the
seconds of one more feature. (b) Only when a step touches an
instrumented loop.

## What approval covers

This design with its picks; the amendment of design/009 (the verdict
`traced` and its place, the counts line, `run`'s flag `traced`, item
`trace` and three options, four subcommands); the crate `spinext-trace`
and its row in the understanding ledger; a dependency on it in
`spinext-timing`, `spinext-metal` and `spinext-simd`, and `serde_json`
in `spinext-timing`; `spinext/TRACE.md`; the `.gitignore` line;
`check.sh`'s Android list; steps t1a and t1b on `spinext` after
`ab24a2c`, t2 and t3 after design/019's f0, t5, t6; the replay's
scratch branch; `trace-summary.tsv` and `trace-diff.tsv` as committed
tables under D-47; OQ-48 and OQ-49 entered in `plan/open-questions.md`,
OQ-20 amended and the roadmap's M5 item moved; about 4 hours alone on
the GPU (two judged comparisons, the overhead comparison, the replays)
[I: gate 3's five comparisons and a probe took 8 hours]. Not t4. No
`SPEC.md`, `COUNTERS.md`, protected file, existing test, trait or
default block set changes.

## Not known

- A slice's and a site's real cost, and so section 6's figures; the new
  code's size.
- How the replay splits, and whether three runs a side place it.
- Whether t1a's sites in `full()` move any function's inlining: the
  symbol check and the judged comparison say.
- The exact key of a JSON argument in `args`; which later slice takes an
  `f` without `"bp":"e"` (not relied on); the Trace Event Format
  document's own wording, the format facts here resting on Perfetto's
  page and importer.
- The prebuilt's version, and whether it has the `query` subcommand.
- Whether a flush buffer's GPU span can overlap a frame buffer's or
  another flush's (the writer's lanes allow for it).
- The renderer's exact site list, fixed by t2's test step from f0's
  code; the lent threads' shape once h3 is merged.
