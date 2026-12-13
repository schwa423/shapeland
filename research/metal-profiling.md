# Profiling Metal compute on Apple silicon from command-line programs

Research notes, 2026-12-13, for the spinext-sort radix sort (MSL compiled at run time, driven through
`objc2-metal`, command-line binaries, M1 Max, macOS 26, Xcode 27.2). Reading only; nothing tried.

Tags: [V] read on a page (URL given) or seen in a local command's output (command given); [R] recalled,
unverified; [I] inferred. Apple doc pages were read through their JSON form
(`developer.apple.com/tutorials/data/documentation/<path>.json`); the URLs below are the human-readable
equivalents.

Local facts [V `xcodebuild -version`, `xcrun metal --version`]: Xcode 27.2 (27B52). The offline Metal compiler
is present but refuses to run: "missing Metal Toolchain; use: xcodebuild -downloadComponent MetalToolchain".
Run-time compilation (`newLibraryWithSource`) is what the crate uses, so this only matters for offline tricks
such as `-frecord-sources` below.

## 1. Counter sample buffers (per-pass GPU timestamps)

- [V] Apple silicon samples counters at stage boundaries, not between commands: "Apple silicon supports
  sampling at the stage boundary", while immediate-mode GPUs sample between commands; a GPU "typically"
  supports one of the two.
  https://developer.apple.com/documentation/metal/sampling-gpu-data-into-counter-sample-buffers
- [V] `atStageBoundary` is defined as "the start and end of a render pass's vertex and fragment stages, and at
  the start and end of compute and blit passes". `atDispatchBoundary` is "between kernel dispatches in a
  compute pass". Check each with `device.supportsCounterSampling(point)`.
  https://developer.apple.com/documentation/metal/mtlcountersamplingpoint
- [V] Apple's tech talk: on Apple silicon you get "precise start and end times for vertex, fragment and
  compute passes"; draw-boundary timings are for Intel and AMD. Stage and draw boundary sampling are mutually
  exclusive. https://developer.apple.com/videos/play/tech-talks/10001/
- [R] On M1 the only counter set exposed through `device.counterSets` is `timestamp` (no `stageUtilization`,
  no `statistic`), and `atDispatchBoundary` reports false. Cheap to confirm at run time by printing
  `counterSets` and the five `supportsCounterSampling` answers.
- Consequence [I]: per-dispatch timing inside one compute encoder is not available through this API on M1. To
  time each sort stage, give each stage (or each kernel) its own compute pass: create the encoder from an
  `MTLComputePassDescriptor` whose `sampleBufferAttachments[0]` names a shared counter sample buffer with
  `startOfEncoderSampleIndex = 2k`, `endOfEncoderSampleIndex = 2k+1`. All passes can stay in one command
  buffer. Splitting encoders may itself add a small per-pass cost; the timeline doc says "There's setup time
  between passes" [V
  https://developer.apple.com/documentation/xcode/analyzing-apple-gpu-performance-using-a-visual-timeline].
- [V] Setup: pick the `timestamp` set, fill an `MTLCounterSampleBufferDescriptor` (counterSet, `storageMode =
  .shared`, `sampleCount`), call `makeCounterSampleBuffer`. "By default, a pass doesn't sample any GPU
  counters." `MTLCounterDontSample` skips an index.
  https://developer.apple.com/documentation/metal/creating-a-counter-sample-buffer-to-store-a-gpus-counter-data-during-a-pass
- [V] Read-back: for a shared buffer call `resolveCounterRange(_:)` on the CPU after the command buffer
  completes, or encode `resolveCounters(_:range:destinationBuffer:destinationOffset:)` in a blit pass. Cast to
  `MTLCounterResultTimestamp` (one u64). Failed samples hold `MTLCounterErrorValue`; Apple's example also
  treats 0 as invalid.
  https://developer.apple.com/documentation/metal/converting-a-gpus-counter-data-into-a-readable-format
- [V] A 2022 forum report (M1, macOS 11.6): compute-pass `sampleBufferAttachments` gave all zeros while render
  passes worked, and `MTLCounterDontSample` as `endOfEncoderSampleIndex` tripped an API validation assertion.
  No reply. https://developer.apple.com/forums/thread/708112 [I] Probably fixed since, but the first
  experiment should check for zeros and run once with `MTL_DEBUG_LAYER=1`.
