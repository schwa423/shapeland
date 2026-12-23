# 026 — Spinext: a Vulkan backend, started on the parts every path shares
Status: Approved (2026-12-23) for step m1 only (D-128)
Answers: none yet. Bears on OQ-38 (a Vulkan port), OQ-56 (a pool in
pages under a 128 MiB binding), OQ-62 (relaxing pixel identity). Basis:
D-103; `research/spinext-vulkan-feasibility-findings.md` (VF) and its
notes (KN: `kernel-needs.md`); design/006, 007, 014, 019, 023, 025.
Amends nothing approved. **Only step m1 is approved to be built, at once;
v0 and v1 wait for the per-tile decision, v2 to v5 for a second word.
Nothing is approved to be installed or downloaded.**

## Summary

**A new crate, `spinext-vulkan`, implements `Renderer` on Vulkan 1.3
through the `ash` binding, runs on this Mac on KosmicKrisp, and is
held to `cpu`'s bytes by the suites `metal` passes. Its kernels are
hand-written GLSL beside the MSL, which is not touched. Its steps
are those kept whether the per-tile decision goes to the present
path, the per-tile path or both. The pick is to wait for that
decision, then start. An approval covers v0, m1 and v1 only, which
need no download; v2 to v5 are asked for again with the SDK.**

What is kept under each outcome [I, `spinext/reports/review-026.md`
M1]:

| Step | Present or both | Per-tile only | Port dropped |
|---|---|---|---|
| v0 rules and scan access table | kept | kept | lost |
| m1 explicit ordering on Metal | kept | kept | kept as a figure |
| v1 generator and planner | kept | kept; its shared-scratch case is a test only | lost |
| v2 the SDK, device, harness | kept | kept | lost |
| v3 scan kernels and the rules kernel | kept | the rules kernel and the scan's functions kept; the wrappers' bindings lost | lost |
| v4 completion, deferred release, read-back | kept | kept | lost |
| v5 scan timing | kept | kept | lost |
| Not asked for: slots and early chains, keys, sort, place, rasterize, the drawing stage | after the decision | after the decision | |

**Waiting loses nothing but time**, and the decision is close: pt0a
has been judged and pt0b is next (`spinext/PROGRESS.md`). v0, m1 and
v1 give a small access table, on Metal the gain from overlapping
independent work, a tested ordering plan and uncompiled GLSL. **They
say nothing about Vulkan.** The first byte comparison of these
kernels across Metal and Vulkan source (VF 5.1 found no such claim by
any project), the table of rules a driver keeps and the layer's
barrier cost come from v2 to v5. So little is gained by starting
before the decision, and a builder's night is better spent elsewhere.
**Nothing here says anything about Android**: the
layer has subgroups of 32 and 64-bit integers, which part of Android
lacks (VF 6.4), and no phone can be measured.

Cost: one download, the Vulkan SDK for macOS (393 MB, section 8),
whose installer asks for a licence acceptance that only the owner can
give; no crate download (`ash` and `libloading` are in the lock file
and the local cache [R]); a second kernel language kept in step by
tests.

| Question for the owner | Pick | Section |
|---|---|---|
| Q1 Start the kept steps now, or wait for the per-tile decision | **wait.** After the decision: m1 first, then v0 and v1; an approval covers these three. v2 to v5 and download 1 are a second request, once m1 is read | 1, 9 |
| Q2 Kernel source | MSL stays; GLSL 4.60 beside it for v0 to v5, compiled offline and checked in; one source is compared again when a path's kernels are written anew | 2 |
| Q3 Floor | Vulkan 1.3; `shaderInt64` a checked feature; a device without it is refused until a two-word design | 3 |
| Q4 Layer on macOS | KosmicKrisp only; MoltenVK not installed | 6 |
| Q5 What is shared with `metal` | `spinext-vulkan` depends on `spinext-metal` for the model, the tables and `Timeline`; nothing moves yet | 4 |
| Q6 The figure that stops the work | a ported chain over 2.0 times `metal`'s time in two comparisons, measured the same way on both | 7 |
| Q7 Who accepts the SDK's terms | the owner, after reading them or not as he chooses; no agent passes the installer's acceptance flag without his word | 8 |

