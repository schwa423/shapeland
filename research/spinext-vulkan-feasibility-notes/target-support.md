# Vulkan compute support by target: notes from sources

Gathered 2026-12-22 for Part 2 of the Vulkan feasibility charter. Facts
only; the judgement belongs to the synthesis.

How to read this:

- "Read raw" means the file or page was downloaded and searched directly.
  "Search summary" means only a search tool's summary was seen; such facts
  are weaker and are marked. "(memory)" marks what no source here confirms.
- Files named `main`, `master` or `trunk` were read on 2026-12-22. Line
  numbers are for that day's copy.
- Nothing was built or run. "Advertised" means the driver's source sets the
  bit, or a device dump shows it, not that it was seen to work.
- Many Android facts come from issues filed by individual developers. They
  are first-hand but unreviewed, and are called "field report".

Three findings that change the frame of the question:

1. **MoltenVK is deprecated.** Khronos announced this on 2026-11-25 and
   recommends KosmicKrisp on Apple silicon with macOS 26 or later [K1].
2. **KosmicKrisp is Vulkan 1.4 conformant** (September 2026) and has been a
   core part of the macOS Vulkan SDK since then [K1, K3].
3. **64-bit integers divide the Android fleet.** `shaderInt64` is on 53% of
   recent Android entries in the public database, is absent from the
   Qualcomm drivers found here, and becomes mandatory only for chipsets
   launching with Android 17 [G1, A3, Q1, Q2].

## Table

Marks: **S** supported; **C** optional and commonly present; **M** optional
and often missing; **N** not available; **?** not established. "Mali",
"Adreno", "Xclipse" and "PowerVR" mean the vendor's own Android driver.
Numbers in brackets refer to the notes under the table.

| Need | MoltenVK 1.4.2 | KosmicKrisp | Adreno | Mali Valhall+ | Xclipse | PowerVR D-Series | Fuchsia |
|---|---|---|---|---|---|---|---|
| Subgroup basic, vote, ballot, arithmetic in compute | S | S | S | S | S | S (1) | ? |
| Subgroup width | 32; reports 4 to 32 | 32 exactly | 64 or 128 | 16 | 64; range 32 to 64 | 128 | ? |
| Pin the width (`requiredSubgroupSize` in compute) | N | N (only 32 exists) | S (2) | ? | S | ? (3) | ? |
| 32-bit integer atomics, buffer and shared | S | S | S | S | S | S | S (4) |
| `shaderInt64` | S | S | M (5) | ? (6) | S (7) | ? (6) | ? |
| 64-bit integer atomics on buffers | N | N | ? (8) | ? (8) | S (7) | ? | ? |
| 64-bit integer atomics on shared memory | N | N | ? | ? | ? | ? | ? |
| Shared memory and barriers | S | S | S | S (9) | S | S | S (4) |
| Indirect dispatch | S | S (10) | S | S | S | S | S (4) |
| CPU reads GPU-written buffers | S | S | S | S | S | S (11) | S (4) |
| GPU timestamps in compute | S (12) | S (12) | S | C (13) | C (13) | C (13) | ? |
| Calibrated timestamps | S | S | C (14) | C (14) | C (14) | C (14) | ? |
| Vulkan memory model | S | S | C (15) | C (15) | S | C (15) | ? |
| Integer results the same as the CPU's | expected (16) | expected (16) | expected (16) | expected (16) | expected (16) | in doubt (17) | ? |
| Float results the same as the CPU's | N by default (18) | N by default (18) | ? (18) | ? (18) | ? (18) | ? (18) | ? |

Notes to the table:

1. Reported as 0x6ff at width 128 on driver 26.1 [P1]. An earlier driver
   crashed on subgroup reductions in one program [P2].
2. Seen on one laptop-class Adreno dump [Q3]; a field report pins 64 on an
   Adreno 740 [Q1].
3. An earlier Pixel 10 driver did not expose `VK_EXT_subgroup_size_control`
   [P2]. The driver now reports Vulkan 1.4, where the feature is core and
   required (memory), so this has probably changed; no dump was found.
4. Core Vulkan 1.0; follows from the conformant 1.1/1.2 driver the porting
   guide asks for [F1], not from a device report.
5. Reported absent on Adreno 720, 740 and one 2023 laptop driver. Nothing
   was found for the 8xx generation with Qualcomm's driver.
6. Open-source Mesa drivers: true for Mali [M3], false for PowerVR Rogue
   [M4]. Neither says what the vendor's driver does.
7. One device dump, Xclipse 940 [X1].
8. Mesa's drivers: per-model for Adreno [M2], true for Valhall [M3].
9. Works, but is ordinary memory behind a cache; see Mali below.
10. A Metal bug on M1/M2 with indirect dispatch and register spills is
    worked around in the driver; see KosmicKrisp below.
11. Host-visible memory is either coherent and uncached, or cached and not
    coherent [P1].
12. Both sample at Metal encoder boundaries, not per dispatch; see below.
13. `timestampComputeAndGraphics` is required for Vulkan 1.4 [V2] and by the
    Android 16 chipset requirements [A2], so present on new parts.
14. `VK_EXT_calibrated_timestamps` on 57% of recent Android entries [G1];
    required by Android 17 chipsets [A3].
15. Feature true on 99.9% of recent entries that report Vulkan 1.2 features
    [G1]; part of the broad 2025 Android profile [A4].
16. From the rules for integer arithmetic, given a kernel with no undefined
    behavior. Not measured here except the radix sort in section 3.
17. Two field reports of wrong compute output on PowerVR; see below.
18. See "Floats" in section 1.

Width pinning across the Android fleet, which bears on the Mali "?": see "Device database, read on the owner's behalf (2026-12-22)" at the end.

## 1. The Vulkan, SPIR-V and GLSL counterpart of each need

**SIMD-group operations.** Subgroup operations, core since Vulkan 1.1 as
properties rather than features: `VkPhysicalDeviceSubgroupProperties` has
`subgroupSize`, `supportedStages`, `supportedOperations`. The core minimum is
only the BASIC bit in compute, with a size as small as 1. The Roadmap 2022
milestone raises it to basic, vote, arithmetic, ballot, shuffle, shuffle
relative and quad, size at least 4 [V2, lines 6962 to 6975 and 7771 to 7781].

| MSL | GLSL | Capability bit |
|---|---|---|
| `simd_ballot` | `subgroupBallot` (a `uvec4`) | BALLOT |
| `simd_broadcast`, `simd_broadcast_first` | `subgroupBroadcast`, `subgroupBroadcastFirst` | BALLOT |
| `simd_all` | `subgroupAll` | VOTE |
| `simd_prefix_exclusive_sum` | `subgroupExclusiveAdd` | ARITHMETIC |
| `simd_sum`, `simd_xor` | `subgroupAdd`, `subgroupXor` | ARITHMETIC |
| `simd_is_first` | `subgroupElect` | BASIC |
| `threads_per_simdgroup` | `gl_SubgroupSize` | BASIC |

