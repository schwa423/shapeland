# Spinext on Vulkan: feasibility, and which variation ports best (findings)

Status: findings (2026-12-22). Charter:
[spinext-vulkan-feasibility.md](spinext-vulkan-feasibility.md). Notes:
[kernel-needs.md](spinext-vulkan-feasibility-notes/kernel-needs.md)
(what the kernels use, read from the code on branch `spinext` at
2bcf9bf and from the probe's patch) and
[target-support.md](spinext-vulkan-feasibility-notes/target-support.md)
(what each target provides, from sources read on 2026-12-22). Serves
OQ-38 and D-103. Nothing was built or run for this study.

How to read this document:

- Bracketed labels such as [K1] are the source labels of
  target-support.md; the ones used here are listed with their dates at
  the end. "Follow-up" is
  [spinext-gpu-scaling-followup.md](spinext-gpu-scaling-followup.md),
  whose figures are all from one Apple GPU (M1 Max).
- Evidence grades: **C** from this repository's code; **P** from a
  primary source (a specification, the source of the driver in
  question, a vendor's document, a Khronos profile or conformance
  list); **P†** by rule only (a core Vulkan or GLSL feature that any
  conformant driver must have; the notes hold no device evidence);
  **R** from a single developer report or a single device dump (two
  independent ones are said to be two); **N** not established.
- "(memory)" marks what no source in the notes confirms.
  "(gatherer's inference)" marks a judgement made in the notes;
  "(synthesis)" marks reasoning added here. Neither is a sourced fact.
- Scope (the owner's): devices that fall back to GLES are out.

## 1. Summary

1. **Are some variations more amenable? Yes, though not where
   guessed.** Subgroup operations are in 99.8% of recent Android
   reports. What Android lacks is the sort's width of 32: it can be
   pinned in a tenth of reports (on a Pixel 11, not a Pixel 9). 64-bit
   integers, which every variation touches, are in 53% of reports, 79%
   from Vulkan 1.3, 98% from 1.4. The per-tile form needs neither
   subgroups nor 64-bit keys. A 128 MiB limit on one storage binding
   (Pixel 11) catches each form's largest buffer at 2048 × 2048 as
   allocated today. On macOS both layers meet every need checked, which
   hides all of this. Confidence: high for kernels (code); medium for
   layers and fleet shares; low per vendor.
2. **Start while byte-identical? The evidence supports it.** Exact
   integer results are the only oracle that works stage by stage and
   tells a port's fault from a driver's; drivers are reported computing
   wrongly. Confidence: medium (language rules; one sort exact on two
   phones).
3. **Would matching GPU time mean something? Yes, about translation on
   one Apple GPU; nothing about Android.** One field report has the
   layers at 55% to 95% of Metal. Confidence: high for the limits.

## 2. Requirement by variation by target

Variation cells: **E** essential as built; **O** used, with a slower or
mechanical replacement named in the notes; **I** incidental (statistics,
timings); "none" not used. "Today" is the pipeline on `spinext` (piece
sort, stored rasters, the sorter's ranking path with the threadgroup
count, blocks of 1024). The three per-tile columns are the probe's
kernels with today's coverage rule, with integer rule I, and with float
coverage. Target cells say whether the need is met. Mali is Valhall and
later; PowerVR is the D-Series and the Pixel 11's CXTP; Adreno, Mali,
Xclipse and PowerVR mean the vendor's own Android driver. [DR9] is one
device report of a Pixel 9 (Mali-G715) and [DR11] two agreeing reports
of a Pixel 11 and 11 Pro (PowerVR CXTP-48-1536): what a driver
advertises, not a test that it works or how fast it is.

| Need | Today | Per-tile, today's rule | Per-tile, integer rule | Per-tile, float | MoltenVK 1.4.2 | KosmicKrisp | Adreno | Mali | Xclipse | PowerVR | Fuchsia |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Subgroup ballot, broadcast, all in compute | E for the sort's scatter, O for its count (C) | none (C) | none (C) | none (C) | yes (P: D4) | yes (P: MK2) | yes (R: Q1, one driver on a 740) | yes (P: AR1) | yes (R: X2) | yes (R: P1); an earlier driver crashed on reductions (R: P2) | ? (N) |
| Subgroups of exactly 32, full and in order | E for the sort's scatter (C) | none (C) | none (C) | none (C) | 32 reported, range 4 to 32, cannot be pinned (P: D4) | 32 only; a request to pin is invalid (P: MK2) | no: 64 or 128 (R: Q3, Q1) | no: 16 (P: AR1); 16 is the only width on a Pixel 9, so 32 cannot be pinned (R: DR9) | 64 by default; 32 can be pinned (R: X2) | 128 by default; 32 to 128 on a Pixel 11 and 11 Pro, so 32 can be pinned (R: DR11); 128 on a Pixel 10 (R: P1) | ? (N) |
| 32-bit atomic add, load, store, on buffers and shared memory | O: the count's shared atomics; device loads and stores are atomic only by declared type (C) | E: record counts, signed row carries, ranks (C) | E, the same (C) | E, the same (C) | yes (P: S1) | yes (P: MK3) | yes (P†: V4) | yes (P†: V4) | yes (P†: V4) | yes (P†: V4) | yes (P†: F1) |
| 32-bit atomic min, max, or on buffers | E in form: `batch_prefix` and the oversized-fill twins (C) | none on fills; or on an error word, I (C) | the same (C) | the same (C) | yes (P: S1) | yes (P: MK3) | yes (P†: V4) | yes (P†: V4) | yes (P†: V4) | yes (P†: V4) | yes (P†: F1) |
| 64-bit integers as data (keys: shift, mask, compare) | E as data in every stage; two words would do (C) | none: the z keys are two words (C) | none (C) | none (C) | yes (P: D4) | yes (P: MK2) | absent on 720, 740 and a 2023 laptop driver (R: Q1 and Q2 independently, Q4, Q3); 8xx ? (N) | yes on a Pixel 9 (R: DR9); other parts and drivers ? (N) | yes (R: X1, one dump) | yes on a Pixel 11 and 11 Pro (R: DR11); other parts ? (N) | ? (N) |
| 64-bit arithmetic (wide product, division, shift) | E: the walk's fallback for large segments, `flat_transform`. O: place's guards; composite's coverage until n3 (C) | fallback for large segments, with division; `rx_x_at`, O (C) | the same, and comparisons on every record, O (C) | `rx_x_at` in count and write only, O (C) | as the row above | as above | as above | as above | as above | as above | as above |
| High word of a 32-bit product (`mulhi`) | none (C) | none (C) | E (C) | none (C) | ? (N) | ? (N) | ? (N) | ? (N) | ? (N) | ? (N) | ? (N) |
| Shared memory with barriers | E: scans 1 KB, sort 10 KB, groups of 256 (C) | E: scans 1 KB; z scan 4 KB at 1,024 threads (a probe shortcut); z sort 16 KB, a barrier a step (C) | the same (C) | the same (C) | yes (P: S1) | yes (P: MK3) | yes (P†: V2) | yes, as ordinary memory behind a cache; the vendor advises keeping it small (P: AR1); 32,768 bytes and 1,024 invocations on a Pixel 9 (R: DR9) | yes (P†: V2) | yes; 32,768 bytes and 1,024 invocations on a Pixel 11 and 11 Pro (R: DR11) | yes (P†: F1) |
| One storage binding as large as the largest buffer | the pool's entries and the records can pass 128 MiB (C; section 3.8) | the probe's coverage buffer passes 128 MiB at 2048 × 2048 (C; section 3.8) | the same (C) | the same (C) | ? (N) | ? (N) | ? (N) | 2 GiB on a Pixel 9 (R: DR9) | ? (N) | 128 MiB on a Pixel 11 and 11 Pro (R: DR11) | ? (N) |
| Indirect dispatch from a count a kernel wrote | O: the sorter only (C) | O: coverage over the slot list (C) | O (C) | O (C) | yes (P†) | yes; a Metal bug on M1 and M2 is worked around (P: MK4) | yes (P†) | yes (P†) | yes (P†) | yes (P†) | yes (P†: F1) |
| Ordering between dispatches | implicit: one serial queue and Metal's hazard tracking; no dependency is stated in the code (C) | the same (C) | the same (C) | the same (C) | the application's barriers (memory; R1 shows the pattern) | the same | the same | the same | the same | the same | the same |
| Buffers the CPU reads after the GPU wrote them | error word, pool headers and state, target pixels; an ordinary in-place frame needs no read to finish (C) | not covered by the probe (C) | not covered (C) | not covered (C) | yes (P†) | yes: one memory type, host-visible, coherent, cached (P: MK2) | yes (P†) | yes: host-visible types coherent or cached on a Pixel 9 (R: DR9) | yes (P†) | yes: coherent and uncached at about 1.3 GB/s of CPU read, or cached and not coherent, on a Pixel 10 (R: P1) | yes (P†: F1) |
| GPU timestamps at stage boundaries | I: tests and timings (C) | not inventoried (N) | not inventoried (N) | not inventoried (N) | yes, taken at the end of the Metal encoder, not per dispatch (P: D6) | yes; each adds a one-thread dispatch and a resolve (P: MK6), about 27 µs each on an M5 Max (R: B2) | yes (the notes cite no source: N) | yes on a Pixel 9, period 40.69 ns (R: DR9); required by Vulkan 1.4 and of Android 16 chipsets (P: V2, A2) | on new parts, by the same requirement (P: V2, A2) | yes on a Pixel 11 and 11 Pro, period 26.04 ns (R: DR11) | ? (N) |
| Integer results equal to the CPU backends' | E: the spec's requirement (C) | E; holds for results, not for buffers whose order atomics decide (C) | the same, under a new rule in the spec (C) | coverage: no; count, write and blend stay integer (C) | expected, not measured (gatherer's inference) | expected, not measured (gatherer's inference) | expected; wrong integer dot products reported on 750, 830, 840 (R: Q6), an operation the inventory lists no use of | expected; one radix sort exact at width 16 (R: X2) | expected; the same sort exact at 32 and 64 (R: X2) | in doubt: two reports of wrong compute output (R: P4, P2) | ? (N) |
| Float results equal to the CPU's, or between devices | none (C) | none (C) | none (C) | needed for byte equality; already differs run to run on one GPU (C; follow-up, section 5) | no by default: Metal's fast math (P: D5) | no by default (P: MK3) | ? (N) | ? (N) | ? (N) | ? (N) | ? (N) |

Notes to the table:

- **What "yes (P†)" is worth.** These cells follow from Vulkan 1.0 or
  1.1 core rules. On Android the notes hold no device observation for
  most of them. For Fuchsia they follow from the conformant Vulkan 1.1
  or 1.2 driver its porting guide asks for [F1], and nothing else
  public was found: no statement on subgroups, on `shaderInt64` or on a
  required profile [F1, F2]. By vendor, the Mali column is the closest
  guide (gatherer's inference).
- **Mesa is not the vendor.** Mesa's open-source drivers report
  `shaderInt64` true for Mali [M3] and for Adreno hardware [M2, Q1],
  and false for PowerVR Rogue [M4]. None of that says what the vendor's
  driver does, so no cell is graded from it; the Mali and PowerVR cells
  rest on the three device reports and are N beyond them.
- **The public device database** (vulkan.gpuinfo.org, Android, "Recent
  (1y)", read 2026-12-22 [G1]) grades as P for what it is: counts of
  submitted reports, or of distinct devices among them, not of phones
  in use. Its summary pages offer no split by GPU vendor, so it grades
  no vendor cell above except where an inference is marked. The site's
  `robots.txt` disallows automated reading; the summary pages were
  read on the owner's behalf, eighteen page loads in all, and the three
  device reports in six more; every load is listed in the notes. Bases differ between pages, so shares from different pages
  are not multiplied or subtracted here. What it gives for the rows
  above:
  - *Subgroup operations:* compute is a supported stage in 1,528 of
    1,528 reports; vote, ballot and both shuffles in 1,526 of 1,527
    (99.9%); arithmetic in 1,524 (99.8%).
  - *Width:* `subgroupSize` over 1,527 reports is 64 in 56.1%, 16 in
    29.3%, 128 in 7.1%, 8 in 3.3%, 32 in 2.7%, 1 in 1.2%, 4 in 0.3%.
    Minimum and maximum widths, and what pinning does with them, are in
    section 3.2.
  - *64-bit integers:* `shaderInt64` in 53.12% of entries of every
    Vulkan version, 79.16% of those at 1.3 and up, 98.16% of those at
    1.4 and up. The version mix (1,613 devices summed over versions):
    1.4 in 10.1%, 1.3 in 49.3%, 1.2 in 1.1%, 1.1 in 38.4%, 1.0 in 1.0%.
  - *Timestamps:* `timestampComputeAndGraphics` true in 2,085 of 2,252
    reports (92.6%).
  - *Whose GPUs the reports are from* (2,252 reports; this is not a
    feature split, and it includes GPUs not found in phones): Qualcomm
    53.6%, Arm 34.1%, Imagination 4.8%, Samsung 2.2%, others the rest.
- **Android's requirements by release** (Khronos profile files, read
  raw): the Android 15 and 16 chipset profiles require the subgroup
  operations above and no 64-bit integers [A1, A2]; the Android 17
  profile adds `shaderInt64` and 64-bit buffer atomics [A3]. They bind
  only chipsets launching on that release: in February 2026 the Android
  15 set was met by 3.69% of active Vulkan devices and the Android 16
  set by 0.85% [A5]. The broad 2025 profile (Vulkan 1.1, no subgroups,
  no 64-bit, 256 invocations, 16 KB of shared memory) was met by 80.1%
  on October 2025 data [A4, A6].
- **Group sizes.** Core Vulkan guarantees 128 invocations a group and
  16 KB of shared memory; 256 invocations come with Vulkan 1.4, the
  Android 16 chipset profile and the broad 2025 profile [V2, G2, A2,
  A4]. Today's kernels use groups of 256 and at most 10 KB; the probe's
  z sort uses the whole 16 KB.
- **Not a per-target matter:** Vulkan takes SPIR-V, not source, so
  compiling kernels at start means shipping a compiler; the SDK ships
  shaderc in a form for run-time use on Apple targets [K2]. 16-bit
  integers (the sort's table, O) are on 99.66% of the database's
  entries [G1]. No pipeline kernel relies on another group's progress
  within a dispatch or on atomic order (C); the one kernel that does is
  the sorter's look-back path, which the renderer does not run. A
  public sorting library says the single-sweep sorts that need such
  progress tend not to run on mobile [R6].

## 3. What is missing where, and the cost of doing without

None of the replacements below was tried unless a measurement is cited
(kernel-needs, conventions).

### 3.1 64-bit integers on part of Android

**The gap.** `shaderInt64` is optional; without it a module must not
use 64-bit types at all [V1], so a fallback branch that is never taken
still disqualifies the kernel. It is reported absent on Adreno 740 with
Qualcomm's driver 512.676 on Android 13 (two independent reports,
2026-12-07 and 2026-12-09 [Q1, Q2]), on Adreno 720 (2026-12-17 [Q4])
and on a 2023 laptop driver [Q3]; the driver rejects any module that
declares the capability [Q1]. Nothing was found for the 8xx generation.
It is present on the three devices read in detail: a Pixel 9 with Arm's
driver r54p3 and a Pixel 11 and 11 Pro with Imagination's drivers 25.3
and 26.1, all reporting Vulkan 1.4 [DR9, DR11]; at what speed is
unknown. Nothing was found for older Arm or Imagination drivers. It is
required only of chipsets that launch with Android 17 [A3].

**How much of Android, by Vulkan version** (the public database, recent
Android entries [G1]; submitted reports, not devices in use, no split
by vendor, and the feature pages do not state their base):

| Floor | `shaderInt64` present | Share of entries at or above the floor |
|---|---|---|
| any version | 53.12% | 100% |
| Vulkan 1.3 | 79.16% | 59.5% |
| Vulkan 1.4 | 98.16% | 10.1% |

So the gap follows the Vulkan version. With no floor, nearly half of
the entries lack 64-bit integers. With a floor of 1.3 about a fifth of
the entries above it still do; the Adreno 740 reports above are of a
Vulkan 1.3 driver [Q2], so that fifth is where they sit, though the
database does not say how much of it is Qualcomm's. With a floor of 1.4
the gap nearly closes, on a tenth of today's entries. Which floor
applies is the owner's decision (section 9.2), and it decides whether
the rework below is needed at all.

**What the code would change** (C, kernel-needs sections 1 and 5):

- Mechanical: keys as two 32-bit words in every stage (one field of
  the piece key straddles the words); place's 48 `long` guards in 32
  bits with a range argument or a clamp (the proof is not done);
  `FlatRow`'s six 64-bit fields as word pairs; composite's coverage,
  which the unmerged branch `spinext-n3` already puts in 32 bits with
  the bytes unchanged.
- Real work, two places: the segment walk's fallback for large
  segments (64-bit products and one 64-bit division a run), by
  two-word arithmetic with a software division or by cutting such
  segments on the CPU in a way that keeps R24's bits; and
  `flat_transform` (two 64-bit products and a shift by 39), by a
  two-word multiply-add or by the CPU transform that already exists.
- Per-tile: `rx_x_at`'s 64-bit division needs only a superset of
  columns, so a 32-bit or conservative bound would do if count and
  write share it; the coverage kernels' fallbacks as above; rule I's
  per-record comparisons by an extended multiply or by skipping them.

**Cost.** Not measured for any of these. Two measurements bear on it,
both on the one Apple GPU. With a 64-bit fallback inside the hot loop
that no record takes, the exact per-tile kernel takes 6.78 and 11.08 ms
on Paris against 5.64 and 8.96 with the fallback in a second loop; rule
I takes 24.9 ms against 3.26 (follow-up, section 7). And every segment
of Tiger and Paris already takes the 32-bit walk of step n2 (follow-up,
section 9). So on this GPU 64-bit code in a hot loop has been a cost,
not a saving; what two-word keys cost is unknown. Whether the
renderer's segments take the 64-bit walk in other scenes is not
established.

**A choice it forces** (synthesis): one two-word build for every
device, or a second build for devices with `shaderInt64`. Two-word
arithmetic gives the same integers, so byte equality survives either
way; two builds double what has to be tested.

### 3.2 An assumed subgroup width of 32, against 16, 64 and 128

**The gap.** The ranked scatter addresses keys as
`round*threads + simd*32 + lane`, takes earlier lanes as
`(1 << lane) - 1`, cuts ballots to 32 bits and assumes full groups laid
out in order; Rust refuses other widths (C). Widths found: 32 on both
macOS layers [D4, MK2]; 16 on Mali Valhall (Arm's guide of 2025-01-31
[AR1]; Mesa agrees [M5]); 64 or 128 on Adreno (one laptop dump [Q3]; a
report pins 64 on a 740 [Q1]); 64 by default and 32 to 64 on an Xclipse
940 [X2]; 128 on a Pixel 10's PowerVR [P1]. Two devices read in detail
stand at the two ends: a Pixel 9 (Mali-G715) has a minimum and a
maximum of 16, and a Pixel 11 and 11 Pro (PowerVR CXTP-48-1536) run at
128 by default with a range of 32 to 128 [DR9, DR11]. Skia's Vulkan
code comments that the reported size alone is not a reliable width
where it varies [G2].

**Across recent Android reports** (the public database [G1]; no split by
vendor):

| Width | Default (`subgroupSize`, 1,527 reports) | Minimum (1,504 reports) | Maximum (1,504 reports) |
|---|---|---|---|
| 128 | 7.1% | none | 440 (29.3%) |
| 64 | 56.1% | 835 (55.5%) | 506 (33.6%) |
| 32 | 2.7% | 123 (8.2%) | 40 (2.7%) |
| 16 | 29.3% | 449 (29.9%) | 447 (29.7%) |
| 8 or less | 4.8% | 97 (6.5%) | 71 (4.7%) |

**Pinning, and what it does for a width of 32.** A width can be pinned
only where the driver lists the compute stage for it. That is nearly
universal on Android: 1,494 of the 1,504 reports that give
size-control properties (99.3%), with the extension listed by 87.32%
of devices [G1]. It is reported on Adreno [Q3, Q1], Xclipse [X2], the
Pixel 9 and the Pixel 11 [DR9, DR11], and 447 reports have a maximum
of 16, Valhall Mali's width, so most of those must be able to pin
(gatherer's inference; the page names no vendor). It is not possible
on either macOS layer [D4, MK2]. But a pinned width has to lie
between the device's minimum and maximum. For 32 that fails where the
minimum is 64 (835 reports) and where the maximum is 16 or less (518),
which leaves 151 of 1,504 reports, 10.0%, where 32 can be had at all
(synthesis's arithmetic from the two pages' counts; it assumes they
cover the same reports). The two devices show both cases: on the Pixel
11 the sort's 32 can be asked for, and with groups of 256 threads that
makes 8 subgroups against the 32 a work group may hold there; on the
Pixel 9 it cannot be had, because 16 is the only width [DR11, DR9]. So
size control gives a kernel a known width and full groups on nearly
every device; it gives today's sort its 32 on a tenth of reports.

**Ways to do without, and what is known of each:**

1. *The subgroup-free kernels that already exist.* `sort_count` and
   `sort_scatter` (the sorter's first path) use no subgroup operation.
   Whole sorts, M1 Max, blocks of 256: 238 ms against 43.1 ms for the
   path the renderer runs at 2^24 keys, and 5.32 against 1.92 ms at
   2^16 (C: the sorter's recorded times). The sort crate's README
   separates the two kernels at 2^24: the ranked scatter with the
   one-thread count takes 69.2 ms, so swapping the grouped count for
   the existing subgroup-free one costs 43.1 to 69.2 ms and swapping
   the scatter the rest. A count by the threadgroup with one atomic
   add a key and no subgroup operation (the code's own other branch)
   is not measured. None of these is at the renderer's block size of
   1024 or inside a frame. For scale: the piece sort is 2.32 of the staged flush's 4.32
   ms on Paris at 1280 × 800 and 4.55 of 8.70 ms at 2048 × 2048
   (follow-up, section 9), and the frame's key sort uses the same
   kernels.
2. *The width as a parameter.* The constant, the table size and the
   masks change (C). At 64 and 128 a ballot is two or four words of
   GLSL's `uvec4`. At 16 with groups of 256 threads the rank table
   doubles: 16 KB of 16-bit counts plus 2 KB, over the 16 KB core
   minimum; fewer threads a group keep it at 10 KB with more rounds
   (synthesis's arithmetic from the sizes in kernel-needs, not checked
   against the code). Outside evidence that a width-generic subgroup
   sort can be exact: a university project's Vulkan radix sort takes
   the width as a specialization constant and reports exact agreement
   with a CPU reference at 16 (Pixel 7a, Mali-G710), at 32 and 64
   (Xclipse 940) and on a desktop AMD part (2026-10-14 [X2]); it does
   not cover Adreno, PowerVR or 128. Against it: a public Vulkan radix
   sort that requires 32 or 64 has an open issue of wrong sorts on
   three Mali phones [R1, R4]. How far three widths reach, by the
   database's counts: 64 lies in range in 946 of 1,504 reports, 16 is
   the maximum in 447 and 32 in 40, so a scatter built for 16, 32 and
   64 and pinned to one of them has a usable width in 1,433 reports
   (95.3%); the other 71 (4.7%) have a maximum of 8 or less and would
   take the subgroup-free kernels. No report has a minimum above 64,
   so a width of 128 never has to be run (synthesis's arithmetic, same
   assumption as above).
3. *Pin 32 where the driver allows.* A tenth of reports, as above.
   Covers the Xclipse 940 [X2] and the Pixel 11 and 11 Pro [DR11] on
   the evidence; not Mali (16 is its width, and the only one on the
   Pixel 9 [DR9]) and not Adreno as reported.
4. *No such sort.* The per-tile form drops the piece sort and the
   frame's radix sort. What it keeps is a sort of each tile's z list in
   shared memory (bitonic, 16 KB, a barrier a step, at most 2,048
   entries, a longer list an error in the probe), which has no width
   assumption and no measured cost off Apple.

**What Mali's guide says about either design** [AR1]: shared memory is
system memory behind the load-store cache; keep it small; prefer
subgroup operations to shared memory for reductions; prefer splitting a
shader to adding barriers. The ranked scatter (10 KB, two barriers a
round) and the per-tile z sort (16 KB, a barrier a step) both lean on
what it advises against. No measurement of either on Mali exists in the
notes.

### 3.3 Atomic min, max and or

**Not a gap on the evidence.** The 32-bit forms on `int` and `uint`,
for buffers and shared memory, are core GLSL [V4]. SPIRV-Cross emits
them for Metal, choosing signed or unsigned min and max from the SPIR-V
opcode [S1], and KosmicKrisp maps all of them [MK3]. Both layers emit
every atomic as relaxed and take ordering from barriers [S1, MK3];
the pipeline relies on no atomic order (C).

**64-bit atomics are missing in places and used nowhere.** Both macOS
layers lack them [D4, MK2, S1]; the Pixel 11 and 11 Pro have them on
buffers and not on shared memory; the Pixel 9 has both [DR11, DR9]. No
kernel uses a 64-bit atomic in either form: the inventory lists none on
the pipeline (C), and no kernel file or the probe's patch declares a
64-bit atomic type (a text search for this document). The shared
atomics that exist, the sort count's, are 32-bit.

**Doing without anyway** would mean reducing a fill's rows by scan in
`batch_prefix` and its twins (C); the cost is not measured. The reason
to consider it is cost, not support: Arm's guide puts the cost of
atomics in contention and suggests spacing them 64 bytes apart and
gathering per core first [AR1]. `batch_prefix` folds several rows of a
fill into the same words by design, and the per-tile form adds 16
signed carries a slot and a record count a slot by contended atomic
adds (C). No figure for either on Mali.

### 3.4 Timestamps

Stage timings are incidental to the pipeline (C) and central to the
owner's third question.

- MoltenVK: timestamps are deferred to the end of the current Metal
  encoder and taken by a small extra encoder, so two stages recorded
  into one encoder may not be separable [D6]. How often that happens
  with a barrier between stages is not established.
- KosmicKrisp: a timestamp is a one-thread dispatch and a resolve on a
  Metal 4 counter heap [MK6]. One report on an M5 Max (2026-11-13)
  measured about 27 µs of GPU time a timestamp for the resolve, with a
  fix open upstream and not merged [B2]. For per-stage timing this can
  exceed the stage (gatherer's inference). For scale, on another
  machine: the staged count stage on Paris at 1280 × 800 is 0.16 ms on
  the M1 Max (follow-up, section 9).
- Android: `timestampComputeAndGraphics` is required by Vulkan 1.4 and
  of Android 16 chipsets [V2, A2], and is true in 2,085 of 2,252
  recent database reports (92.6%) [G1]. Most reports give a timestamp
  period between 38 and 77 ns (52.08 ns in 53.6%, 76.92 ns in 19.8%);
  7.5% give 0, which presumably means no support (gatherer's
  inference). Calibrated timestamps, which relate the GPU's clock to
  the CPU's, are listed by 57.48% of devices in the EXT form and 23.74%
  in the KHR form [G1]. The Pixel 9 reports compute timestamps at
  40.69 ns and the Pixel 11 and 11 Pro at 26.04 ns, all with calibrated
  timestamps [DR9, DR11].
- wgpu notes that timestamps inside a pass are not available on Apple
  GPUs [R3].

What the code would change: the counter-sample markers become timestamp
queries (memory), and the Metal backend's other measure, a command
buffer's GPU start and end time, has no counterpart named in the notes.
Which single measure both backends can share is not established.

### 3.5 Explicit ordering

The code states no dependency: serial encoders and Metal's hazard
tracking order everything, and no barrier, fence or event is encoded
(C). A port has to add them; the plain reading is a barrier after
almost every dispatch, since each stage consumes the one before
(gatherer's inference). It also needs its own deferred release of
replaced buffers (today the command buffers' retained references keep
them alive) and a completion counter in place of command-buffer status
(a timeline semaphore (memory)), with two frames in flight (C).

Cost: not established. Metal inserts its own ordering today and the
code does not list it. The one outside hint is that the December 2026
SDK reworked KosmicKrisp's barriers to let more GPU work overlap [K4],
which implies the earlier mapping serialized work that could overlap
(gatherer's inference).

A risk particular to a first port on macOS (synthesis): a dependency
left out may still be ordered by Metal underneath the layer and pass
there, then fail on an Android driver. The notes record that
GPU-assisted validation does not work on MoltenVK [K1]; whether
Vulkan's synchronization validation (memory) runs on either layer was
not looked up.

### 3.6 Memory the CPU shares with the GPU

Today's buffers are either private or shared, with no copies; the CPU
reads the error word, pool headers and state, flat overflow words and
target pixels, and an ordinary in-place frame needs no read to finish
(C). Keys and pool entries are shared only for tests and the model (C),
so they need not be CPU-visible in a port.

What the notes establish: KosmicKrisp has a single memory type that is
device-local, host-visible, coherent and cached [MK2]. On a Pixel 10's
PowerVR, host-visible memory is either coherent and uncached at about
1.3 GB/s of CPU read, or cached and not coherent [P1]. Non-coherent
memory needs an explicit invalidation before the CPU reads (memory).

What the code would change: a memory-type choice per buffer and device,
an invalidation or flush around each CPU read or write where memory is
not coherent, and for the target's read-back a choice between a slow
uncached read and a cached copy (synthesis). The notes hold nothing on
devices without unified memory, so that case is not established.

### 3.7 Smaller differences

From the code (C), with Vulkan counterparts named from memory in the
notes: the threadgroup size is chosen at dispatch on Metal and in the
pipeline on Vulkan (specialization constants); null buffer arguments;
parameters by `setBytes` beyond the push-constant limit; device
pointers and references as function arguments (the walk is one template
used by count and emit); one buffer bound at two slots of a kernel; up
to 13 buffers a kernel; an 8-bit storage buffer in the probe; kernels
that write the parameter buffers of later kernels. Each is a rewrite in
form, not a missing feature.

One of them is a safety matter: an out-of-range index into a shared
array is undefined on Metal [L2] and on Mali is a wild address into
system memory, which cost Vello a lost device on a Pixel 9 Pro and a
Pixel 10a (2026-08-13 [AR2]). The reporter says hardware with dedicated
shared memory hides the same bug.

### 3.8 The size of one storage binding

**The gap.** The Pixel 11 and 11 Pro report a storage buffer range of
128 MiB for one binding; the Pixel 9 reports 2 GiB [DR11, DR9]. 128 MiB
is also the least a driver may report (memory), so a port that means to
run anywhere has to live inside it. A single buffer above it must be
split or reached by device address (gatherer's reading). How the limit
is distributed over the database was not read. Metal has put no such
limit on the buffers below.

**Each large buffer against 128 MiB (134.2 MB).** Sizes marked
[estimate] are arithmetic for this document from an element size in
the code and a count measured elsewhere; nothing was run. Paris's
counts are from `research/spinext-gpu-scaling-findings.md` (section 2
and its measured `entry_capacity`) and the follow-up (sections 6, 10
and 11). The two columns are Paris at 1280 × 800 and at 2048 × 2048.

| Buffer | Element | 1280 × 800 | 2048 × 2048 | Under 128 MiB? |
|---|---|---|---|---|
| Today: piece keys, each of two buffers | 8 bytes a piece; capacity 2^21 (C) | 16 MiB | 16 MiB | yes at any size: the capacity is fixed and larger fills go in chunks |
| Today: a chain's scratch, largest buffer | 8 bytes a piece (C) | 16 MiB | 16 MiB | yes |
| Today: the sorter's tables | 2^19 words (C) | 2 MiB | 2 MiB | yes |
| Today: frame keys, each of two buffers | 8 bytes a key; at most 2^21 keys (C; design/006) | at most 16 MiB | at most 16 MiB | yes |
| Today: records | 4 + 12·T bytes a key (C) | at most 36 MB at T = 16 [estimate: every one of 185,739 candidates a key] | at most 126 MB at T = 16 [estimate: 640,656 candidates] | yes on Paris if the capacity is not rounded up (not checked). At the full 2^21 keys: 109 MB at T = 4, 210 MB at T = 8 [estimates], about 410 MB at T = 16 (design/006): no at T = 8 and 16. The limit is about 685 thousand keys at T = 16 and 1.34 million at T = 8 [estimates] |
| Today: the raster pool's entries | 16 bytes an entry (C) | 27.7 MB of content (1,734,159 entries); capacity 2^23 entries, exactly 128 MiB [estimate] | 72.2 MB of content (4,514,799 entries); capacity 2^24 entries, 256 MiB [estimate] | at the limit, then no: the capacity passes it, the content does not |
| Today: staging, a set | 16 bytes a segment and a 4-byte fill word (design/014) | about 22 MB before items and doubling [estimate: 1,096,346 segments] | about 24 MB [estimate: 1,224,006 segments] | yes |
| Today: the target | 4 bytes a pixel (C) | 4.1 MB | 16.8 MB | yes, up to about 33.5 megapixels [estimate] |
| Per-tile probe: coverage, a byte a pixel of every slot of each placement's box | 256 bytes a slot at tile 16 | 47.0 MB (follow-up, section 10) | 162.9 MB, which is 155 MiB (follow-up, section 10) | yes, then no |
| Per-tile: coverage only for slots with a record or a carry | the same | 29.1 MB (follow-up, section 10) | 65.8 MB | yes; not built: the probe allocates the row above |
| Per-tile: the same with one shared solid tile | the same | 27.3 MB (follow-up, section 10) | 53.9 MB | yes; not built |
| Per-tile: records | 16 bytes a record | about 17 MB [estimate: 106,493 edge slots at 10.2 records each] | about 22 MB [estimate: 209,673 at 6.6] | yes |

What the table says:

- **At 1280 × 800 every buffer fits**, the pool's entries only just, by
  the capacity it had been grown to.
- **At 2048 × 2048 each form's largest buffer does not fit as it is
  allocated today**: the pool's entries (256 MiB of capacity) and the
  probe's coverage (155 MiB). Both fit by content (72 MB of entries, 66
  MB of coverage written), so at this size the cause is how the buffer
  is sized: doubling for the pool, whole bounding boxes for the probe.
- **Allocation by need, which the follow-up already proposes for the
  per-tile form, clears 2048 × 2048 with a factor of two to spare**;
  the shared solid tile adds little on Paris (65.8 to 53.9 MB) and
  more on scenes with interiors (follow-up, sections 10 and 11).
- **Beyond that size content itself would pass the limit.** Nothing was
  measured above 2048 × 2048. If one more doubling of each side grew
  Paris as the last did (entries 2.60 times, written coverage 2.26
  times), the entries would be near 188 MB and the coverage near 149 MB
  [estimate: one measured ratio carried one step further].
- **Coverage kept across frames** for move frames, as the follow-up's
  section 6 reasons it, is the first per-tile row: it has the same
  sizes and the same answer.
- **The records' full capacity** is over the limit at tile sizes 8 and
  16, which design/006 calls a case for adversarial frames only.

**What the code would change.** For buffers over the limit by capacity:
grow in steps smaller than a doubling, or size by a count first. For
buffers over it by content: several buffers in place of one, with the
kernels that read across the whole pool in one dispatch (composite
today, the blend in the per-tile form) selecting a binding by index; or
device addresses, a further optional feature the notes did not look up.
A split pool also changes the pool's own kernels (grow, compact, copy)
(synthesis). Cost: not established.

### 3.9 Reading the destination inside a pass

Not a need of today's pipeline or of the probe: both write the surface
as a 32-bit storage buffer from a compute kernel, with no texture or
image write and no render pass (C). It bears on blending done in a
render pass and on effects, so on later designs.

All three devices advertise it: rasterization-order attachment access
and `VK_EXT_shader_tile_image` on the Pixel 9; `VK_EXT_shader_tile_image`
and dynamic rendering local read on the Pixel 11 and 11 Pro [DR9,
DR11]. What is advertised is not what one shipping renderer trusts:
Flutter's Impeller marks input attachments that read the pass's own
target as broken on every PowerVR GPU and turns its framebuffer fetch
off there, matching GPUs by "CXT" and "DXT" in the device name, which
covers the Pixel 10 and the Pixel 11 [IM]. Its source gives no reason
and does not say whether the tile-image extension or local read has the
same trouble. Impeller does run on Vulkan on those GPUs; it refuses
PowerVR series before CXT and Pixel 10 drivers before 25.1 [IM].

## 4. Which variation is most portable, and does the order of work change

### 4.1 The ranking, by features needed

From the inventory and the table (gatherer's inference, which the
target notes do not contradict):

1. **Per-tile with float coverage** needs the least: 32-bit atomic add,
   small shared memory, one replaceable 64-bit division. It gives up
   repeatable bytes even on one GPU.
2. **Per-tile with an integer rule** needs in addition a 64-bit or
   two-word fallback for large segments, and `mulhi` under rule I. It
   keeps exact results. With today's rule it needs no change to the
   spec and no `mulhi`.
3. **Today's pipeline with the sorter's subgroup-free kernels** needs
   no subgroup operation but keeps 64-bit keys in every stage, device
   atomic min, max and or, and pays the sort's cost of section 3.2.
4. **Today's pipeline as it runs** needs a width of 32 as well, which
   the notes find on Apple GPUs and, by pinning, in a tenth of recent
   Android reports (section 3.2): the Xclipse 940 and the Pixel 11 are
   among them, the Pixel 9 is not.

So the owner's guess holds in direction: the sort is the least portable
part and tile-based coverage does not share its problem. Two
corrections. The operations are nearly everywhere; the width is not,
though a scatter written for 16, 32 and 64 would have a width to run
at on 95% of reports. And 64-bit integers, not subgroups, are the gap
that reaches every variation, unless a Vulkan version floor removes it
(sections 3.1 and 4.4). The limit of 128 MiB a storage binding (section
3.8) does not separate the variations: each form's largest buffer
passes it at 2048 × 2048 as allocated today, and neither does by
content.

**If "portable" includes "checkable on another driver", the most
portable variation is the per-tile form with an integer rule.** That is
a statement about features and oracles only. It rests on a probe, not a
renderer: retained rasters, frame tables on the GPU and clips are not
covered; more than 2,048 keys in a tile has no answer; its contended
atomic adds and its 16 KB shared-memory sort have no measurement off
Apple; and every speed figure for it (follow-up, section 9: on Paris
1.19 and 1.00 of the present pipeline's GPU time with today's rule,
0.87 and 0.72 under rule I, 0.57 and 0.53 in float) is from one Apple
GPU.

Reference points (sourced, for scale, not as a verdict): Vello's
compute renderer has moved to `research/` in its repository and is
called experimental; by its README it asks only for WebGPU's default
limits, with no mention of subgroups; its two most recent mobile
failures are about shared memory, not subgroups (2026-12-21 [R2],
[Q5], [AR2]). Skia Graphite has
compute switched off in its native Vulkan backend (2026-12-09 [G2]), so
it is not a precedent for a compute path renderer on Android.

### 4.2 Port before or after a coverage-rule change

- **Before (today's rule).** The oracle is the present spec and the
  present suite. The risk is porting the rule twice: by the inventory
  it lives in the rasterize kernels' walk and in composite's coverage,
  and a new rule replaces both.
- **After an integer rule.** One rule to port, and the rule can be
  written knowing what Vulkan lacks. Rule I as probed uses `mulhi` and
  has a 64-bit form with a different rounding for wide pieces that a
  spec would have to state (follow-up, section 7); on a driver without
  `shaderInt64` that form has to be two-word arithmetic or be excluded
  by cutting on the CPU. The risk of this order is only delay: the rule
  is the owner's call and is not made.
- **After a float rule.** The port has no exact oracle for coverage
  (section 5). This is the order with the most to lose.

What the evidence adds to the rule decision itself (synthesis): a rule
whose every path fits 32-bit operations would remove the one piece of
real 64-bit work that the per-tile form keeps.

### 4.3 Port before or after the per-tile decision

- **Before.** The port carries the piece sort, the reduce stage and the
  pool: the parts with the Vulkan-specific rework (width, contended min
  and max) and the parts the per-tile form deletes. If the per-tile
  form is then chosen, that work is discarded except for scaffolding.
  It would not inform the decision either, as long as it runs on macOS:
  the layer gives a width of 32 and 64-bit integers, so the sort's
  portability problem cannot show.
- **After.** A smaller feature set to port. But the per-tile form has
  no design, its per-frame tables are still on the CPU (10.8 and 14.3
  ms on Paris as probed; follow-up, section 7), and if a float rule is
  chosen meanwhile the exact oracle is gone before the port starts.
- **Across.** Some kernels are common to both forms by the inventory:
  the scan kernels (the probe uses them) and the blend, which in the
  probe is composite's integer blend (C). The Vulkan scaffolding
  (device, buffers, explicit ordering, deferred release, timing, a
  test harness) is common to everything. Work confined to those does
  not depend on the decision.

What Vulkan adds to the per-tile decision (synthesis, in D-103's
terms): the per-tile form's assumptions that are Apple's are the cost
of contended atomic adds and of shared memory, both unmeasured on a
mobile GPU; today's pipeline has those and adds the width of 32 and
64-bit keys.

### 4.4 What a Vulkan 1.4 floor would and would not guarantee

- **Would, by the version's own rules:** 256 invocations a group and
  compute timestamps [V2]; subgroup size control, core since 1.3 [V1].
- **Would in practice, not by rule:** 64-bit integers. They are on
  98.16% of entries at 1.4 and up [G1] and on all three devices read
  in detail [DR9, DR11]; what requires them is the Android 17 chipset
  profile [A3], not the version as far as the notes show.
- **Would not:** a width of 32 (the Pixel 9 reports Vulkan 1.4 and has
  16 only); more than 128 MiB a storage binding, or 64-bit atomics on
  shared memory (the Pixel 11 reports 1.4 and has neither); results
  that are right (section 5.4); or the cost of anything. It also leaves
  a tenth of today's entries, against three fifths at 1.3 [G1].

So the floor decides one piece of work, the 64-bit rework of section
3.1, and nothing else in this document: the sort's width, the binding
limit, explicit ordering and driver defects are the same at 1.3 and at
1.4. The evidence therefore does not pick a floor. A floor of 1.3 keeps
about six times the entries and makes the two-word rework necessary for a
fifth of them, at a cost nobody has measured (option 1 of section 8
would measure it on Metal). A floor of 1.4 avoids that rework and
little else.

## 5. Byte-equality as a port's oracle

### 5.1 What it buys

**Tests that become the port's tests** (C; the test tree was read for
this section, not by the gatherers):

- The sort crate's suite is plain Rust, builds on any host and takes
  any implementation of its `SorterUnderTest` trait. Every case
  compares the result key for key with a reference sort, checks the
  guard keys past the count, stability, indirect counts and rejected
  arguments. Deliberately faulty sorters show that the suite fails
  each fault by name.
- The test kit's conformance suite is the one every implementation
  must pass. The comparisons with `cpu` byte for byte (seeded frame
  sequences and the multi-app scenes at tile sizes 4, 8 and 16, whole
  frames and retained rasters with damage) take the renderer as a
  parameter, as the staged model's test file states them.
- The per-stage checks feed a GPU stage the staged model's input
  buffers and compare its output buffer with the model's. They are
  possible because every buffer of today's pipeline is deterministic:
  positions come from count, scan and write, not from append counters
  (C). A Vulkan stage could be checked alone the same way.

What is not reusable as it stands: the GPU harness runs each case in a
child process under Metal's debug layer and shader validation, gated by
a Metal-specific switch. A Vulkan harness is new work; the cases and
the oracles are not. Whether the stage checks take the backend as a
parameter was not examined.

**Integer kernels across drivers.** Integer results are expected to be
the same on every target given a kernel with no undefined behaviour
(gatherer's inference from the languages' rules; measured nowhere but
the sort below). The kernels' exactness rests on wrapping unsigned
arithmetic, truncating signed division, arithmetic right shift of
negative values and signed products proven not to overflow (C). The
rules that decide it by any route (gatherer's reasoning): signed
overflow is undefined in MSL, as naga's source comments say [L5];
shifts by the width or more and division by zero are undefined in
SPIR-V (memory); out-of-range indexing is undefined on Metal [L2];
order-dependent results of atomics are fixed by no language. The
SPIR-V counterparts of truncating division and arithmetic shift were
named from memory only.

The closest outside evidence is the radix sort of section 3.2, exact on
a Mali-G710, an Xclipse 940 and a desktop AMD part [X2]. The notes
looked for any project's claim of byte-identical compute output between
Metal and Vulkan and found none. A Spinext port would be producing that
evidence, not relying on it.

**A fault's owner** (synthesis). With an exact oracle a wrong byte on a
new driver is a fault to find, and a stage check names the kernel. That
matters because the notes hold reports of drivers computing wrongly
(5.3), and with a tolerance in place of equality a small driver fault
is indistinguishable from rounding.

### 5.2 What the per-tile form does to it

Even under an integer rule the per-tile form ranks records, list
entries and slots by the value an atomic add returns, so the order
within a slot and the lists' order are not repeatable; buffers can no
longer be compared byte for byte, only order-independent results can
(C). The probe's exact path gave today's pixels (0 differing on the
four scenes) and repeatable hashes with shuffled items (follow-up,
section 7). So the end-to-end oracle survives and the stage-by-stage
oracle weakens to results that do not depend on order, or to buffers
put in a canonical order first (synthesis).

### 5.3 What a float rule would cost on Vulkan

- On Metal alone the float path's hash already differs from run to
  run, because float sums follow the atomics' order (follow-up, section
  5). Its distance from the spec's value after the fill rule was at
  most 8 of 255 on the probe's scenes; that is a distance from the
  rule, not between devices.
- On Vulkan, 32-bit add, subtract and multiply must be correctly
  rounded [V3], but a compiler may contract or reassociate unless the
  operation is decorated `NoContraction` [V3]. Both macOS layers use
  Metal's fast math by default and turn it off per operation when asked
  [D5, MK3]. Division, square root and the transcendental functions
  have looser bounds (memory). The probe's float coverage kernel has
  two divisions and a `rint` (C). So matching floats is possible for a
  kernel of adds and multiplies with contraction off and is not
  promised beyond that (gatherer's inference). No Android driver's
  float behaviour was established.
- The cost in tests: coverage could be checked only against a
  tolerance, on every device separately; count, write and blend stay
  integer (C) and keep an exact check up to order.
- GPU flattening, as far as it is designed, would add floats whose
  rounding reaches the result through square roots (C: design/012 as
  kernel-needs reports it); the same limits apply more strongly.

### 5.4 Wrong compute results reported on drivers

All are single reports unless said otherwise; none was reproduced.

- **PowerVR.** Intermittent wrong compute results when buffer memory is
  reused between dispatches, on three PowerVR generations, with the
  same commands right on Mali, Adreno and the CPU; the reporter
  believes it a driver defect (2026-10-06 [P4]). Wrong bit-field
  results and a crash with subgroup reductions on an earlier driver
  (2026-07-17 [P2]). Spinext reuses scratch buffers between stages (C),
  so the first is a direct risk (gatherer's inference), and the Pixel
  11 and 11 Pro are PowerVR parts. A shipping renderer's own list of
  PowerVR exclusions is in section 3.9 [IM]; it concerns attachment
  reads, not compute.
- **Adreno.** Integer dot-product shaders give wrong results or aborts
  on 750, 830 and 840 as of 2026-12-22 [Q6]. Compute shaders fail to
  build when one struct type is both the element of a shared array and
  stored whole to a buffer, on 7xx (2026-09-28 [Q5]).
- **Mali.** The out-of-range shared-memory index of section 3.7 [AR2].
- **Apple, under both backends.** The Metal bugs of section 6.2.
- **This repository's own record** (C): a comment in the sorter's
  look-back kernel says plain atomic loads kept returning a stale value
  on M1 Max, which is why it reads by an atomic add of 0. The renderer
  does not run that kernel.

## 6. What a Vulkan-on-macOS result would and would not show

### 6.1 The state of the two layers

- **MoltenVK is deprecated.** Khronos announced it on 2026-11-25:
  best-effort community upkeep, no new Vulkan versions or extensions,
  still recommended for Intel Macs, iOS and macOS before 26 [K1, D3].
  Its current release is 1.4.2, dated 2026-07-20 [D1]; the last commit
  seen on `main` is 2026-10-13 [D2]; the SDK of 2026-12-15 makes it an
  optional package [K4]. It is not conformant [K1]. (The unreleased
  1.4.3 notes list four new extensions, against the announcement [D1].)
- **KosmicKrisp** is LunarG's Vulkan driver in Mesa, on Metal 4,
  compiling SPIR-V through NIR to MSL text [K1, MK1]. Vulkan 1.3
  conformance in October 2025 and 1.4 in September 2026 [K1]; the
  Khronos list has a 1.4 submission dated 2026-09-25 naming M1 through
  M5 and A18 Pro parts **on macOS 27** [K5]. It needs macOS 26 or later
  on Apple silicon [MK1, 2026-11-20]. It has been a core part of the
  macOS Vulkan SDK since the SDK of 2026-09-28 [K3]; an application
  bundles the driver and the loader itself [K6, 2026-10-15]. Commits
  were seen up to 2026-12-19 [MK5].
- On both, subgroups are 32 wide and cannot be pinned, `shaderInt64` is
  true and 64-bit atomics are absent (section 2).

### 6.2 This machine

This machine runs macOS 26.6 on an M1 Max. That meets KosmicKrisp's
stated requirement and is outside its conformance submission, which was
made on macOS 27. What the notes report for this combination:

- The driver's documentation says M1 and M2 on macOS 26 have
  considerably more trouble than others when new features are exposed
  [MK1].
- Workaround 19, macOS 26 and 27, M1 and M2 only, Apple's fix still
  awaited: under indirect dispatch, registers spilled to threadgroup
  memory read back as zero after the first few bytes [MK4].
- Workaround 3, macOS 15.4 until fixed in macOS 27: `simd_ballot`
  inside a conditional may return all active threads; the page suspects
  the vote functions too [MK4].
- Workaround 10 (macOS 26.4, an MSL miscompile in inclusive subgroup
  arithmetic, now off for M3 and later) and workaround 9 (macOS 26.4, a
  ballot in a loop's break path reconverges early) [MK4]. Workaround 18
  (stale reads after a memory barrier) is suspected on M3 and later and
  fixed in macOS 27 [MK4].

These are Apple's bugs, so they concern the Metal backend as much as a
layer (gatherer's inference). Read against the code (synthesis, from
two passages of the sorter's kernel file, nothing run): the sorter is
the only user of indirect dispatch, and its indirectly dispatched
kernels use shared memory; the count's ballot sits inside a conditional
(`count_add_digit`), the shape workaround 3 describes; the ranked
scatter's ballots are in a loop body, not under a conditional or in a
break path; no pipeline kernel uses inclusive subgroup arithmetic.
Whether any native kernel is affected on this machine is not
established. What each workaround costs in GPU time is not stated in
the notes.

### 6.3 What matching the Metal backend's GPU time would show

- That these kernels, expressed for Vulkan, translated to MSL by the
  layer and ordered by explicit barriers, lose no GPU time on this
  Apple GPU. That would be a new result: the notes found no published
  figure for a layer's cost alone, nor for a sort or a 2D renderer on
  either layer.
- For comparison, the one field measurement of both layers against
  Metal on compute (a language-model runtime, Apple M1 with 8 GB,
  KosmicKrisp 26.3.2 and MoltenVK 1.4.2, 2026-12-15 [B1]) has
  KosmicKrisp at 55% of Metal's throughput on the arithmetic-bound
  phase and 95.5% on the bandwidth-bound one, MoltenVK at 77% and 84%,
  after the author tuned shaders for each layer. It is whole-program
  throughput with different shaders on each side. Khronos and LunarG
  publish only relative gains with no workload named [K1, K2].
- With byte equality kept, that the translated kernels compute the
  same bytes: the first evidence for the claim of 5.1.
- That machine-translated MSL of these kernels can equal the
  hand-written kernels, which bears on section 7's single-source routes
  for that translator (synthesis).

### 6.4 What it would not show

- **Anything about Android's gaps.** The layer has a width of 32 and
  64-bit integers. A port that passes there has exercised neither
  problem of section 3.1 or 3.2.
- **Anything about a mobile GPU's costs.** The same Apple GPU runs the
  kernels either way. Shared memory as system memory on Mali, contended
  atomics, non-coherent or uncached CPU-visible memory and driver
  defects are all absent.
- **That the ordering is right.** See section 3.5.
- **CPU cost.** Excluded by the question; the layer adds translation
  and Metal's compile at pipeline creation (field reports of 1.3 to 1.5
  s for one heavy kernel on an M2 Pro and 25 to 100 s for another
  program's largest [B3, B4]; those kernels are not this renderer's).
- **Fuchsia.** Nothing public to compare with.

Two cautions on the measurement itself:

- *The clock.* Per-stage figures need timestamps, which on MoltenVK
  fall at encoder ends and on KosmicKrisp each cost a dispatch and a
  resolve (section 3.4). A whole-frame GPU time comparable with Metal's
  command-buffer time has no named counterpart in the notes.
- *The GPU's state* (synthesis, from the follow-up's section 1). On
  this GPU the same dispatches cost up to 2 times more after under 5 ms
  of idle. A layer's CPU overhead changes the gaps between submissions,
  so GPU time is not independent of it: a fair comparison has to hold
  the pacing equal (back to back, or warmed alike) on both sides.

## 7. Kernel source for two backends

| Route | Metal side | 64-bit integers | Subgroups | Atomics on Metal | Byte-identical integers | Maturity |
|---|---|---|---|---|---|---|
| Slang (v2026.24.2, 2026-12-18) | marked "experimental" [L1] | a supported type [L2] | the core library emits `simd_*` [L3]; the compatibility table says no [L2] | yes [L2]; 64-bit forms not for Metal [L3] | no statement found | a public subgroup sort is written in it, for Vulkan only [R1] |
| GLSL to SPIR-V, then SPIRV-Cross to MSL | the route MoltenVK uses | supported | supported [S1] | 32-bit only [S1] | no statement found | mature through MoltenVK [S1]; last commit seen 2026-12-04 |
| WGSL through naga (wgpu 31.0.1, 2026-12-05) | full output status [L4] | an extension, native targets only [R3] | supported [L5]; an optional feature in wgpu [R3] | 32-bit; 64-bit min and max only [L5] | helped by the language: integer overflow wraps [L7], and the Metal writer casts signed arithmetic to unsigned [L5] | nothing found beyond that status |
| Hand ports | the existing kernels, unchanged | as written | as written | as written | by tests only | the Metal side is what is measured today |

What each does to byte-identical integer results:

- **No route promises them.** Only WGSL defines the arithmetic in a way
  that helps, and its atomics have no explicit memory orders (memory),
  which the pipeline does not need (C). For Slang and SPIRV-Cross the
  notes found no statement, and Slang's documents contradict each other
  on Metal subgroup operations; its code is the better evidence, but
  nothing states what is tested (gatherer's inference).
- **Any single-source route rewrites the Metal kernels.** The MSL would
  be machine output, so the Metal backend's measured GPU time is at
  risk (gatherer's inference for SPIRV-Cross; the same holds for the
  others). The kernels use forms with no direct counterpart: device
  pointers as arguments, one walk as a template, 8-bit and 16-bit
  types, `as_type` (C).
- **Hand ports keep the Metal kernels and their times** and leave two
  sources to keep in step. The byte-equality suite is the tool that
  holds two hand ports together (synthesis), which ties this choice to
  section 5.
- A Vulkan build on macOS already passes through one translator
  (KosmicKrisp's NIR to MSL, or SPIRV-Cross under MoltenVK), so its GPU
  time is a measurement of that translator's MSL against the
  hand-written kernels (synthesis, section 6.3).

No pick: the evidence is documents and source, with no trial of any
kernel through any route. What would decide it is one kernel taken
through the candidate routes, with the bytes checked and the generated
MSL's GPU time compared with the hand-written kernel's.

## 8. Staged options, smallest first

Options, not a plan. Every one needs a design the owner approves before
any code (D-1), and every download (an SDK, a driver, a toolchain) needs
his permission. A Vulkan binding for Rust and a SPIR-V compiler would be
new dependencies; neither was surveyed here.

**(0) No code: the decision and the checks of section 9.2.** Proves
nothing; settles what the port must do without. The fleet figures are
in hand (sections 3.1 and 3.2), so the first item is the owner's
answer on which Android devices or which Vulkan version floor counts.
Needs no download. A split of any figure by GPU vendor would still
need a person reading device lists, since the database's summary pages
offer none.

**(1) Doing without, on Metal.** The replacements of section 3 that
need no Vulkan (keys as two words in a stage, the sorter's width as a
parameter, the dependencies between dispatches written down), built on
the present backend and judged by the present suite and timing harness.
Would prove: the cost of each on this GPU, with the bytes unchanged.
Needs: no download. Leaves unknown: everything about Vulkan and about
other GPUs; a width other than 32 cannot be run on this machine.

**(a) The sort crate alone on Vulkan.** It holds the subgroup-dependent
code and has its own suite that any sorter can be put through. Would
prove: that ballot ranking, 10 KB of shared memory in groups of 256,
indirect dispatch and explicit barriers between passes survive the
layer with exact results; the sorter's GPU time against its Metal times
at the same sizes; how the timestamps behave. On this machine it lands
on the two Metal bugs of section 6.2 that involve ballot and indirect
dispatch, which is information either way. Running the subgroup-free
path beside it gives the cost of doing without on the layer. Needs: the
macOS Vulkan SDK with KosmicKrisp (current: the SDK of 2026-12-15
[K4]), a binding, a compiler, a kernel-source choice for one file.
Leaves unknown: every other width (KosmicKrisp has only 32, MoltenVK
cannot pin; whether a software Vulkan implementation offers others was
not looked up), 64-bit keys on a driver without them, the renderer's
ordering. If the per-tile form is later chosen, the sorter itself does
not ship; the scaffolding and the layer's measurements carry over.

**(b) One renderer kernel chain.** For instance segment and composite
(no shared memory, no essential atomics, keys as the only 64-bit data
once n3 is in; its blend is what the per-tile probe reuses), or the
scan kernels with place. Would prove: the per-stage oracle working for
a Vulkan stage, keys in the chosen form, ordering inside a chain, a
non-sort stage's GPU time against Metal's. Needs: as (a), and the
buffer and ordering part of a backend design. Leaves unknown: the sort,
the walk and its 64-bit fallback, contended atomics, the pool,
read-back, two frames in flight.

**(c) The full pipeline on Vulkan-on-macOS.** Would prove: the
conformance suite passing on a second backend, and the whole-frame
comparison of section 6.3. Needs: a full backend design (kernel source,
ordering, lifetime, memory, timing), and a decision on which pipeline,
since the piece sort, reduce and pool are what the per-tile form
deletes. Leaves unknown: everything in section 6.4.

**(d) Any of (a) to (c) on an Android device.** The first step that
says anything about Android. Would prove what the layer cannot: a real
width, a real driver, real memory. It waits for a device: this
project can measure no Android device now. The three devices read in
detail say what such a run would meet: a Pixel 9 would force a width
of 16 on the sort; a Pixel 11 would allow its 32 and would bring the
128 MiB binding limit and the PowerVR reports of section 5.4. The
check script's Android clippy stage already holds the Spinext crates
to building for `aarch64-linux-android` (D-103); nothing has run
there.

## 9. Not established, and what to check first

### 9.1 Not established

About the targets:

- `shaderInt64` on Adreno 8xx with Qualcomm's driver, and on Arm's and
  Imagination's drivers other than the three devices read in detail.
- Anything measured on an Android device: every Android fact here is
  what a driver advertises or what someone else reported.
- The storage binding limit over the database (only two devices' values
  were read), and on the two macOS layers.
- Why Impeller distrusts PowerVR's attachment reads, and whether the
  tile-image extension or local read shares the trouble.
- `shaderInt64` and subgroup widths by GPU vendor or family. No summary
  page of the public device database offers such a split or a vendor
  filter, and it was not approximated from device lists. So how much
  of the missing fifth at Vulkan 1.3 is Qualcomm's is not known.
- Shares of devices in use, as against reports submitted.
- Whether a width can be pinned on every Mali and PowerVR part (it can
  on the Pixel 9 and the Pixel 11, and on 99.3% of reports of whatever
  vendor); exactness of any subgroup sort at 128, which the database's
  minimums suggest never has to be run.
- Qualcomm's compute guidance (the page returned only its title) and
  any Samsung document on Xclipse compute.
- Fuchsia: any required compute feature beyond a conformant Vulkan 1.1
  or 1.2. (`plan/background.md` expects a Fuchsia port of the scene
  graph to use Forma behind the renderer abstraction; OQ-38 names
  Fuchsia as a Vulkan port's destination. Which Fuchsia products that
  means is not something public documents answer.)
- `mulhi`'s Vulkan counterpart and its support (named from memory
  only), and the SPIR-V rules for truncating signed division and
  arithmetic shift.

About the layers and this machine:

- The layer's cost alone (the same kernels on each side), for any
  workload.
- Whether KosmicKrisp can separate timestamps of consecutive dispatches
  in one encoder, and what the open fix for their cost became.
- Whether the Metal bugs of section 6.2 affect the native kernels on
  macOS 26.6 with an M1 Max, and what the driver's workarounds cost.
- Whether a MoltenVK crash report on macOS 26 (title only read) is
  fixed.
- Two articles on KosmicKrisp's performance refused automated fetching
  and were not pursued.

About the code (kernel-needs, section 6):

- The cost of every replacement judged O; only the sorter's paths were
  measured, at blocks of 256 and not in a frame.
- The language version and math mode Metal's default options select.
- Whether segments take the 64-bit walk in scenes other than Tiger and
  Paris; a proof that place's guards fit 32 bits.
- Per-thread stack limits (composite keeps about 430 bytes a thread).
- The per-tile form on clips, on its 64-bit paths and past 2,048 keys
  in a tile.
- What the barriers a port must insert would cost.
- Whether the records' capacity is rounded up, how the pool's capacity
  grows past 2^24 entries, and any buffer's size above 2048 × 2048
  (section 3.8's estimates rest on these).

### 9.2 What to check first, if the owner wants to go on

1. **Which Android devices, or which Vulkan version floor, count.** The
   owner's decision, and it changes the answer more than any
   measurement on macOS can. With a floor of Vulkan 1.4, or with only
   chipsets launching on Android 17 [A3], 64-bit integers are there
   (98.16% of entries at 1.4 and up) and section 3.1's rework is not
   needed; that is a tenth of today's entries. With a floor of 1.3,
   three fifths of the entries qualify and about a fifth of those lack
   64-bit integers. With no floor, nearly half do [G1]. Whether the
   subgroup picture moves with the floor is not known: widths by
   Vulkan version were not read. Over all versions the operations and
   size control are nearly universal and a width of 32 is available in
   a tenth of reports. What a floor of 1.4 does and does not settle is
   in section 4.4.
2. **A split by vendor, if the decision turns on one.** The fleet
   figures above needed no person: the database's summary pages were
   read on the owner's behalf (its `robots.txt` disallows automated
   reading; eighteen page loads in all, each listed in the notes), and
   three devices' reports were read the same way. What the summary
   pages cannot give is `shaderInt64` or widths by GPU vendor or driver
   generation: no summary page has a vendor filter. That needs a person
   going through device lists, or more single reports of the devices
   that matter, as for the Pixel 9 and the Pixel 11.
3. **The Metal bugs against the native kernels.** Reading the driver's
   workaround page (entries 3 and 19) against the sorter's count and
   its indirectly dispatched kernels needs no download and concerns the
   Metal backend today.
4. **The SPIR-V rules the exactness rests on** (signed division, shifts,
   wrapping, extended multiply), from the specification. A reading
   task.
5. **What the SDK installs** (size, contents, licence, how the driver
   and loader are bundled), before asking for the download.
6. **The per-tile decision's timing**, since options (a) and (c) carry
   code that decision may delete (section 4.3).
7. **Buffer sizes against 128 MiB**, in whichever design comes next:
   the limit is the least Vulkan allows (memory) and is the Pixel 11's
   value, so a buffer that grows with the surface needs a stated answer
   (section 3.8). No Vulkan is needed to settle it.

## Sources cited

Labels are target-support.md's; all were read on 2026-12-22, raw unless
that file marks them a search summary. Dates are the source's own where
it has one. Files named `main` or `trunk` are that day's copy.

- K1: Khronos blog, "From portability to conformance: a new chapter for
  layered Vulkan on Apple" (2026-11-25)
- K2, K3, K4: LunarG, Vulkan SDK releases 1.4.357.0 (2026-07-28),
  1.4.363.0 (2026-09-28), 1.4.370.0 (2026-12-15)
- K5: Khronos list of conformant Vulkan products (undated page;
  submission dates as given)
- K6: LunarG, "The state of Vulkan on Apple" (2026-10-15)
- V1, V2, V3: Vulkan-Docs `main`: features, limits, SPIR-V environment
- V4: glslang `Test/spv.atomic.comp`
- D1 to D6: MoltenVK `main`: release notes; commit feed (2026-10-13);
  README and user guide; `MVKDevice.mm`; configuration parameters;
  `MVKCommandBuffer.mm`
- S1: SPIRV-Cross `spirv_msl.cpp`, `main` (last commit 2026-12-04)
- MK1 to MK6: Mesa `main`, KosmicKrisp: driver documentation
  (2026-11-20); `kk_physical_device.c` (2026-11-23); `nir_to_msl.c`;
  workarounds page; commit list (2026-12-19); `kk_query_pool.c`
- M2, M3, M4, M5: Mesa `main`: the Adreno, Mali and PowerVR Vulkan
  drivers' device files, and the Mali compiler header
- A1 to A4: Khronos Vulkan-Profiles `main`: Android 15, 16 and 17
  chipset requirement files, and the Android 2025 profile
- A5: Vulkanised 2026, "Vulkan on Android" slides, page 10 (February
  2026)
- A6: Android developer guide to the Android Vulkan profile (updated
  2026-03-06)
- G1: vulkan.gpuinfo.org summary pages, Android, recent entries
  (2026-12-22): the six pages of the first pass and the twelve loads
  listed in the notes' section "Device database, read on the owner's
  behalf"
- G2: Skia `VulkanCaps.cpp`, `main` (2026-12-09)
- Q1: Link-248/asterwake pull 10 (2026-12-07). Q2: arkeyan-forge/forge
  issue 462 (2026-12-09). Q3: a device dump of an Adreno 8cx Gen 3
  laptop part (driver built 2023). Q4: tiann/iDroid issue 2778
  (2026-12-17). Q5: linebender/vello issue 1957 (2026-09-28). Q6:
  leehack/llamadart-native issue 244 (2026-12-22)
- AR1: Arm GPU Best Practices Developer Guide 101897, revision 3.4
  (2025-01-31). AR2: linebender/vello issue 1816 (2026-08-13)
- X1: alpersamur3/asoft-ios-android issue 22 (2026-11-12). X2:
  ucsc-redwood/better-together pull 20 (2026-10-14)
- P1: Pathansan/pixel10-tensor-g5-powervr-dxt-guide, hardware and
  driver profile (last commit 2026-12-18). P2, P4: Imagination forum
  topics 4291 (2026-07-17) and 4303 (2026-10-06)
- DR9: vulkan.gpuinfo.org device report 51222, Pixel 9 (Mali-G715),
  Arm driver r54p3, Vulkan 1.4.343, Android 17 (submitted 2026-08-22)
- DR11: vulkan.gpuinfo.org device reports 51646, Pixel 11 (submitted
  2026-09-09, driver 25.3, Vulkan 1.4.317) and 54199, Pixel 11 Pro
  (2026-12-14, driver 26.1, Vulkan 1.4.344), both PowerVR
  CXTP-48-1536; the two agree on every row used here
- IM: Flutter engine source, Impeller's Vulkan backend:
  `workarounds_vk.cc` (the `powervr_gpu` branch), `capabilities_vk.cc`
  and `driver_info_vk.cc` (`IsKnownBadDriver`); the notes give no
  revision or date
- F1, F2: Fuchsia's Magma porting guide and RFC-0198
- R1, R4: jaesung-cs/vulkan_radix_sort README (2026-11-23) and issue 25
- R2: linebender/vello README and `research/` READMEs (2026-12-21)
- R3: wgpu `wgpu-types/src/features.rs`, `trunk`
- R6: b0nes164/GPUSorting README
- L1, L2, L3: Slang README, target compatibility page, core library
- L4, L5: naga README and its Metal writer. L7: the WGSL specification
- B1: KyaniteLabs/SandRunes pull 45 (2026-12-15). B2: athei/mach9 issue
  117 (2026-11-13). B3: Broyojo/hadron pull 104 (2026-10-21). B4:
  scarletnx/mesa issue 23 (2026-11-28)
