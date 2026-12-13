# Findings: GPU radix sort, published work and open implementations
Status: Findings · Date: 2026-12-12
Charter: [radix-sort.md](radix-sort.md) (section B, questions 1 to 5)

Marks: **[V]** verified in the cited source as read for this survey;
**[I]** inference by the researcher (arithmetic on cited figures, or
judgement). Every source is cited by title and URL. Sources that could
not be opened are listed in "Open points", and statements that depend on
them say so. Throughput figures from different papers were measured on
different GPUs, key widths, distributions and sizes; they are not
comparable with each other except where a section says so.

Abbreviations: LSD, least-significant-digit first; MSD,
most-significant-digit first; GKey/s, 10⁹ keys per second; d, digit width
in bits; P, number of digit passes; w, key size in bytes; N, number of
keys.

## Summary

- The current reference design for large LSD sorts is Onesweep (Adinets
  and Merrill, 2022): 8-bit digits, one up-front pass that builds the
  histograms of all digit places, then one pass per digit that reads and
  writes each key once and finds its offsets by a chained scan with
  decoupled look-back. It is stable. It reports 29.4 GKey/s for 256M
  uniform 32-bit keys on an A100, and 4.319 GKey/s for 64M random 64-bit
  keys on a V100. [V, details below]
- For 64-bit keys with 8-bit digits (P = 8), memory traffic is about
  136 bytes per key for Onesweep and about 192 bytes per key for the
  older reduce-then-scan structure (histogram pass plus scatter pass per
  digit). [I, from the 2n versus 3n counts stated in the Onesweep paper]
- On NVIDIA hardware in CUDA, the literature supports memory traffic as
  the bound: Onesweep's 32-bit and 64-bit V100 figures both work out to
  about 590 to 600 GB/s of modelled traffic, and two papers report
  speedups that match their reduction in passes. An older study (Merrill
  and Grimshaw, GT200) found its sort compute-bound. [V figures; I
  arithmetic]
- Portable compute-shader implementations run well below the memory
  bound. Gridwise's WebGPU Onesweep measures about 100 GB/s per 64-bit
  key-value pass on an Apple M1 Max, 29% of its own copy kernel
  (360 to 370 GB/s); on a V100 the same code reaches 28% to 38% of copy,
  and in-tile ranking and staging take as much time as moving the bytes.
  [V, Gridwise documentation; not peer reviewed]
- Chained scan with plain look-back needs forward progress between
  threadgroups. Metal guarantees it only between SIMD-groups of one
  threadgroup; Apple GPUs fail the occupancy-bound progress model; plain
  look-back on an M1 Max ran slower than reduce-then-scan and often hit
  the GPU timeout. Decoupled Fallback (Smith, Levien, Owens, SPAA 2025)
  removes the dependence: after a bounded wait, the waiting workgroup
  reduces the stalled tile's input itself. Its prefix sum of 2²⁵ 32-bit
  values ran at 98.4% of memcpy and 1.43× reduce-then-scan on an M1 Max
  (WebGPU through Dawn). It is a scan result only; the paper leaves sort
  as future work. [V]
- M1 is GPU family Apple7: 1024 threads and 32 KB of threadgroup memory
  per threadgroup, SIMD width 32, no 64-bit atomics (full 64-bit atomics
  start at Apple9). [V, Metal Feature Set Tables; WWDC22]
- M1's GPU reached 60 GB/s on a Metal STREAM port against a 67 GB/s
  theoretical figure. At 60 GB/s a 64-bit, 8-pass Onesweep cannot exceed
  about 0.44 GKey/s; a reduce-then-scan sort cannot exceed about
  0.31 GKey/s. [V bandwidth, Hübner et al.; I bound]
- Apple ships no radix sort. MPSGraph has a tensor sort operation (macOS
  13 and later) whose algorithm and stability are undocumented. [V doc
  page; absence of other sorts is I]