The translation in the other direction, as SPIRV-Cross does it, confirms the
pairs [S1, lines 7139 to 7270, 18372, 18480 to 18500]. Which bit guards
which function is from memory of the GLSL extension.

**Width.** `VK_EXT_subgroup_size_control`, core in 1.3, adds
`minSubgroupSize`, `maxSubgroupSize`, `requiredSubgroupSizeStages` and the
features `subgroupSizeControl` and `computeFullSubgroups` [V1, lines 4336 to
4390]. A width can be pinned only for stages in
`requiredSubgroupSizeStages`. Skia's Vulkan code comments that
`subgroupSize` alone is not a reliable width on drivers whose width varies
[G2, lines 173 to 177].

**Atomics.** GLSL has `atomicAdd`, `atomicAnd`, `atomicOr`, `atomicXor`,
`atomicMin`, `atomicMax`, `atomicExchange` and `atomicCompSwap` on `int` and
`uint`, for `shared` variables and buffer members [V4]. `atomicLoad` and
`atomicStore`, with explicit scope and semantics, come with
`GL_KHR_memory_scope_semantics` [V5, lines 86, 87, 292 to 295]. All 32-bit
forms are core. The needs listed in the brief are all covered.

**64-bit integers.** `shaderInt64`, a Vulkan 1.0 optional feature; without it
a module must not use 64-bit types at all [V1, lines 689 to 695]. 64-bit
atomics are separate: `shaderBufferInt64Atomics` and
`shaderSharedInt64Atomics` (`VK_KHR_shader_atomic_int64`, core but optional
in 1.2) [V1, lines 1336 to 1347]. Subgroup operations on 64-bit values need
`shaderSubgroupExtendedTypes` as well (search summary of the features
chapter).

**Shared memory and workgroups.** Core. The minimums are 128 invocations and
16 KB in core; 256 invocations in Vulkan 1.4 [V2, lines 6955 to 6961; Skia's
comment for the 16 KB, G2 line 164].

**Ordering.** There is no hazard tracking: the application records pipeline
barriers between dispatches (memory; `vulkan_radix_sort` shows the pattern
[R1]). `vulkanMemoryModel` (core 1.2, optional) gives atomics defined
scopes and semantics.

**Indirect dispatch.** `vkCmdDispatchIndirect`, core 1.0; the count buffer
needs an indirect-read barrier (memory).

**CPU-readable buffers.** Memory types with HOST_VISIBLE and optionally
HOST_COHERENT and HOST_CACHED. Non-coherent memory needs explicit
invalidation before the CPU reads (memory; P1 shows a device where it
matters).

**Compiling from source at start.** Vulkan takes SPIR-V, not source.
Compiling at run time means shipping a compiler such as shaderc or Slang;
the SDK now ships shaderc in a form for run-time use on Apple targets [K2].

**Timestamps.** `vkCmdWriteTimestamp`, with `timestampPeriod`,
`timestampValidBits` per queue and `timestampComputeAndGraphics` (required in
Vulkan 1.4 [V2, line 7801]). `VK_KHR_calibrated_timestamps` or the EXT form
relates GPU and CPU clocks.

**Floats.** In 32-bit, add, subtract and multiply must be correctly rounded
[V3, lines 4135 to 4140], but a compiler may contract or reassociate unless
the operation is decorated `NoContraction` [V3, lines 3964 to 3982];
`shaderFloatControls2` refines this. Both Vulkan-on-Metal layers use Metal's
fast math by default and turn it off per operation when asked [MK3, D5].
Division, square root and the transcendental functions have looser bounds
(memory). So matching floats is possible for a kernel of adds and
multiplies with contraction off, and is not promised beyond that.

## 2. Targets

### 2a. MoltenVK on Apple silicon

**Status.** Current release 1.4.2, dated 2026-07-20 in the release notes; the
1.4.3 section is still "TBD" [D1]. Last commit on `main` seen: 2026-10-13
[D2]. Khronos deprecated it on 2026-11-25: best-effort community upkeep, no
new Vulkan versions or extensions, still recommended for Intel Macs, iOS and
macOS before 26 [K1, D3]. The December SDK makes it an optional package
[K4]. It is not conformant [K1].

From `MVKDevice.mm` [D4]:

- **Subgroups:** basic, vote, ballot, shuffle, relative shuffle, rotate,
  clustered, arithmetic and quad, in compute and fragment (lines 1484 to
  1508).
- **Width:** `subgroupSize` 32, minimum 4, maximum 32. A comment says the
  true minimum on Apple GPUs is unknown and assumed (lines 2713 to 2717).
  `requiredSubgroupSizeStages` is 0 (line 921), so 32 cannot be pinned.
  Field reports find 32 in practice, and find that programs which insist on
  pinning refuse to run (search summary: several projects' issues, M1 Max to
  M6).
- **`shaderInt64`:** true on Apple silicon (line 2842).
- **64-bit atomics:** both feature bits are false (lines 181, 182), and
  SPIRV-Cross refuses them outright [S1, line 11909]. The extension name is
  still listed in the user guide [D3], so test the feature, not the name.
- **Memory model:** true, without availability and visibility chains (lines
  217 to 219).

**Atomics translation.** SPIRV-Cross emits `atomic_load`, `atomic_store`,
`atomic_exchange` and `atomic_fetch_*`, choosing signed or unsigned min and
max from the SPIR-V opcode [S1, lines 10333 to 10386, 11896 to 11900]. Every
atomic is emitted `memory_order_relaxed` (line 12169). Ordering comes from
barriers: with MSL 3.2 or later, an acquire or release barrier becomes a
sequentially consistent `atomic_thread_fence` (lines 11618 to 11650).

**Timestamps.** 64 valid bits, period 1 ns on Apple silicon. A source comment
says dispatches cannot be individually timestamped on tile-based GPUs, so
timestamps are deferred to the end of the current Metal encoder and taken by
a small extra encoder [D6, lines 1268 to 1277]. Two stages recorded into one
encoder may therefore not be separable. How often this happens with a
barrier between stages was not established.

**Other gaps.** No pipeline statistics queries [D3]. GPU-assisted validation
and debug printf do not work [K1]. The issue tracker has a report of 1.4.1
crashing on macOS 26 over an undeclared `thread_scope_subgroup` (title only
read; whether it is fixed was not checked).

