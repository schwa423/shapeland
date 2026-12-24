# 009 — Spinext timing harness
Status: Approved (2026-12-17); amended 2026-12-17 (probes after each block and at the cadence, D-40; process names kept out of committed files, D-41; back-to-back rows are the benchmark metric and paced rows are reported, not judged, D-44; a row is not judged when its block's probes drift or its median is near zero, D-45; per-sample files stay on the machine under `target/timing-data/`, their checksums in the committed tables, D-46, D-47); amended 2026-12-24 (a block whose GPU probe alone moved is judged by parts, D-166)
Answers: OQ-33 (b). Carries out D-35; prepares D-37 items 3 and 4.

## Summary

One program, `spinext-timing`, in a crate of its own, replaces the five
timing examples. It runs every renderer (`cpu`, `simd`, `metal`, and the
Vello baselines behind a cargo feature) under one method: the measuring
thread on a production-like profile (D-35), the machine's state recorded
per run and per sample so a slow-state sample can be recognized from the
data, results summarized as medians and quartiles over many runs with
the share of slow samples reported beside them, and a comparison of two
builds as a built-in, alternated operation.

Whether the harness must be a windowed, frontmost app is not known, and
decides much of its shape. So the first GPU step after the skeleton is
an experiment: three variants of one program, measured for how often
they land in the slow state (step t4). Every workload runs unchanged
from the command line and inside the windowed app, whatever the
result; the result decides which host the reported figures come from.

The figures the harness reports as a renderer's cost, and the only
rows a comparison judges, are back-to-back rows (D-44): the machine
warm, the rows steady to a few percent from run to run. Paced rows
are reported beside them and never judged; paced work is limited to
the experiment, which asks what setup brings a paced frame closest to
its back-to-back cost, and to one cross-renderer table.

The renderer changes only through its test extension trait (D-37 item
2): GPU start and end times in the probe, the in-place render recorded
too, and read access to the target buffer and, later, the command queue
(section "The window").

## Context

- S4's timing was taken by five programs written one per question
  (`spinext/crates/spinext-metal/examples/{timing,stage_timing,paced_cpu,reference_timing}.rs`,
  `spinext/crates/spinext-simd/examples/timing.rs`; `spinext-cpu`'s
  `timing` example prints a sixth table).
- **The slow state**
  ([s4f2-reference/README.md](../spinext/reports/data/s4f2-reference/README.md)):
  any one run has rows at about 1.3 to 3.3 times their reference,
  whichever binary made it; a scene's whole rasterize chain is
  sometimes 1.6 to 2.8 times slow, every stage together (runs with
  such a scene: 3 of 36 for the old binary, 9 of 36 for the new, over
  balanced runs). Nothing recorded the GPU's clock or power state,
  its other clients, which app was frontmost, or the thermal state.
  Comparisons were trustworthy only as medians over 92 alternated
  runs, arranged by hand.
- **Paced frames**
  ([s4-metal-performance.md](../spinext/reports/s4-metal-performance.md),
  "The paced full redraw's CPU time"): with one frame every 16.7 ms and
  the measuring thread at user-interactive quality of service, `metal`'s
  frames started on an efficiency core in 11 to 24 of 31 frames; those
  took 1.3 to 1.8 times the others; a fixed arithmetic loop ran 3.1 to
  3.6 times slower at a paced frame's start than back to back; the GPU's
  own time doubled when paced (2.94 against 1.44 ms on Glyph).
- Every timing run so far was a child of a desktop app's shell, whose
  foreground state changed during the day.
- D-35: the harness shows the renderer in its best light, never on an
  efficiency core; S4's paced figures are restated once it does
  ([s4.md](../spinext/reports/s4.md), "Headline measurements"). D-37
  item 3 and 4: what `InPlace` promises, and whether
  `render_in_place()` keeps its `damage` parameter, wait for this
  harness to show how a target is presented.

## Terms

- **Run:** one process executing a fixed list of blocks once (about
  17 s for the stage set). Runs are the unit of statistics: samples in
  one run share the machine's state and are not independent.
- **Block:** one workload (scene, frame kind, renderer, cadence) timed
  for a number of samples after a warm-up. **Sample:** one timed frame
  or stage.
- **Cadences:** **b2b**, frames back to back; **paced**, frames started
  at a fixed period by a sleep, as S4 did; **display-paced**, frames
  started by the display's callback (`CAMetalDisplayLink`) in a
  window.
- **Thread profile:** what the measuring thread and the process tell
  the scheduler (section "The thread profile").
- **Core type:** performance (P) or efficiency (E). On this machine
  (MacBookPro18,2, M1 Max, macOS 26.6.2) CPUs 0 and 1 are E, 2 to 9 P:
  the device tree's `cpu0` and `cpu1` carry `cluster-type` "E", and
  `sysctl hw.perflevel1.logicalcpu` is 2.
- **Slow state:** a run, or a block within it, whose samples sit well
  above the same block's value in other runs. Detected from the data as
  "Measurement method" defines; never asserted from one row.
- **Calibration probes:** a fixed CPU loop (20,000 dependent
  multiply-adds, as `paced_cpu.rs` has) timed by thread CPU time, and a
  fixed GPU kernel (one dispatch of known work) timed by its command
  buffer. They measure the machine's speed beside the workload: a slow
  probe marks a slow clock, a fast probe beside a slow workload points
  at the workload. Both run before and after every block. In a paced
  or display-paced block they also run at the cadence itself: one
  probe frame in every 30, in a frame slot that carries no timed
  frame, so that the state the paced frames meet (a GPU or core that
  idled down in the gap) is measured, not the state before the
  warm-up. Probe frames are not samples; their cost (estimated at 2
  to 5 ms per block before and after, under 1% of a block) is
  reported once measured.
- **Variant:** one way of running the harness, V1 to V3 in the
  experiment.
- **A/B comparison:** the same blocks run by two builds, alternated.

## Goals / Non-goals

Goals:

1. **Production thread profile** (D-35): the measuring thread, and
   `simd`'s workers, set up as a compositor's render thread would be;
   the profile read back and recorded; the core type of every sample
   recorded.
2. **Back-to-back rows are the metric; pacing is measured as a gap**
   (D-44): every reported cost and every comparison verdict comes
   from back-to-back rows, including whole-frame wall and CPU rows
   so that a renderer's CPU side is in the metric. Paced frames, by
   sleep on the command line and by the display at its refresh rate
   in a frontmost window, are measured to find the setup that brings
   them closest to back-to-back, and are reported as that gap.
3. **Machine state controlled where it can be, recorded where it
   cannot**, so that a slow-state sample is identifiable from the data
   (section "Machine state").
4. **Comparisons as an operation:** `spinext-timing compare A B`
   alternates two builds, summarizes, and says whether a difference is
   established by a stated rule.
5. **Two hosts, one set of workloads:** every workload is written once
   and runs from the command line and inside the windowed app, with
   the same blocks, sample counts and output files; display pacing and
   the present are the only things the app alone has. The experiment
   decides which host is the reference for a reported figure, not
   which host exists.
6. **One harness for all renderers:** `cpu`, `simd`, `metal`, and the
   baselines (`vello_hybrid`, the compute Vello, `vello_cpu`, Forma,
   resvg) behind a cargo feature, so that dropping the baselines (D-37
   item 8) removes a feature and its dependencies and touches nothing
   else.
7. **S4's figures and the cross-renderer comparison restated** in
   back-to-back rows under the new method, with one cross-renderer
   table at the paced cadence beside them (last step).

Non-goals:

- Correctness checking. The byte-identity suites stay where they are.
  The harness keeps only the guards the current programs have: a
  frame's pixels equal `cpu`'s before it is timed.
- A general benchmarking framework. Workloads are Spinext's scenes and
  frames, written in the harness's code.
- Root, entitlements, or changes to system settings by the harness.
  Settings the owner may change by hand are named where they matter.
- Diagnosis tools for one question (the `split`, `poll`, `spin`,
  `pretouch` variants of `paced_cpu.rs`). A later diagnosis may add a
  block; the harness does not carry them by default.

## Design

### The thread profile

**Conclusion:** the documented, unprivileged mechanisms are quality of
service, the time-constraint (real-time) thread policy, a workgroup
interval, and a process activity assertion. None is documented to
choose the core type. Quality of service alone is measured to leave
paced frames on E cores. The candidate production profile is all of
them together; the experiment (t4) measures what each contributes.

| Mechanism | Call (all without root or entitlement) | What the documentation says | Core type |
|---|---|---|---|
| Quality of service, user-interactive | `pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0)` | "emphasizes maximum performance and responsiveness"; on Apple silicon QoS "influences" placement, background work more likely on E cores [A1, A2] | Not chosen: measured on E in 11 to 24 of 31 paced frames (S4) |
| Time-constraint policy | `thread_policy_set(thread, THREAD_TIME_CONSTRAINT_POLICY, {period, computation, constraint})` in Mach absolute units | The SDK header `mach/thread_policy.h`: for threads with real-time constraints; computation below constraint/2 is raised to constraint/2. Apple's tuning guide asks apps to move from manual policies to QoS [A1] | Not documented. Believed to favour P cores; to be measured |
| Workgroup interval | `AudioWorkIntervalCreate`, `os_workgroup_join`, then per frame `os_workgroup_interval_start(start, deadline)` and `_finish` (macOS 11) | "The system uses the audio workgroups to observe CPU usage of real-time threads so that it can better balance ... power consumption and performance"; "only real-time threads can join" [A3, A4]. The SDK header `os/workgroup_interval.h`: "the only supported interval workgroups are for audio workloads" | Not documented. It is the only interface that gives the scheduler a deadline. Use for a renderer is outside its stated (audio) purpose |
| Process activity | `NSProcessInfo.beginActivityWithOptions(NSActivityUserInteractive)` (macOS 13; `UserInitiated` with `LatencyCritical`) | The SDK header `NSProcessInfo.h`: user-initiated work, no idle system sleep, no App Nap; latency-critical "should be reserved for activities like audio or video recording" | Not documented |
| Foreground app | a window, frontmost | Apple: "An app running in the background may have its threads placed on E cores ... while the foreground app is taking advantage of P cores" [A2] | Documented as an input, not a guarantee |
| Game Mode | `LSSupportsGameMode` (macOS 26) or `GCSupportsGameMode` in the bundle, full screen; or forced with Xcode's `gamepolicyctl game-mode set on` | Prioritizes CPU and GPU for the game, lowers background work; the system may decline [A5, A6] | Not documented in detail. Forcing it is a system setting: not used, status recorded |
| Affinity | `THREAD_AFFINITY_POLICY` | Not supported on Apple silicon, by a forum answer relaying Apple's DTS [A7] | Unavailable |

Observing core type, verified in the SDK headers and `libc` 0.2.189:
`pthread_cpu_number_np` (macOS 11) gives the CPU a thread is on at the
call; the CPU to core-type map is read once per run from the device
tree (IORegistry, `IODeviceTree:/cpus`, property `cluster-type`); and
`proc_pid_rusage(RUSAGE_INFO_V6)` gives the process's user and system
time on P cores (`ri_user_ptime`, `ri_system_ptime`) beside its total,
so the share of CPU time on P cores is measured over each block, not
only sampled at frame starts. (`libc` declares the v0 to v4 structures;
the harness declares v6 from the SDK's `sys/resource.h`.)

Two cautions recorded as not known: whether a time-constraint thread
that runs back to back, exceeding its computation every period, is
demoted by the kernel (the harness reads the policy back with
`thread_policy_get` after every block and records it); and whether
`simd`'s rayon workers inherit the creating thread's class (the
harness sets the profile in each worker through a start hook, below).

**Production-like profile, as the harness applies it:** process
activity `NSActivityUserInteractive`; measuring thread at
user-interactive QoS, then time-constraint policy with period = the
frame period (8.33 ms at 120 Hz, the display's rate), constraint = period, computation =
half the period; joined to a workgroup interval whose deadline per
frame is the frame's start plus its period (paced) or plus the
display's next target time (display-paced). b2b blocks run the same
thread without the interval. Which parts are kept is t4's result.

### The window

**Conclusion:** a window adds two things documentation supports, being
the foreground app (an input to core placement [A2]) and pacing by the
display (`CAMetalDisplayLink` [A8]), and one it does not, any change to
the GPU's performance state, which is only believed. It needs no new
crate. The renderer's output reaches a drawable by a copy the harness
encodes, through a narrow test seam.

What it is:

- A `winit` 0.30 window (as `crates/harness` already has), a
  `CAMetalLayer` attached to its view by `raw-window-metal`, on the
  device the renderer uses. Layer: `BGRA8Unorm` (the SDK header
  `CAMetalLayer.h` names `BGRA8Unorm` and its sRGB form as supported
  formats; `RGBA8Unorm`, Spinext's target layout, is not),
  `framebufferOnly` YES, opaque, drawable size 1280 × 800 pixels.
- A render thread of its own carrying the thread profile, owning the
  renderer (the renderer is not `Send`) and a run loop with a
  `CAMetalDisplayLink` (macOS 14) at `preferredFrameRateRange` 120 Hz,
  the rate of this machine's ProMotion panel. The request is best
  effort [A8], so the period actually delivered is recorded per frame
  (the updates' `targetPresentationTimestamp` deltas). A frame that
  misses its 8.33 ms period is counted and reported as a missed frame,
  not dropped from the samples. A 60 Hz cadence is a later block.
- The main thread runs the `winit` event loop only.

How a renderer's output reaches the drawable:

| Renderer | Output | To the drawable |
|---|---|---|
| `metal` in place | the renderer's target buffer (`MTLBuffer`, RGBA8, W × H) | a render pass on the harness's queue draws one triangle whose fragment shader reads the buffer and swaps R and B; works with `framebufferOnly` |
| `metal` with copy back | the same buffer, and a CPU copy | as in place (the CPU copy is what is timed; presenting it again would only add an upload) |
| `cpu`, `simd` | a CPU `Target` | copied into a shared `MTLBuffer` the harness owns, then the same pass |
| baselines | a `wgpu` texture | not presented; rendered offscreen, started by the same display callback (no `wgpu` surface on the layer) |

The timed region stays S4's (the renderer's call to GPU completion).
The present is timed separately as `present`, so figures remain
comparable with S4's and between renderers.

The red and blue swap is this harness's, so that the renderer's
target layout does not change for it. Whether the renderer should
write the layout a platform's compositor takes directly (BGRA8 here)
is OQ-36; when it does, the swap pass becomes a blit or goes away,
and the harness's figures for `present` say what that saves.

Synchronizing the present with the render. Two options; the first is
built first, the second in t6:

| | How | Renderer seam | Cost |
|---|---|---|---|
| P1 | `InPlace::wait()` on the CPU (the timed region ends there anyway), then the harness's own queue | read access to the target buffer | one CPU wait per frame, already in the timed region |
| P2 | the present encoded on the renderer's queue right after the render, no CPU wait, as a compositor would pipeline | the command queue too | none; it is what shows D-37 items 3 and 4 |

The seam, all in `spinext_metal::renderer::testing` (the extension
trait of D-37 item 2), nothing in production API:

- H1: `RenderTimes` gains the command buffer's `GPUStartTime` and
  `GPUEndTime` (host seconds, the clock of `CACurrentMediaTime`), not
  only their difference; `render_in_place()` is recorded too (today it
  records nothing, so the in-place path has no GPU time,
  s4-metal-performance.md, "Not measured").
- H2: the target buffer of an `InPlace`, borrowed, and the renderer's
  device (the harness asserts it is the object its layer uses).
- H3 (t6 only): the renderer's command queue.
- H4: in `spinext-simd`, a constructor taking a thread-start callback,
  so the profile is applied in each worker; it stays out of the
  default constructor.

What the window teaches D-37 items 3 and 4. The layer keeps two or
three drawables in rotation. With P2:

- **Item 3 (one buffer or a buffer per frame slot):** with one target
  buffer, render N+1 writes the buffer the present of N reads; on one
  queue Metal orders them, so the cost is lost overlap. The harness
  measures it from H1's GPU start and end times: the gap between the
  present's end and the next render's start, and frame throughput at
  the display rate, against a variant (harness-side, same seam) that
  presents from a copy. If the overlap lost is negligible at 60 and 120
  Hz, one buffer with a weaker stated contract (a read is valid until
  the next render is issued) suffices; if not, a buffer per frame slot.
- **Item 4 (damage):** if the present copies only the damaged tiles,
  a drawable last drawn k frames ago needs the union of the damage
  since then, not the frame's own. The harness computes that union
  over the S2 recordings (`typing`, `scroll`, `drag`) for k = 2 and 3
  (no GPU needed), and times a whole-surface present against a
  damaged one. If the whole copy costs little against the render, the
  present copies everything and the renderer's damage stays the
  frame's own; otherwise the parameter carries the union.

**Frontmost.** A process started by an agent's shell is a child of the
desktop app the agent runs in; it is not a bundled app and its
activation request (`NSApplication.activate`, cooperative from macOS
14) "doesn't guarantee app activation" [A9]. The harness therefore:

- writes a minimal bundle, `target/spinext-timing.app` (an
  `Info.plist` and the binary), and starts the window variant through
  Launch Services: `open -W -n --stdout F --stderr F target/spinext-timing.app --args ...`
  (`open` brings a launched app to the foreground unless `-g`; the
  flags are in `man open`);
- checks with `lsappinfo front` (no root) at the run's start, every
  second, and at its end, and records the frontmost application's name
  and pid each time, and whether the window was occluded (`winit`'s
  occlusion event);
- marks a run whose window was not frontmost throughout as such; the
  summaries exclude it and say how many were excluded.

If the agent's launch does not come frontmost, or the screen is locked
or asleep, the honest answer is the owner running the variant by hand:
the harness prints the one command, the owner starts it and leaves the
machine alone for its duration (about 20 minutes for t4).

### Machine state

**Conclusion:** everything except the GPU's clock is readable without
root through public interfaces. The GPU's performance state is readable
only through a private interface (IOReport) or root (`powermetrics`);
the harness uses two public proxies, the GPU calibration probe and the
GPU's utilization counter, and records the GPU's clients.

Per run (start and end, and every 10 s for those marked so):

| Item | How, without root |
|---|---|
| Load average | `getloadavg` (`libc`) |
| Thermal state | `NSProcessInfo.thermalState` [A10]; `pmset -g therm` (warning levels) |
| Low-power mode | `NSProcessInfo.isLowPowerModeEnabled`; `pmset -g` field `powermode` (0 automatic, 1 low, 2 high on this model) |
| Power source, battery | `pmset -g batt` |
| Frontmost app (every 1 s) | `lsappinfo front`, `lsappinfo info -only name -only pid`; `runs.tsv` holds whether it is the harness, the name goes to the local file (below) |
| Display refresh rate | `CGDisplayCopyDisplayMode` and `CGDisplayModeGetRefreshRate` (CoreGraphics, declared by the harness); in the window, the measured display-link period |
| Other GPU clients | `ioreg -r -c AGXAccelerator -l`: each user client's `IOUserClientCreator` ("pid N, name"). It lists processes holding a GPU connection, not which are submitting work; `runs.tsv` holds their count, the names go to the local file (below) |
| GPU busy before the run | the same node's `PerformanceStatistics`, "Device Utilization %", sampled for 2 s with the harness idle: other clients' load |
| GPU clock | not read (private or root); proxy: the GPU calibration probe before and after every block, and at the cadence in paced blocks |
| Game Mode | `gamepolicyctl game-mode status`, when Xcode is installed |
| Thread profile | `qos_class_self`, `thread_policy_get` (both policies), workgroup join result, the activity's options |
| Build | commit, dirty flag, binary hash, build profile, `MTL_*` variables removed (as today) |
| Machine | model, macOS version, CPU to core-type map, time since boot |

Per sample:

| Item | How |
|---|---|
| Wall start and end | `mach_absolute_time` |
| Thread CPU time | `clock_gettime(CLOCK_THREAD_CPUTIME_ID)` |
| CPU and core type at start and end | `pthread_cpu_number_np` and the run's map |
| P-core share of process CPU time | `proc_pid_rusage(RUSAGE_INFO_V6)` per block, and per sample on paced blocks |
| GPU start and end, against wall time | H1's `GPUStartTime`, `GPUEndTime` (host time, convertible to Mach time) |
| CPU clock proxy | the fixed loop at the frame's start (paced and display-paced) |
| Display timing (window) | the update's `targetTimestamp`, `targetPresentationTimestamp` |

The per-run `ioreg`, `pmset` and `lsappinfo` calls run as child
processes outside timed blocks; per-sample reads are in-process calls
of a few microseconds, outside the timed region.

### Measurement method

**Conclusion:** many runs, each short; per row, the median over runs of
each run's median, with quartiles; the share of slow runs beside it;
A/B by alternated runs with a bootstrap interval on the ratio.

- **Warm-up:** b2b blocks as today (at least 30 frames and 0.5 s, until
  the median of the last 8 is within 3% of the 8 before, at most 2 s);
  paced and display-paced blocks: 120 frames at their cadence, then
  the timed frames continue the cadence.
- **Samples per block:** 31 b2b (as S4); 241 paced or display-paced
  (two seconds at 120 Hz, enough to estimate the share of E-core
  starts to about ±3 points). The paced cadence's period is the
  display's, 8.33 ms; a paced block at S4's 16.7 ms is kept on the
  command line so that S4's paced figures have a like-for-like row.
- **Runs:** 20 per configuration by default; blocks within a run in an
  order rotated from run to run.
- **Reported per row:** median of run medians; first and third
  quartiles of run medians; the median of all samples pooled; the share
  of runs in which the row is slow; for paced rows, the share of
  samples that started on an E core and the P-core share of CPU time.
  A single run's row is never reported as a figure.
- **Slow detection:** the reference for a row is the median of its run
  medians over the whole set being summarized (not an older file). A
  run's row is slow above 1.25 times it (s4f2's threshold); a scene is
  slow in a run when its rasterize chain's sum is above 1.4 times its
  reference (s4f2's rule). Each slow run is reported with its
  calibration probes: slow probes mark the machine, normal probes the
  workload. Thresholds are parameters, written into the file header.
- **A/B:** two binaries built from two commits (`spinext/scripts/build-rev.sh REV`
  builds a commit in a temporary worktree with `--offline` and copies
  the binary to `target/timing-bin/REV`); `spinext-timing compare BIN_A BIN_B`
  runs them in the order A B B A repeated (each a child process, a
  2 s gap, a 90 s pause first unless the load average is under 2),
  writes each build's run files under `target/timing-data/<name>/`
  (ignored by git), and summarizes.
- **Established:** a difference in a row is established when, with at
  least 16 runs per build, the 95% bootstrap interval (10,000 resamples
  of runs, fixed seed) of the ratio of medians excludes 1 and the
  ratio is outside 0.98 to 1.02. A difference in how often the slow
  state occurs is reported separately (Fisher's exact test, one-sided
  p below 0.05). Chromium's Pinpoint compares repeated runs of two
  builds with Mann-Whitney U and Kolmogorov-Smirnov tests [A11]; the
  bootstrap on run medians is chosen because it gives an interval on
  the effect, which is what a report quotes.
- **What is judged (D-44):** back-to-back rows only. A paced row
  carries its figures, ratio and interval with the verdict `paced`,
  and a calibration probe's row with the verdict `probe`; neither is
  counted as established or not. Paced rows vary from run to run by
  more than the differences a comparison is asked about (at 16 runs
  a side their intervals span a factor of 1.13 or more; back-to-back
  stage rows, about 1.03), because a paced frame's cost includes
  what the system's power management does to a lightly loaded
  thread and GPU, which is not the renderer's.
- **Two guards on a back-to-back row (D-45).** *Drift:* a block's
  probes drift when one of its probe rows meets the established
  rule between the two builds (the machine, not the build, differed
  over that block: small-damage blocks switch between two cost
  levels about 2.2 times apart, and their probes move with them).
  Every row of such a block gets the verdict `drift` and is not
  judged; the table lists the blocks, and the remedy is more runs.
  Amended 2026-12-24 (D-166): when only GPU-time or wall probe rows
  moved, the block is judged by parts. Its GPU-time rows stay
  `drift`; its rows of thread CPU time are judged as usual; a wall
  row is judged with its interval widened by the change of the
  block's GPU time a frame, because a slower GPU clock can delay a
  frame by no more than that. A CPU-loop probe that moves still
  withholds the block.
  The plain test of the probe's interval excluding 1 is not used,
  because with six probe rows a block it would withhold about a
  quarter of all blocks by chance. *Near zero:* a row whose median
  of run medians is under 1 µs in either build (the time a command
  buffer spends outside its stages, for one) gets the verdict
  `near zero` and is not judged: its ratio means nothing. The floor
  is a parameter written into the header. Rows not judged keep
  their figures.
- **Files:** TSV with `#` header lines, as `spinext/reports/data/`
  holds today. Three files per invocation: `runs.tsv` (one row per run:
  machine state, profile readback, flags), `samples.tsv` (one row per
  sample, long format: run, block, sample index, every per-sample
  item), `summary.tsv` (one row per block row, the figures above). No
  JSON; the existing reports and the hand analyses in s4f2 read TSV.
- **What is committed (D-46):** `samples.tsv` is not; it is about
  1 MB a run (19 MB a build in a 16-run comparison, against 1.4 MB
  for everything `spinext/reports/data/` held before the harness).
  Every invocation's files stay under `target/timing-data/<name>/`;
  what a report cites is copied to `spinext/reports/data/<name>/`:
  `runs.tsv`, `summary.tsv` and, for a comparison, `compare.tsv`.
  A committed table can therefore be re-derived only on the machine
  that holds its samples. So that it can be told later whether the
  samples on disk are the ones a table came from (D-47), the header
  of `summary.tsv` and of `compare.tsv` records the SHA-256 and the
  size in bytes of each `samples.tsv` it was computed from, and
  `compare --summarize` says whether the files it reads match the
  values an existing table records. The hash is the system
  library's (CommonCrypto), so no crate is added; `shasum -a 256`
  gives the same value by hand.
- **Process names stay on the machine (D-41):** the data files are
  committed to a public repository, so they name no process but the
  harness. The names of the GPU's clients and of the frontmost app,
  per run, go to a fourth file, `names.local.tsv`, beside the others;
  `*.local.tsv` is ignored by git. A slow run is traced to a program
  from that file, on the machine that made it.

### The experiment (t4)

**Conclusion:** three variants on the same workload, 20 runs each,
interleaved; the rule below decides whether the window is needed for
stage timing.

| Variant | Process | Thread |
|---|---|---|
| V1 | command line, as today | user-interactive QoS |
| V2 | command line, `NSActivityUserInteractive` | time-constraint policy; on paced blocks joined to a workgroup interval |
| V3 | the bundled app, frontmost, presenting through the layer | as V2; paced blocks display-paced |

V3 is built on V2's profile, so V3 against V2 isolates the window.

Workload per run (about 40 s): the s4f2 stage set (`stage_timing.rs`'s
blocks, b2b, Glyph and Glyph rounded, 121 rows; where the slow state was
characterized), then `metal`'s full redraw with paths retained, Glyph,
Line, Paragraph, at the paced cadence (V1, V2: 8.33 ms sleep) or
display-paced at 120 Hz (V3), 241 frames each. All at T16,
1280 × 800.

Order: V1 V2 V3, V3 V2 V1, repeated ten times (60 runs, about an hour
with gaps). The agent runs V1 and V2 itself; V3 if its launch is
frontmost, else the owner runs the whole sequence by hand (the driver
launches all three, so the order holds).

Measured per variant: the share of runs with a slow scene; the share of
rows above 1.25 times their reference; on paced blocks, the share of
frames starting on an E core, the P-core share of CPU time, the paced
wall over b2b wall, and the GPU's paced over b2b time; the calibration
probes' spread.

Reading the result (the rate of slow-scene runs was 16 of 92 over
s4f2's balanced runs, about 17%, all binaries together; at that rate 0 of 20 happens by chance
about one time in 40):

1. **V1 shows the slow state in fewer than 3 of 20 runs:** the
   experiment did not reproduce it; repeat after a release build (s4f2's
   first pairs were made then) before reading anything else.
2. **V2 removes it** (at most 1 of 20 slow runs, and paced frames on E
   cores in at most 1% of frames): the command-line process with V2's
   profile is the reference host for stage timing and b2b frames; the
   app is the reference only for display-paced frames and the present
   (t6).
3. **V2 does not, V3 does:** the app is the reference host for every
   reported figure; the command line still runs every workload, its
   runs marked as such.
4. **Neither does:** the slow state is not the process's or thread's
   state. The harness keeps V2's profile, reports slow runs with their
   probes (which then show whether the GPU clock is the cause), and
   Q6 (IOReport) comes back to the owner.
5. **E-core starts:** judged on their own. If V2 removes them and the
   paced figures stay above b2b by the low clock alone, that is the
   production truth of a lightly loaded thread, reported as such.

What the paced blocks yield (D-44) is a recommended setup and, per
scene, the gap: paced over back-to-back for wall time, GPU time and
the two probes, with the share of E-core starts and of missed frames.
They are not benchmark figures and no later step compares builds on
them.

### Structure

**Conclusion:** a new crate, `spinext/crates/spinext-timing`
(`publish = false`), one binary with subcommands (`run`, `compare`,
`experiment`, `app`), the baselines behind a feature. `run` and `app`
take the same workload arguments and call the same workload code; a
workload sees its host only through the frame-start callback (a loop,
a sleep, or the display link). Surface size and tile size are
parameters of every workload (1280 × 800 and T16 by default, as S4),
so a measurement above 1280 × 800 is a run, not a change. Every dependency
is already in `Cargo.lock`; nothing is downloaded.

Modules: `stats` (medians, quartiles, bootstrap, slow detection,
Fisher's test; pure Rust, tested on every host), `tsv`, `state`
(machine state), `profile` (thread profile), `window` (app, layer,
display link, present), `workloads` (`cpu`, `simd`, `metal`, the stage
blocks), `baselines` (feature `baselines`).

Dependencies (checked against `Cargo.lock` and the workspace table):

| Crate | Version in `Cargo.lock` | Use | Present |
|---|---|---|---|
| `spinext-core`, `spinext-cpu`, `spinext-simd`, `spinext-metal`, `spinext-testkit`, `spinext-sort` | path | renderers, scenes, the sort's own timing | yes (workspace) |
| `objc2` | 0.6.4 | messaging, the display-link delegate class | yes |
| `objc2-foundation` | 0.3.2 | `NSProcessInfo`, `NSRunLoop`, `NSString` features | yes (registry source present) |
| `objc2-metal` | 0.3.2 | layer device, render pass, textures (more features than `spinext-metal` enables) | yes |
| `objc2-quartz-core` | 0.3.2 | `CAMetalLayer`, `CAMetalDisplayLink`, `CAFrameRateRange` features | yes (in the lock through `wgpu-hal`) |
| `objc2-core-foundation` | 0.3.2 | CF types for the IORegistry and CoreGraphics calls the harness declares | yes |
| `winit` | 0.30.13 | window and event loop | yes (workspace) |
| `raw-window-handle` | 0.6.2 | the view handle | yes (workspace) |
| `raw-window-metal` | 1.1.0 | the layer on the view | yes (through `wgpu-hal`) |
| `libc` | 0.2.189 | `thread_policy_set`, `pthread_cpu_number_np`, `proc_pid_rusage`, `getloadavg`, `mach_absolute_time` | yes |
| `rayon` | workspace | only through `spinext-simd` | yes |
| feature `baselines`: `vello_hybrid`, `vello_common`, `vello` (pinned rev), `wgpu` 29.0.3, `pollster` 0.4, `vello_cpu`, `forma` (path), `resvg` and `usvg` 0.51.0 | as pinned | the baselines | yes |

AudioToolbox's `AudioWorkIntervalCreate`, the `os_workgroup_*`
functions, and CoreGraphics' display-mode calls are declared by the
harness (`extern "C"`, linking the frameworks); no binding crate exists
in the lock for them, and none is needed. `objc2-app-kit` 0.3 and
`objc2-core-video` are not in the lock; the design avoids both
(`winit` owns the window; `CAMetalDisplayLink` replaces `CVDisplayLink`).
`winit` 0.30 links `objc2` 0.5 beside 0.6, as `shapeland-harness` and
`shapeland-render` already do in one build.

CLAUDE.md's Vello rule: the harness depends on Vello only under its
`baselines` feature; the timing-baseline exception widened by D-37
item 8 must name this crate.

The existing programs:

| Program | Fate | When |
|---|---|---|
| `spinext-metal/examples/stage_timing.rs` | folded in (the stage blocks) | deleted at t7, once the harness's medians match s4f2's `balanced-medians.tsv` within its spread |
| `spinext-metal/examples/reference_timing.rs` | folded in (cross-renderer frames) | deleted at t8 |
| `spinext-metal/examples/timing.rs` (`metal-timing`, S4 items 1 to 9) | folded in (the render and rasterize configurations, item 9's level types) | deleted at t7 |
| `spinext-metal/examples/paced_cpu.rs` | not folded; its per-frame core and loop probes become the harness's per-sample items | deleted at t8; its data and report section stay |
| `spinext-simd/examples/timing.rs` (`simd-timing`, with the Forma translation and its unit tests) | folded in; the translation and its tests move to `baselines` | deleted at t7 |
| `spinext-cpu/examples/timing.rs` | covered by the harness's `cpu` blocks | deleted at t7 |
| `spinext-cpu/examples/measure.rs` | kept: S2's counters, not timing | |

### Steps

Each step lands only after its checks pass. "GPU" means the step runs
Metal work and takes the GPU lock; "display" means a window must be
frontmost.

| Step | Builds | Must pass | Measured | Needs |
|---|---|---|---|---|
| t1 | crate skeleton; `stats`, `tsv`; `state` (per-run items); `profile` (QoS, time-constraint, workgroup, activity, readback); `build-rev.sh` | statistics tests on synthetic data (Testing plan); profile readback equals what was set; core map agrees with `hw.perflevel*` counts; each check fails a mutation | nothing | CPU only |
| t2 | renderer seams H1, H2 (test trait); `simd` seam H4; `metal` stage set and paced full redraw at the command line, per-sample state, calibration probes | the frames' pixels equal `cpu`'s before timing; H1's start and end lie within the wall span of their frame; 8 runs' medians of the stage set within the s4f2 medians' range | the stage set, 8 runs (V1) | GPU |
| t3 | window: bundle, `open` launch, layer, display link on the render thread, present P1, frontmost and occlusion recording | one presented frame read back (a harness texture variant with `framebufferOnly` NO) equals `cpu`'s pixels with R and B swapped; frontmost recorded as the harness's pid while it runs; display period recorded | display period and present time, one run | GPU, display |
| t4 | the experiment | its 60 runs complete, or the excluded ones are listed | as "The experiment"; data and a short report under `spinext/reports/` | GPU, display (the owner by hand if needed) |
| t5 | `compare`; the established rule | A/A (one binary against itself, 16 runs each) establishes nothing; A against A with a harness-side 5% busy loop inside the timed region (a test flag) is established on the back-to-back whole-frame rows it touches; paced and probe rows are not judged | the two checks' tables | GPU |
| t6 | present P2 on the renderer's queue (seam H3); the D-37 measurements | pixels presented equal `cpu`'s as in t3; ordering checked by a frame whose damage changes every frame | overlap lost with one buffer; whole against damaged present; union of damage over S2 recordings for k = 2, 3 | GPU, display |
| t7 | remaining workloads (`cpu`, `simd`, item 1 to 9 configurations, baselines feature), each renderer with back-to-back whole-frame wall and CPU rows; deletions above | the harness's medians reproduce each deleted program's rows within their spread across S4's runs, or the difference is explained; `cargo build` without `baselines` pulls no Vello crate | each program's rows once | GPU |
| t8 | restatement | | S4's figures (design/007 goals 1 and 2) and the cross-renderer table of s4.md in back-to-back rows on the reference host, with quartiles and slow shares; one cross-renderer table at the paced cadence under the setup t4 recommends, as gaps; the old examples deleted | GPU, display if t4 chose the window |

t1 needs no GPU; t3 needs t2's seam H2. t5 to t8 wait for t4's
reading, which names the reference host of each block.

## Portability notes

None of this is core-portable: the harness is macOS tooling, and its
seams live in the renderers' test traits, outside any production API.
Fuchsia's nearest equivalent of the profile is a deadline scheduler
profile for the compositor's thread; the harness does not model it.
Nothing here touches the renderer boundary or Forma, which is timed
unmodified as a baseline.

## Testing plan

- **Statistics, on synthetic data (every host):** medians, quartiles
  and the upper-median convention against hand-computed values; the
  bootstrap's interval covering a known ratio in at least 93 of 100
  seeded trials at 95%; slow detection recovering the share of a
  synthetic mixture (a known fraction of runs at 2 times) within 5
  points; A/A synthetic sets established in at most 5% of seeded
  trials; a 5% shift established in at least 90% at 16 runs per side;
  Fisher's test against tabulated values. Each with a mutation shown
  failing, as the project does.
- **State against known states:** the profile read back after setting
  each part, and the default read back without; the core map against
  `sysctl hw.perflevel0.logicalcpu` and `hw.perflevel1.logicalcpu`; the
  frontmost check against `lsappinfo` while the app is known frontmost
  (t3) and while it is launched with `open -g` (known not frontmost);
  the display period against the display mode's rate; power source and
  low-power mode read once on AC and once on battery or in low-power
  mode, by the owner by hand, once (optional).
- **Timing plumbing:** H1's GPU times inside each frame's wall span;
  a frame with a known added GPU delay (a calibration kernel of N times
  the work) seen in H1's difference.
- **End to end:** t5's A/A and injected-slowdown checks.

## Alternatives considered

- **Keep examples, add a shell driver:** what S4 did; the alternation,
  state recording and summaries were redone by hand for each question.
- **Criterion** (or similar crates): built for back-to-back
  microbenchmarks in one process; no pacing, no machine state, no
  alternation of builds across processes; a download.
- **Instruments / `xctrace`:** the right tool for diagnosing one slow
  frame; it does not run unattended A/B comparisons, and its own
  recording perturbs what is timed. It stays the tool for diagnosis.
- **`powermetrics` for GPU frequency:** needs root.
- **Pinning threads to P cores:** unsupported on Apple silicon [A7].
- **Game Mode on:** a system policy change, documented only in general
  terms, and a compositor does not run in it; recorded, not used.
- **A `wgpu` surface for the baselines in the window:** two presenting
  APIs on one layer, and a pacing source (`wgpu`'s FIFO) different from
  Spinext's; the baselines' timed region ends at GPU completion either
  way, so they are paced by the same display callback and not presented.

## Questions for the owner

| # | Question | Options | Recommendation |
|---|---|---|---|
| Q1 | Where the harness lives | a crate `spinext-timing`; examples in `spinext-metal` | the crate: one place for all renderers, the baselines separable by feature |
| Q2 | The old programs | fold in and delete once reproduced; keep beside | fold in and delete at t7 and t8 |
| Q3 | Variant V2's profile | as stated (activity, time-constraint, workgroup interval on paced blocks); without the workgroup interval (it is an audio API by name) | as stated, the interval's effect read separately from its readback and the E-core share |
| Q4 | V3's base | V2's profile; V1's | V2's, so V3 against V2 isolates the window |
| Q5 | The present's synchronization | P1 first, P2 at t6; P2 only | P1 first: no queue access until the experiment says the window stays |
| Q6 | GPU clock | proxies only (calibration probe, utilization, clients); IOReport (private, no root) as well | proxies; IOReport only if t4's reading is case 4 |
| Q7 | Game Mode | not used, status recorded; forced on for a comparison block | not used |
| Q8 | Baselines in the window | offscreen, started by the display callback; presented through a `wgpu` surface | offscreen |
| Q9 | The established rule | as stated (16 runs, bootstrap 95%, outside ±2%); other thresholds | as stated |
| Q10 | Data format | TSV, three files per invocation; JSON lines | TSV |
| Q11 | Power settings for runs | AC power required, energy mode as you leave it, recorded; High Power mode required (you set it by hand) | AC required; energy mode recorded, your choice whether to set High Power |

Answered (Josh, 2026-12-17): every question as recommended, and the
display-paced cadence at 120 Hz from the start. On Q8: the baselines
stay offscreen in this design; if Spinext's figures improve to where
the comparison is close, presenting the baselines in the same window
is the fair comparison and becomes a step of its own. The
machine is set to High Power when plugged in; the harness records the
energy mode and marks a run made in another mode. The command-line
host stays whatever t4 shows (goal 5).

## Open questions introduced

- **OQ-36 — The target's pixel layout.** (Recorded in
  `plan/open-questions.md`.)

- **OQ-34 — Who sets the renderer's thread profile in production.**
  Resolved by D-40: the embedder. Spinext owns no threads and sets no
  scheduler policy; it documents what it expects of the threads it
  runs on and takes a per-frame deadline from its caller. The harness
  plays the embedder.
- **OQ-35 — The GPU's performance state** (to be considered if t4
  points there; Josh, 2026-12-17). macOS has no public way to
  read or request it; a compositor-class client's GPU priority is not
  reachable by a user process. If t4 points at the GPU clock, how
  Spinext's figures should be stated (best state, typical state, or
  both) needs a decision.

## Not known

From documentation, only believed; t4 or the step named measures it:

- Whether the time-constraint policy, the workgroup interval or the
  activity keeps a thread on P cores, or raises its clock sooner (t4).
- Whether a time-constraint thread running back to back is demoted
  (every block's readback, t2 and t4).
- Whether being frontmost, or presenting through a layer, changes the
  GPU's performance state (t4, through the GPU probe).
- Whether a launch by `open` from an agent's shell comes frontmost under
  cooperative activation (t3).
- Whether `CAMetalDisplayLink` delivers a steady 120 Hz to this
  process on the ProMotion display, and whether the full redraws
  (2.4 to 5.8 ms of wall time back to back in S4) hold an 8.33 ms
  period when paced (t3, t4).
- Whether `MTLCreateSystemDefaultDevice` returns the renderer's device
  object, so the layer and renderer share it (t3 asserts it; H2
  provides the device if not).
- Whether `simd`'s rayon workers inherit the creating thread's QoS (H4
  makes it moot; t2 records it).
- Whether CPU numbers from `pthread_cpu_number_np` equal the device
  tree's `logical-cpu-id` (t2 compares them with the register read
  `paced_cpu.rs` uses).
- The cause of the slow state itself; this design makes it identifiable,
  not necessarily removable.

## Sources

- [A1] Apple, "Tuning your code's performance for Apple silicon",
  https://developer.apple.com/documentation/apple-silicon/tuning-your-code-s-performance-for-apple-silicon
- [A2] Apple, "Optimize for Apple Silicon with performance and efficiency cores",
  https://developer.apple.com/news/?id=vk3m204o
- [A3] Apple, "Understanding Audio Workgroups",
  https://developer.apple.com/documentation/audiotoolbox/understanding-audio-workgroups
- [A4] Apple, "Adding Asynchronous Real-Time Threads to Audio Workgroups",
  https://developer.apple.com/documentation/audiotoolbox/adding-asynchronous-real-time-threads-to-audio-workgroups
- [A5] Apple, "Use Game Mode on Mac", https://support.apple.com/105118
- [A6] Apple Developer Forums, "How to Enable Game Mode",
  https://developer.apple.com/forums/thread/782343
- [A7] Apple Developer Forums, "M1 Pro / Max / Ultra Thread Affinity",
  https://developer.apple.com/forums/thread/703361 (the accepted answer
  relays a DTS engineer: "thread affinity is not implemented /
  supported for Apple Silicon"; second-hand)
- [A8] Apple, `CAMetalDisplayLink`,
  https://developer.apple.com/documentation/quartzcore/cametaldisplaylink
- [A9] Apple, `NSApplication.activate()`,
  https://developer.apple.com/documentation/appkit/nsapplication/activate()
- [A10] Apple, `NSProcessInfo.thermalState`,
  https://developer.apple.com/documentation/foundation/processinfo/thermalstate
- [A11] Skia buildbot, Pinpoint's comparison,
  https://skia.googlesource.com/buildbot/+/5e5efc5f8a30/pinpoint/go/compare/compare.go
- The macOS 26.2 SDK headers on this machine: `mach/thread_policy.h`,
  `os/workgroup_interval.h`, `os/workgroup_object.h`,
  `AudioToolbox/AudioWorkInterval.h`, `pthread.h`, `sys/resource.h`,
  `Foundation/NSProcessInfo.h`, `QuartzCore/CAMetalLayer.h`,
  `QuartzCore/CAMetalDisplayLink.h`.
