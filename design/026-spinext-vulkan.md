# 026 — Spinext: a Vulkan backend, started on the parts every path shares
Status: Draft
Answers: none yet. Bears on OQ-38 (a Vulkan port), OQ-56 (a pool in
pages under a 128 MiB binding), OQ-62 (relaxing pixel identity). Basis:
D-103; `research/spinext-vulkan-feasibility-findings.md` (VF) and its
notes (KN: `kernel-needs.md`); design/006, 007, 014, 019, 023, 025.
Amends nothing approved. **Nothing here is approved to be built,
installed or downloaded.**

## Summary

**A new crate, `spinext-vulkan`, implements `Renderer` on Vulkan 1.3
through the `ash` binding, runs on this Mac on KosmicKrisp, and is
held to `cpu`'s bytes by the suites `metal` passes. Its kernels are
hand-written GLSL beside the MSL, which is not touched. The work
starts with what is the same whichever path is chosen (present,
per-tile or both): the device, memory, barriers planned from one table
of what each dispatch reads and writes, the timeline on one timeline
semaphore, the scan kernels, and a test harness. The drawing stage
follows the per-tile decision. This draft asks approval for steps v0
to v5 only; v0 needs no download and no code.**

Why now: the common steps do not wait for the per-tile decision, and
they produce two things nothing else can, the first byte comparison
of a kernel across Metal and Vulkan (VF 5.1 found no such claim
anywhere) and the cost of explicit barriers on this GPU (VF 3.5: not
established). Why not all of it now: the piece sort, reduce and pool
are what the per-tile path deletes, and they hold the Vulkan-specific
rework (VF 4.3).

What a result on this Mac is worth: translation and ordering on one
Apple GPU, and equal bytes. **Nothing about Android**: the layer has
subgroups of 32 and 64-bit integers, the two things part of Android
lacks (VF 6.4), and no phone can be measured.

Cost: one download that needs the owner's word (the Vulkan SDK for
macOS; its size was not found); no crate download, since `ash` and
`libloading` are already in the lock file and the local cache [R];
a new crate of about the size of `spinext-metal`'s Rust once whole
(17,000 lines there outside the model [R]) [I]; a second kernel language to keep in
step by tests.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 What is ported first | the common steps v0 to v5; the drawing stage after the per-tile decision | 1 |
| Q2 Kernel source | MSL stays as it is; GLSL 4.60 beside it, compiled to SPIR-V offline and checked in; no Slang now | 2 |
| Q3 Floor | Vulkan 1.3; `shaderInt64` a checked feature; a device without it is refused until a two-word design | 3 |
| Q4 Keys in GLSL | two 32-bit words from the first kernel, so modules with keys only need no 64-bit feature | 3 |
| Q5 Layer on macOS | KosmicKrisp only; MoltenVK not installed | 6 |
| Q6 What is shared with `metal` | `spinext-vulkan` depends on `spinext-metal` for the model and the tables; nothing moves yet | 4 |
| Q7 Binding | `ash`, loaded at run time; no allocator crate | 5 |
| Q8 Software driver | none for v0 to v5; SwiftShader asked for when a two-word build exists | 6 |
| Q9 The figure that stops the work | a ported chain over 2.0 times `metal`'s time, measured the same way on both | 7 |

## Terms

- **Present path**: the sort-based pipeline (design/006, 007).
  **Per-tile path**: design/023's. **Drawing stage**: composite on the
  present path, the blend on the per-tile path.
- **Layer**: a Vulkan driver on top of Metal. **Width**: the number of
  invocations in a subgroup.
- **Access table**: for every dispatch, each buffer it binds and
  whether it reads or writes it (section 5).
- Marks: [R] read from this repository's code; [VF n], [KN n] the
  findings' or notes' section; [W] read on the web on 2026-12-22,
  listed at the end; [I] inferred; [N] not established; (memory) not
  confirmed by any source read. **Every GPU figure in the basis is
  from one Apple GPU.**

## Context