- Units [V]: Apple's tech talk says "the GPU timestamps are aligned to mach_absolute_time" on Apple silicon,
  so they compare directly with CPU time (tech-talks/10001 above). [R] On Apple silicon one mach tick is 125/3
  ns (24 MHz), so multiply by `mach_timebase_info` numer/denom, not
  1. Two ways to confirm: [V] macOS 26 adds `MTLDevice.queryTimestampFrequency()` ("frequency of the GPU
     timestamp in ticks per second")
     https://developer.apple.com/documentation/metal/mtldevice/querytimestampfrequency(); [V] the general
     method is two `sampleTimestamps()` CPU/GPU pairs and linear interpolation; Apple warns `sampleTimestamps`
     "may trap to the kernel" so call it sparingly.
     https://developer.apple.com/documentation/metal/converting-gpu-timestamps-into-cpu-time
- Limits: [V] `sampleCount` is "the number of instances of a counter set's data" the buffer can store; no
  maximum stated on the page read. [R] There is a driver-side cap on sample buffer size; creation fails with
  an `MTLCounterSampleBufferError` if exceeded. [V] Tech talk: watch for counter overflow (negative durations)
  and outliers after sleep.
- Metal 4 alternative [V]: `MTL4CounterHeap` (type `.timestamp`, macOS 26) plus
  `MTL4ComputeCommandEncoder.writeTimestamp(granularity:counterHeap:index:)`, which "ensures that any prior
  work finishes" and takes `.relaxed` (may "group all timestamps for a pass together") or `.precise` (may cost
  performance). Resolve with `MTL4CounterHeap.resolveCounterRange(_:)`.
  https://developer.apple.com/documentation/metal/mtl4computecommandencoder/writetimestamp(granularity:counterheap:index:)
  [I] This is the only documented route to timestamps between dispatches inside one pass, but it means moving
  the crate to the MTL4 queue and argument-table model; not worth it for profiling alone. [R] Metal 4 runs on
  M1-class GPUs and later.

## 2. Xcode Metal debugger and GPU traces

- [V] Programmatic capture: set `MetalCaptureEnabled` in Info.plist, "Alternatively, in macOS 14 and later,
  you can set the environment variable on your Metal app: `MTL_CAPTURE_ENABLED=1`." Then
  `MTLCaptureManager.shared()`, descriptor with `captureObject` = device or queue, `destination =
  .gpuTraceDocument`, `outputURL` ending in `.gputrace`, check `supportsDestination(.gpuTraceDocument)` first.
  Only command buffers created after start and committed before stop are captured.
  https://developer.apple.com/documentation/xcode/capturing-a-metal-workload-programmatically [I] The env var
  is exactly what a bundle-less cargo binary needs; nothing else on the page requires an app bundle.
- [V] Xcode can also capture from a binary it did not build: Debug > Debug Executable, choose the file, set
  GPU Frame Capture in the scheme Options.
  https://developer.apple.com/documentation/xcode/capturing-a-metal-workload-in-xcode
- [V] `gpucapture(1)` can trigger a capture from outside on any process launched with `MTL_CAPTURE_ENABLED=1`
  (boundaries: Device, Queue, Layer, Scope). Its man page ships in the SDK
  (`.../MacOSX.sdk/usr/share/man/man1/gpucapture.1`) but [V `xcrun --find gpucapture`, `find`] the binary is
  not installed here; same for `gpudebug`. [I] They likely arrive with the Metal Toolchain component.