## Terms

- **Present path**: the sort-based pipeline (design/006, 007).
  **Per-tile path**: design/023's. **Drawing stage**: composite on the
  present path, the blend on the per-tile path.
- **Layer**: a Vulkan driver on top of Metal. **Width**: the number of
  invocations in a subgroup.
- **Access table**: for every dispatch, each buffer it binds and
  whether it reads or writes it (section 5).
- **Rules kernel**: a test kernel that computes each integer operation
  the port means to rely on over a table of operands (section 3).
- Marks: [R] read from this repository's code; [VF n], [KN n] the
  findings' or notes' section; [W] read on the web on 2026-12-22,
  listed at the end; [RV] read or counted for
  `spinext/reports/review-026.md`, which lists its sources; [I]
  inferred; [N] not established; (memory) confirmed by no source
  read. **Every GPU figure in the basis is from one Apple GPU.**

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

## Goals / Non-goals

Goals: steps that lose nothing to the per-tile decision; a kernel
language; the kernel differences; the host side; what can be tested
with no phone; a stop figure; every download named.

Non-goals: any measurement on a phone, or a way to obtain one; GLES;
WebGPU; presentation; frame slots and early chains on Vulkan (they
serve the present path's flush, and a per-tile frame's are not
designed); the sort at other widths, a two-word build and a pool in
pages beyond stating what each needs; any change to `SPEC.md`, to
`spinext-metal`'s sources or tests, or to Forma or Vello behind the
scene graph's renderer abstraction, which this crate does not touch.

## Design

### 1. What is ported first

| Part | Present | Per-tile | Order |
|---|---|---|---|
| Device, memory, ordering, completion, deferred release, read-back, harness, SPIR-V build | needed | needed | now |
| The integer rules (section 3) | needed | needed | now |
| `scan.metal`'s block scan: 6 of the pipeline's 42 kernels [RV] | place, rasterize | its functions carry over; the probe has wrappers of its own with other bindings [R, `d2.patch`] | now: the three `raster_scan_*` wrappers |
| The integer blend inside composite | needed | reused by the probe [VF 4.3] | with the drawing stage |
| Slots, staging sets, early chains (design/019, 025) | needed | open | after the decision |
| Segment, composite's lookup, both sorts, place, rasterize, reduce, the pool | needed | deleted or replaced | after the decision |
| Per-tile kernels | no | needed, no design yet | after design/023's successor |

The pipeline's kernels take 225 buffer arguments; the per-tile path
keeps about 35 of them [RV]. So the access table is written for the
kernels a step runs and grows with each step that ports one, and
64-bit keys are not touched before the drawing stage: the per-tile
path's keys are two words already [VF 2].

After the decision the stages are ported from the frame's end
backwards, as design/006 did, each fed the model's input buffers and
compared with the model's output [R, `tests/stage_check`].

### 2. Kernel source

| | One source through Slang | One source through GLSL and SPIRV-Cross | MSL kept, GLSL beside it (pick for v0 to v5) |
|---|---|---|---|
| Exact integers | no statement found [VF 7] | none found | by the suites on both sides |
| Subgroup control | Metal side "experimental"; its documents disagree on subgroups [VF 7] | supported | a pinned width per pipeline; MSL as written |
| Debugging | generated MSL on Metal | generated MSL | `metal` reads as written; on this Mac the layer turns SPIR-V into MSL again [VF 6.1] |
| Risk to `metal`'s kernels | all rewritten; every timing gate rerun | the same | none |
| Upkeep | one source | one source | every MSL change needs its twin: the kernel files changed in 61 commits from 2026-12-13 to 12-21 [RV] |
| Tooling | `slangc` for both backends | glslang, SPIRV-Cross | glslang, for Vulkan only |