### 2b. KosmicKrisp on Apple silicon

**What it is.** A Vulkan driver in Mesa written by LunarG, sponsored by
Google for the Android emulator. It compiles SPIR-V through Mesa's NIR to
MSL text, and sits on Metal 4 [K1, MK1].

**Status.** Vulkan 1.3 conformance in October 2025, 1.4 in September 2026
[K1]. The Khronos list has a 1.4 submission dated 2026-09-25 naming M1
through M5 and A18 Pro parts, on macOS 27 [K5]. The driver reports
conformance version 1.4.6.2 [MK2, line 706]. No M6 is in that submission.

**Needs.** macOS 26 or later on Apple silicon [MK1]. No iOS build is enabled
[K6].

**Install.** From the macOS Vulkan SDK, as a core part since the September
2026 SDK, or built from Mesa [K1, K3]. An application bundles the driver
and the loader itself; there is no system copy [K6].

From `kk_physical_device.c` [MK2]:

- **Subgroups:** all operation bits (lines 677 to 688). Size, minimum and
  maximum are all 32 (lines 677, 758, 759). `requiredSubgroupSizeStages` is
  0 (line 761): a pipeline that asks to pin 32 would be invalid even though
  32 is the only size.
- **`shaderInt64`** true (line 253). **`VK_KHR_shader_atomic_int64`** false
  (line 80).
- **Memory model** true (lines 344, 345). Full subgroups and size control
  true (lines 325, 340).
- **Memory:** a single type that is device-local, host-visible, coherent and
  cached, so CPU reads need no copy.
- **Queues:** one family with one queue.

**Atomics.** All listed operations map to `atomic_*_explicit`, always
relaxed, on `device` and `threadgroup` memory; barriers map to
`threadgroup_barrier`, `simdgroup_barrier`, or `atomic_thread_fence` with
sequential consistency [MK3, lines 907 to 970, 1431 to 1476].

**Metal and MSL bugs the driver works around** [MK4]. These matter to a
Metal-native renderer too, since the bugs are Apple's:

- Workaround 19, macOS 26 and 27, M1/M2 only, Apple's fix still awaited:
  under indirect dispatch, registers spilled to threadgroup memory read back
  as zero after the first few bytes.
- Workaround 3, macOS 15.4 until fixed in macOS 27: `simd_ballot` inside a
  conditional may return all active threads. The page suspects the vote
  functions as well.
- Workaround 18, macOS 26, fixed in 27: stale reads after a memory barrier,
  suspected on M3 and later.
- Workaround 10, macOS 26.4: an MSL miscompile seen in inclusive subgroup
  arithmetic; now off for M3 and later.
- Workaround 9, macOS 26.4: a ballot in a loop's break path reconverges
  early.

**Maturity.** Active: commits to the driver up to 2026-12-19 [MK5]. The docs
say M1 and M2 on macOS 26 have considerably more trouble than others when
new features are exposed [MK1]. The December 2026 SDK reports improved
subgroup operations and a barrier rework that lets more GPU work overlap
[K4].

**Timestamps.** Supported, 64 bits, using a Metal 4 counter heap. A write
adds a one-thread dispatch and a resolve [MK6, lines 195 to 212, 462 to 482].
A field report on an M5 Max (2026-11-13) measured about 27 µs of GPU time a
timestamp for the resolve; a fix was open upstream, not merged [B2]. For
per-stage timing this can exceed the stage.

### 2c. Android

**Requirements by Android release** (JSON files read raw from the Khronos
Vulkan-Profiles repository, `profiles/Android/`):

| Profile | Vulkan | Subgroup operations | 64-bit integers | Other |
|---|---|---|---|---|
| Android 15 chipsets [A1] | 1.3 | basic, vote, arithmetic, ballot, shuffle, relative shuffle | none | |
| Android 16 chipsets [A2] | 1.3 | as 15, in compute, plus rotate and uniform control flow | none | 256 invocations; compute timestamps |
| Android 17 chipsets [A3] | 1.4 | adds the fragment stage | `shaderInt64` and buffer 64-bit atomics | calibrated timestamps |
| Broad profile 2025 [A4] | 1.1 | none | none | memory model; 256 invocations; 16 KB shared |

The chipset rows bind only chipsets that launch, or renew their freeze, on
that release. In February 2026 the Android 15 set was met by 3.69% of active
Vulkan devices and the Android 16 set by 0.85% [A5]. The 2025 broad profile
is met by 80.1% (October 2025 data) [A6]. The Compatibility Definition for
Android 16 itself requires only Vulkan 1.1 on devices that support Vulkan,
and strongly recommends 1.3 [A7].