- Stability: every LSD design is stable by construction, and the fastest
  published GPU sort (Onesweep) is stable. The one major unstable design
  (Stehle and Jacobsen's hybrid MSD sort) gave up stability to use
  shared-memory atomics; Onesweep later matched its 8-bit digits while
  staying stable and outperformed it in almost all cases. [V]
- Known Fuchsia-derived implementations: wgpu_sort (KeKsBoTer) and the
  projects built on it (web-splat, and per search snippets
  wgpu-3dgs-viewer and cuneus). The builder must not read these.
  Several others are of unknown lineage (table below). [V for wgpu_sort
  and web-splat]

## Published designs

### Satish, Harris, Garland (IPDPS 2009)

Source: "Designing Efficient Sorting Algorithms for Manycore GPUs",
author preprint http://mgarland.org/files/papers/gpusort-ipdps09.pdf
(NVIDIA page:
https://research.nvidia.com/publication/2009-05_designing-efficient-sorting-algorithms-manycore-gpus).

- Change: each block sorts its tile in on-chip shared memory by the
  current digit (b iterations of a 1-bit split) before writing, so the
  global scatter writes contiguous runs per digit instead of single
  scattered keys; four kernels per pass (local sort and histogram, write
  histograms and sorted tile, prefix sum over the column-major histogram
  table, scatter). [V]
- Digit width b = 4, chosen empirically; tiles of 1024 elements (256
  threads, 4 elements each). 32-bit keys therefore take 8 passes. [V; pass
  count I]
- Stable: yes; the paper relies on the per-digit counting being stable. [V]
- Throughput: 32-bit float keys only on a GeForce GTX 280, "on average 187
  million keys per second for the data shown"; key-value (32-bit/32-bit)
  rates appear only in plots. [V]

### Merrill and Grimshaw (2010 technical report; Parallel Processing Letters 2011)

Sources: "Revisiting Sorting for GPGPU Stream Architectures", University
of Virginia technical report CS2010-03,
https://mvdirona.com/jrh/TalksAndPapers/RadixSortTRv2.pdf; abstract of
"High Performance and Scalable Radix Sorting: A case study of
implementing dynamic parallelism for GPU computing", Parallel Processing
Letters 21(2), 2011, https://hgpu.org/?p=6689 (full paper not opened).

- Change: a reduce-then-scan prefix-sum primitive extended with
  "visiting logic" (digit decoding and scatter fused into the scan
  kernels) and "multi-scan" (r concurrent prefix sums in one pass), so no
  per-key intermediate flag vectors go through global memory. Stated
  memory workload: (k/d)(3n) for keys only and (k/d)(5n) with values. [V]
- Digit width d = 4 on the GPUs of the time; 8 passes for 32-bit keys. [V]
- Stable: yes; each pass is a stable distribution sort. [V]
- Throughput (technical report, GTX 285, saturated rates for 16M or more
  uniform random elements): 482 million 32-bit key-value pairs per second
  and 550 million 32-bit keys per second, 3.6× and 2.8× over CUDPP. [V]
- The 2011 journal abstract reports average rates above 1 billion 32-bit
  keys per second and up to 3.8× over prior GPU sorts; the GPU is not
  named in the abstract. [V abstract only; the paper itself was not
  opened]
- Bound: on the GTX 285 the report finds its 3-bit and 4-bit variants
  compute-bound, at 94% or more of available computational throughput,
  against device maximums of 354×10⁹ thread-cycles/s and 136 to 149×10⁹
  bytes/s. [V]
- This work is the basis of the radix sort in CUB. [V, stated in the
  Onesweep paper's account of CUB's history; CUB's own documentation was
  not consulted]

### Stehle and Jacobsen, hybrid radix sort (SIGMOD 2017)

Source: "A Memory Bandwidth-Efficient Hybrid Radix Sort on GPUs",
https://arxiv.org/pdf/1611.01137.

- Change: MSD instead of LSD. Each global pass partitions buckets by an
  8-bit digit using shared-memory atomics for histograms and for the
  in-tile scatter; buckets small enough for on-chip memory are finished
  by a local sort that reads and writes device memory once. [V]
- Digit width 8; chosen because 9 to 11 bits would lower worst-case memory
  transaction efficiency from 80% to 66.66%, 50% or 33.33%. [V]
- Stable: no. The paper states it does not rely on stable passes and that
  this is what allows shared-memory atomics. [V]
- Throughput, NVIDIA Titan X (Pascal), 2 GB inputs:
  500 million 32-bit uniform keys in 62.6 ms; 2 GB of uniform 64-bit keys
  in 66.7 ms; up to 40.2 GB/s for 32/32-bit pairs and 35.7 GB/s for
  64/64-bit pairs. [V] In keys per second these are about 8.0 GKey/s
  (32-bit) and about 3.8 to 4.0 GKey/s (64-bit, depending on whether
  "2 GB" means 2×10⁹ or 2³¹ bytes). [I]
- Comparison: the CUB of that time used 5-bit digits, so 13 passes for
  64-bit keys against 8 here; the measured 1.58× speedup for 64-bit keys
  at zero entropy matches the 1.625× reduction in traffic, and the authors
  state they reach more than 97% of the expected speedup. [V] This is
  direct support for the memory-traffic model. [I]
- Performance depends on key distribution: uniform keys reach local sort
  sooner. [V]

### Adinets and Merrill, Onesweep (2022)

Sources: "Onesweep: A Faster Least Significant Digit Radix Sort for GPUs",
https://arxiv.org/abs/2206.01784 (PDF https://arxiv.org/pdf/2206.01784);
A. Adinets, "A Faster Radix Sort Implementation", GTC 2020 slides,
https://developer.download.nvidia.com/video/gputechconf/gtc/2020/presentations/s21572-a-faster-radix-sort-implementation.pdf.

- Change 1: the digit histograms of all digit places depend only on the
  multiset of keys, so one up-front pass computes all of them (one read
  of the keys), followed by one exclusive-sum kernel per histogram. [V]
- Change 2: each digit pass is a single kernel. Each thread block ranks
  its tile, publishes its per-digit tile counts, and obtains its
  per-digit global offsets through r = 256 concurrent chained scans with
  decoupled look-back (after Merrill and Garland 2016). Memory traffic per
  pass is about 2n (n reads, n writes) against about 3n for
  reduce-then-scan; whole sort about (2p+1)n against 3pn. [V]
- Digit width 8 (up from 7 bits, or 5 passes for 32-bit keys, in CUB
  1.10); 4 passes for 32-bit keys, 8 for 64-bit. [V; 64-bit count also
  stated on GTC slide 9 and in Gridwise docs]
- In-tile ranking uses warp-level multisplit (Ashkiani et al.): one warp
  vote per digit bit per batch of 32 keys; tiles are staged in shared
  memory by digit before the global write to coalesce it. Tiles are
  assigned to blocks in order by a global atomic counter. Look-back state
  is one 32-bit word per digit per tile: 2 status bits and a 30-bit value,
  which limits one invocation to fewer than 2³⁰ items; larger inputs are
  split into strips of 2²⁸. A short-circuit writes a tile directly when
  all its keys share one digit. [V]
- Tiles on Ampere: 256 or 384 threads, 21 to 46 items per thread. [V]
- Stable: yes. The paper notes LSD variants are necessarily stable, and
  that atomics' nondeterministic order rules them out for stable binning
  other than counting. [V]
- Throughput, A100-80GB-SXM at locked 1410 MHz, CUDA 11.4.1:
  29.4 GKey/s for 256M uniform 32-bit keys; 28 GKey/s at a highly skewed
  distribution (q = 8); up to 36 GKey/s when tiles become homogeneous
  (q = 16); 1.4× to 1.6× over CUB 1.10 against a theoretical ceiling of
  1.67× for 32-bit keys. 64-bit keys-only results are shown only in a
  plot (axis to 16 GItem/s) that this survey could not read numerically.
  [V]
- Per-kernel times, A100, 256M uniform 32-bit keys, 8-bit digits:
  histogram 747 µs, one partition pass 1995 µs. [V] These correspond to
  about 1.44 TB/s for the read-only histogram and about 1.08 TB/s of
  read-plus-write traffic per partition pass. [I]
- Throughput, V100-SXM2, CUDA 10.1, 64M random elements (GTC 2020): 16.615
  GKey/s for uint32 keys and 4.319 GKey/s for uint64 keys, against 7.999
  and 2.324 GKey/s for the CUB of February 2020. [V]
- Onesweep is in CUB from v1.10 per the paper, and is CUB's default radix
  sort per a 2026 third-party benchmark README (see vulkan_radix_sort
  below). [V for each statement in its source]

### Related: decoupled look-back (prefix scan, not sort)

- Merrill and Garland, "Single-pass Parallel Prefix Scan with Decoupled
  Look-back", NVIDIA technical report NVR-2016-002,
  https://research.nvidia.com/publication/2016-03_single-pass-parallel-prefix-scan-decoupled-look-back.
  Not opened; its data-movement figures (about 2n for chained scan, about
  3n for reduce-then-scan) are reproduced on GTC 2020 slide 6 and in the
  Onesweep paper. [V via those sources]
- Smith, Levien, Owens, Decoupled Fallback (SPAA 2025): see the next
  subsection.

### Smith, Levien, Owens, Decoupled Fallback (SPAA 2025)

Source: "Decoupled Fallback: A Portable Single-Pass GPU Scan", Proceedings
of the 37th ACM Symposium on Parallelism in Algorithms and Architectures
(SPAA '25), pages 255 to 268, DOI 10.1145/3694906.3743326
(https://dl.acm.org/doi/abs/10.1145/3694906.3743326, which refused
automated access). Full text read from the open-access copy on
eScholarship, CC BY 4.0:
https://escholarship.org/content/qt0bk9z4bt/qt0bk9z4bt.pdf. Section
numbers below are the paper's.

It is a prefix scan, not a sort. It is the technique the Gridwise sort
uses for its look-back (Gridwise docs, above).

**The problem (§2.4, §2.5).** In a chained scan each workgroup takes the
next tile index from an atomic counter, posts its tile's reduction, then
walks back over earlier tiles' posted values. If an earlier tile has not
posted, plain decoupled look-back spins until it does. With tile ranks
taken from an atomic counter, termination then needs the
occupancy-bound execution model (progress for every workgroup once it
has started); Sorensen et al.'s data show Apple and ARM GPUs do not give
it. On an M1 Max, plain look-back "at best" ran slower than
reduce-then-scan and "frequently" ran into the GPU timeout (Figure 2,
500 runs, 2²⁵ 32-bit elements). [V]

**The technique (§3, §4.2), in prose** [V unless marked]:

1. Each tile has a status word in a global "spine" array: Not Ready,
   Ready (holds the tile's own reduction) or Inclusive (holds the
   reduction of all tiles up to and including it). States only move
   forward. All start Not Ready, values at the identity.
2. A workgroup takes its tile index from a global atomic counter, so
   tiles are started in index order. It loads and scans its tile in
   registers and shared memory, then posts its tile reduction with state
   Ready (tile 0 posts Inclusive directly and skips the next steps).
3. One thread (in the implementation, the first SIMD-group) walks back
   from the immediate predecessor, keeping a running sum. A Ready tile:
   add its value and step back. An Inclusive tile: add its value and stop.
   A Not Ready tile: re-read it up to a maximum spin count (4 in their
   tests, §5.1). If it is still Not Ready, set a shared-memory flag and
   broadcast that tile's index to the whole workgroup.
4. Fallback: the whole workgroup reads the stalled tile's input elements
   from global memory and reduces them itself (a workgroup-wide
   reduction, using a little extra shared memory). It then tries to post
   that value as the stalled tile's Ready state, with an atomic that
   cannot move a state backward, and reads the tile's latest state in
   the same operation. If the tile had meanwhile become Inclusive, the
   workgroup uses that inclusive value and stops. Otherwise it adds its
   computed value and, unless the stalled tile was tile 0, continues the
   walk from the tile before it (step 3).
5. Finalisation: add the own tile reduction to the running sum, post it
   as Inclusive at once (to unblock successors), share the running sum
   through shared memory, release the flag, and let every thread write
   its output.

**Why it needs no progress between threadgroups** [V §2.6, §3, §6.4; I
for the argument]: every wait is bounded by the spin count, and the
value being waited for is a pure function of the stalled tile's input,
which the waiting workgroup can read and reduce itself. The walk visits
each earlier tile at most once, so a workgroup finishes after a bounded
amount of its own work whether or not any other workgroup is ever
scheduled. A false positive (a tile that was merely late) costs only
redundant work, since both computations give the same value.

**What it assumes** [V §4.3, §6.1 unless marked]:

- Only relaxed atomics: atomic add for the tile counter, atomic load to
  read a status, and atomic max to post. No memory barrier and no
  acquire/release ordering are needed, because each status and its value
  share one 32-bit word: 2 high bits of state (ordered so that a larger
  number is a later state) and 30 bits of value. For wider values it
  splits the value into 16-bit pieces, each in its own 32-bit word with
  its own copy of the state, and accepts the message only when all
  pieces show the same state; this gives 32-bit and 64-bit sums without
  64-bit atomics. Atomic max replaces compare-and-swap, which WebGPU
  lacks, and prevents a fallback from overwriting an Inclusive value.
- The scan must be out of place: without a memory barrier the input of a
  stalled tile could otherwise already be overwritten when a fallback
  reads it.
- Workgroup barriers inside the look-back loop (all threads join the
  fallback), and SIMD-group ballot and shuffle for the split words.
- An associative operator; the fallback must reproduce the stalled
  tile's reduction exactly. For integer sums that holds [I]; for
  floating-point sums with a different reduction order the split-word
  pieces from two writers could disagree [I, not discussed in the paper].
- No assumption about scheduling beyond each workgroup running once
  started. The paper claims "SOL performance across all progress models"
  (§6.4); correctness under starvation is argued, not formally verified;
  the stress test only simulates blocking (below).

**Cost** [V unless marked]:

- Traffic: reduce-then-scan moves about 3n, plain look-back and Decoupled
  Fallback about 2n; fallbacks add about f·n, where f is the fallback
  rate (§3). The authors argue fallback reads are mostly cache hits
  because tiles in flight are close together in the input (§3).
- Measured fallback rates (Table 2, 2²⁵ elements, tiles of 4096, so 8192
  tiles [I]): fallbacks initiated 1046 on the M1 Max (about 13% of tiles
  [I]), 450 on the M3 (about 5.5% [I]), 333 on an RTX 2080 Super; the
  Mali-G78 reached 57.8% of workgroups. Successful insertions, an upper
  bound on real stalls: 4.8 on the M1 Max, 23.9 on the M3. Mean spins
  per workgroup under 1 on Apple GPUs; mean look-back length 10.7 tiles
  on the M1 Max.
- Simulated blocking (§5.4): dropping tile posts at rates from 1 in 512
  to 1 in 2 kept throughput above 85% of the unblocked run on all
  devices except one, against 66% for reduce-then-scan.
- Stated limits (§6.1, §6.2): look-back latency is not hidden by other
  work because the loop has barriers; on compute-poor GPUs and slow
  atomics the extra work shows.

**Results** (§5, Table 2; inclusive prefix sum of 2²⁵ 32-bit elements;
workgroups of 256 threads, 16 elements per thread; WebGPU through Dawn,
Chrome's native implementation, chosen as fastest; Dawn's 128 MB buffer
limit capped the size) [V]:

| Device | Memcpy (10⁹ elements/s) | Decoupled Fallback | Reduce-then-scan | DF / memcpy | DF / RTS |
|---|---|---|---|---|---|
| Apple M1 Max (32 cores) | 37.42 | 36.85 | 25.75 | 98.4% | 143.1% |
| Apple M3 (10 cores) | 10.82 | 10.87 | 7.46 | 100.5% | 145.7% |
| NVIDIA RTX 2080 Super | 50.95 | 51.25 | 34.36 | 100.6% | 149.1% |
| AMD RX 7900 XT | 73.68 | 83.27 | 62.57 | 113.0% | 133.1% |
| ARM Mali-G78 MP20 | 2.626 | 2.725 | 2.025 | 103.8% | 134.6% |
| Intel HD 620 | 1.481 | 1.511 | 1.06 | 102.0% | 142.6% |

The memcpy column corresponds to about 299 GB/s on the M1 Max (8 bytes
moved per element) [I]. The base M1 was not tested. The paper also has a
CUDA version, at parity with CUB above cache-resident sizes on the 2080
Super (Figure 6). Memcpy here is the authors' own kernel.

**Sort** (§6.3) [V]: the authors name Onesweep as the main beneficiary
but state it is "unclear" whether the technique maps well to sorting,
given the sort's compute load and its 256-entry per-tile value. The
Gridwise documentation reports that its Onesweep does use look-back with
fallback over the full 256-entry histogram, the whole workgroup falling
back when any digit's look-back fails, with fallbacks on 4% to 6% of
tiles on a V100. [V, Gridwise docs/sort.md]

**What a stable 8-bit LSD scatter would need** [I]: the per-tile value
becomes the tile's 256 digit counts for the current digit; a fallback
reads the stalled tile's keys from the pass's input buffer (unchanged
during the pass, since passes ping-pong) and counts their digits, about
w·T bytes plus a 256-bin histogram; with fewer than 2³⁰ keys each count
fits the 30-bit value, so no word splitting is needed; 256 status words
per tile, one per digit, posted with atomic max. Stability is
unaffected: counts do not depend on order, a tile's own ranks come from
its in-order stable ranking, and tile order comes from the atomic tile
counter.

**Implementations** [V]: the paper's artifact
(https://github.com/b0nes164/Decoupled-Fallback-Paper; MIT, Thomas
Smith; WGSL under Dawn, and CUDA) and Gridwise (Apache-2.0, scan and
sort). Neither mentions Fuchsia (artifact README and licence header,
Gridwise docs); the paper builds on Merrill and Garland's look-back, and
Gridwise's sort on Onesweep. Derived from Fuchsia's radix_sort: no.

### Other recent papers considered

- Ala'anzy et al., "Performance evaluation of GPU-based parallel sorting
  algorithms", PLOS ONE 21(2): e0342167, 2026,
  https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0342167:
  textbook CUDA merge, quick, bubble sorts, a radix top-k selection and a
  bitmap integer sort, global memory only, on a GTX 1660 SUPER, 10M
  integers; no radix sort in the sense used here. Not relevant. [V]
- Its cited single-GPU sorting work, apart from Onesweep and Stehle and
  Jacobsen (above):
  - Liu, "Study on the Particle Sorting Performance for Reactor Monte
    Carlo Neutron Transport on Apple Unified Memory GPUs", EPJ Web of
    Conferences 302, 04001 (2024); preprint
    https://arxiv.org/html/2401.11455v2: a Metal bitonic sort (power-of-two
    sizes, O(n log² n)) on an M2 Max, against the C++ standard sort and
    TBB; the CPU wins on nearly sorted input; numbers only in figures.
    The only cited work on Apple GPUs, but it has no radix sort and no
    numbers usable here. [V preprint]
  - Li et al., RadiK, ICS 2024: radix top-k selection, not a full sort.
    [second-hand, from the PLOS paper]
  - Schmid et al. 2022 and Schmid and Cáceres 2019: segmented sorting of
    many small arrays. [second-hand]
  - Blanchard et al. 2016: selecting multiple order statistics. [second-hand]
  - Gowanlock and Karsin 2019: hybrid CPU and GPU sorting. [second-hand]
  - Casanova, Iacono, Karsin 2017: multiway merge sort that reduces global
    memory traffic; comparison-based, not stable LSD. [second-hand]
  - Singh, Joshi, Choudhary 2017: survey of GPU sorting. [second-hand]
  - Yoshida et al. 2024 (CUDA version effects), Faujdar and Ghrera 2015
    (twice), Kumari and Singh 2014, Mujić et al. 2023, Wang and He 2025
    (SlowSort): CUDA-specific or simple sorts. [second-hand]
- Zhang and Tian 2026, "Accelerating Radix Sort on AI Accelerators via
  Vector-Matrix Multiplication Units" (IEEE Xplore document 11621826,
  https://ieeexplore.ieee.org/abstract/document/11621826). Title only:
  the Xplore page refused automated access (HTTP 418), and the only
  other source was a search-engine summary of a citation record, giving
  CAIBDA 2026 (6th International Conference on AI, Big Data and
  Algorithms), pages 508-512, DOI 10.1109/CAIBDA70336.2026.11621826
  [second-hand]. No abstract or full text was found, so the target
  hardware, technique, key width, stability and results are unknown, and
  the earlier note that it sorts float32 keys is still unverified. The
  title implies matrix-unit NPUs rather than GPU compute kernels [I].
  Verdict: probably not relevant to M1 Metal u64 LSD sort; revisit only
  if the full text becomes available.

### Comparison table

Figures are as reported. Rows on different GPUs are not comparable; the
"modelled traffic" column applies the byte counts of section "Bounds" to
the reported rate and is inference.

| Design | Digit (bits) | Passes 32-bit / 64-bit | Stable | Reported throughput | Hardware | Keys | Distribution | Size | Modelled traffic [I] |
|---|---|---|---|---|---|---|---|---|---|
| Satish et al. 2009 | 4 | 8 / not reported | yes | 187 M keys/s (average) | GTX 280 | 32-bit float, keys only | random | sizes shown in its plots; not stated in text | not computed |
| Merrill, Grimshaw TR 2010 | 4 | 8 / not reported | yes | 550 M keys/s; 482 M pairs/s | GTX 285 | 32-bit; 32/32-bit pairs | uniform random | ≥ 16M | not computed |
| Merrill, Grimshaw PPL 2011 | not read | not read | yes | > 1 G keys/s (average) | not named in abstract | 32-bit | not stated | not stated | n/a |
| Stehle, Jacobsen 2017 (MSD) | 8 | 4 / 8 at most (local finish ends early) | no | 500M keys in 62.6 ms (≈ 8.0 GKey/s [I]) | Titan X (Pascal) | 32-bit keys only | uniform | 500M | distribution dependent |
| Stehle, Jacobsen 2017 (MSD) | 8 | as above | no | 2 GB in 66.7 ms (≈ 3.8 to 4.0 GKey/s [I]) | Titan X (Pascal) | 64-bit keys only | uniform | 2 GB | distribution dependent |
| Onesweep 2022 | 8 | 4 / 8 | yes | 29.4 GKey/s | A100-80GB, 1410 MHz | 32-bit keys only | uniform | 256M | ≈ 1.06 TB/s (36 B/key) |
| Onesweep (GTC 2020) | 8 | 4 / 8 | yes | 16.615 GKey/s | V100-SXM2 | 32-bit keys only | random | 64M | ≈ 598 GB/s (36 B/key) |
| Onesweep (GTC 2020) | 8 | 4 / 8 | yes | 4.319 GKey/s | V100-SXM2 | 64-bit keys only | random | 64M | ≈ 587 GB/s (136 B/key) |
| CUB before Onesweep (GTC 2020) | 6 to 7 | 5 / not stated | yes | 7.999 / 2.324 GKey/s (32 / 64-bit) | V100-SXM2 | keys only | random | 64M | not computed (digit width for 64-bit not stated) |

## Open implementations for compute shaders

"Derived from Fuchsia's radix_sort?" uses: **yes** (the project says so),
**no** (the project states a different origin), **unknown** (no origin
stated, or evidence not conclusive). Fuchsia's own library is excluded
here; another researcher covers it.

| Name | URL | Language | Licence | Key widths | Algorithm | Derived from Fuchsia's radix_sort? |
|---|---|---|---|---|---|---|
| wgpu_sort (KeKsBoTer) | https://github.com/KeKsBoTer/wgpu_sort | WGSL (Rust/wgpu host) | BSD-2-Clause (GitHub metadata) [V] | 32-bit key-value pairs only [V] | not read (deliberately) | **yes**: README says it "is a re-implementation of the Vulkan radix sort found in the fuchsia repos" [V] |
| web-splat (KeKsBoTer) | https://github.com/KeKsBoTer/web-splat | WGSL (Rust/wgpu) | Apache-2.0 (GitHub metadata) [V] | splat depth keys | uses its Fuchsia port | **yes**: README says "We ported the Fuchsia RadixSort to WGPU" [V] |
| wgpu-3dgs-viewer (radix_sorter) | https://docs.rs/crate/wgpu-3dgs-viewer/0.7.0/source/src/radix_sorter.rs | WGSL (Rust) | BSD-2-Clause notice per snippet | not checked | modified wgpu_sort | **yes**, per a search-result snippet stating it uses a modified wgpu_sort; page not opened [not verified] |
| cuneus (radix_sort) | https://docs.rs/crate/cuneus/0.5.0/source/src/radix_sort/mod.rs | WGSL (Rust) | BSD-2-Clause notice per snippet | adds a 16-bit key mode per snippet | extends wgpu_sort per snippet | **yes**, per search-result snippet only [not verified] |
| Gridwise OneSweepSort | https://github.com/gridwise-webgpu/gridwise (docs: https://gridwise-webgpu.github.io/gridwise/sort) | WGSL (WebGPU, JavaScript host) | Apache-2.0 [V] | u32, i32, f32, u64; u32 payloads [V] | Onesweep, 8-bit digits, 4 or 8 passes, decoupled look-back plus fallback, ≤ 2³⁰ items, ascending key-value sort stable [V] | **no**: docs cite Onesweep and CUB's DoubleBuffer convention; no mention of Fuchsia [V absence in docs/sort.md and README] |
| Decoupled Fallback paper artifact (Thomas Smith) | https://github.com/b0nes164/Decoupled-Fallback-Paper | WGSL (Dawn), CUDA | MIT (LICENSE file) [V] | prefix scan of 32-bit values (64-bit via split words, per the paper) [V] | chained scan with decoupled look-back and fallback; no sort [V] | **no**: builds on Merrill and Garland's look-back; no Fuchsia mention [V absence in README] |
| GPUSorting (Thomas Smith, b0nes164) | https://github.com/b0nes164/GPUSorting | CUDA, HLSL (D3D12), Unity compute | MIT (LICENSE file) [V] | 32-bit keys; 16-bit mentioned; 64-bit keys not mentioned [V] | DeviceRadixSort (reduce-then-scan) and OneSweep (chained scan); README warns OneSweep needs forward-progress guarantees and recommends DeviceRadixSort for portability [V] | **no**: states both are "based on those found in the CUB library" [V] |
| FidelityFX Parallel Sort (AMD) | https://gpuopen.com/fidelityfx-parallel-sort/ ; https://github.com/GPUOpen-Effects/FidelityFX-ParallelSort | HLSL (SM 6.0 wave ops), D3D12 and Vulkan | MIT [V] | 32-bit keys, optional 32-bit payload [V] | reduce-then-scan, 4-bit digits, 8 passes for 32-bit; count, reduce, scan, scan-add, scatter; indirect dispatch supported; stability not stated [V] | **no**: AMD's own RDNA-optimised implementation; no Fuchsia mention [V absence] |
| vk3dGaussianSplatting (SiTronXD) | https://github.com/SiTronXD/vk3dGaussianSplatting | GLSL (Vulkan) | none declared (GitHub metadata) [V] | 64-bit keys with 32-bit payload [V] | FidelityFX-based, 4 bits per pass, indirect dispatch; 10.0M elements sorted in 14.141 ms on an RTX 3080 Ti [V] (≈ 0.71 G elements/s [I]) | **no**: README says "based on AMD FidelityFX Parallel Sort" [V] |
| Brush (brush-sort) | https://github.com/ArthurBrussee/brush | WGSL (Rust, Burn/wgpu) | Apache-2.0 [V] | not checked | credits "Raph Levien, for the original version of the GPU radix sort" [V] | **no** (indirect): Levien's sort experiment (next row) states it was adapted from FidelityFX [V]; Brush's own README names no other origin |
| compute-shader-101 "Sort experiment" (Raph Levien), draft PR #31 | https://github.com/googlefonts/compute-shader-101/pull/31 | WGSL presumably (repository uses wgpu) [I] | repository licence not checked | not stated | "mostly adapted from FidelityFX sort", with warp-local multisplit inspired by Onesweep, subgroup ops replaced by shared memory; "approximately 1G element/s on M1 Max" [V] | **no**: states FidelityFX origin [V] |
| vulkan_radix_sort (jaesung-cs) | https://github.com/jaesung-cs/vulkan_radix_sort | Vulkan, C host (shader language not stated in README) | MIT [V] | 32-bit keys, 32-bit key-value [V] | reduce-then-scan (upsweep, spine, downsweep) [V]; RTX 5080, 2²⁵ items: 16.59 GItems/s keys only, 9.96 key-value, against Fuchsia 15.77 / 10.22 and CUB 22.55 / 11.74 [V] | **unknown**: README benchmarks against Fuchsia's sort and names no origin [V] |
| VkRadixSort (Mirco Werner) | https://github.com/MircoWerner/VkRadixSort | GLSL (Vulkan) | MIT [V] | uint32; 64-bit needs shader changes [V] | single-workgroup and multi-workgroup variants; 8-bit digits, 4 passes [V] | **no**: "based on Intel's Embree sorting kernel" [V] |
| PlayCanvas compute radix sort | https://app.unpkg.com/playcanvas@2.21.1/files/build/playcanvas/src/scene/graphics/radix-sort/compute-radix-sort.d.ts | WGSL (JavaScript engine) | engine MIT (GitHub metadata for playcanvas/engine) [V] | 32-bit keys [V] | portable backend for all WebGPU devices; OneSweep backend "supported for NVIDIA only" because it "relies on forward-thread-progress guarantees" and 32-lane subgroups [V] | **unknown**: no origin stated in the declarations read |
| webgpu-radix-sort (kishimisu) | https://github.com/kishimisu/WebGPU-Radix-Sort | WGSL | MIT per npm listing (search result); no licence in GitHub metadata [not verified] | 32-bit unsigned integers and floats, with values [V] | Ha, Krüger, Silva "Fast 4-way parallel radix sorting on GPUs" [V] | **no**: states the paper it implements [V] |
| forge-sort | https://docs.rs/crate/forge-sort/latest/source/README.md | Metal Shading Language (Rust host) | AGPL-3.0 or commercial [V] | u32, i32, f32, u64, i64, f64; u32 values [V] | MSD 8-bit histogram and atomic scatter to 256 buckets, then a fused 3-pass LSD inner sort per bucket; 4 dispatches; stability not stated [V] | **unknown**: no origin or credits stated [V absence] |
| AppleNumericalComputing, 05_radix_sort | https://github.com/ShoYamanishi/AppleNumericalComputing/tree/main/05_radix_sort | Metal Shading Language | MIT for that directory per top-level README [V] | 32-bit int and float [V] | Ha et al. 4-way (2-bit) sort, 16 shifts, many dispatches per shift; measured on M1 Mac mini; numbers only in charts [V] | **no**: states the Ha et al. paper [V] |

Throughput claims from these projects, where given:

- Gridwise, 2²⁴ keys, Dawn in Node, measured per pass against its own
  copy kernel: Apple M1 Max copy 360 to 370 GB/s; 32-bit keys 2.6 ms per
  pass at the default tile (15 keys per thread), 1.8 ms at 11 keys per
  thread; 64-bit key-value about 100 GB/s per pass, 29% of copy. NVIDIA
  V100 copy 808 GB/s; 32-bit keys 0.585 ms per pass, 230 GB/s (28%);
  64-bit key-value about 1.31 ms per pass, 308 GB/s (38%). For the V100
  64-bit key-value pass, instrumented builds attribute about 0.50 ms to
  moving the bytes at copy rate, about 0.5 ms to in-tile work (ranking,
  per-subgroup histograms, staging keys and payloads through workgroup
  memory), about 0.26 ms to scattered global writes, and 0.05 ms or less
  to look-back, with fallbacks on 4% to 6% of tiles. [V, docs/sort.md,
  https://github.com/gridwise-webgpu/gridwise/blob/main/docs/sort.md]
  The 32-bit M1 Max times correspond to about 52 and 75 GB/s of key
  traffic per pass. [I]
- forge-sort on an Apple M4 Pro (20-core GPU, stated 273 GB/s), random
  keys, 16M: u32 2,802 Mkeys/s including copies (4,131 without); u64 918
  Mkeys/s (1,174 without). [V] Not comparable to LSD figures: MSD with a
  fused inner sort moves less data on uniform keys, and the README states
  narrow-range keys are slower. [I, and V for the narrow-range statement]
- wgpu_sort, NVIDIA RTX A5000, 32-bit key-value pairs: 20 million pairs
  in 3.980834 ms. [V] (Listed only as a published number; the builder must
  not read this implementation.)

Not compute shaders, for reference only: CUB (CUDA), and Intel oneDPL,
whose documentation describes a Onesweep-variant radix sort in SYCL
(https://www.intel.com/content/www/us/en/docs/onedpl/developer-guide/2022-9/radix-sort.html;
seen in search results, page not opened) [not verified].

## Apple

What Apple ships:

- No radix sort in Metal Performance Shaders was found. MPSGraph has
  `sort(_:axis:descending:name:)` on tensors, available from macOS 13 and
  iOS 16; the documentation states neither the algorithm, the supported
  key types nor stability.
  (https://developer.apple.com/documentation/metalperformanceshadersgraph/mpsgraph/sort(_:axis:descending:name:))
  [V for the doc page; the absence of an MPS sort kernel is I, supported
  by the Apple developer forum thread "Missing Reduce, Scan, Radix Sort ?",
  https://developer.apple.com/forums/thread/105886 (title only seen) and
  by the forge-sort README]
- Apple's MLX framework has a Metal sort; a third-party port describes it
  as a block sort followed by a multi-block merge. Not verified in Apple's
  sources. [not verified]

M1 limits (Metal Feature Set Tables, dated 23 October 2026,
https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf):

- M1-series GPUs are family Apple7. [V]
- Apple7: maximum 1024 threads per threadgroup; maximum total threadgroup
  memory allocation 32 KB; threadgroup memory length alignment 16 B. [V]
- 64-bit atomics: Apple8 supports only 64-bit atomic min and max, on
  macOS; the full set starts at Apple9. M1 (Apple7) therefore has no
  64-bit atomics. [V table and footnote; the M1 conclusion is I]
- SIMD-scoped permute from Apple6, SIMD-scoped reduction from Apple7,
  floating-point atomics from Apple7. [V]

Guidance (WWDC 2022, "Scale compute workloads across Apple GPUs",
https://developer.apple.com/videos/play/wwdc2022/10159/; transcript):

- `threadExecutionWidth` returns the SIMD width, "and on all Apple GPUs,
  it is equal to 32". Threadgroups may have up to 1024 threads and 32K of
  threadgroup memory. [V]
- Occupancy rule of thumb: 1K to 2K concurrent threads per GPU core;
  use the smallest multiple of the SIMD width that suits the workload. [V]
- Global atomics are coherent across the GPU and contend; reduce in
  threadgroup memory first and issue one device atomic per threadgroup.
  [V]
- Back-to-back serial dispatches cost synchronisation and a ramp-up per
  dispatch; concurrent dispatch lets the driver overlap kernels, with
  barriers placed by hand. [V]

Memory model (Metal Shading Language Specification 4.1, dated 2026-06-04,
https://developer.apple.com/metal/Metal-Shading-Language-Specification.pdf):

- Section 4.8: device-address-space memory has threadgroup coherence by
  default; the `coherent(device)` qualifier (Metal 3.2 and later, Apple
  silicon) makes writes visible across threadgroups when properly
  synchronised. [V]
- Section 6.16: `atomic_thread_fence` with a thread scope (Metal 3.2 and
  later); acquire, release and acq_rel orders on atomics from Metal 4.1.
  The same section still contains the sentence that relaxed is the only
  order for atomic operations other than the fence; the two statements
  appear to describe different versions. [V text; reconciliation I]
- Forward progress: the specification states that SIMD-groups within a
  threadgroup "make independent forward progress with respect to each
  other, in the absence of threadgroup barrier operations". No statement
  about forward progress between threadgroups was found in the text.
  [V; absence I from a text search]
- A forum report ("M1 GPU violates atomic_thread_fence across
  threadgroups", https://developer.apple.com/forums/thread/771118, Dec
  2024) of a fence failing across threadgroups on an M1 Pro was resolved
  by pointing to `coherent(device)`. The answer is not marked as from
  Apple staff. [V]
- An unanswered June 2026 forum question asks whether Metal gives any
  forward-progress guarantee across threadgroups
  (https://developer.apple.com/forums/thread/831017). [V]

Independent findings on Apple GPUs:

- Sorensen et al., "Specifying and testing GPU workgroup progress
  models", PACMPL (OOPSLA) 2021, DOI 10.1145/3485508 (abstract via
  Crossref): Vulkan and Metal "say almost nothing" about forward progress
  between workgroups, and "Apple and ARM GPUs do not support the linear
  occupancy-bound model". [V abstract]
- Gridwise scan documentation
  (https://github.com/gridwise-webgpu/gridwise/blob/main/docs/scan-and-reduce.md):
  without a forward-progress guarantee a look-back scan can stall, and
  "On Apple hardware, as we found during the development of our scan
  primitive, this locks up the entire machine." [V]
- Smith, Levien, Owens (SPAA 2025, above): plain decoupled look-back on
  an M1 Max ran slower than reduce-then-scan at best and often hit the
  GPU timeout; with Decoupled Fallback the same scan ran at 98.4% of
  memcpy. The paper treats the M3 as fair in scheduling yet still
  lacking the guarantee (§5.3), and notes that the device-scope memory
  barrier is missing in Metal before 3.2 and is usually a cache flush
  where present (§2.1.1). [V]
- Raph Levien, "Prefix sum on portable compute shaders" (2021),
  https://raphlinus.github.io/gpu/2021/11/17/prefix-sum-portable.html:
  at that time Metal lacked the device-scope barrier and acquire/release
  semantics needed for decoupled look-back. Metal 3.2 and 4.1 have since
  added fences with device scope and acquire/release orders (above). [V
  each in its source; "since added" I]
- Beischl et al., "Evaluating Apple Silicon for Data Processing", DaMoN
  2026, https://db.in.tum.de/~beischl/papers/Evaluating_Apple_Silicon_for_Data_Processing.pdf:
  SIMD-groups on Apple GPUs execute in lockstep, so conventional spin
  locks deadlock when two lanes of one SIMD-group contend; on the chips
  they test, CPU and GPU reach up to 90% of advertised bandwidth. [V]

Memory bandwidth of M1:

- Apple's M1 Pro and M1 Max announcement states M1 Max delivers up to
  400 GB/s, "nearly 6x that of M1"
  (https://www.apple.com/newsroom/2021/10/introducing-m1-pro-and-m1-max-the-most-powerful-chips-apple-has-ever-built/).
  [V] That implies roughly 67 GB/s for M1. [I]
- Hübner, Hu, Peng, Markidis, "Apple vs. Oranges: Evaluating the Apple
  Silicon M-Series SoCs for HPC Performance and Efficiency",
  https://arxiv.org/html/2502.05317v1: theoretical 67 GB/s for M1; Metal
  STREAM measured up to 60 GB/s on the M1 GPU (59 GB/s CPU); array sizes
  not stated. [V]
- AnandTech's M1 Mac mini review gives 68.25 GB/s for LPDDR4X-4266 on a
  128-bit bus (https://www.anandtech.com/show/16252); seen in search
  results only. [not verified]
- Apple's documentation describes an integrated GPU as one that "uses
  system memory and shares the bus with the CPU"
  (https://developer.apple.com/documentation/metal/adjusting-for-gpu-memory-bandwidth-tradeoffs).
  [V]

## Bounds

### What limits an LSD radix sort

- Memory traffic. Each pass must read and write every key. Papers since
  2009 reduce the number of passes (wider digits) or the passes over the
  data per digit (Onesweep), and two report speedups matching the
  traffic they remove: Stehle and Jacobsen (97% of expected speedup) and
  Onesweep (1.4× to 1.6× against a 1.67× ceiling). [V]
- Write coherence of the scatter. Without in-tile staging by digit, the
  scatter writes isolated keys; Satish et al. state coalescing is worth up
  to a factor of 10 on their hardware, which is why every design since
  stages each tile in shared memory. Stehle and Jacobsen bound digit width
  by worst-case transaction efficiency. On Apple M1, one study reports
  that uncoalesced writes cost little compared with CUDA (AppleNumericalComputing
  05_radix_sort README). [V]
- In-tile compute. Ranking keys by digit stably, building per-SIMD-group
  histograms, and staging keys through shared memory grow with digit width
  (Onesweep's Table 2: 9-bit digits cost more per bit than 8-bit;
  Merrill and Grimshaw: d ≥ 5 reduced occupancy). Merrill and Grimshaw
  found GT200 sorts compute-bound; Gridwise finds in-tile work as large as
  the data movement on V100 and reaches 29% of copy rate on M1 Max. [V]
- Inter-block communication. Look-back latency is hidden on NVIDIA (≤ 5%
  of a pass in Gridwise's V100 measurement); plain look-back needs
  forward progress between threadgroups, which Metal does not document;
  Decoupled Fallback removes that need at the cost of occasional
  redundant tile reductions, and its look-back loop contains barriers, so
  its latency is not overlapped with other work (Smith et al. §6.1). [V]
- Fixed costs for small N: dispatch ramp-up and serial dispatches (WWDC22),
  and the per-pass histogram and scan kernels. Onesweep's plots show
  throughput rising with N until resources saturate. [V]

### Bytes per key

Notation: w = key bytes (8 for 64-bit keys), P = digit passes
(P = ⌈b/d⌉ for b sorted bits and d-bit digits; P = 8 for 64 bits at
d = 8), T = keys per tile, r = 2ᵈ. Counts below are DRAM-level traffic,
ignoring cache hits. [I, from the n-counts stated in the Onesweep paper,
GTC 2020 slides and Merrill and Grimshaw]

| Design | Bytes per key | 64-bit keys, d = 8, P = 8 |
|---|---|---|
| Reduce-then-scan, histogram per pass (upsweep reads w; downsweep reads w, writes w) | 3wP | 192 |
| Onesweep, all histograms in one up-front sweep, single-pass digit binning | w + 2wP | 136 |
| Onesweep with Decoupled Fallback, fallback on a fraction f of tiles (each fallback rereads one tile of keys) | w + (2 + f)wP | 136 + 8·8f, e.g. 144 at f = 0.13 (DRAM upper bound; fallback reads are often cache hits) |
| Floor for any out-of-place pass structure (read and write once per pass, histograms free) | 2wP | 128 |
| One copy of the data (lower bound of any out-of-place sort) | 2w | 16 |

Small terms omitted: per-tile histograms in reduce-then-scan (about
2·4r/T bytes per key per pass, written and read back); Onesweep look-back
state (4r/T bytes per key per pass written, plus look-back reads that
mostly hit cache); the exclusive-sum kernels. For r = 256 and T = 3072
(12 keys × 256 threads, Gridwise's 64-bit default) the written state is
about 0.33 bytes per key per pass. Ratio of the two main designs:
3P/(2P+1) = 1.41 at P = 8, 1.33 at P = 4. Key-value sorts add 2v bytes per
pass for v-byte values. [I]

Implied ceilings on an M1 at the 60 GB/s measured by Hübner et al. [I]:

| Design | Bytes/key | Max rate | 1M keys | 16M keys |
|---|---|---|---|---|
| Onesweep, 64-bit, P = 8 | 136 | ≈ 0.44 GKey/s | ≥ 2.3 ms | ≥ 38 ms |
| Reduce-then-scan, 64-bit, P = 8 | 192 | ≈ 0.31 GKey/s | ≥ 3.2 ms | ≥ 54 ms |

Inputs that fit in on-chip caches can exceed these rates; the M1's cache
sizes were not verified in this survey.

### Procedure to measure an upper bound on an M1 [I]

1. Use the same build, storage mode and timing method as the sort
   (command-buffer GPU timestamps or Metal counter sample buffers; not
   verified here), private storage for the buffers, and sizes from 2¹⁶ to
   2²⁷ keys so the curve shows where caches stop helping. Warm up, repeat,
   and report the median.
2. Sequential read kernel: each thread reads 16 bytes or more per load
   across the whole key buffer and reduces to one value per threadgroup.
   This gives the read rate R_read for the up-front histogram pass.
3. Sequential copy kernel: read w·N bytes, write w·N bytes to a second
   buffer, with the same tile shape the sort uses. This gives R_copy.
4. 256-way scatter with known destinations: a kernel that reads a tile of
   T keys and writes them to 256 output runs whose positions are computed
   from the tile index and digit, not loaded from memory. Run three
   variants: (a) uniform digits, runs of about T/256 contiguous keys per
   tile and digit, as after in-tile staging; (b) the same destinations
   but each key written individually in input order, as without staging;
   (c) destinations taken from a real digit of uniform random 64-bit keys,
   with offsets precomputed on the CPU and kept in a small per-tile table
   so their own traffic is negligible. This gives R_scatter, the
   achievable rate for a pass's data movement.
5. Optional: a pass with full in-tile ranking and staging but no
   inter-threadgroup communication (constant offsets). Its gap to step 4
   is the in-tile compute cost; its gap to the real pass is the cost of
   the scan or look-back. Gridwise used this decomposition on the V100.
6. Bound for the sort: t_min = w·N / R_read + P · 2w·N / R_scatter for the
   Onesweep structure, or P · (w·N / R_read + 2w·N / R_scatter) for
   reduce-then-scan. Report the sort's time as a fraction of t_min, and
   R_scatter as a fraction of R_copy.

### Does the literature support memory traffic as the bound?

- For tuned CUDA sorts on NVIDIA GPUs since about 2016: yes. Stehle and
  Jacobsen state state-of-the-art sorts are "heavily memory
  bandwidth-bound"; Onesweep is designed and tuned "assuming
  memory-limited performance"; the V100 figures for 32-bit and 64-bit
  keys give the same modelled traffic within 2%. [V quotations; I
  arithmetic]
- For older GPUs: no. Merrill and Grimshaw measured their GT200 sorts as
  compute-bound. [V]
- For portable compute shaders and Apple GPUs: shown for prefix scan,
  not for sort. Decoupled Fallback's scan reaches 98.4% of memcpy on an
  M1 Max and 100.5% on an M3 under Dawn, so a light 2n-traffic kernel can
  run at the memory bound on Apple GPUs (Smith et al. Table 2). The only
  sort measurements found (Gridwise, WebGPU through Dawn) run at 28% to
  38% of copy rate, limited mainly by in-tile work. No published Metal
  LSD sort with a measured fraction of copy rate was found. [V; last
  sentence I from search]
- Factors specific to a tile-based integrated GPU with shared memory [I
  unless marked]: DRAM bandwidth is shared with the CPU and display
  (Apple doc, V); 32 KB of threadgroup memory caps tile size and the
  number of private histograms (a tile of 3072 64-bit keys alone takes
  24 KB) (limit V); no 64-bit atomics on M1 (V); SIMD-groups run in
  lockstep, so any spin-wait must be per SIMD-group, not per lane
  (Beischl et al., V); no documented progress between threadgroups (V);
  dispatch ramp-up for many short dispatches (WWDC22, V); and a system
  cache that can make small inputs run faster than DRAM rates.

## Stability

- Cost: a stable LSD pass must rank keys within each tile in input order,
  so offsets cannot come from shared-memory atomics whose order is
  nondeterministic (Onesweep, V). Stable ranking is done with per-bit
  warp votes (Onesweep's WLMS: d votes per batch of 32 keys) or match
  operations (CUB, GTC 2020 slides 10 to 15), followed by a prefix sum
  over per-warp counts (V). Atomics remain usable for counting (the
  histograms) (V). Tiles must also be processed in a fixed order; Onesweep
  assigns tile indices with a global atomic counter (V).
- The one large published unstable design, Stehle and Jacobsen's MSD
  sort, dropped stability to use shared-memory atomics for the scatter and
  argued this is what made 8-bit digits affordable in 2017 (V). Onesweep
  reached 8-bit digits while stable by using atomics only for histograms
  and warp-level multisplit for ranking, and outperformed that sort "in
  almost all cases" on an A100 (V).
- No paper found measures the same sort with and without stability. The
  closest indirect figure is Gridwise's V100 breakdown, where in-tile
  ranking and staging take about 38% of a 64-bit key-value pass (V); that
  work would be needed in some form even without stability (I).
- Which fastest designs keep it: Onesweep and all CUB LSD sorts (stable,
  V); Gridwise ascending key-value (stable, V); FidelityFX (not stated,
  V); forge-sort (MSD with atomic scatter, not stated, V; likely unstable,
  I); Stehle and Jacobsen (unstable, V).
- For keys only, stability is observable only when equal sorted bits
  carry different unsorted bits, i.e. when fewer than all key bits are
  sorted, or when values travel with the keys. [I]

## Open points

Sources that could not be opened:

- IEEE Xplore document 11621826 (Zhang and Tian 2026, CAIBDA 2026):
  refused automated access (HTTP 418); no abstract or full text found
  elsewhere, so only its title is known.
- The ACM Digital Library page of the Decoupled Fallback paper refused
  automated access (HTTP 403); the open-access eScholarship PDF was read
  instead.
- Merrill and Grimshaw, Parallel Processing Letters 2011 full text: the
  University of Virginia copy
  (https://libraopen.lib.virginia.edu/downloads/t148fh143) returned HTTP
  403; only the 2010 technical report and the hgpu.org abstract were read.
- Merrill and Garland 2016 decoupled look-back report: not opened; cited
  through the Onesweep paper and GTC slides.
- AnandTech M1 review (68.25 GB/s figure): seen only in search results.
- jaesung-cs/vk_radix_sort returned 404; the repository is
  jaesung-cs/vulkan_radix_sort, which was read.
- wgpu-3dgs-viewer and cuneus source headers: seen only as search-result
  snippets.
- Intel oneDPL radix sort documentation: seen only in search results.
- Apple's "Calculating threadgroup and grid sizes" page returned no body
  text; the SIMD width of 32 is taken from the WWDC22 transcript instead.

Not verified or not found:

- Onesweep's 64-bit A100 throughput (plot only); Satish et al.'s
  key-value rates (plot only); AppleNumericalComputing M1 sort times
  (charts only).
- Whether FidelityFX Parallel Sort, forge-sort, PlayCanvas and
  vulkan_radix_sort are stable.
- Lineage of PlayCanvas's sort, forge-sort and jaesung-cs's
  vulkan_radix_sort.
- MLX's sort algorithm, and whether any Apple framework other than
  MPSGraph exposes a GPU sort.
- M1 system-level cache size; M1 copy and scatter rates under native
  Metal (no published copy-kernel figure for the base M1 GPU was found
  beyond Hübner et al.'s STREAM result).
- Gridwise's measurements are project documentation, not peer reviewed,
  and were taken under WebGPU (Dawn), not native Metal.
- A published, native-Metal LSD sort with throughput on a base M1 was not
  found.
- Decoupled Fallback: no results on a base M1, none under native Metal
  (only Dawn, which translates to Metal on macOS [I]), and no published
  measurement of it inside a sort apart from Gridwise's fallback rate on a
  V100. Its starvation-freedom is argued in prose and stress-tested by
  simulated blocking, not by real starvation or formal proof.

## Recommendations (inference, kept apart from the findings)

1. Structure: LSD, 8-bit digits, stable, with all digit histograms built
   in one up-front read (the Onesweep observation). This is the most
   studied design, and it is the cheapest in memory traffic of the LSD
   options (136 against 192 bytes per 64-bit key).
2. Offsets, and Decoupled Fallback in the plan of design/004 (draft,
   which chooses count, scan and scatter per pass, 24 bytes per key per
   pass, so as not to depend on progress between threadgroups): make
   Decoupled Fallback a planned later step, not the first version, and
   not dropped.
   - For: it removes the progress dependence that made look-back
     unacceptable, using only relaxed 32-bit atomics (load, add, max),
     which M1 has. For Spinel-like keys (P = 5) it cuts modelled traffic
     from 120 to about 88 to 93 bytes per key (22% to 27%); for P = 8,
     from 192 to about 136 to 144. On an M1 Max its scan reached 98.4% of
     memcpy and 1.43× reduce-then-scan. Its loops are bounded by
     construction (spin count, and a walk no longer than the tile index),
     which fits design/003's bounded-loop rule.
   - Against: the saving appears only once a pass is memory-bound. The
     first version ranks each block with one thread, and the only sort
     measured on an Apple GPU ran at 29% of copy, so the first
     measurements will probably be limited by compute, not traffic. It
     adds a status array with 256 words per tile, a tile counter, a
     look-back loop with workgroup barriers inside, a workgroup-wide
     recount of a stalled tile, and atomic-max posting; a mistake there
     can hang the GPU or give wrong offsets only under rare timing. The
     evidence is one peer-reviewed paper on scan (WebGPU through Dawn, no
     base M1, no native Metal), its MIT artifact, and Gridwise's
     unreviewed sort; the authors themselves call its fit to sorting
     unclear.
   - What would show it is safe: (a) a forced-fallback mode with the spin
     limit at zero, so every look-back that meets a Not Ready tile
     recomputes it, which must still match the oracle byte for byte;
     (b) simulated blocking as in §5.4: a test-only switch that withholds
     the post of chosen tiles (every k-th, random, and the first tile), so
     successors must fall back; (c) delayed tiles: a test-only bounded
     busy loop before chosen tiles post, to produce false positives and
     racing fallback posts; (d) counters for fallbacks and insertions,
     reported with each run; (e) many repetitions at 2²⁰ to 2²⁴ keys under
     the child-process timeout. A version that passes (a) to (c) on the
     M1 without a timeout, and whose measured pass rate is close to the
     scatter bound, is the point at which to replace count-and-scan.
   - Order: after the sort-4 measurements and after faster in-block
     ranking, and only if the measurements show the count pass costs a
     share of the time close to its share of the traffic.
3. Measure the bound before tuning: the read, copy and 256-way scatter
   kernels described above, on the M1, at the sizes the renderer will use.
   State the sort's result as a fraction of that bound; the expected
   ceiling at 60 GB/s is about 0.44 GKey/s for 64-bit keys over 8 passes.
4. Expect in-tile ranking, not DRAM, to limit a first version on Apple
   GPUs (Gridwise: 29% of copy on M1 Max). Use SIMD-group ballot or
   shuffle operations for ranking, keep look-back spin loops per
   SIMD-group, and budget the 32 KB of threadgroup memory between the
   staged tile and the histograms. Tile size should be a tuning parameter.
5. Use 32-bit counters and status words; M1 has no 64-bit atomics.
   Onesweep's 2-bit status and 30-bit value layout limits a single pass to
   fewer than 2³⁰ keys, which is a limit to record in the design doc.
6. Reading list for the builder: the Satish, Merrill and Grimshaw, Stehle
   and Jacobsen, and Onesweep papers; the GTC 2020 slides; Gridwise
   (Apache-2.0, documents Onesweep lineage); GPUSorting (MIT, CUB lineage);
   FidelityFX Parallel Sort (MIT). Do not read wgpu_sort, web-splat,
   wgpu-3dgs-viewer or cuneus (Fuchsia-derived). Treat vulkan_radix_sort,
   PlayCanvas's sort and forge-sort as off limits until their lineage is
   known; forge-sort is also AGPL-3.0.