For v0 to v5 the kernels are the scan (120 lines [R]) and test
kernels, so two sources cost little. The comparison is made again
when a path's kernels are written anew: the
per-tile kernels would be new on both sides, so "rewriting measured
MSL" does not count against one source there, and a common subset of
integer functions (walk, coverage, blend) included by both languages
through macros is a candidate then.

Tooling for the pick:

- A generator in `spinext-vulkan` writes the GLSL declarations from
  the tables `msl.rs` uses (`KERNEL_STRUCTS`, `KERNEL_CONSTANTS`,
  core's layouts), plain Rust on every host, with a layout test like
  `spinext-metal/tests/layout.rs` [R].
- SPIR-V is compiled by a script with the SDK's `glslangValidator`
  and **checked in** beside a manifest holding, for each kernel, the
  hash of its GLSL, the hash of the MSL it was ported from, and the
  compiler's version. A test on every host fails if either hash
  differs, so an MSL change that was not looked at fails with no GPU.
  Where the tool exists and its version is the manifest's, a second
  test recompiles and compares bytes. A build needs no SDK.
- Variants by specialization constants (group size, tile size,
  width), not by `#define`.

### 3. What differs in the kernels

**Integer rules.** Exactness rests on a few operations (VF 5.1), and
the languages do not give all of them:

| Operation | GLSL and SPIR-V | In the port |
|---|---|---|
| Signed `/` | **neither states how it rounds** [W7; RV: `OpSDiv`] | not used on `int`. Division is done on magnitudes with unsigned `/`: for b > 0, floor(a / b) is `ua / b` for a ≥ 0 and `-int((ua + ub - 1u) / ub)` for a < 0. R3's `floor_div` (three copies in the MSL [R]) is ported so |
| Signed `%` | undefined for a negative operand [W7] | not used on signed values |
| `>>` of a signed value | extends the sign [W7] | used |
| Shift by the width or more | undefined [W7] | never; a two-word shift is written by cases (0, 1 to 31, 32, 33 to 63, and the present code's sentinel of 64) |
| Add, subtract, multiply | low-order bits, so they wrap [RV] | the MSL's overflow proofs stand |
| High word of a product | `umulExtended`, `imulExtended` [RV] | rule I's `mulhi`, if adopted |

The rules kernel runs every row, with plain `/` beside the magnitude
form, signed and unsigned `atomicMin` and `atomicMax`, `atomicOr`,
and under `shaderInt64` a 64-bit product, division and shift by 39.
Rust computes the same table. A row that differs is a rule the port
may not use on that driver. It is needed under every path and is the
first use of Q3's feature check; the scan uses none of these
(unsigned add, compare and one unsigned division only [R]).

**Other matters:**

| Matter | Today (MSL) | In GLSL | State |
|---|---|---|---|
| Width 32 | assumed by the ranked scatter [KN 1.1] | not in v0 to v5. Later: a specialization constant with a pinned size for 16, 32, 64; 8 or less takes the subgroup-free kernels; 128 never has to run [VF 3.2] | own design, after the decision |
| 64-bit keys | `ulong` | two words, decided with the drawing stage if the present path stays | later |
| 64-bit arithmetic | walk's fallback, `flat_transform`, place's guards | `int64_t` under `shaderInt64`, in modules of their own: a module may not name a 64-bit type where the feature is absent [VF 3.1] | Q3 |
| 128 MiB a binding | no limit met | the least a driver may give is 2^27 bytes [RV]. Each binding's range is checked against the device's and a larger one is an error. Pages: OQ-56 | first steps only |
| Atomics | `atomic_uint` by type | `atomicAdd`, `atomicMin`, `atomicMax`, `atomicOr` on plain words (core [VF 3.3]). A word that any invocation of a dispatch writes is touched only atomically, or only by one invocation | rule |
| Barrier in a kernel | `threadgroup_barrier(mem_threadgroup)` | `barrier()` alone: in Vulkan's GLSL it orders shared memory within the group. It must sit in uniform control flow, which the scan's does [RV] | settled |
| Group size | 256, chosen at dispatch | fixed in the pipeline by a specialization constant; checked against the invocation limit and the size limit in x, both 128 at least [RV]. At 128 or 64 the same three scan dispatches work with smaller blocks, since `scan_sums` already loops over chunks [R; RV] | v3 runs 64, 128, 256 |
| Out-of-range shared index | undefined | masked or clamped: on Mali it is a wild write that lost a device [VF 3.7] | rule |
| Out-of-range buffer index | undefined | in range by construction, as today. `robustBufferAccess` is on in tests and off in timing runs; the bytes must not depend on it | rule |
| Bounded loops | the standing kernel-safety rule, `gpu_bounded_loops` | the same bound in each loop, and the test's twin | rule |
| Parameters | `setBytes` | push constants: 128 bytes at least, and the largest parameter struct is 80 [RV]. Parameters a kernel writes (`place_given` [KN 1.6]) stay in a buffer | settled |
| Buffers a kernel | up to 12 beside parameters [RV] | core's least is 4 storage buffers a stage, 30 in the 2022 roadmap profile [RV]. The scan's largest binds 4, so v0 to v5 fit; 14 of 42 present-path kernels do not [RV] | open (below) |
| Binding offsets | aligned to 256 [KN 2] | carry over: 256 is the largest alignment a driver may ask [RV] | settled |
| Pointers, references, templates | throughout rasterize [KN 1.4] | buffers as globals; shared code by include and macro | form only |

### 4. Crates

`spinext-metal` builds on every host and for Android with its Metal
part behind `cfg(target_os = "macos")` [R, `lib.rs`; the check
script's Android list].

- **Now (pick):** `spinext-vulkan` depends on `spinext-metal` and
  uses `model`, `msl`'s constants and parameter structs, and
  `model::timeline`'s `Timeline`. No file of `metal` moves or
  changes, so its code generation cannot change. This project has
  measured a 2.5 ms frame cost from one function no longer inlined
  (`spinext/PROGRESS.md`, 2026-12-22 07:51).
- **What is not reused:** `batch`, `flat`, `raster`, `kernels` and
  `renderer` are macOS-only modules [R]; the code that builds chains
  is written again for Vulkan when its stages are ported.
- **Later, its own step:** the model, tables, access table and stage
  checks move to a crate both backends use, behind a timing gate and
  design/021's `symbol-diff`. Until then a build for Fuchsia or
  Android carries a crate named for Metal, and on macOS the `objc2`
  crates come with it.
- New modules: `glsl` (declarations), `access` (the table), `plan`
  (ordering), `manifest`, `vk` (device, memory, pipelines, submit).
  The first four are plain Rust on every host and join the Android
  clippy list. A `renderer` module comes with the first stage.

### 5. Host side

- **Binding.** `ash` 0.38.0+1.3.281; its headers are Vulkan 1.3, the
  floor. `vulkano` and `wgpu-hal` hide the barriers this port has to
  state. No allocator crate: one allocation a buffer.
- **Finding the loader.** `ash`'s default opens a bare library name
  [R], which a copy-only install does not put on any search path. The
  harness opens the loader with `Entry::load_from` at a path from one
  variable of ours, from which it also sets the driver and layer paths
  of each child process. With `SPINEXT_REQUIRE_VULKAN=1`, which the
  check script sets for its `vulkan` stage, **a missing loader, driver
  or validation layer is a failure**, as D-21 has it for Metal [R,
  `tests/harness`]. Without the variable the GPU tests do not run and
  say so by name.
- **Memory.** Buffers `metal` keeps private are device-local; those
  the CPU touches are host-visible, cached where offered. Flush after
  CPU writes and invalidate before CPU reads are always called,
  whatever the memory type.
- **Descriptors.** One set a dispatch, from a pool its submission
  owns, written before the chain is recorded and reset when the
  submission's value completes. A set a kernel would not do: a chain
  runs the scan kernels several times on different buffers in one
  command buffer [R, `batch.rs`], and a set in use by a pending
  command buffer may not be rewritten [RV]. Push descriptors would
  also serve and are core only from 1.4 (memory).
- **Ordering.** Metal's hazard tracking is replaced by a planner over
  the access table. For each buffer it keeps whether it was written
  and whether it was read since the last barrier, and carries that
  across submissions on the queue. Before a dispatch it adds a
  barrier if the dispatch reads a written buffer, writes a written
  buffer, or writes a read buffer; the last alone needs only an
  execution dependency [W8]. The barrier is from compute (read and
  write) to compute (read and write) and indirect-argument read. The
  third case occurs in today's order: every chain of a flush shares
  one scratch [R, `batch.rs`], which one chain's last kernels read
  and the next chain's first kernel writes. A submission whose output
  the CPU reads ends with a barrier from compute write to host read:
  waiting for completion does not by itself make device writes
  visible to the host [RV], and this Mac's coherent memory would hide
  the omission. The GLSL declarations take `readonly` from the table,
  so a kernel that writes a buffer the table calls read-only does not
  compile: a dependency cannot be left out for a buffer the table
  names. The planner is plain Rust, tested with no GPU. If m1 finds
  no gain from overlap, the port puts a barrier after every dispatch,
  which is correct with no table, and the planner stays a checker in
  tests.
- **Completion.** One timeline semaphore whose counter is design/014's
  value. It implements `model::timeline::Completion`, the seam
  `Timeline` is generic over [R], so `Timeline` is used unchanged. A
  replaced buffer is kept until the last value that read it completes.
  `Intermediates` has `Renderer` as a supertrait [R] and comes with
  the renderer.
- **Timing.** Section 7; no timestamp queries, which on KosmicKrisp
  each cost a dispatch and a resolve [VF 3.4].

### 6. Testing without a phone

1. **Every host, no GPU.** The generator's layouts, the manifest, the
   planner.
2. **On KosmicKrisp.** The scan against `model::flat::flat_scan` and
   a scan written in the test; the rules kernel against Rust. Later
   stages against the model's buffers, then the conformance suite and
   the comparisons with `cpu`, which take the renderer as a parameter
   [VF 5.1]. Each case in a child process.
3. **Validation layers** in every GPU test: the core checks and
   synchronization validation, which does not see which bytes a
   shader touches or buffers reached through indirect arguments [W5].
   "0 messages" proves nothing unless the layer is shown to speak, so
   each step plants a fault it must report: a wrong binding for the
   core checks, a missing barrier of each of the three kinds for
   synchronization validation. Whether the latter runs on this layer
   is [N]; if v2 finds it does not, the owner is asked before v4.
4. **A software driver, later.** SwiftShader reports its SIMD width
   and no `shaderInt64`; lavapipe its vector width in bits over 32
   [W3, W4], so 4 or 8 here [I]. Neither gives 16, 64 or 128.
   SwiftShader is the one driver on this Mac that would refuse a
   64-bit module, so it is asked for when a two-word build exists.

MoltenVK is not used: deprecated, not conformant, no GPU-assisted
validation [VF 6.1]. A caution: this machine (M1 Max, macOS 26.6) is
outside KosmicKrisp's conformance submission, and two of its listed
troubles touch ballots and indirect dispatch [VF 6.2], unused here.

**What no test here can tell:** anything on Android; widths 16, 64
and 128 on hardware; the cost of shared memory, atomics or barriers
on a tile-based GPU; whether flush, invalidate and the host barrier
are right on memory that is not coherent; driver faults (VF 5.4);
behaviour at a 128 MiB limit unless this layer has one.

**OQ-62 (a budget of differing pixels).** The port starts exact and
v0 to v5 have no use for a budget: every kernel is integer, a wrong
byte is a fault to find, and a budget would hide the driver faults
the oracle exists to catch. Its first honest use in a port is a front
end with floats (float coverage, GPU flattening, a distance field),
which two GPUs cannot be promised to compute alike [VF 5.3]. What
this design keeps for it: every Vulkan stage takes its input from
buffers a test can supply. The seams, each with a model today: a
raster's entries, rows and header after rasterize
(`model::pool::PoolBuffers`, through the renderer's test seam); keys
and records after place; sorted keys; tile ranges; the target. On the
per-tile path: a slot's coverage bytes, which do not depend on the
order atomics gave (design/023, pt0d), and the target. Coverage is
where a loose front end would hand to an exact drawing stage.

### 7. Performance

One measure for both backends: wall time from commit (or submit) to
completion of 100 back-to-back repeats of a chain in one command
buffer, at lengths 2^14 and 2^21, sides alternated, 16 runs a side,
medians compared, on AC under the GPU lock. `metal`'s side is built
in the new crate from `msl::SCAN_SOURCE`, since the existing scan
seam commits and waits each run [RV]. It needs no GPU clock and holds
pacing equal, which this GPU's idle penalty requires [VF 6.4].

It shows translated MSL and this layer's barriers against
hand-written MSL and Metal's own ordering; not a phone's cost, the
layer's CPU cost, or pipeline build time.

- **Stops for the owner:** a chain over **2.0 times** `metal`'s time
  at either length in two comparisons (D-66's rule). The one field
  report has the layer at 55% to 95% of Metal's throughput, 1.05 to
  1.8 times its time [VF 6.3]. For a later stage its own design names
  the scene, the size and the chain, and the figure is read on that
  stage alone and on the whole chain ported so far.
- **Also stops:** a byte traced to the layer or to Metal; a GPU hang
  twice on one kernel.

### 8. Downloads and installs, each for the owner to approve

| # | What | Source | Size | Licence | Needed for |
|---|---|---|---|---|---|
| 1 | Vulkan SDK for macOS 1.4.370.0 (2026-12-15), `vulkansdk-macos-1.4.370.0.zip`: loader, KosmicKrisp, validation layers, glslang, SPIRV-Tools [W1, W2] | LunarG's SDK site | 393,482,926 bytes; SHA-256 `9129b49478ec1712354b67b48bc862875cde6616eb8477a994c41b3d8aac8348` [W2]; installed size not found [N] | per component: loader and validation layers mostly Apache-2.0, SPIRV-Tools Apache-2.0, glslang several [RV]; KosmicKrisp's not read [N] | v2 onward |
| 2 | `ash` 0.38.0+1.3.281, `libloading` 0.8.9 | crates.io | 457,775 bytes for `ash` [W6] | MIT OR Apache-2.0 [W6] | v2. **No download: both are in the lock file and the local cache [R]** |
| 3 | SwiftShader, built from source; no binaries offered [W4] | its public repository | not looked up [N] | Apache-2.0 [W4] | not in v0 to v5 |

Download 1: the hash is checked before anything is run. **The
installer asks for acceptance of licence terms; a scripted install
passes an acceptance flag [W1]. Only the owner can accept: he runs
the installer himself, or gives his word for the flag (Q7).** The
install is the copy-only mode into a user folder, which touches no
system folder and asks for no administrator password; no "system
global" copy; MoltenVK and the other optional parts left out [W1].
The guide asks for the latest Xcode to build applications against the
SDK [W1]; this crate links nothing from it, so that is taken not to
apply [I]. Not needed: MoltenVK, Slang, shaderc, lavapipe, the
Android NDK, any change to CI.

### 9. Steps

Tests first; a failed must-pass stops for the owner. All on a
branch; none merges into `spinext` before v5's report is read. **An
approval of this design covers v0, m1 and v1, started after the
per-tile decision; v2 to v5 need a second word, with download 1.**

| Step | Does | Waits for | Must pass |
|---|---|---|---|
| v0 | No code. The access table of the kernels v1 to v5 run (the three `raster_scan_*` wrappers and the test kernels); other kernels get rows with the step that ports them. The clauses behind section 3's [RV] and (memory) marks, each read. The SDK's licence texts listed for the owner | approval | every buffer argument of the three wrappers is in the table, checked by a second reader against `const`; each mark confirmed or corrected with its clause |
| m1 | On Metal, no download: four independent scan chains in one command buffer, ordered as the four reduces, the four sums, the four blocks: (a) in a serial encoder, (b) in a concurrent encoder with a barrier after every dispatch, (c) with a barrier after each of the three groups. Metal has both the dispatch type and the barrier [RV, its headers]. A new test file in `spinext-vulkan/tests/`, which calls the concurrent encoder itself (`spinext-metal`'s public helper is serial [R]) through a macOS-only dev-dependency on `objc2-metal` at the lock file's version; no source of `metal` changes | approval; a quiet machine | bytes equal in all three; a report of b/a (explicit ordering against Metal's) and c/b (the gain from overlap), by section 7's measure. Neither is a cost on Vulkan. **Decides:** if c is not established faster than b, the port puts a barrier after every dispatch and the planner is a checker only; v5 asks the same of the layer |
| v1 | `spinext-vulkan` on every host: `glsl`, `access`, `plan`, `manifest`; the GLSL of the scan and the rules kernel written, not compiled | v0 | declarations match core's layouts field for field; over hand-written chains, among them two rasterize chains of one flush on shared scratch, the planner covers all three hazards within a command buffer and across two, and adds nothing between independent dispatches; one missing barrier of each kind, planted, fails by name; Android clippy 0 |
| v2 | The SDK (download 1). A device on KosmicKrisp, required by its reported driver name so that no other installed driver stands in; a report test: version, width, `shaderInt64`, group, binding and storage-buffer limits, which validation runs; the SPIR-V script; one trivial kernel | v1; the second request, download 1 and Q7 | Vulkan 1.3 or later with timeline semaphores; the kernel's bytes right; the planted wrong binding is reported; with the require variable set and the loader path wrong, the tests fail; a stale manifest fails |
| v3 | The scan and the rules kernel | v2 | scan: lengths 0, 1, 255 to 257, 1023 to 1025, 2^20 and 2^20 + 1, a length word above the capacity, sums that wrap, outputs filled with a pattern first; group sizes 64, 128, 256; positions and total equal `flat_scan`'s and block sums a scan written in the test. Rules: every row equals Rust's, or is listed as a rule the port may not use. A planted off-by-one fails by element |
| v4 | `Completion` on the semaphore under `Timeline` unchanged; deferred release; read-back with the host barrier; a set a dispatch; the planner on chains of scans | v3 | new cases: issue, poll, wait, two in flight, a buffer replaced while read stays alive until its value completes; each planted missing barrier is reported by synchronization validation, or the owner has ruled on its absence; 200 repeats under validation |
| v5 | Timing by section 7: the scan chain on both backends, and P3's two forms. A report | v4; a quiet machine | the report exists with its tables and the machine's state; the stop figures applied |

**Predictions, each false if:**

| Prediction | False if |
|---|---|
| P1 The scan and the rules kernel give Rust's bytes through KosmicKrisp | a row or a v3 case still differs once the GLSL is corrected |
| P2 The scan chain on Vulkan takes at most 1.3 times `metal`'s time [I] | over 1.3 in two comparisons; over 2.0 stops |
| P3 Four independent scan chains interleaved: barriers only where needed are faster than a barrier after every dispatch, on Metal (m1) and on the layer (v5) [I] | not established faster: a barrier after every dispatch is used |
| P4 Plain signed `/` agrees with the magnitude form on this layer | a rules-kernel row differs: the rule stands, and the driver is recorded |
| P5 Synchronization validation runs on KosmicKrisp | v2 reports it does not: the planner's tests are then the only check of ordering, the host barrier has no check at all (this Mac's memory hides its omission), and the owner is asked |
| P6 No step edits an existing test, a protected file or a source of `metal` | any is needed: stop and ask. D-119 covers small edits of unprotected tests, and neither downloads nor installs |

**Protected files and existing tests.** None changes. Changed beside
the new crate: the workspace manifest (a member), the lock file (the
new crate's entry only), and the check script, which gains the crate
in its Android list and a `vulkan` test stage under the GPU lock with
the require variable set; v2's brief must name that edit. From then
on the full tier needs the SDK on this Mac; the fast tier runs the
stage only when the crate is named.

## Portability notes

- Prototype-only: KosmicKrisp and everything about this Mac.
  Core-portable: the crate, the first Spinext backend meant for
  Android and Fuchsia. It uses no Vello or Forma type; the scene
  graph's renderer abstraction is not involved, and Forma stays
  unmodified. Its own code names no Apple API outside macOS-only
  tests; on macOS the `objc2`
  crates come through `spinext-metal`, elsewhere none do (section 4).
- Assumptions that are this Mac's, per D-103: width 32; `shaderInt64`;
  one coherent memory type; fast shared memory; no binding limit met.
  Each has a row in section 3 or 5 for where it fails.
- Fuchsia: its porting guide asks for a conformant Vulkan 1.1 or 1.2
  driver [VF 2]; a 1.3 floor may exclude some [N]. Timeline
  semaphores are core in 1.2 and the 1.3 features used have extension
  forms before it (memory).

## Testing plan

Section 6 and the must-pass column of section 9. New tooling: the
GLSL generator, the manifest check, the planner's tests, the rules
kernel and its Rust twin, a Vulkan harness. Reused unchanged:
`model::flat`, `Timeline`, the test kit.

## Alternatives considered

- **Start v0, m1 and v1 before the per-tile decision.** They cost no
  download and are kept either way, but say nothing about Vulkan, and
  the decision is close (Q1).
- **A barrier after every dispatch**, with no table and no planner.
  Correct; what it costs is m1's and v5's question.
- **The sort crate first** (VF 8, option a): the best suite, but
  what the per-tile path deletes, and it meets two open Metal bugs.
- **One source now**; **WGSL through naga** (64-bit integers an
  extension [VF 7]): section 2. **A shared crate first**: section 4.
- **A floor of Vulkan 1.4.** 64-bit integers in practice, on a tenth
  of recent entries against three fifths at 1.3 [VF 4.4].

## Open questions introduced

To be numbered in `plan/open-questions.md` at approval:

- **Storage buffers a stage:** join tables, or require a limit above
  core's 4; no phone's value was read.
- **A two-word build:** one build for every device or a second for
  those without `shaderInt64`.
- **The sort at widths 16 and 64**, which nothing here runs on a GPU.
- **When the shared crate is cut**, and its gate.
- **Which Fuchsia drivers a 1.3 floor excludes.**
- **Slots and early chains on Vulkan** for whichever path is chosen.

Not settled, and why: KosmicKrisp's licence and the SDK's installed
size (not on the pages read); whether validation runs on the layer
(needs the install); every Android cost.

## Sources read on the web (2026-12-22)

Each site's `robots.txt` was read first and allowed the path, or the
host had none.

- W1: LunarG, "Getting Started with the macOS Vulkan SDK" (the copy
  served described SDK 1.4.363.0)
- W2: LunarG's SDK version file, build manifest and file list for
  macOS, 1.4.370.0
- W3: Mesa, `lvp_device.c`, in a public mirror; no date on the page
- W4: SwiftShader, `README.md` and `VkPhysicalDevice.cpp`, `master`
- W5: Khronos Vulkan-ValidationLayers, `docs/syncval_usage.md`, `main`
- W6: crates.io's record of `ash`
- W7: Khronos GLSL specification, `chapters/operators.adoc`, `main`
- W8: Khronos Vulkan-Docs, `chapters/synchronization.adoc`, `main`
  (the note on hazards and data races; its first part only)