**The public device database** (gpuinfo.org summary pages, Android, "Recent
(1y)" filter, read 2026-12-22 [G1]). Shares are of submitted entries, not of
phones in use; enthusiasts and developers submit, so new parts are likely
over-represented (memory).

| Item | Share |
|---|---|
| `shaderInt64` | 53.12% |
| `shaderInt16` | 99.66% |
| `shaderBufferInt64Atomics` | 67.61% of those reporting 1.2 features |
| `shaderSharedInt64Atomics` | 46.05% of those reporting 1.2 features |
| `vulkanMemoryModel` | 99.89% of those reporting 1.2 features |
| `subgroupSizeControl`, `computeFullSubgroups` | 100% of those reporting 1.3 features |
| `VK_EXT_subgroup_size_control` | 87.32% |
| `VK_EXT_calibrated_timestamps` | 57.48% |

The atomics share exceeds the `shaderInt64` share. The likely reason is that
the two pages count different populations (inference; the site does not say).

`subgroupSize`, 1527 reports: 64 in 856 (56%); 16 in 448 (29%); 128 in 109
(7%); 8 in 51; 32 in 41 (3%); 1 in 18; 4 in 4. So the 32 that Apple GPUs use
is rare on Android, about 29% are at 16, and about 5% are at 8 or below.

`subgroupSupportedOperations`: every distribution row has basic, vote,
arithmetic, ballot and both shuffles. The bits that vary are clustered,
quad and partitioned.
Corrected: not quite every row; see "Device database, read on the owner's behalf (2026-12-22)" at the end.

#### Adreno (Qualcomm)

- **Width:** 64 and 128 on a dump of a laptop Adreno from 2023 (minimum 64,
  maximum 128, compute can be pinned) [Q3]. Mesa's driver uses a base size
  and its double [M2, line 203, lines 1121 to 1131]; older families have
  smaller bases (memory).
- **Operations:** 0xbf on Adreno 740 with Qualcomm's driver 512.676, which
  is everything needed here; clustered is the missing bit [Q1].
- **`shaderInt64`:** absent on Adreno 740 with driver 512.676 on Android 13
  (two independent field reports, December 2026) [Q1, Q2], on Adreno 720
  [Q4], and on the 2023 laptop driver [Q3]. The driver rejects any module
  that declares the capability [Q1]. Mesa's Turnip driver reports it true
  for the same hardware [Q1, M2 line 498], so the limit is in the driver.
- **Vulkan version:** 1.3 on Adreno 740 [Q2]. Recent Qualcomm submissions to
  Khronos include both 1.3 (undisclosed phone parts, 2026-09-26) and newer
  laptop parts [K5].
- **Quirks:** a field report that WGSL compute shaders fail to build when one
  struct type is both the element of a workgroup array and stored whole to a
  buffer, Adreno 7xx, September 2026 [Q5]. Integer dot-product shaders give
  wrong results or aborts on 750, 830 and 840 as of 2026-12-22 [Q6].
- Qualcomm's own compute guidance could not be read; see the end.

#### Mali (Arm)

Arm's best-practices guide, revision 3.4, issued 2025-01-31, read raw [AR1]:

- **Width:** 16 on Valhall; 8 on Mali-G52 and G76; 4 on other Bifrost. It
  warns that code assuming more than 16 may need changes. Mesa agrees: 16
  from architecture 9 on [M5].
- **Shared memory:** it has no dedicated on-chip store; it is system memory
  behind the load-store cache. The guide advises against copying from
  buffers into shared memory, and says to keep it small, prefers subgroup
  operations to shared memory for reductions, and prefers splitting a shader
  over adding barriers. (Section 9.3 and page 70.)
- **Atomics:** the cost is contention; it suggests spacing atomics 64 bytes
  apart and gathering per core before a global update. (Section 10.13.)
- **`shaderInt64`:** not stated in the guide. Mesa's driver has it, with
  64-bit atomics on buffers and shared from Valhall on [M3, lines 358, 394,
  395].
- **Vulkan version:** Arm has 1.4 conformance submissions from Mali-G68 and
  G78 up to the current generation [K5].
- **Quirk:** because shared memory is ordinary memory, an out-of-range index
  into a workgroup array becomes a wild address; this cost Vello a lost
  device on a Pixel 9 Pro and a Pixel 10a [AR2]. The reporter says hardware
  with dedicated shared memory hides the same bug.

#### Xclipse (Samsung, AMD-derived)

- **Width:** default 64, range 32 to 64, and can be pinned: measured on an
  Xclipse 940 by a university project, October 2026 [X2]. An independent
  analysis also notes 64 in the driver and 32 in the kernel interface [X3].
- **Features:** a dump of an Xclipse 940 (driver API 1.3.304, 2026-11-12)
  shows `shaderInt64`, `shaderBufferInt64Atomics`, `vulkanMemoryModel`,
  `subgroupSizeControl` and `computeFullSubgroups` all present [X1].
- **Vulkan version:** 1.3 on the 940; Khronos lists the 960 with a 1.4-era
  test suite [K5].
- No Samsung document on compute was found.

#### PowerVR (Imagination)

- **Width:** 128 on the Pixel 10's DXT-48-1536, with every operation bit
  (0x6ff), driver 26.1, Vulkan 1.4.344, December 2026 [P1]. The older Rogue
  architecture had subgroups of 1 according to Imagination's examples page
  (search summary) [P3].
- **`shaderInt64`:** not found for the vendor's driver. Mesa's driver for
  Rogue says false [M4, line 302].
- **Vulkan version:** 1.4 conformance submissions for the D-Series [K5].
- **CPU-visible memory:** coherent but uncached at about 1.3 GB/s CPU read,
  or cached but not coherent [P1].
- **Quirks:** intermittent wrong compute results when buffer memory is reused
  between dispatches, reported on three PowerVR generations while the same
  commands are right on Mali, Adreno and the CPU; the reporter believes it a
  driver defect (2026-10-06) [P4]. Wrong bit-field results and a crash with
  subgroup reductions in another program on an earlier driver (2026-07-17)
  [P2]. A renderer that reuses scratch buffers between stages should treat
  the first of these as a direct risk.

### 2d. Fuchsia

Public documents only.

- The Magma porting guide asks a client driver for a conformant Vulkan 1.1 or
  1.2 [F1]. It uses the Arm Mali and Intel drivers as its examples.
- RFC-0198 says there were four supported Magma drivers, three in
  production, without naming the products [F2].
- No public statement of subgroup operations, `shaderInt64`, or a required
  profile was found. By vendor, the Mali section above is the closest guide.

## 3. Reference points

**Vello.** The compute renderer has moved to `research/` in its repository
and is described as experimental; the root README points to other renderers
[R2]. It asks only for WebGPU's default limits by its README, with no
mention of subgroups (searched, none found) [R2]. Its two most recent mobile
failures are the Adreno and Mali ones above [Q5, AR2]. Neither is about
subgroups; both are about workgroup memory.

**wgpu.** Version 31.0.1, 2026-12-05. `SUBGROUP` is an optional feature on
Vulkan, DX12, Metal and WebGPU. `SHADER_INT64` is native only: Vulkan, DX12,
Metal. `SHADER_INT64_ATOMIC_MIN_MAX` includes Metal;
`SHADER_INT64_ATOMIC_ALL_OPS` does not [R3, lines 868 to 946]. Timestamps
inside a pass are not available on Apple GPUs [R3, lines 405 to 430].

**`vulkan_radix_sort`** (last commit 2026-11-23) [R1]. Reduce then scan,
32-bit keys, written in Slang. Needs Vulkan 1.4 with push descriptors and
synchronization2, a subgroup size of 32 or 64, and at least 20 KB of shared
memory. It says mobile GPUs at 16 or smaller are not supported, and an open
issue shows wrong sorts on three Mali phones for that reason [R4]. It names
macOS as a build target. It publishes only NVIDIA timings.

**AMD FidelityFX Parallel Sort.** 32-bit keys, 4 bits a pass, eight passes,
HLSL or GLSL with wave operations, tuned for AMD's RDNA; direct and indirect
[R5]. No fallback for missing wave operations is described.

**GPUSorting.** Handles wave sizes from 4 to 128 at run time in one shader;
tested at 4, 16, 32 and 64. It says OneSweep needs forward progress between
thread groups and tends not to run on mobile, and recommends the
reduce-then-scan variant when portability matters [R6].

**A radix sort on phones that passes.** A university project merged one
Vulkan radix sort shader in October 2026 that takes the subgroup size as a
specialization constant, read from the device and pinned where possible. It
reports exact agreement with a CPU reference at 16 (Pixel 7a, Mali-G710), 32
and 64 (Xclipse 940), and on a desktop AMD part [X2]. This is the closest
evidence found that a subgroup sort can be exact across mobile widths. It
does not cover Adreno, PowerVR or width 128.

**Forward progress on Apple GPUs.** A paper, "Decoupled Fallback", treats M1
Max and M3 as lacking a forward-progress guarantee and gives a single-pass
scan that works without one (search summary) [R7].

**Skia Graphite.** Compute is switched off in the native Vulkan backend: the
code fills in the compute limits and then clears them under the comment
"Compute is currently disabled on Vulkan." [G2, lines 191, 192; file last
changed 2026-12-09]. The Vello-based path atlas needs compute support
[G3], so it does not run on that backend. The Dawn and Metal backends keep
compute on [G4]. So Graphite on Vulkan is not a precedent for a compute path
renderer; on Android it draws paths by other means.

## 4. Writing kernels once for two backends

| Route | Metal side | 64-bit integers | Subgroups | Atomics on Metal | Identical integers |
|---|---|---|---|---|---|
| Slang | "experimental" [L1] | supported type [L2] | emitted as `simd_*` [L3]; table says no [L2] | yes [L2]; 64-bit forms not for Metal [L3] | no statement found |
| GLSL, then SPIRV-Cross | the route MoltenVK uses | supported | supported [S1] | 32-bit only [S1] | no statement found |
| WGSL through naga | full output status [L4] | extension, native only [R3] | supported [L5] | 32-bit; 64-bit min and max only [L5] | defined by the language (below) |
| Hand ports | the existing kernels, unchanged | as written | as written | as written | tests only |

**Slang.** v2026.24.2, 2026-12-18. Its README marks Metal experimental and
says it covers vertex, fragment, compute, task and mesh shaders. Its Metal
page says nothing on wave operations or 64-bit integers [L6]. The core
library has Metal forms for wave ballot-style, broadcast, shuffle,
is-first, exclusive prefix sum and reductions [L3, for example lines 18351,
18979, 19120, 19526, 19596]. `vulkan_radix_sort` is a public subgroup sort
written in it, but for Vulkan only.

**SPIRV-Cross.** Last commit seen 2026-12-04. Mature through use in
MoltenVK. The output is translated MSL, not the hand-written kernels, so
Metal performance of the existing kernels would be at risk if it replaced
them.

**naga.** Two points help with exact integers. WGSL defines integer overflow
as wrapping [L7, line 2932], and naga's Metal writer casts signed arithmetic
to unsigned because signed overflow is undefined in MSL [L5, lines 2651 to
2655, 6245 to 6250]. Atomics are 32-bit in standard WGSL. There are no
explicit memory orders (memory).

**Points that decide identical integers by any route** (reasoning, not
sourced beyond the citations):

- Signed overflow is undefined in MSL, as naga's comments say; SPIR-V's
  integer add, subtract and multiply wrap (memory). Use unsigned arithmetic.
- Shifts by the bit width or more, and division by zero, are undefined in
  SPIR-V (memory).
- Out-of-range indexing is undefined in Metal [L2, line 168] and harmful on
  Mali [AR2].
- Order-dependent results of atomics are not fixed by any language. Only
  the final values of commutative operations are.

## 5. Vulkan on Metal: compute performance

**No official figure exists that compares either layer with native Metal for
compute.** Khronos and LunarG give only relative gains: about three times
faster since the 1.3 milestone [K1], and up to about 2.35 times over the
previous SDK in July 2026 [K2]. Neither names a workload.

One field measurement compares both layers with Metal on compute [B1]: a
language-model runtime, one model, Apple M1 with 8 GB, KosmicKrisp 26.3.2 and
MoltenVK 1.4.2, December 2026, after the author tuned the shaders for each
layer. Tokens a second:

| | Metal | KosmicKrisp | MoltenVK |
|---|---|---|---|
| Prefill (arithmetic bound) | 133.40 | 72.86 (55%) | 102.14 (77%) |
| Decode (bandwidth bound) | 13.03 | 12.44 (95.5%) | 10.95 (84%) |

Before tuning, KosmicKrisp prefill was 38.83. The author puts part of the
prefill gap down to register spills and to both layers reporting no integer
dot product and no cooperative matrix. The percentages for the MoltenVK row
are computed here from the table. This is whole-program throughput with
different shaders on each side, not the cost of the layer alone.

**What the layer costs, piece by piece:**

- **Pipeline creation.** SPIR-V becomes MSL text, then Metal compiles it.
  Field reports for KosmicKrisp: a heavy kernel 1.3 to 1.5 s on an M2 Pro,
  with most of the wall time in Metal's compiler [B3]; the largest kernels
  of one program 25 to 100 s [B4]. The heavy kernels there are not this
  renderer's.
- **Render passes.** 100 to 170 µs of GPU time a pass on KosmicKrisp against
  25 to 80 µs on MoltenVK, on an M4 [B5]. That is render passes; no
  equivalent for compute dispatches was found.
- **Encoders.** LunarG's own talk warns that switching between compute and
  graphics is expensive, as on Metal [K7].
- **Barriers.** Both layers map them to Metal barriers or fences. The
  December SDK's rework [K4] implies the earlier mapping stopped work that
  could overlap.
- **Timestamps.** See the KosmicKrisp section: the measuring itself has a
  cost.

## Looked for and not found

- `shaderInt64` for Qualcomm's own driver on Adreno 8xx, for Arm's own
  driver, and for Imagination's own driver.
- `shaderSharedInt64Atomics` for any vendor's own driver.
- Qualcomm's compute guidance: the documentation page returned only its
  title. The search summary says it has a section on choosing the subgroup
  size but gives no values.
- Any Samsung document on Xclipse compute.
- A Fuchsia statement of required Vulkan compute features.
- A published figure for the layer cost alone (the same SPIR-V or MSL on
  each side), or for a sort or a 2D renderer on either layer.
- Any project's claim of byte-identical compute output between Metal and
  Vulkan.
- Whether KosmicKrisp can separate timestamps of consecutive dispatches in
  one encoder.
- Per-vendor shares in gpuinfo.org. Its `robots.txt` disallows automated
  reading. Six summary pages had been fetched before that was seen; nothing
  was fetched after. Per-vendor numbers need a person with a browser.
  Later: twelve more pages were loaded; see "Device database, read on the owner's behalf (2026-12-22)" at the end.
- Two Phoronix articles on KosmicKrisp performance refused automated
  fetching (HTTP 403) and were not pursued.

## Contradictions between sources

- **MoltenVK and 64-bit atomics.** The user guide lists the extension; the
  code reports both features false and the shader translator rejects them.
- **Slang and Metal wave operations.** The compatibility table says "No";
  the wave page names Metal for some; the core library has the Metal code.
  The code is the better evidence, but nothing states what is tested.
- **MoltenVK's minimum width of 4** against field measurements of 32. The
  code calls the 4 an assumption.
- **Pixel 10 size control.** Missing in the July 2026 report; the later
  driver claims Vulkan 1.4, where it is required.
- **Database shares.** More entries appear to have 64-bit atomics than
  64-bit integers. The bases probably differ; do not compare them.
- **PowerVR width.** 1 in Imagination's older example text, 128 on the
  Pixel 10. Different architectures.
- **Android 16 and Vulkan 1.4.** A search summary said Android 16 means
  Vulkan 1.4; the requirement file says 1.3.276, and 1.4 arrives with the
  Android 17 file.
- **MoltenVK "will not add extensions"** [K1] against the unreleased 1.4.3
  notes, which list four new ones [D1].

## Sources

All read 2026-12-22, raw unless marked. The date is the source's own where
it has one.

Khronos and LunarG:

- K1: khronos.org/blog/from-portability-to-conformance-a-new-chapter-for-layered-vulkan-on-apple (2026-11-25)
- K2: lunarg.com/lunarg-releases-vulkan-sdk-1-4-357-0 (2026-07-28)
- K3: lunarg.com/lunarg-releases-vulkan-sdk-1-4-363-0 (2026-09-28)
- K4: lunarg.com/lunarg-releases-vulkan-sdk-1-4-370-0 (2026-12-15)
- K5: khronos.org/conformance/adopters/conformant-products/vulkan (undated)
- K6: lunarg.com/the-state-of-vulkan-on-apple-oct-2026 (2026-10-15)
- K7: lunarg.com/wp-content/uploads/2026/02/Richard-Wright-LunarG.pdf (February 2026, slide 19)
- Background: lunarg.com/wp-content/uploads/2025/10/XDC-2025-KosmicKrisp-Overview.pdf (October 2025); it describes the Metal 3 design, since replaced.

Vulkan and GLSL (github.com/KhronosGroup, `main`):

- V1: Vulkan-Docs `chapters/features.adoc`
- V2: Vulkan-Docs `chapters/limits.adoc`
- V3: Vulkan-Docs `appendices/spirvenv.adoc`
- V4: glslang `Test/spv.atomic.comp` (lines 28 to 47: shared variables, with one buffer member)
- V5: GLSL `extensions/khr/GL_KHR_memory_scope_semantics.txt`

MoltenVK (github.com/KhronosGroup/MoltenVK, `main`) and SPIRV-Cross:

- D1: `Docs/Whats_New.md`
- D2: commit feed (2026-10-13)
- D3: `README.md` and `Docs/MoltenVK_Runtime_UserGuide.md`
- D4: `MoltenVK/MoltenVK/GPUObjects/MVKDevice.mm`
- D5: `Docs/MoltenVK_Configuration_Parameters.md`, `MVK_CONFIG_FAST_MATH_ENABLED` (line 201)
- D6: `MoltenVK/MoltenVK/Commands/MVKCommandBuffer.mm`
- S1: github.com/KhronosGroup/SPIRV-Cross `spirv_msl.cpp`, `main` (last commit 2026-12-04; MoltenVK pins its own revision)

Mesa (gitlab.freedesktop.org/mesa/mesa, `main`, version 27.0.0-devel; the SDK ships an older build):

- MK1: `docs/drivers/kosmickrisp.rst` (2026-11-20)
- MK2: `src/kosmickrisp/vulkan/kk_physical_device.c` (2026-11-23)
- MK3: `src/kosmickrisp/compiler/nir_to_msl.c` (float modes at lines 2050 to 2100)
- MK4: `docs/drivers/kosmickrisp/workarounds.rst`
- MK5: commit list for `src/kosmickrisp` (2026-12-19)
- MK6: `src/kosmickrisp/vulkan/kk_query_pool.c`
- M2: `src/freedreno/vulkan/tu_device.cc`
- M3: `src/panfrost/vulkan/panvk_vX_physical_device.c`
- M4: `src/imagination/vulkan/pvr_physical_device.c`
- M5: `src/panfrost/compiler/pan_compiler.h` (lines 582 to 592)

Android (Vulkan-Profiles `main`, `profiles/Android/`, and Google):

- A1: `VP_ANDROID_15_requirements.json`
- A2: `VP_ANDROID_16_requirements.json`
- A3: `VP_ANDROID_17_requirements.json` (revision 4)
- A4: `VP_ANDROID_vulkan_profile_2025.json`
- A5: vulkan.org, Vulkanised 2026, "Vulkan on Android" slides, page 10 (February 2026)
- A6: developer.android.com/ndk/guides/graphics/android-vulkan-profile (updated 2026-03-06)
- A7: source.android.com/docs/compatibility/16/android-16-cdd (sections 2.2.1 and 7.1.4.2)
- G1: vulkan.gpuinfo.org, `listfeaturescore10/12/13.php`, `listextensions.php`, `displaycoreproperty.php` for `subgroupSize` and `subgroupSupportedOperations`, `platform=android`

Vendors and field reports (github.com unless given):

- Q1: Link-248/asterwake pull 10 (2026-12-07)
- Q2: arkeyan-forge/forge issue 462 (2026-12-09)
- Q3: gist woachk/36d2c7ffd3e7b08c38800cbfcea044ea (driver built 2023; Adreno 8cx Gen 3, a laptop part)
- Q4: tiann/iDroid issue 2778 (2026-12-17)
- Q5: linebender/vello issue 1957 (2026-09-28)
- Q6: leehack/llamadart-native issue 244 (2026-12-22)
- AR1: Arm GPU Best Practices Developer Guide 101897, revision 3.4 (2025-01-31)
- AR2: linebender/vello issue 1816 (2026-08-13)
- X1: alpersamur3/asoft-ios-android issue 22 (2026-11-12)
- X2: ucsc-redwood/better-together pull 20 (2026-10-14)
- X3: avavo/XclipseDecomp README (undated)
- P1: Pathansan/pixel10-tensor-g5-powervr-dxt-guide, `docs/01-hardware-and-driver-profile.md` (last commit 2026-12-18)
- P2: forums.imgtec.com topic 4291 (2026-07-17)
- P3: docs.imgtec.com Vulkan examples page (search summary)
- P4: forums.imgtec.com topic 4303 (2026-10-06)
- F1: fuchsia.googlesource.com `docs/development/graphics/magma/concepts/porting.md`
- F2: same, `docs/contribute/governance/rfcs/0198_magma_api_design.md`

Other renderers, sorts and languages:

- R1: jaesung-cs/vulkan_radix_sort README and `src/shader/downsweep.slang` (2026-11-23)
- R2: linebender/vello README, `research/README.md`, `research/vello_research/README.md` (2026-12-21)
- R3: gfx-rs/wgpu `wgpu-types/src/features.rs`, `trunk`
- R4: jaesung-cs/vulkan_radix_sort issue 25 (open)
- R5: FidelityFX SDK v1.1.4 `docs/techniques/parallel-sort.md`, and the older FidelityFX-ParallelSort README
- R6: b0nes164/GPUSorting README
- R7: "Decoupled Fallback: A Portable Single-Pass GPU Scan", UC Davis (search summary)
- G2: google/skia `src/gpu/graphite/vk/VulkanCaps.cpp`, `main` (2026-12-09)
- G3: same, `RendererProvider.cpp` lines 67 to 72 and `AtlasProvider.cpp` lines 49 to 51
- G4: same, `dawn/DawnCaps.cpp` line 379 and `mtl/MtlCaps.mm` line 131
- L1: shader-slang/slang README, target table (line 112)
- L2: same, `docs/target-compatibility.md`
- L3: same, `source/slang/hlsl.meta.slang` (64-bit atomics at 7490)
- L4: gfx-rs/wgpu `naga/README.md`
- L5: same, `naga/src/back/msl/writer.rs` (64-bit atomics at 9018)
- L6: slang `docs/user-guide/a2-02-metal-target-specific.md`
- L7: gpuweb/gpuweb `wgsl/index.bs`

Performance field reports:

- B1: KyaniteLabs/SandRunes pull 45 (2026-12-15)
- B2: athei/mach9 issue 117 (2026-11-13)
- B3: Broyojo/hadron pull 104 (2026-10-21)
- B4: scarletnx/mesa issue 23 (2026-11-28)
- B5: prjoni99/smo-recomp pull 9 (2026-10-26)

## Device database, read on the owner's behalf (2026-12-22)

The site's `robots.txt` disallows automated reading. The project owner asked
that the relevant summary pages be read on his behalf, within a limit of 15
page loads spaced at least 8 seconds apart. Twelve were made. Load 6 returned
the site's own error page ("You may have passed a wrong device property
name"), caused by a guessed property name; reading paused there, and resumed
with names taken from the site's property list (load 7).

Pages loaded (UTC, all on vulkan.gpuinfo.org):

1. 17:10:55 `/displaycoreproperty.php?platform=android&name=subgroupSupportedStages&core=1.1`
2. 17:11:06 `/displaycoreproperty.php?platform=android&name=minSubgroupSize&core=1.3`
3. 17:11:16 `/displaycoreproperty.php?platform=android&name=maxSubgroupSize&core=1.3`
4. 17:11:27 `/displaycoreproperty.php?platform=android&name=requiredSubgroupSizeStages&core=1.3`
5. 17:11:38 `/listversions.php?platform=android`
6. 17:11:56 `/displaycoreproperty.php?platform=android&name=timestampComputeAndGraphics&core=1.0` (error page, no figure)
7. 17:13:20 `/listpropertiescore10.php?platform=android` (navigation, for exact names)
8. 17:13:41 `/displaydevicelimit.php?name=timestampComputeAndGraphics&platform=android`
9. 17:13:52 `/displaydevicelimit.php?name=timestampPeriod&platform=android`
10. 17:14:03 `/listfeaturescore10.php?platform=android&age=recent&apiversion=1.3`
11. 17:14:14 `/listfeaturescore10.php?platform=android&age=recent&apiversion=1.4`
12. 17:14:25 `/displaycoreproperty.php?name=vendorid&platform=android`

Rows marked "saved" were not loaded again: they come from the copies the
earlier pass [G1] fetched the same day, at about 16:52 UTC.

Every figure below was read on 2026-12-22 with the filters Android, "Recent
(1y)" and, unless the row says otherwise, all Vulkan versions. **The database
counts submitted reports, or distinct devices among them, not devices in
use.** Percentages of distributions are computed here from the page's counts.

| Item | Page | Figure | Based on |
|---|---|---|---|
| `shaderInt64` | `listfeaturescore10.php`, saved | 53.12% | not stated on the page |
| `shaderInt64`, Vulkan 1.3 and up | load 10 | 79.16% | not stated on the page |
| `shaderInt64`, Vulkan 1.4 and up | load 11 | 98.16% | not stated on the page |
| `shaderBufferInt64Atomics` | `listfeaturescore12.php`, saved | 67.61% | not stated on the page |
| `shaderSharedInt64Atomics` | `listfeaturescore12.php`, saved | 46.05% | not stated on the page |
| `VK_KHR_shader_atomic_int64` listed | `listextensions.php`, saved | 42.19% | 1491 devices |
| `VK_EXT_calibrated_timestamps` | `listextensions.php`, saved | 57.48% | 1491 devices |
| `VK_KHR_calibrated_timestamps` | `listextensions.php`, saved | 23.74% | 1491 devices |
| `timestampComputeAndGraphics` | load 8 | true 2085 (92.6%); false 167 (7.4%) | 2252 reports |
| `timestampPeriod`, ns | load 9 | 52.0833: 1206 (53.6%); 76.9231: 447 (19.8%); 0: 169 (7.5%); 38.4615: 121 (5.4%); 39.0625: 50; 40.6901: 46; 1: 36; 156.25: 31; about 520.83: 33 in three spellings; 512: 22; the other 13 values: 91 together | 2252 reports |
| `subgroupSize` | `displaycoreproperty.php`, saved | 64: 56.1%; 16: 29.3%; 128: 7.1%; 8: 3.3%; 32: 2.7%; 1: 1.2%; 4: 0.3% | 1527 reports |
| `subgroupSupportedOperations` | `displaycoreproperty.php`, saved | vote, ballot, shuffle, relative shuffle 1526 (99.9%); arithmetic 1524 (99.8%); quad 93.5%; clustered 70.9%; rotate 66.8% | 1527 reports |
| `subgroupSupportedStages` | load 1 | compute 1528 (100%); fragment 1428 (93.5%) | 1528 reports |
| `minSubgroupSize` | load 2 | 64: 835 (55.5%); 16: 449 (29.9%); 32: 123 (8.2%); 8: 64 (4.3%); 1: 18 (1.2%); 4: 15 (1.0%) | 1504 reports |
| `maxSubgroupSize` | load 3 | 64: 506 (33.6%); 16: 447 (29.7%); 128: 440 (29.3%); 8: 51 (3.4%); 32: 40 (2.7%); 1: 18 (1.2%); 4: 2 (0.1%) | 1504 reports |
| `requiredSubgroupSizeStages` | load 4 | compute 1494 (99.3%); none 10 (0.7%) | 1504 reports |
| GPU vendor of the reports | load 12 | Qualcomm 1206 (53.6%); Arm 767 (34.1%); Imagination 109 (4.8%); Huawei 51; Samsung 50 (2.2%); AMD 21; NVIDIA 18; Intel 18; Mesa 9; Google 3 | 2252 reports |
| Vulkan version | load 5 | 1.4: 163 (10.1%); 1.3: 796 (49.3%); 1.2: 18 (1.1%); 1.1: 620 (38.4%); 1.0: 16 (1.0%) | 1613 devices, summed over versions |

Reading notes:

- **Operations, a correction.** The page prints every operation name in
  every row and marks the missing ones only by style. Decoding the bit value
  in each row's link shows two reports without arithmetic (187) and one with
  only basic and the two rotate bits (1537). The practical conclusion stands.
- **Pinning.** Of reports that give size-control properties, all but ten can
  pin a width in compute. Those with a maximum of 16 number 447, so most of
  them must be able to pin. That suggests Valhall Mali can, since 16 is its
  width (inference; the page names no vendor).
- **Default against range.** 128 is the default width in 109 reports but the
  maximum in 440, so many devices that report 64 can also run at 128.
- **Versions.** 59.5% of the entries are at 1.3 or later. The total of 1613
  exceeds the 1491 devices of the extension page, probably because a device
  reported under two versions counts twice (inference).
- **`shaderInt64` follows the Vulkan version.** 53% overall, 79% at 1.3 and
  up, 98% at 1.4. Requiring 1.4 nearly settles it, but 1.4 is a tenth of
  the entries.
- **Timestamp resolution.** Most reports give a period between 38 and 77 ns,
  fine enough for stages that take microseconds. A period of 0 (7.5%) presumably
  means no timestamp support (inference).
- **Vendor mix.** Load 12 shows whose GPUs the reports come from, not which
  of them have a feature. It includes GPUs not found in phones.
- **Bases differ** between pages, so shares from different pages should not
  be multiplied or subtracted.

Still unknown:

- `shaderInt64`, 64-bit atomics and `subgroupSize` by GPU vendor or family.
  No summary page read here offers such a split or a vendor filter, and it
  was not approximated from device lists.
- 64-bit atomics by Vulkan version (the filter exists; not read).

## One device in detail: Pixel 9 (Mali-G715), report 51222

Read on the owner's behalf, 2026-12-22 (one list request, one report):
https://vulkan.gpuinfo.org/displayreport.php?id=51222, submitted
2026-08-22. Arm driver r54p3 (54.3.0), Vulkan 1.4.343, Android 17. What a
driver advertises, not a test that it works or how fast it is.

| Need | Reported |
|---|---|
| `shaderInt64` | yes |
| 64-bit atomics, buffer and shared | yes, both |
| Subgroup width | 16 only (minimum and maximum 16) |
| Width control in compute; full subgroups | yes; yes |
| Subgroup operations | basic, vote, arithmetic, ballot, shuffle, relative shuffle, clustered, quad, rotate |
| 64-, 16- and 8-bit types in subgroup operations | `shaderSubgroupExtendedTypes` yes |
| Subgroup uniform control flow; maximal reconvergence | yes; yes |
| Vulkan memory model, device scope | yes |
| Shared memory | 32,768 bytes |
| Work group | 1,024 invocations |
| Storage buffer range | 2 GiB |
| Compute timestamps | yes, 40.69 ns; calibrated timestamps yes |
| Memory | one main device-local heap, host-visible types coherent or cached, and a lazily allocated type |
| Destination read | rasterization-order attachment access and `VK_EXT_shader_tile_image`, both yes |

For the kernels as they are: only the sort's assumed width of 32 fails on
this device, and it cannot be pinned there. The 64-bit arithmetic is
supported, at unknown speed.

## Two more devices: Pixel 11 and Pixel 11 Pro (PowerVR CXTP-48-1536)

Read on the owner's behalf, 2026-12-22 (two list requests, two reports):
https://vulkan.gpuinfo.org/displayreport.php?id=51646 (Pixel 11, submitted
2026-09-09, driver 25.3, Vulkan 1.4.317) and
https://vulkan.gpuinfo.org/displayreport.php?id=54199 (Pixel 11 Pro,
2026-12-14, driver 26.1, Vulkan 1.4.344). Advertised features, not tests.
The two reports agree on every row below.