- D-103: Android on Vulkan will be an important target. OQ-38 holds
  the port's questions; GLES is out of scope.
- VF's ranking by features: the per-tile path with an integer rule
  ports best; the present path as it runs needs a width of 32 (a tenth
  of recent Android reports) and 64-bit keys in every stage.
- design/023's probe, in `spinext/PROGRESS.md` (2026-12-22): pt0a's
  pans win (`frame_wall` 0.85 and 0.84 on Paris, most rows marked
  drift); pt0d holds 0 differing pixels; pt1 finds rule I workable on
  the CPU with 292 of 729 golden scenes changed. **Neither the path
  nor the rule is decided**, and this design assumes neither.
- design/025 (draft) states what a slot a frame asks of Vulkan; this
  design's timeline (section 5) is written to carry it.

## Goals / Non-goals

Goals: an order of work that loses nothing to the per-tile decision; a
kernel language; the list of kernel differences; where shared code
lives; the host side; what can be tested with no phone; a stop figure;
every download named.

Non-goals: any measurement on a phone, or a way to obtain one; GLES;
WebGPU; presentation (a later design); the sort at other widths, a
two-word build and a pool in pages beyond stating what each needs;
any change to `SPEC.md`, to `spinext-metal`'s kernels or tests, or to
Forma or Vello behind the scene graph's renderer abstraction, which
this crate does not touch.

## Design

### 1. What is ported first

| Part | Present | Per-tile | Both | Order |
|---|---|---|---|---|
| Device, memory, descriptors, barriers, timeline, deferred release, read-back, harness, SPIR-V build | needed | needed | needed | first |
| `scan.metal`'s block scan (shared memory, 18 barriers a call [KN 1.3]) | place, rasterize | used by the probe [VF 4.3] | needed | first |
| The integer blend (levels, group stack, R40) inside composite | needed | reused by the probe [VF 4.3] | needed | with the drawing stage |
| Segment, and composite's lookup of sorted keys, ranges and rasters | needed | not used | needed | after the decision |
| Piece sort, key sort (width 32, indirect dispatch) | needed | deleted | needed | after the decision; own design |
| Place, rasterize, reduce, the pool | needed | replaced | needed | after the decision |
| Per-tile kernels | no | needed, no design yet | needed | after design/023's successor |

So v0 to v5 are the first row and the scan, and are the same under
every choice. The orchestrator's leaning (settle per-tile, then the
drawing stage) holds with one correction: nothing has to wait for the
decision to begin. If the decision is late, the drawing stage may
still go first as composite fed by the model's buffers: under
"per-tile only" its lookup is thrown away and its blend, parameters
and target write are kept [I].

The stages are ported from the frame's end backwards, as design/006
did, because each stage can be fed the model's input buffers and
compared with the model's output alone [R, `tests/stage_check`].

### 2. Kernel source

| | One source through Slang | One source through GLSL and SPIRV-Cross | MSL kept, GLSL beside it (pick) |
|---|---|---|---|
| Exact integers | no statement found [VF 7] | none found | by the suites on both sides |
| Subgroup control | Metal side "experimental"; its own documents disagree on subgroups [VF 7] | supported | `gl_SubgroupSize` and a pinned width per pipeline; MSL as written |
| Debugging | generated MSL on the Metal side | generated MSL | each side reads as written |
| Risk to `metal`'s kernels | all rewritten; every timing gate rerun | the same | none |
| Build tooling | `slangc` (in the SDK) for both backends, so the Metal build gains a tool | glslang and SPIRV-Cross | glslang (in the SDK) for Vulkan only |

A single source would put about 3,000 lines of measured MSL [R] through a
translator before anything is learned, and the kernels use forms with
no counterpart (device pointers as arguments, one walk as a template)
[VF 7]. The pick leaves two sources kept equal by the stage checks,
which name the kernel that differs. It closes nothing: once both pass
the suites, a later move to one source is itself checkable.

Tooling for the pick:

