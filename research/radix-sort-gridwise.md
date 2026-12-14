# Findings: Gridwise's sort and the Decoupled Fallback artifact, against our look-back path

Status: Findings · Date: 2026-12-13
Question: what Gridwise's sort and the Decoupled Fallback paper's code do
that our look-back path lacks, and which differences could explain the
gap between our pass rate and theirs.
Related: [radix-sort-survey.md](radix-sort-survey.md) (where both
sources were first found), [../spinext/reports/sort.md](../spinext/reports/sort.md)
(our measurements), [../design/004-spinext-sort.md](../design/004-spinext-sort.md)
(the clean-room rule this note is written for).

## Conventions

Marks on each claim:

- **[src]**: read in the source code, with the file and, where useful,
  the function or kernel name. Names are citations only.
- **[doc]**: read in the project's documentation or in the paper's text.
- **[I]**: inferred by the researcher (arithmetic on cited figures, or
  judgement). Estimates of how much a difference could explain are all
  [I].

This note holds no code and no pseudo-code. It describes what the two
sources do in prose, tables and arithmetic.

Terms, defined once here:

- **Tile** (Gridwise) or **block** (ours): the contiguous run of keys one
  threadgroup sorts locally in a pass.
- **Workgroup** (WGSL) is Metal's **threadgroup**; **subgroup** (WGSL) is
  Metal's **SIMD-group**, 32 lanes on Apple GPUs.
- **Status row**: the 256 words, one per digit value, that a tile posts
  for others to read during a pass. Gridwise calls the array of rows
  `passHist`; the paper calls its one-value-per-tile array the
  **spine**.
- **Aggregate** (Gridwise: "reduction"): a status word holding only the
  tile's own count. **Inclusive**: a status word holding the count over
  this tile and every earlier one. **Not ready**: nothing posted yet.
- **Look-back** (or **walk**): reading earlier tiles' status rows, newest
  first, summing aggregates until an inclusive word is met.
- **Visit**: one step of a walk, reading one earlier tile's row.
- **Fallback**: after a bounded number of re-reads of a not-ready word,
  the waiting threadgroup counts the stalled tile's keys itself.
- **Staging** (or **staged scatter**): writing a tile's keys into
  threadgroup memory at their local sorted positions, then writing them
  to device memory in that local order, so that consecutive threads
  write consecutive addresses.
- **Coalesced**: the stores of one SIMD-group instruction fall in few
  contiguous memory segments.
- **Pass**: one digit's scatter over all keys. **P**: number of passes
  (8 for our uniform case). **n**: number of keys (2²⁴ throughout).
- **Copy bound**: a kernel that copies one buffer to another, its rate
  counted as bytes read plus bytes written per second.
- **Forward progress**: a guarantee that a threadgroup that has started
  keeps being scheduled. Metal gives none between threadgroups.

## Sources and commits

| Source | URL | Commit read (shallow clone) | Commit date | Licence |
|---|---|---|---|---|
| Gridwise | https://github.com/gridwise-webgpu/gridwise | `e68ed80f76a09214c09bc6343f35dd0b45306461` | 2026-11-10 | Apache License 2.0 (`LICENSE.txt`) |
| Decoupled Fallback paper artifact | https://github.com/b0nes164/Decoupled-Fallback-Paper | `02958924d29b91be0657363608d9c94059680dc4` | 2026-03-28 | MIT for the artifact (`LICENSE`, Thomas Smith); the same file carries a Creative Commons Attribution 4.0 licence, which reads as covering the paper text [I from the file's layout] |

Both URLs come from the survey's implementation table and its Decoupled
Fallback section. Nothing was built, run or installed. Files read:

- Gridwise: `docs/sort.md`, `docs/scan-and-reduce.md`, `docs/multisplit.md`,
  `docs/suffix-array.md` (sort-related paragraphs), `src/onesweep.mjs`
  (kernels `global_hist`, `onesweep_scan`, `onesweep_pass`, and the
  functions `wlmsWGSL`, `finalizeRuntimeParameters`, `passWorkgroupBytes`,
  `compute`, the getter `bytesTransferred`), `src/wgslFunctions.mjs`
  (`subgroupDigitMatch`), `src/scandldf.mjs` (look-back and fallback
  parts), `misc/onesweep_probe.mjs`, `misc/device_rates.mjs`.