| Need | Pixel 11 and 11 Pro | Pixel 9, for comparison |
|---|---|---|
| `shaderInt64` | yes | yes |
| 64-bit atomics | buffer yes, **shared no** | both |
| Subgroup width | 128 by default, **32 to 128** | 16 only |
| Width can be pinned in compute | yes, so 32 can be asked for | yes, but only 16 |
| Subgroup operations | basic, vote, arithmetic, ballot, shuffle, relative shuffle, clustered, quad | the same |
| Subgroups in a work group, at most | 32 | 64 |
| Shared memory; invocations | 32,768 bytes; 1,024 | the same |
| Storage buffer range (one binding) | **128 MiB** | 2 GiB |
| Compute timestamps; calibrated | yes, 26.04 ns; yes | yes, 40.69 ns; yes |
| Vulkan memory model, device scope | yes | yes |
| Destination read | `VK_EXT_shader_tile_image` and dynamic rendering local read | those, and rasterization-order access |

For the kernels as they are: the sort's width of 32 can be pinned here,
which the Pixel 9 does not allow. The 128 MiB limit on one storage
binding is new: any single buffer above it must be split or reached by
device address. The defect reported on three PowerVR generations (section
2, PowerVR) stays the main risk.

**A caution on PowerVR's destination read.** The table above is what the
driver advertises. Flutter's Impeller does not use it: it marks input
attachments that read the pass's own target as broken on every PowerVR
GPU, and turns its framebuffer fetch off there
(`FLUTTER/engine/src/flutter/impeller/renderer/backend/vulkan/workarounds_vk.cc`,
the `powervr_gpu` branch; `capabilities_vk.cc:927`). It matches GPUs by
"CXT" and "DXT" in the device name, so the Pixel 11's
"CXTP-48-1536" falls under it as the Pixel 10 does. The source gives no
reason and does not say whether `VK_EXT_shader_tile_image` or dynamic
rendering local read has the same trouble. Impeller does run on Vulkan
there; it refuses PowerVR series before CXT and Pixel 10 drivers before
25.1 (`driver_info_vk.cc`, `IsKnownBadDriver`).