- A generator in `spinext-vulkan` writes the GLSL declarations from
  the tables `msl.rs` uses (`KERNEL_STRUCTS`, `KERNEL_CONSTANTS`,
  core's layouts), plain Rust on every host, with a layout test like
  `spinext-metal/tests/layout.rs` [R].
- SPIR-V is compiled by a script with the SDK's `glslangValidator`
  and **checked in** beside a manifest of source hashes. A test on
  every host fails if a source's hash differs from the manifest; where
  the tool exists, a second test recompiles and compares. So a build
  needs no SDK, and CI needs nothing new.
- Variants by specialization constants (group size, tile size, width),
  not by `#define`, so one blob serves a kernel; the sorter's paths
  remain separate blobs.

### 3. What differs in the kernels

| Matter | Today (MSL) | In the GLSL kernels | Settled? |
|---|---|---|---|
| Width 32 | assumed by the ranked scatter [KN 1.1] | not in v0 to v5. Later: the width a specialization constant with a pinned size and full subgroups for 16, 32, 64; 8 or less takes the subgroup-free kernels; 128 never has to run [VF 3.2]. On KosmicKrisp only 32 runs and a pin is invalid [VF 2] | needs its own design, after the decision |
| 64-bit keys | `ulong`, shift, mask, compare | two words and helpers (Q4). Predicted free [I]; one kernel is built both ways to measure it (step v5) | pick |
| 64-bit arithmetic | walk's fallback, `flat_transform`, place's guards | `int64_t` under `shaderInt64`; those modules are refused where it is absent (Q3). A module must not name a 64-bit type at all there [VF 3.1], so such code sits in its own module | pick; two-word form not designed |
| 128 MiB a binding | no limit met | every binding's range is checked against the device's limit at creation and a larger one is an error, not a crash. Pages are OQ-56; the limit on this Mac's layer is [N] and is printed by v2 | first steps only |
| Atomics | typed `atomic_uint`; loads and stores atomic by type | `atomicAdd`, `atomicMin`, `atomicMax`, `atomicOr` on plain words (core [VF 3.3]). Rule: within one dispatch a word is touched only atomically or only by one invocation | rule stated |
| Barriers in a kernel | `threadgroup_barrier(mem_threadgroup)` | `barrier()` with `memoryBarrierShared()` (memory); the exact pair is read from the specification in v0 | v0 |
| Shared memory | 1 KB scans, 10 KB sort, groups of 256 | the same sizes; 256 a group is over core's 128 and inside 1.4's and both Pixels' 1,024 [VF 2], so the group size is checked and, below 256, the block is smaller with more levels [KN 1.3] | check stated; smaller form not built |
| Out-of-range shared index | undefined | every index into a shared array is masked or clamped: on Mali it is a wild write that lost a device [VF 3.7] | rule stated |
| Bounded loops | every loop has a bound, under the standing kernel-safety rule and `gpu_bounded_loops` | the same bound in each GLSL loop, and the test's twin | rule stated |
| Division, remainder, shifts | truncating `/` and `%`, arithmetic `>>` of negatives [VF 5.1] | `/` as `OpSDiv`; **`%` is not used on signed values** (GLSL leaves it undefined for negatives (memory)): a remainder is `a - (a / b) * b`; no shift by the width or more | v0 reads the rules |
| Signed overflow | proven absent [VF 5.1] | SPIR-V's integer add and multiply wrap (memory); the proofs stand | v0 |
| Group size | chosen at dispatch | fixed in the pipeline, by a specialization constant | settled |
| Parameters | `setBytes` | push constants up to 128 bytes (memory: the least allowed); larger ones, and those a kernel writes (`place_given` [KN 1.6]), in a buffer | v0 reads the sizes |
| Buffers a kernel | up to 13 [KN 1.6] | a device's limit of storage buffers a stage is checked; the least Vulkan allows is small (memory: 4) and the three phones' values were not read [N] | open (below) |
| Pointers, references, templates | throughout rasterize [KN 1.4] | buffers as globals; the walk's two uses by an include with a macro | form only |
| Null buffer, one buffer at two slots | 2 uses, 1 use | two kernels, or a second binding of a range | form only |

### 4. Crates

`spinext-metal` already builds on every host and for Android with
its Metal part behind `cfg(target_os = "macos")`: the staged model,
the timeline's model and the tables are plain Rust [R, `lib.rs`; the
check script's Android list]. So:

- **Now (pick):** `spinext-vulkan` depends on `spinext-metal` and
  uses `model`, `msl`'s constants and parameter structs, and
  `spinext-sort`'s model. No file of `metal` moves or changes, so its
  code generation cannot change. This project has measured a 2.5 ms
  frame cost from one function no longer inlined
  (`spinext/PROGRESS.md`, 2026-12-22 07:51), which is the reason not
  to move hot code between crates on the way to something else.
- **Later, its own step:** the model, tables, access table and
  `stage_check` move to a crate both backends use, behind a timing
  gate and design/021's `symbol-diff`. Asked for when the port has a
  drawing stage, not before.
- The stage-check helpers live under `spinext-metal/tests/` and are
  not a library [R]. `spinext-vulkan/tests/` includes the same file
  by path; it is not edited.
- New in `spinext-vulkan`: `glsl` (declarations), `access` (the
  table), `plan` (barriers from the table), `vk` (device, memory,
  pipelines, submit), `renderer`. `glsl`, `access` and `plan` are
  plain Rust on every host and join the Android clippy list.

### 5. Host side

- **Binding.** `ash` 0.38.0+1.3.281 with its `loaded` feature: the
  loader is opened at run time, so the crate builds with no SDK and
  its GPU tests skip themselves where no loader is found, as the Metal
  tests do off macOS. Its headers are Vulkan 1.3, which is the floor.
  `vulkano` and `wgpu-hal` hide the barriers this port has to state;
  a hand-made binding is more code for nothing.
- **Memory.** One allocation a buffer (tens of buffers [I]); no
  allocator crate. Buffers `metal` keeps private are device-local;
  those the CPU touches are host-visible, cached where the device
  offers it. Flush after CPU writes and invalidate before CPU reads
  are **always called**, whatever the memory type, because the type on
  this Mac is coherent [VF 3.6] and a missing call could not show.
- **Descriptors.** One layout a kernel, storage buffers only; sets are
  made once a (kernel, slot) and rewritten when a buffer is replaced.
- **Ordering.** Metal's hazard tracking is replaced by a planner over
  the access table: while encoding it remembers which buffers were
  written since the last barrier and puts a memory barrier (compute
  write to compute read, or to indirect-argument read) before a
  dispatch that touches one. The GLSL declarations take `readonly`
  from the same table, so a kernel that writes a buffer the table
  calls read-only does not compile. A dependency therefore cannot be
  left out by hand, which is the fault VF 3.5 expects a macOS layer to
  hide. The planner is plain Rust and is tested without a GPU.
- **Timeline.** One timeline semaphore whose counter is design/014's
  value: a submit signals its value; `completed()` reads the counter;
  `wait_until` waits on it. Busy-until, reclaim and early chains
  (design/019) stay as the model has them. A replaced buffer is kept
  until the last value that read it completes (the command buffer
  retains it on Metal). design/025's slot a frame needs nothing more.
- **Timing.** Section 7. Timestamp queries are not used in v0 to v5:
  on KosmicKrisp each costs a dispatch and a resolve [VF 3.4].
- **Presentation.** Not here. The target stays a storage buffer read
  back by the CPU, as the suites need.

### 6. Testing without a phone

On this Mac, in order of what each can tell:

1. **The model, every host.** The generator's layouts, the planner,
   the timeline: no GPU.
2. **Stage checks on KosmicKrisp.** A Vulkan stage is fed the model's
   input buffers and its output compared byte for byte; then the
   conformance suite and the comparisons with `cpu`, which take the
   renderer as a parameter [VF 5.1]. Each case runs in a child
   process, as the Metal harness does.
3. **Validation layers** in every GPU test: the core checks and
   synchronization validation. The latter does not see which bytes a
   shader touches and does not check buffers reached through indirect
   arguments [W5]; whether it or GPU-assisted validation runs on
   KosmicKrisp is [N] and is the first thing v2 reports.
4. **A software driver, later.** SwiftShader reports a width of its
   SIMD width and **no `shaderInt64`**; lavapipe reports its vector
   width in bits over 32 [W3, W4], so 4 or 8 on this machine [I].
   Neither gives 16, 64 or 128. SwiftShader is therefore no help for
   widths and is the one driver here that would refuse a 64-bit
   module, so it is asked for when a two-word build exists (Q8).

MoltenVK is not used: deprecated, not conformant, no GPU-assisted
validation, timestamps at encoder ends [VF 6.1, 3.4]. A caution on
the pick: this machine (M1 Max, macOS 26.6) is outside KosmicKrisp's
conformance submission and is where its own notes list the most
trouble, two entries of which touch ballots and indirect dispatch [VF
6.2]. v0 to v5 use neither.

**What no test here can tell:** anything measured on Android; widths
16, 64 and 128 on hardware; the cost of shared memory, contended
atomics or barriers on a tile-based GPU; whether flush and invalidate
are right on memory that is not coherent; driver faults (VF 5.4 lists
reports on PowerVR and Adreno); behaviour at a 128 MiB limit unless
this layer has one.

**OQ-62 (a budget of differing pixels).** The port starts exact and
none of v0 to v5 has a use for a budget: every kernel is integer, and
a wrong byte there is a fault to find. A budget would hide the driver
faults the oracle exists to catch. Its first honest use in a port is
a front end with floats (float coverage, GPU flattening, a distance
field), where two GPUs cannot be promised equal [VF 5.3]. What this
design keeps so that it stays possible: every Vulkan stage accepts
its input from a buffer a test supplies. The seams, each a buffer
with a model today: a raster's entries, rows and header after
rasterize (`Intermediates::bytes`); keys and records after place;
sorted keys; tile ranges; the target. On the per-tile path: a slot's
coverage bytes, which do not depend on the order atomics gave (design
/023, pt0d), and the target. Coverage is where a loose front end
would hand to an exact drawing stage.

### 7. Performance

One measure for both backends: wall time from commit (or submit) to
completion of N back-to-back repeats of the same chain on the same
buffers, alternated, on AC, under the GPU lock. It needs no GPU clock
and holds the pacing equal, which this GPU's idle penalty requires
[VF 6.4].

It would show the cost of translated MSL and explicit barriers
against hand-written MSL and Metal's own ordering. It would not show
any phone's cost, CPU cost of the layer, or pipeline build time.

- **Stops for the owner:** a ported chain over **2.0 times**
  `metal`'s time. The one field report has the layer at 55% to 95% of
  Metal's throughput, 1.05 to 1.8 times its time [VF 6.3]; beyond that
  this Mac has stopped being a gauge of anything, and the port would
  go on blind.
- **Also stops:** a byte that differs and is traced to the layer or to
  Metal and cannot be worked round in the kernel; a GPU hang twice on
  one kernel (the standing kernel-safety rule).
- Performance on KosmicKrisp is not a product figure: `metal` is the
  Mac's backend.

### 8. Downloads and installs, each for the owner to approve

| # | What | Source | Size | Licence | Needed for |
|---|---|---|---|---|---|
| 1 | Vulkan SDK for macOS 1.4.370.0 (2026-12-15): loader, KosmicKrisp, validation layers, glslang, SPIRV-Tools, `vulkaninfo` [W1, W2] | LunarG's SDK site | **not found** in what was read [N] | per component; the guide states none [W1]. Loader, layers and glslang are open source under permissive licences (memory) | v2 onward |
| 2 | `ash` 0.38.0+1.3.281, `libloading` 0.8.9 | crates.io | 457,775 bytes for `ash` [W6] | MIT OR Apache-2.0 [W6] | v2. **No download: both are in the lock file and the local cache [R]** |
| 3 | SwiftShader, built from source with CMake; no binaries offered [W4] | its public repository | not looked up [N] | Apache-2.0 [W4] | not in v0 to v5 (Q8) |

How 1 would be installed: the installer's copy-only mode into a user
folder, which skips system files and needs no administrator password;
no "system global" copy; MoltenVK and the other optional parts left
out; the driver chosen a process by `VK_DRIVER_FILES` [W1]. The guide
asks for the latest Xcode to build applications against the SDK [W1];
this crate links nothing from it, so that is taken not to apply [I].
Not needed by anything here: MoltenVK, Slang, shaderc, lavapipe, the
Android NDK, any change to CI.

### 9. Steps

Tests first; each waits for the one before unless said; a failed
must-pass stops for the owner. None merges into `spinext` before v5's
report is read; all live on a branch.

| Step | Does | Waits for | Must pass |
|---|---|---|---|
| v0 | No code. (a) The access table as a document: every buffer argument of every pipeline kernel, read or write, from the code. (b) From the specifications: the GLSL and SPIR-V rules of section 3 marked v0 or (memory). (c) The SDK's size and licences read from its download page | approval; no download | every `device` argument of the pipeline's kernel files (five in `spinext-metal`, `sort.metal`) is in the table, checked by a second reader against `const`; each (memory) of section 3 confirmed or corrected with its clause |
| v1 | `spinext-vulkan` on every host: `glsl`, `access`, `plan`; the scan kernels' GLSL written, not compiled | v0 | generated declarations match core's layouts field for field; the planner puts a barrier between every writer and a later reader over the chains `timeline_model` enumerates and none between independent dispatches; a planted missing table row fails by name; Android clippy 0 |
| v2 | The SDK installed (copy-only). Device on KosmicKrisp; a report test printing version, width, `shaderInt64`, group and binding limits, storage buffers a stage, which validation runs; the SPIR-V script and manifest; one trivial kernel | download 1 approved | Vulkan 1.3 or later with timeline semaphores; the trivial kernel's bytes right; 0 validation messages; tests skip cleanly with no loader; a stale manifest fails |
| v3 | The scan kernels on Vulkan against the model, at every block size the Metal test uses; the bounded-loop twin | v2 | bytes equal the model's on every case; 0 validation and synchronization messages; a planted off-by-one in the GLSL fails by element |
| v4 | Timeline, two slots, deferred release, read-back, the planner in use on a chain of scans; `Intermediates`' three timeline calls | v3 | the cases of `timeline_model` and `timeline_early` hold against the Vulkan timeline; a buffer replaced while read is alive until its value completes; 200 repeats under validation |
| v5 | Timing by section 7's measure: the scan chain on both backends; one small test kernel that searches and unpacks sorted keys as composite does, built with 64-bit and with two-word keys, to price Q4. A report | v4; a quiet machine | the report exists with both tables and the idle state recorded; the stop figures are applied |

After v5, outside this approval: the drawing stage (after the
per-tile decision), then the remaining stages each with its stage
check, the conformance suite, and separate designs for the sort's
widths, a two-word build and pages.

**Predictions, each false if:**

| Prediction | False if |
|---|---|
| P1 Integer kernels give the model's bytes through KosmicKrisp | any v3 case differs after the GLSL is shown equal to the MSL line for line |
| P2 The scan chain on Vulkan takes 1.0 to 1.3 times `metal`'s time [I] | outside that range; over 2.0 stops |
| P3 Planned barriers cost under 5% of the chain against one barrier at its end [I] | 5% or more |
| P4 Two-word keys cost under 5% against 64-bit in the same GLSL kernel [I] | 5% or more: Q4's pick returns to the owner |
| P5 Synchronization validation runs on KosmicKrisp | v2 reports it does not: the planner's tests are then the only check of ordering |
| P6 v0 to v5 need no edit of any existing test, protected file or `metal` source | any is needed: stop and ask |

**Protected files and existing tests.** None changes in v0 to v5.
Changed outside them: the workspace manifest (a member) and the lock
file (the new crate's entry only); the check script, which gains the
crate in its Android list and a `vulkan` test stage under the GPU
lock, an edit the brief of v2 must name. New tests are new files.

## Portability notes

- Prototype-only: KosmicKrisp and everything about this Mac.
  Core-portable: the crate itself, which is the first Spinext backend
  meant for Android and Fuchsia. It depends on no Apple crate and on
  no Vello or Forma type; the scene graph's renderer abstraction is
  not involved, and Forma stays unmodified.
- Assumptions that are this Mac's, stated per D-103: width 32;
  `shaderInt64`; one coherent memory type; shared memory that is fast;
  no binding limit met. Each has a row in section 3 or 5 saying what
  is done where it fails.
- Fuchsia: its porting guide asks for a conformant Vulkan 1.1 or 1.2
  driver [VF 2]; a 1.3 floor may exclude some Fuchsia drivers [N].
  What 1.3 is used for (subgroup size control, the newer barrier
  call) has extension forms on 1.1 and 1.2 (memory); timeline
  semaphores are core in 1.2 (memory).

## Testing plan

Section 6, and the must-pass column of section 9. New tooling: the
GLSL generator and its layout test; the manifest check; the planner's
tests; a Vulkan harness (child processes, validation required, a skip
when no loader). Reused unchanged: the staged model, `stage_check`,
the timeline's model tests, the test kit.

## Alternatives considered

- **Wait for the per-tile decision before anything.** Loses nothing
  but time, and the common steps are where the layer's unknowns are
  first met. Lost to starting them now.
- **The sort crate first** (VF 8, option a). It has the best suite and
  the most Vulkan-specific code, but it is what the per-tile path
  deletes, and on this machine it lands on two open Metal bugs. Kept
  as the first step after the decision if the present path stays.
- **One source for both backends.** Section 2.
- **WGSL through naga**, already in the lock file. Its integer rules
  help exactness, but 64-bit integers are an extension there and the
  Metal side would again be generated [VF 7].
- **A floor of Vulkan 1.4.** Brings 64-bit integers in practice and
  256 a group by rule, on a tenth of recent entries against three
  fifths at 1.3 [VF 4.4]. It removes one piece of rework and not the
  width, the binding limit or driver faults.
- **Two builds now** (64-bit and two-word). Doubles what is tested
  before either is measured [VF 3.1].
- **A shared crate first.** Section 4.
- **MoltenVK**, or both layers. Section 6.

## Open questions introduced

To be numbered in `plan/open-questions.md` at approval:

- **Storage buffers a stage.** Kernels bind up to 13; the least a
  driver may allow is believed far lower, and no phone's value was
  read. Either tables are joined or a limit is required.
- **A two-word build:** one build for every device or a second for
  those without `shaderInt64`; `metal` can price it without Vulkan
  (VF 8, option 1).
- **The sort at widths 16 and 64**, which nothing on this Mac can run
  on a GPU.
- **When the shared crate is cut**, and what its gate is.
- **Which Fuchsia drivers a 1.3 floor excludes.**

Not settled by this draft, and why: the SDK's size and licence text
(not on the pages read; v0c); whether validation runs on the layer
(needs the install); the drawing stage's form (waits for the per-tile
decision); every Android cost (no device).

## Sources read on the web (2026-12-22)

Each site's `robots.txt` was read first and allowed the path, or the
host had none.

- W1: LunarG, "Getting Started with the macOS Vulkan SDK" (the copy
  served described SDK 1.4.363.0)
- W2: LunarG's SDK version file and build manifest for macOS,
  1.4.370.0
- W3: Mesa, `lvp_device.c`, in a public mirror; no date on the page
- W4: SwiftShader, `README.md` and `VkPhysicalDevice.cpp`, `master`
- W5: Khronos Vulkan-ValidationLayers, `docs/syncval_usage.md`, `main`
- W6: crates.io's record of `ash`
- Slang's `LICENSE` (Apache-2.0 with the LLVM exception) and its
  latest release page (v2026.24.2), read for section 2 and not relied
  on