- Paper artifact: `README.md`, `LICENSE`, `artifact/Dawn/Shaders/csdldf.wgsl`,
  and the paper's own source `paper.tex` and `appendix.tex` (results
  table, statistics, limits, future work).

**The paper's artifact contains no sort.** It is a prefix scan of 32-bit
values (WGSL under Dawn, and CUDA) [src, file list; doc, paper "Future
Work" says whether the technique maps well to sorting is "unclear"]. All
sort-specific findings below therefore come from Gridwise. The artifact
is used for the look-back and fallback mechanics and for the paper's
Apple measurements.

The Gridwise docs mention an ablation build of the sort on a branch
named `onesweep-instruments` [doc, `docs/sort.md`]. Only the default
branch was cloned, as the brief allows; the ablation code was not read.

## 1. How their figures are counted, and the like-for-like comparison

### What the 29% and the GB/s figures are

From `misc/onesweep_probe.mjs` [src] and `docs/sort.md` [doc]:

- **Per pass, not per sort.** The time is the GPU timestamp time of the
  `onesweep_pass` kernels, averaged over the P passes of one sort, then
  the median of 5 sorts after a 1 s warm-up. The histogram and scan
  kernels are not in it.
- **Bytes per key per pass** = 2 × (key bytes + payload bytes): one read
  and one write of the key and of the payload. For 64-bit keys with a
  32-bit payload that is 2 × (8 + 4) = **24 bytes per key**. Status rows
  and fallback reads are not counted.
- **Key plus value.** The M1 Max 64-bit figure is for key-value sorts
  (a 4-byte payload). There is no 64-bit keys-only figure for the M1
  Max in the docs or the probe's recorded findings.
- **Size and keys.** n = 2²⁴, keys from a hash generator filling every
  32-bit word, so uniform on all 64 bits, 8 passes. Through Dawn in
  Node on an M1 Max.
- **Copy kernel**: each thread copies 16 bytes, over buffers of up to
  256 MiB (clamped to the device's storage-binding limit), GPU-timed, counted as 2 × bytes / time
  (`copyBandwidth` in `misc/device_rates.mjs`) [src]. Reported as 360 to
  370 GB/s on the M1 Max [doc].
- **The result**: tile size of 12 keys per thread (the default) was the
  fastest valid one tried (8, 10, 12, 14, 16), "about 100 GB/s (29% of
  copy)" [doc]. 29% of 360 to 370 is 104 to 107 GB/s, so "about 100"
  is rounded down [I].
- Also on the M1 Max, **32-bit keys only**: 2.6 ms per pass at the
  default 15 keys per thread, 1.8 ms at 11 [doc].
- A separate whole-sort count exists: the getter `bytesTransferred` and
  `sortBytesPerElement` count the histogram's one read of each key plus
  every pass's reads and writes, 8 + 2 × 12 × 8 = 200 bytes per key for
  a 64-bit key-value sort of 8 passes [src]. No whole-sort M1 Max time is
  given in the docs.

### Their result restated in our terms [I]

| | Gridwise, 64-bit key + 32-bit value | Gridwise, 32-bit keys only | Ours, look-back, blocks of 2048, 64-bit keys only |
|---|---|---|---|
| Bytes per key per pass (keys and payload only) | 24 | 8 | 16 |
| Time per pass at 2²⁴ | 3.8 to 4.0 ms (402.7 MB at 100 to 107 GB/s) | 1.8 ms (best tile) to 2.6 ms (default) | about 3.9 ms (see below) |
| GB/s per pass by that count | 100 to 107 | 52 to 75 | about 68 |
| Fraction of their own copy bound | 27% to 29% (of 365) | 14% to 20% (of 365) | about 18% (of 385) |
| Keys per second per pass | 4.2 to 4.4 G | 6.5 to 9.3 G | about 4.3 G |
| Pass at copy bound | 1.10 ms (at 365 GB/s) | 0.37 ms | 0.70 ms (at 385 GB/s) |

How our per-pass figure was formed [I]: our best whole sort is 32.7 ms
(sort-7 run 2, lo 0, uniform keys, blocks of 2048). The histogram
dispatch took 1.11 to 1.30 ms at 2²⁴ in sort-6 (its Table 8; init and
offsets are single small dispatches). (32.7 − 1.2) / 8 ≈ 3.9 ms per
pass, and 2²⁴ × 16 bytes / 3.9 ms ≈ 68 GB/s. Our status words add about
34 bytes per key per sort at this block size (sort-7 table), about 4.3
per pass; counting them would raise our figure to about 86 GB/s, 22% of
copy. Gridwise does not count theirs.

A Gridwise 64-bit key-value sort of 2²⁴ keys would take about 8 × 3.8
to 4.0 = 30 to 32 ms in its passes, plus its histogram, scan and the
clearing of its status array [I; no measured whole-sort time]. That is
about the same wall time as our 32.7 ms keys-only sort.

### How like-for-like this is [I]

Alike: the same GPU model (the core count of Gridwise's machine is not
stated; the paper's M1 Max has 32 cores), the same n, the same uniform
64-bit keys, 8 passes of 8 bits, both copy bounds counted read plus
write on buffers too large for the caches (theirs 256 MiB, ours 128
MiB), both excluding status traffic from the byte count.

Unlike:

- **The payload.** Their 24 bytes include a 4-byte payload read and a
  4-byte scattered payload write, plus a second staging round through
  threadgroup memory. A payload adds bytes more cheaply than it adds
  work per key: the per-key work (loading, ranking, look-back) is paid
  once whether or not a payload rides along. So a key-value pass scores
  a higher fraction of copy than a keys-only pass doing the same per-key
  work. Their own 32-bit keys-only passes reach only 14% to 20% of copy,
  no better than our 18%.
- **Per kernel against per command buffer.** Their pass time excludes
  everything but the pass kernel; ours is a whole-sort command buffer
  less an estimated 1.2 ms.
- **Compiler path.** Their WGSL goes through Dawn's translator to Metal
  Shading Language; ours is written in Metal Shading Language directly.
- **Buffer storage mode.** Ours are shared buffers; what Dawn uses was
  not established. Our own copy bound on shared buffers reached 385
  GB/s, so this does not appear to limit streaming.

A like-for-like target would be a Gridwise 64-bit **keys-only** pass on
the M1 Max, which nobody has published. It lies between two bounds: if
its time scaled with bytes, 16/24 of 3.8 to 4.0 ms = 2.5 to 2.7 ms; if
the payload cost nothing, 3.8 to 4.0 ms. Our 3.9 ms is therefore between
equal to theirs and about 1.5 times theirs. Judging from where their
time goes on the V100 (below), most likely 1.1 to 1.4 times [I].

The 29%-against-18% comparison overstates the gap: in keys per second
per pass, our keys-only pass and their key-value pass are about equal.
What would reaching their 29% mean for us? 268 MB per pass at 0.29 ×
385 = 112 GB/s is 2.4 ms per pass, about 1.5 ms per pass (12 ms per
sort) below today. That is a target their own keys-only passes do not
show they reach on this GPU.

## 2. Structure of their sort

### Dispatches per sort [src, `compute` in `src/onesweep.mjs`]

1. A buffer clear of the histogram and of the whole status array (all
   passes' rows), each sort.
2. `global_hist`: one read of the keys builds the histograms of every
   digit place at once.
3. `onesweep_scan`: one workgroup per pass (8 for 64-bit keys), 256
   threads each, turns each pass's 256 digit totals into exclusive
   prefixes (the global digit offsets).
4. `onesweep_pass` × P: one dispatch per digit. Keys and payloads
   ping-pong between two buffer pairs.

So 2 + P dispatches plus clears, the same shape as our look-back path
(init, histogram, offsets, then one scatter per pass).

### The histogram [src, `global_hist`]

- Workgroups of 128 threads, each thread 30 keys, so 3840 keys per
  workgroup.
- Two private copies of all P × 256 counters in workgroup memory, one per
  64 threads, to cut atomic contention; each key adds 1 to one counter
  per digit place with a workgroup atomic (8 atomics per 64-bit key).
- At the end the two copies are summed and added into the global
  histogram with device atomics.

### Global offsets [src, `onesweep_scan`]

Each pass's exclusive prefix over its 256 digit totals is written,
tagged inclusive, as row 0 of that pass's segment of the status array.
Tile 0's predecessor is therefore this row: the global digit offsets
enter the chained scan as if they were an earlier tile's inclusive
totals, so tile 0 needs no special case and every inclusive value is
already a global output position for the digit [src, layout comment in
`compute`; doc, `docs/sort.md`]. Our path adds the global offsets
separately after the walk [our `lb_scatter`]; the arithmetic is the same
[I].

### What one tile owns [src, `onesweep_pass`, `finalizeRuntimeParameters`; doc]

- 256 threads (equal to the radix). Each thread owns 12 keys for 64-bit
  keys (15 for 32-bit), so a tile is **3072 keys** for 64-bit keys,
  24 KB of keys.
- Tiles are handed out in start order through an atomic counter per
  pass, as ours are.
- **Subgroup-blocked load.** SIMD-group s takes one contiguous range of
  32 × 12 keys; lane l takes positions l, l + 32, l + 64, and so on
  within it. Every load instruction is 32 consecutive keys, and all of
  SIMD-group s's keys precede all of SIMD-group s + 1's [src].
- Keys are held in registers through ranking.
- Threadgroup memory: one array of 3072 × 2 words for the keys (it first
  holds the per-SIMD-group histograms, later the staged keys), 256 words
  for the tile's digit offsets, 256 for a fallback histogram and a few
  scalars: about 26 KB for 64-bit keys (`passWorkgroupBytes`) [src].

### Ranking inside a tile [src, `wlmsWGSL`, `subgroupDigitMatch`, `onesweep_pass`]

Gridwise calls it warp-level multisplit (**WLMS**):

1. For each of the thread's keys in turn, the SIMD-group finds the lanes
   that share this key's digit with one ballot per digit bit (8 ballots),
   giving each lane its rank among equal digits below it and the highest
   lane with its digit.
2. That highest lane adds the group's size to **this SIMD-group's own
   256-entry histogram** in threadgroup memory and gets back the count
   before the add; the count is shuffled to the other lanes of the group.
   A lane's local rank within its SIMD-group's keys is then that count
   plus its rank in the ballot. One threadgroup barrier per key round.
3. After all 12 rounds: for each digit, one thread runs down the eight
   SIMD-group histograms, turning them into exclusive prefixes over
   SIMD-groups and getting the tile's total for the digit.
4. The tile's 256 totals are posted to the status array as aggregates
   (see section 3) and then scanned over digits (one SIMD-group scan
   plus a small spine) to give each digit's start within the tile.
5. Each key's local position = its digit's start in the tile + its
   SIMD-group's prefix for the digit + its rank within its SIMD-group.

The point of the subgroup-blocked layout [I]: since every key of
SIMD-group s precedes every key of s + 1 in the input, one cross-SIMD-group
prefix per tile suffices, taken once after all rounds. Stability follows
from the order of rounds within a SIMD-group and of lanes within a round.

### Staging and write-out [src, `onesweep_pass`; doc]

- Before the look-back, every key is written into the threadgroup key
  array at its local sorted position. Registers holding keys are free
  during the walk [I from the order of steps].
- After the walk, each digit's slot holds the digit's global start for
  this tile minus its local start in the tile, so a key's destination is
  that value plus its local position.
- Thread t then writes local positions t, t + 256, t + 512, and so on.
  Consecutive threads write consecutive local positions, which within a
  digit's run are consecutive global addresses.
- For key-value sorts, the payloads then make a second trip: read from
  device memory, written into the same threadgroup array at the same
  local positions after a barrier, then written out the same way.
- Both the source and the docs describe staging as a large gain in
  the throughput of the global scatter, through coalescing [src, doc].
  Neither gives an M1 Max measurement with and without it.

## 3. The look-back

[src, `onesweep_pass`, the block after staging; doc, `docs/sort.md`]

- **A status entry** is one 32-bit word per digit per tile: 2 high bits
  of state (not ready, aggregate, inclusive, ordered so that a later
  state is a larger number) and 30 bits of count. A row is 256 words
  (1 KB). Each pass has its own segment of rows, one per tile plus the
  global row; segments are not reused across passes and the whole array
  is cleared before each sort. At 2²⁴ 64-bit keys that is 5462 tiles ×
  8 passes × 1 KB ≈ 44.7 MB [I from `finalizeRuntimeParameters`].
  Nothing more compact than a word per digit.
- **When a tile posts its aggregates.** Right after ranking, before the
  scan over digits, staging and the walk, with a plain atomic store
  [src]. Ours posts after ranking too in the default order, and before
  ranking in our order 2 [our `lb_scatter`]. The last tile posts
  nothing, since no tile reads it [src].
- **Digits in parallel.** Thread d (of the 256) owns digit d. All
  threads step to the same predecessor row in lockstep; every step ends
  with a threadgroup barrier and a uniform read of a shared flag [src].
  This is what ours does.
- **Plain atomic loads.** A status word is read with WGSL's relaxed
  atomic load, re-read up to **4 times** while it shows not ready
  (`MAX_SPIN_COUNT`) [src]. No read-modify-write, no fence, no other
  trick to see a fresher value [src]. What Dawn emits for this load in
  Metal Shading Language was not established (Dawn's source was out of
  scope); whether their re-reads suffer the staleness ours did with
  `atomic_load_explicit` is not known [I].
- **When a digit resolves.** As soon as digit d's thread meets an
  inclusive word, it adds it and **posts its own inclusive word for
  digit d at once**, by an atomic add that both adds the running sum and
  advances the state from aggregate to inclusive [src]. Other digits keep
  walking. Ours posts all 256 inclusive words after the whole walk ends
  [our `lb_scatter`].
- **How far a walk goes.** Until every digit has met an inclusive word.
  Nothing bounds it but the tile's index; there is no maximum look-back
  distance [src]. Gridwise reports no walk length for the sort. The
  paper's scan on the M1 Max walked 10.7 tiles on average (tiles of 4096
  32-bit values, 2²⁵ values) and states walks stay "typically under 10%"
  of the number of tiles resident [doc, `paper.tex` results table and
  statistics]. Ours walks 5.1 to 5.2 rows at blocks of 2048 [our report].
  The walk is bounded in practice by how many earlier tiles are resident
  and have not yet posted inclusive totals, which grows with occupancy
  (threadgroups resident per core) [I].

**The paper's scan differs** [src, `csdldf.wgsl`]: one value per tile,
split into two 16-bit halves in two words, each with its own state bits;
the look-back runs in one SIMD-group with no threadgroup barrier per
visit, only when it falls back. It contains an unbounded wait: once one
half shows inclusive, it re-reads until the other half does, which is
safe only if the two halves are written together.
This needs no counterpart in ours, whose counts fit one word, and must
not be copied: it is a wait on another threadgroup [I].

## 4. The fallback

[src, `onesweep_pass`; doc]

- **Trigger.** Any digit's thread still sees not ready after 4 re-reads.
  One flag per SIMD-group is raised and, after the barrier, the whole
  threadgroup falls back [src; doc].
- **What it recomputes.** The whole threadgroup reads the stalled tile's
  keys from the pass's input buffer (unchanged during the pass) and
  counts their digits with one threadgroup atomic per key, giving all 256
  counts [src].
- **Published.** Yes: each count is posted with an atomic maximum as an
  aggregate on the stalled tile's word, so a later state is never
  overwritten, and the old value comes back. If the old value was
  already inclusive, that digit uses it and resolves; otherwise it adds
  the computed count and the walk moves to the next earlier row [src].
  Digits whose words were ready also use the recomputed count, which
  equals the posted one [src; I for the equality].
- **How often.** On a V100, 4% to 6% of tiles, and raising the spin limit
  did not help [doc]. No M1 Max fallback rate is given for the sort. The
  paper's scan on the M1 Max: 1046 fallbacks started per run of 8192
  tiles (about 13%), of which 4.8 succeeded in inserting a value (an
  upper bound on true stalls), and 0.75 spins per workgroup on average
  [doc, `paper.tex` results table].
- Ours does the same, with 16 re-reads, and since we post counts before
  ranking it falls back on 0.011 block-passes or fewer at blocks of 2048
  [our report]. Fallbacks are not a source of the gap at 2048 [I].

## 5. The histogram and global offsets

All digit places in one read up front, then one small scan dispatch for
all passes; nothing per pass [src; section 2]. Ours is the same in
outline: one read for all passes (tiles of 8192, one histogram copy, a
shortcut when a SIMD-group's lanes share a digit) and one dispatch whose
thread q scans pass q's 256 totals serially [our `lb_histogram`,
`lb_offsets`]. Ours takes 1.1 to 1.3 ms against a read bound of 0.36 ms
at 2²⁴, about 0.8 ms of a 32.7 ms sort [our report; I]. Gridwise's
version privatises two copies per workgroup; it may be faster, but this
stage is under 3% of our sort [I].

## 6. Anything that reduces status traffic or shortens walks

Neither source uses a second-level reduction, a hierarchy of chained
scans, a split of a pass into a reduce dispatch and a scatter dispatch,
or fewer than 8 bits per pass [src; doc]. Gridwise has "never tested" a
digit other than 8 bits [doc]. The only measures found:

- **Larger tiles**: 3072 keys for 64-bit keys, the fastest of the
  tiles tried that fit (2048, 2560, 3072, 3584, 4096) on the M1 Max; on
  the V100, 2048 to 3072 tie and larger ones are slower [doc]. Status bytes per key fall with tile size.
- **Posting aggregates early** (after ranking, before the local scan,
  staging and walk) [src].
- **Posting each digit's inclusive word the moment it resolves** [src].
- **Lower occupancy as a side effect** [I]: at about 26 KB of
  threadgroup memory per tile, few tiles are resident per GPU core,
  which bounds how many earlier tiles can be in flight and so the walk
  length. How much threadgroup memory an M1 Max core has was not
  established.

Estimated status traffic per pass [I]: a Gridwise tile writes 2 KB
(aggregate and inclusive rows) and reads L × 1 KB for a walk of L rows,
over 3072 keys: 2.3 bytes per key at L = 5, 4 at L = 10. Ours at blocks
of 2048 is about 4.3 bytes per key per pass [our report]. These are of
the same order, and small next to the 16 bytes of keys. Status rows of
tiles in flight were written moments before they are read, so most of
these reads are likely cache hits [I; the paper argues the same for
fallback reads, doc].

## 7. Features they rely on, and Apple specifics

WGSL features Gridwise's sort relies on [src; doc]: subgroups (ballot,
shuffle, inclusive and exclusive add, any, all), a uniform workgroup
load, relaxed 32-bit atomic load, store, add and max on device and
workgroup memory. No 64-bit atomics, no compare-and-swap, no memory
fences beyond workgroup barriers. Without hardware subgroups it emulates
them at large cost [doc, `docs/scan-and-reduce.md`].

What WGSL lacks that costs them [doc, `docs/sort.md` "Possible
improvements not made"]: a workgroup array cannot be both atomic and
non-atomic. Because the key array doubles as the per-SIMD-group
histograms, which they update with atomics, every staged key and payload
goes through atomic loads and stores (two per 64-bit key). WGSL's
proposed buffer views forbid atomic views "because Metal cannot cast
non-atomic memory to atomic". Our ranking needs no threadgroup atomics
for the per-SIMD-group counts (one lane per digit writes a SIMD-group's
count), so in Metal Shading Language the staging area can be plain
threadgroup memory [I].

Nothing found that Metal lacks and they need [I].

On Apple GPUs in particular:

- Apple and ARM GPUs give no forward-progress guarantee; a chained scan
  without fallback "locks up the entire machine" on Apple hardware
  [doc, `docs/scan-and-reduce.md`].
- The paper's M3 shows a scheduler can be fair yet lack the guarantee
  [doc, `paper.tex`].
- Apple GPUs do not support timestamp queries inside encoders through
  Dawn, so the paper wrote its own copy kernel to measure bandwidth
  [doc, `appendix.tex`].
- On the M1 Max, the best 32-bit tile is 11 keys per thread rather than
  the default 15 (1.4 times faster per pass); the default 64-bit tile of
  12 is the fastest valid one [doc].
- A random 4-byte write to an array beyond the cache costs about 0.8 ns
  and about 290 bytes of traffic on the M1 Max at 2²⁴; grouping such
  writes by destination first (their multisplit) gave 6% to 16% on the
  M1 Max against 29% to 53% on a V100 [doc, `docs/multisplit.md`].
- The paper attributes part of chained scan's speed to its "queue-like"
  exit order, which staggers writers and improves locality, measured on
  AMD [doc]. Not measured on Apple.

## 8. Licences

Gridwise: Apache License 2.0. Decoupled Fallback paper artifact: MIT
License (the file also carries Creative Commons Attribution 4.0,
apparently for the paper). [src, licence files]

## The differences from ours, and how much of the gap each could explain

The gap to explain, per pass at 2²⁴, blocks of 2048 [I, section 1]:
ours about 3.9 ms; a Gridwise 64-bit keys-only pass most likely about
2.8 to 3.5 ms (unmeasured); reaching their 29% of copy on our bytes
would mean 2.4 ms. So between 0.4 and 1.5 ms per pass, 3 to 12 ms per
sort. Estimates below are per pass and are judgements from our own
bounds and Gridwise's V100 breakdown, not measurements.

Gridwise's own V100 breakdown of a 64-bit key-value pass of 1.31 ms
[doc]: moving the bytes at copy rate 0.50 ms (38%); work inside the
tile (ranking, per-SIMD-group histograms, staging keys then payloads)
about 0.5 ms (38%); the scattered global writes about 0.26 ms (20%); the
look-back about 0.05 ms (5% or less). For 32-bit keys the look-back was
about 22% and the scatter 3%. No such breakdown exists for the M1 Max.

### D1. We write keys straight from registers; they stage first

Ours: after the walk each thread writes its own keys, in the order it
loaded them, to their global positions [our `lb_scatter`]. The 32 lanes
of one store instruction hold about 30 different digits for uniform keys,
so the instruction writes about 30 separate 8-byte pieces into about 30
different output runs [I]. Theirs: consecutive threads write consecutive
local positions, so one store instruction covers a few digit runs, each
written as a contiguous piece [src].

Estimate: **the largest single factor, about 0.5 to 1.5 ms per pass**
[I]. Reasoning: our own bounds at 2²⁴ put a copy at 0.70 ms and the
256-stream scatter (key i to stream i mod 256, each stream contiguous and
in input order, which is our unstaged pattern taken to its limit) at
2.54 ms for the same bytes [our report, Tables]. Our pass, at 3.9 ms,
spends at most about 1.8 ms more than a copy on its write pattern if it
behaves like that bound. Our runs are longer than the bound's (about 8
keys per digit per block of 2048, all written within one block's
lifetime), so some of these pieces may merge in cache before they reach
memory, and the real excess may be smaller. Gridwise, which stages,
still spends 20% of a V100 pass on its scattered writes [doc].

### D2. Our ranking prefixes across SIMD-groups every round; theirs once per tile

Ours loads round-major (round r is keys r × 256 to r × 256 + 255, spread
over all SIMD-groups), so after each round every thread runs down the
SIMD-groups' counts for its digit (8 reads and 8 writes at 8 SIMD-groups),
zeroes the next round's table (8 writes), and the threadgroup meets two
barriers [our `lb_scatter`]. At blocks of 2048 that is 8 rounds, so about
190 threadgroup memory operations per thread and 16 barriers for ranking
[I]. Theirs: subgroup-blocked load; per round one ballot match and one
threadgroup atomic per distinct digit per SIMD-group and one barrier;
one prefix across SIMD-groups per tile [src].

Estimate: **0.2 to 0.6 ms per pass, low confidence** [I]. Gridwise's
in-tile work is 38% of its V100 pass even with the cheaper scheme; ours
does more per key. No ablation of our pass separates ranking from
writing.

### D3. We hold keys and ranks in registers through the walk; they hold them in threadgroup memory

Ours keeps up to 8 keys (64 bytes) and 8 ranks per thread in registers
from ranking to write-out, across the walk [our `lb_scatter`]. Theirs
stages keys into threadgroup memory before the walk [src]. Our report
leaves open whether our per-thread arrays spill at 16 and 32 rounds,
which could explain why blocks of 4096 and 8192 are slower than 2048
[our report]. Moving keys into threadgroup memory removes that pressure
and is what makes Gridwise's 3072-key tile possible [I].

Estimate: **small at 2048 (under 0.2 ms), larger if it unlocks bigger
blocks** [I].

### D4. We read status words with an atomic read-modify-write; they use a plain atomic load

Ours reads every status word as an atomic add of zero, because re-reads
by `atomic_load_explicit` kept returning the first value seen [our
`lb_read` and report]. At blocks of 2048 that is about 8192 blocks × 5.1
visits × 256 = 10.7 million read-modify-write operations per pass, beside
4.2 million atomic maxima for posts [I]. Gridwise reads with a plain
relaxed load and accepts that a stale value costs only a fallback; it
re-reads 4 times [src].

Estimate: **unknown, between nil and about 0.5 ms per pass** [I]. The
cost of a device-memory atomic read-modify-write against a load on the
M1 Max was not established by either source or by us.

### D5. We post inclusive words after the whole walk; they post each digit as it resolves

Estimate: **small** [I]. With uniform keys all digits of a walk mostly
resolve on the same visit (the first wholly inclusive row), so the
post happens at about the same moment either way. It matters where
digits resolve on different visits (a row being written while read, or
after a fallback).

### D6. Status traffic and walk length

Ours at blocks of 2048 moves about 4.3 bytes of status per key per pass
over 5.1 visits; Gridwise's estimated 2.3 to 4 bytes over an unknown
walk [I, section 6]. Estimate: **under 0.1 ms per pass at 2048** [I].
Status traffic is a large share of our bytes only at blocks of 256 and
1024 (401 and 100 bytes per key per sort), which the larger blocks have
already removed.

### D7. Tile size

Theirs 3072 keys, ours 2048. Estimate: **small directly** [I]; status
bytes per key fall by a third, and walks may shorten with fewer, larger
tiles in flight. Its value is mostly through D3.

### D8. Things that are the same and explain nothing

Dispatch structure, one histogram read for all passes, global offsets
folded into the chain (ours adds them after the walk), 256 threads per
tile, tiles handed out in start order, one 32-bit word per digit with 2
state bits, lockstep walk across 256 digit threads with one barrier per
visit, fallback that counts the stalled tile from the pass input and
publishes with an atomic maximum [src; our `lookback.metal`].

## What we could adopt, ordered by expected gain against risk

None of these adds a wait on another threadgroup. Every one keeps the
bounded re-read and the fallback as they are, so none changes our
forward-progress argument [I]. Each should be measured on its own.

1. **Measure the staged write pattern first, then stage.** Add a bound
   that writes 2²⁴ keys as 256 runs per block of B keys, each run
   written by consecutive lanes (the staged pattern), beside today's
   256-stream bound. If it lands near the copy bound, stage the block's
   keys in threadgroup memory at their local sorted positions and write
   them out in local order, keeping per digit "global start minus local
   start". Expected gain: the largest (D1). Risk: threadgroup memory of
   8 bytes per key (16 KB at 2048) lowers occupancy; stability is
   unaffected because a key's local position is its stable rank in the
   block. No forward-progress risk.
2. **Subgroup-blocked ranking.** Give each SIMD-group a contiguous range
   of the block, keep one 256-count histogram per SIMD-group across all
   its rounds, and take the prefix across SIMD-groups once per block.
   Combine with item 1 by reusing the histogram space as the staging
   area once ranks are known, as Gridwise does; in Metal Shading
   Language both can be plain threadgroup memory. Expected gain: second
   (D2, D3). Risk: the stability argument changes (it rests on the
   range order of SIMD-groups and the round order within one), and the
   tests should cover it; no forward-progress risk.
3. **Stage before the walk.** Write keys into threadgroup memory before
   the look-back, so registers are free during it; then retry blocks of
   3072 (12 rounds) and 4096. Expected gain: small to moderate, mostly
   by allowing larger blocks (D3, D7). Risk: threadgroup memory
   pressure; none for progress.
4. **First read by load, re-reads by read-modify-write.** Our report
   says loads went stale on re-reads; it says nothing against a first
   read by load. Measure the fallback rate and the pass time with the
   first read of each word a relaxed load. Expected gain: unknown (D4).
   Risk: more fallbacks if first reads are stale too; each fallback
   reads 16 KB of keys. Correctness and progress are unaffected because
   a stale read can only show an earlier state.
5. **Post each digit's inclusive word when it resolves.** Expected gain:
   small (D5). Risk: low; the post is an atomic maximum of a value every
   writer agrees on, as today.

Not recommended on this evidence: fewer bits per pass, a separate reduce
dispatch, or a second-level reduction (neither source uses or measures
them); raising or lowering the re-read limit (Gridwise found the V100
insensitive, and ours already falls back on 1% or fewer of block-passes
at 2048); the paper's two-half wait (an unbounded wait on another
threadgroup).

## What could not be established

- A Gridwise 64-bit **keys-only** pass time on the M1 Max; the
  like-for-like gap rests on the bounds in section 1.
- Gridwise's whole-sort time, walk length and fallback rate for the sort
  on the M1 Max; any M1 Max breakdown of where a pass's time goes. The
  V100 breakdown came from an ablation branch that was not fetched.
- What Dawn emits in Metal Shading Language for WGSL's atomic load, and
  so whether Gridwise's status re-reads see stale values on the M1 Max
  as ours did; which buffer storage mode Dawn uses on Metal.
- The core count of Gridwise's M1 Max, and how much threadgroup memory
  an M1 Max core holds, hence the occupancy of either sort.
- The cost on the M1 Max of a device-memory atomic read-modify-write
  against a load.
- How much of our 3.9 ms pass is ranking, walking and writing: we have
  no ablation of our own pass. The per-pass figure is our whole sort
  less an estimated 1.2 ms for the histogram, not a per-pass timestamp.
- Whether staging helps as much on the M1 Max as the Gridwise comments
  claim in general; neither source measures a pass with and without it
  on Apple hardware.