- What the trace shows when opened in Xcode (all GUI):
  - [V] Performance timeline: a Compute track with each pass's start and duration, per-shader tracks, and a
    Counters timeline with Occupancy, Limiter/Utilization and GPU Read/Write Bandwidth. Selecting a shader
    shows compiler statistics including "Max Theoretical Occupancy".
    https://developer.apple.com/documentation/xcode/analyzing-apple-gpu-performance-using-a-visual-timeline
  - [V] Counters view per encoder or per command ("GPU Commands" tab, i.e. per dispatch). Counters are
    measured "from the passes running without overlap".
    https://developer.apple.com/documentation/xcode/analyzing-apple-gpu-performance-using-counter-statistics
  - [V] Profiling can be forced into a GPU performance state and into Serial or Concurrent execution mode via
    the GPU Profiler button. https://developer.apple.com/documentation/xcode/optimizing-gpu-performance
  - [V] Per-line shader profiling: line weights plus a pie chart splitting cost into ALU, memory, control flow
    and several synchronization kinds (barrier, atomics, wait memory); the pie chart is for "Apple 4 family or
    later". https://developer.apple.com/documentation/xcode/inspecting-shaders [I] M1 Max is Apple 7, so
    per-line weights should work, including for compute kernels (the docs say "draw commands and compute
    dispatches"). Not verified on a Mac; an old forum thread said per-line was iOS only.
  - [V] Shader cost graph, performance heat maps and SIMD-group execution history (instruction counts per
    line, divergence) are "Mac computers with M3 or later" only.
    https://developer.apple.com/documentation/xcode/analyzing-apple-gpu-performance-using-shader-cost-graph-a17-m3
- [V] Source lines need the source in the capture: "Include source code when you capture" (Xcode builds use
  "Yes, include source code"; offline builds use `-frecord-sources`).
  https://developer.apple.com/documentation/xcode/building-your-project-with-embedded-shader-sources [R]
  Libraries made with `newLibraryWithSource` carry their source string into the trace, so the shader editor
  shows it. [V] `MTLCompileOptions` has no "record sources" property in its documented list.
  https://developer.apple.com/documentation/metal/mtlcompileoptions
- [V] `gpudebug(1)` is a REPL/scriptable reader of `.gputrace` files with a `performance` subtree (encoder,
  dispatch and shader cost rankings, counter time series fetchable as JSON), but its `profile run` is
  "(M3/A17+ required)"; on M1 it can only read profiles already embedded in a trace (`profile load`). man page
  in the SDK as above, and
  https://developer.apple.com/documentation/xcode/debugging-with-interactive-command-line-tools [I] So on M1
  the workflow is: capture from the CLI, profile once in the Xcode GUI, File > Export with "Embed performance
  data" [V optimizing-gpu-performance], then `gpudebug` could read it as text if the binary were installed.

## 3. Instruments / xctrace

- [V `xcrun xctrace list templates`] Templates include Metal System Trace, Game Performance, Game Performance
  Overview, Power Profiler. [V `xcrun xctrace list instruments`] Relevant instruments: GPU, Metal Application,
  Metal GPU Counters, Metal Performance Overview, Metal Resource Events, Power Profiler, Thermal State.
- [V `xcrun xctrace help record`] `--launch -- command [args]` works with a plain path; the help's own example
  is `xctrace record --template 'Time Profiler' --target-stdout - --launch -- /tmp/tool arg1 arg2`. `--env`,
  `--time-limit`, `--output x.trace`, `--no-prompt` exist. [I] Metal System Trace with `--launch --
  target/release/<bin>` should therefore work.
- [V] Metal System Trace shows "CPU and GPU durations for different rendering stages, GPU counters, and shader
  timelines", and has a "track for GPU performance state"; Instruments can induce a GPU performance state from
  Recording Options "if the device can sustain it". https://developer.apple.com/videos/play/wwdc2021/10157/
- [V] GPU limiter/utilization counters are off by default; enable via Recording Options > Counter Set >
  Performance Limiters (GUI).
  https://developer.apple.com/documentation/xcode/analyzing-the-performance-of-your-metal-app [V `xctrace
  record --template 'Metal System Trace' --instrument 'Metal GPU Counters' --show-recording-options`] the
  counter set is not among the JSON-settable options (only Hangs and Time Profiler appear). [I] A template
  saved from the GUI with counters enabled could be passed to `--template <path>` for headless runs.
- [V `xcrun xctrace help export`] `xctrace export --input x.trace --toc` lists tables; `--xpath` exports a
  table to XML. [R] GPU intervals appear in schemas such as `metal-gpu-intervals`; check the toc.

## 4. GPU frequency and power state

- [V `powermetrics -h`] sampler `gpu_power` is "gpu power and frequency info"; `-i N` sets the interval in ms
  (default 5000), `-n` the count, `-f plist` machine-readable output. [V `man powermetrics`] power values "are
  estimated and may be inaccurate". Needs root.
- [R] Its output per sample: GPU HW active frequency (MHz), active and idle residency, residency per DVFS
  frequency step, GPU power (mW). Suggested run: `sudo powermetrics --samplers gpu_power -i 50 -f plist` in
  one terminal while the measurement program loops. [I] With 50 ms windows and millisecond kernels, it shows
  the clock trend across a run (ramp-up at start, steady state), not per-kernel clocks.
- [V] Metal System Trace has a GPU performance state track (above), and the Metal debugger replays at the
  capture-time state by default, noting that "thermals and system settings" affect it.
  https://developer.apple.com/documentation/xcode/optimizing-gpu-performance
- [I] Without tools: run a warm-up loop of a second or more before timing and report per-iteration times over
  the run; a downward trend in the first iterations is the clock ramping. [R] There is no public Metal API
  that reports or pins the GPU clock on macOS.

## 5. Other aids, and what is not available

- [V] Shader logging (`os_log` from MSL): Metal 3.2, macOS 15+; for run-time compilation set
  `MTLCompileOptions.enableLogging`, attach an `MTLLogState` to the queue or command buffer, env vars
  `MTL_LOG_LEVEL`, `MTL_LOG_BUFFER_SIZE` (1 KB to 1 GB); drained only after the command buffer finishes.
  Debugging aid, not a profiler; it has overhead.
  https://developer.apple.com/documentation/metal/logging-shader-debug-messages
- [V] API validation `MTL_DEBUG_LAYER=1`; shader validation `MTL_SHADER_VALIDATION=1` (out-of-bounds, etc.),
  with per-pipeline enable lists; it instruments every function and slows the GPU. Run correctness checks with
  it, never timing runs. `man MetalValidation` is in the SDK.
  https://developer.apple.com/documentation/xcode/validating-your-apps-metal-shader-usage
- [V] Counters Apple documents for its GPUs are limiter and utilization pairs (ALU, texture read cache, buffer
  read/write, threadgroup/imageblock memory, last level cache, and others), occupancy, and read/write
  bandwidth. https://developer.apple.com/documentation/xcode/reducing-shader-bottlenecks [I] No cache hit or
  miss rates are documented; the last-level-cache limiter ("time the GPU spends on requests to the
  highest-level GPU cache") is the nearest proxy. [R] These counters are reachable only through Xcode and
  Instruments, not through `MTLCounterSet` on Apple silicon.

## What to try first

Ranked by information per unit of setup for a command-line compute program.

1. Per-pass timestamps in code (section 1). One encoder per sort stage, one shared counter sample buffer,
   resolve after `waitUntilCompleted`, convert with the mach timebase (cross-check against
   `queryTimestampFrequency` and `GPUStartTime`/`GPUEndTime`). Gives stage-by-stage GPU time on every run, no
   GUI, no sudo. First print `counterSets` and the `supportsCounterSampling` answers.
2. `sudo powermetrics --samplers gpu_power -i 50` alongside a looped run (the owner runs it). Tells whether
   short runs happen at a low clock. Zero code.
3. One programmatic `.gputrace` (`MTL_CAPTURE_ENABLED=1`, capture one sort's command buffers to a file),
   opened and profiled in Xcode. Gives per-pass and per-dispatch time, occupancy, limiters (ALU vs buffer
   read/write vs threadgroup memory vs last level cache), bandwidth, and likely per-line weights. Small code,
   then GUI. The M3-only features and `gpudebug profile run` will not be available on M1 Max.
4. `xctrace record --template 'Metal System Trace' --launch -- <bin>`. Headless recording works; useful for
   gaps between command buffers and the performance-state track, less for kernel internals. Counters need a
   GUI-saved template.
5. Logging and validation: correctness only, never for timing.

Not verified: per-line profiling on an M1 Mac for compute; whether compute-pass sample attachments still
return zeros on M1; exact `powermetrics` output fields; whether runtime-compiled source appears in the shader
editor; the counter sample buffer size cap.

