# What Spinext's Metal kernels need (Part 1)

Notes for [spinext-vulkan-feasibility.md](../spinext-vulkan-feasibility.md),
Part 1. Read from the code on branch `spinext` at 2bcf9bf; branch
`spinext-n3` at 79215f2 (not merged) is reported as a difference.
Nothing was built or run.

Conventions:

- `M/` is `spinext/crates/spinext-metal/src/`, `S/` is
  `spinext/crates/spinext-sort/src/`, `P` is
  `research/spinext-gpu-scaling-probe/d2.patch` (line numbers of the
  patch file).
- Counts are textual uses in code (comments removed), not executions.
- **E** essential to the algorithm as built; **O** an optimization with
  an obvious slower replacement; **I** incidental (statistics, checks,
  experiments).
- "(memory)" marks a Vulkan/GLSL counterpart named from memory; support
  is Part 2's question.
- Judgements on what a replacement would be are readings of the code.
  None of the replacements was tried unless a measurement is cited.

## 0. What matters most

1. **The renderer runs one of the sorter's several paths.**
   `M/renderer.rs:142-150`: `Path::Ranking { count: Threadgroup, write:
   Direct }`, blocks of 1024 keys, for both the piece sort and the
   frame's key sort. Not run by the renderer: all of `lookback.metal`,
   `bounds.metal` and `xform.metal`; in `sort.metal`, the kernels
   `sort_count` and `sort_scatter` and the staged write-out.
2. **Subgroup operations that do pipeline work occur in two kernels**:
   `sort_count_grouped` (O: broadcast, all, ballot) and
   `sort_scatter_ranked` (ballot, and a SIMD-group of exactly 32
   threads). The same file already holds subgroup-free replacements for
   both kernels. Elsewhere they only gather statistics.
3. **No kernel on the pipeline relies on another threadgroup's progress**
   or on atomic order. Every buffer is deterministic: positions come from
   count, scan, write, not from append counters.
4. **64-bit integers are in every stage**, but in three kinds: packed
   keys (shift, mask, compare: two 32-bit words would do), range guards
   (32 bits would do with an argument or a clamp), and real 64-bit
   arithmetic with division or a wide product. The last kind is in two
   places only: the segment walk's fallback for large segments, and
   `flat_transform`.
5. **No pipeline kernel uses floats.**

## 1. Per kernel file

### 1.1 `S/sort.metal`

| Feature | Lines | Uses | Path run by the renderer? | Judgement and replacement | Counterpart (memory) |
|---|---|---|---|---|---|
| `simd_broadcast` | 144 | 1 | yes, `sort_count_grouped` | O: with the two below, folds a SIMD-group's equal digits into one atomic add. Replace by one threadgroup atomic add a key (the code's own other branch, 151), or by `sort_count` (117-155), one thread a block | subgroupBroadcast |
| `simd_all` | 145 | 1 | yes, same | O, as above | subgroupAll |
| `simd_ballot` (count) | 146 | 1 | yes, same | O, as above | subgroupBallot |
| `simd_ballot` (rank) | 424, 427 | 2 (at most 8 a key and pass: one per digit bit) | yes, `sort_scatter_ranked` | **E to this scatter**: ranks a key among equal digits of its SIMD-group. Replacement in the same file: `sort_scatter` (286-307), one thread a block, no subgroup operation, atomic or threadgroup memory. Its count and scatter together (path Reference) are recorded at 238 ms against 43.1 ms for this path at 2^24 keys, and 5.32 against 1.92 ms at 2^16, blocks of 256, M1 Max (`S/metal.rs:154-176`) | subgroupBallot |
| SIMD-group width 32 assumed | 313-314 (`RANK_SIMD`, `RANK_MAX_SIMDS`), 414, 418, 491 | - | yes, ranked scatter | **E to this scatter**: keys are addressed `round*threads + simd*32 + lane`, and the previous lanes are `(1 << lane) - 1`. Another width needs the constant, table size and masks changed. Checked in Rust, which refuses other widths (`S/metal.rs:831-837`) | required subgroup size, full subgroups |
| `simdgroup_index_in_threadgroup`, `thread_index_in_simdgroup` | 168, 363, 364 | 3 | yes | E to the ranked scatter: also assumes full SIMD-groups laid out in order | gl_SubgroupID, gl_SubgroupInvocationID |
| Ballot cut to 32 bits | 146, 424, 427 | 3 | yes | follows from the width | uvec4.x |
| `simd_prefix_exclusive_sum`, `simd_sum` | 475, 476 | 1 each | **no** (staged write-out) | O: a scan in threadgroup memory | subgroupExclusiveAdd, subgroupAdd |
| `popcount` | 146, 413, 430, 432 | 4 | yes | core operation | bitCount |
| `clz` | 81 (`sort_setup`) | 1 | yes | O: a loop | findMSB |
| Atomics, **threadgroup**, 32-bit relaxed: store 177, add 148 and 151, load 196 | | 4 | yes, `sort_count_grouped` | O: `sort_count` has none | shared atomics |
| Atomics, device | none | 0 | | | |
| `threadgroup_barrier(mem_threadgroup)` | count 179, 192; ranked 405, 434, 449; staged only 481, 489, 505 | 8 | yes but the last three | E to those kernels (ranked: 1 + 2 a round, 4 rounds at 1024 keys and 256 threads) | barrier() |
| Threadgroup memory | count: 256 atomics, 1 KB (169). Ranked: 2 x 256 words (365-366) and `ushort[2][2048]` (378), 10 KB | | yes | E to those kernels | shared |
| 16-bit integers in threadgroup memory | 375-378, 416-417, 432, 441 | 7 | yes | O: 32-bit words, ranked table 16 KB instead of 8 | 16-bit storage, or uint |
| `reinterpret_cast` of a threadgroup pointer | 376 | 1 | no (staged) | O: two arrays, or pack and unpack | none |
| 64-bit, keys | 117-134, 161, 188, 286-300, 355-356, 385, 420-421, 454, 493-513 | | yes | E as data; only shifted, masked and copied: `uint2` | uvec2 or shaderInt64 |
| 64-bit, table indices | 125, 194, 217-219, 234, 273-275, 295, 397 | | yes | O here: needed for 2^28 one-key blocks; the renderer's 2^21 keys in blocks of 1024 give 2^19 table words, which 32 bits index | uint |
| Threadgroup size | up to 256 (`rank_threads(1024)` = 256) | | yes | the kernels read it from an attribute | local_size, spec constant |

### 1.2 `S/lookback.metal`, `S/bounds.metal`, `M/xform.metal`: not run by the renderer

| File | Features | Judgement |
|---|---|---|
| `lookback.metal` (the sorter's onesweep-like path) | Device atomics: `fetch_max` 484, 565, 699, 755 (posting state); `fetch_add` 387 (ticket), 268, and of 0 as a coherent read (144; the comment there records that plain atomic loads kept returning a stale value on M1 Max); stores, diagnostics counters. Threadgroup atomics: add, store, load, `atomic_exchange` 695. SIMD: broadcast 206, all 207, ballot 208, 507, 510, prefix exclusive sum 585, sum 586. 12 barriers; 8 KB or more of threadgroup memory; width 32 | I for the renderer. The only kernel that depends on relaxed device writes becoming visible **between threadgroups of one dispatch**. Its waits are bounded with a fallback |
| `bounds.metal` | `simd_xor` 52 (x2), `threads_per_simdgroup` 41, 64-bit keys and one 64-bit index | I: bandwidth measurements |
| `xform.metal` | 64-bit transform 25-46; `fma`, `rint`, float 50-67 | I: the experiment behind design/017 |

The renderer's sorter still creates the pipelines of `sort_count` and
`sort_scatter` (`S/metal.rs:538-549`); the look-back library is compiled
only for the look-back path.

### 1.3 `M/scan.metal` (included by place and rasterize)

| Feature | Lines | Uses | Judgement |
|---|---|---|---|
| Threadgroup memory, 256 words (1 KB) | 55, 104, and the calling kernels | | E: prefix sums. A subgroup scan would be an optimization, not a need |
| `threadgroup_barrier(mem_threadgroup)` | 36, 39, 41, 45 | 4 (18 executed a call: 2 + 2 x 8 steps) | E |
| SIMD, atomics, 64-bit, floats | none | 0 | |
| Threadgroup 256, blocks of 1024 | | | E as written; a smaller size needs smaller blocks and more levels |
| Threadgroup array passed to a function | | | O: a global shared array |

### 1.4 `M/rasterize.metal`

| Feature | Lines | Uses | Judgement and replacement |
|---|---|---|---|
| SIMD-group operations | none | 0 | |
| Threadgroup atomics | none | 0 | |
| Threadgroup memory | 694, 708, 731 (the scan kernels) | 3 | E, as 1.3 |
| Device atomic `fetch_min` / `fetch_max` / `fetch_or`, 32-bit relaxed, min and max signed | 1081 / 1083 / 1086 (`batch_prefix`) | 3 | E in form (several rows of a fill fold into the same words). Slower replacement: reduce by scan over a fill's rows. Since n1 (0d7955c) once a row, no longer once an entry |
| The same, only on the path for fills too large for a batch | 839, 840 (`raster_compact`), 882 (`raster_rows`) | 3 | As above |
| Device atomic store | 946-948 (`batch_init`), 1110, 1111 (`batch_header`) | 5 | O: plain writes by one thread; atomic only because of the declared type |
| Device atomic load | 817, 825, 854, 1126, 1127, 1129 | 6 | O: plain reads, as above |
| Counters appended to by atomics | none, by design (comment 34-38) | 0 | |
| 64-bit, **piece keys** | 96, 159-179, 196-212, 394, 402, 479-495, 614, 622, 746, 786-794, 821-831, 998, 1024-1029 | | E as data; shift, mask, compare: `uint2`. One field may straddle the two words |
| 64-bit, **segment walk**, with division | 106, 123-155, 218-283, 318-407 | | **E for large segments**: `walk()` runs when `walk_fits_32()` (423-434) refuses, i.e. abs(dx)·abs(dy) ≥ 2^31 in 1/32 px (a diagonal of more than about 1,448 px each way) or a coordinate beyond ±2^20. 64-bit products, order test (372-373), one 64-bit division a run (270 ff; operand below 2^43, 239). Replacement: two-word arithmetic with a software division, or cutting such segments on the CPU, which must keep R24's bits |
| 64-bit, admission test | 431-433 | 1 product | O: extended multiply's high word, or bit lengths |
| The 32-bit walk (n2, 8e71d33) | 411-627 | | All 32-bit but the key packing (479-495, `ulong`/`long` fields 184-193). Signed 32-bit `/` and `%`, truncating. Every segment of Tiger and Paris takes it (follow-up, section 9) |
| Signed division and remainder by truncation | 106-119, 438-441 and callers | | E: R3's exact rounding is built on it. SPIR-V has OpSDiv, OpSRem (memory) |
| `as_type` | 913, 914 | 2 | core (int to uint) |
| `nullptr` as an unused output buffer | 657 | 1 | O: two functions |
| `device ulong*` and `thread&` function arguments | throughout | | O in form: buffers as globals; the walk is one template used by count and emit |
| One buffer bound at two slots of a kernel | `raster_run_sums` 768-800 (values and output), guarded by `from_values` = 0 | 1 | O: a second kernel or binding |
| Same buffer atomic in one dispatch, plain in another | fill scratch (1145), `rc` | | O: atomic loads throughout |
| Buffers bound | up to 12 (`batch_compact`, 1008-1020) | | O: join small tables |
| Threadgroup size | 256 in every kernel | | O outside the scans: threads are independent |
| Floats | none | 0 | |

### 1.5 `M/composite.metal`

| Feature | Lines | Uses | Judgement and replacement |
|---|---|---|---|
| `simd_sum`, `simd_is_first` | 108, 109 (`segment`) | 1 each | **I**: sums the keys skipped, only if `p.stats != NO_STATS`. Drop, or an atomic add a thread |
| Device atomic add | 110 | 1 | I: the same statistic |
| Device atomic load | 70, 341 | 2 | O: guard of the key total; a plain read does |
| Device atomic store | 301 | 1 | I: the error word (an internal check) |
| Threadgroup memory, barriers | none (header comment 8-10) | 0 | |
| Stack in per-thread memory | 359-367: 33 levels of `uchar4`, 33 `uchar` factors, 2 x 33 `uint` | about 430 bytes a thread | E: nesting to 32 (R40). Private memory, indexed dynamically |
| 64-bit, keys | 19-43, 71-75, 82, 92, 375-378 | | E as data: `uint2`, lexicographic compare in `lower_bound` |
| 64-bit, **coverage arithmetic** | 127-138 (`coverage(long)`), 269-296, 417, 442 | | O. **n3 removes all of it** (section 1.8) |
| 8-bit types | 233-261, 365, 434 | | O: only in thread memory, never in a buffer; packed `uint` |
| `as_type<uchar4>`, `as_type<uint>` | 172-260 | 7 | unpack and pack helpers, in integers |
| Floats: `half4`, `float`, `rint` | 193-228 | | **I**: compiled only with `SPINEXT_LEVEL_FLOAT16`, a timing variant |
| `ushort4` levels | 149-191 | | I: `SPINEXT_LEVEL_INT16`, a timing variant |
| Threadgroup size | `segment` 64; `composite` tile² (T = 4, 8 or 16: up to 256), one threadgroup a damaged tile | | O: threads are independent (no shared memory) |
| Output | a `u32` storage buffer of the surface | | no texture or image writes |
| Buffers bound | 11 | | |

### 1.6 `M/place.metal`

| Feature | Lines | Uses | Judgement and replacement |
|---|---|---|---|
| `simd_sum`, `simd_is_first` | 380, 381 (`place_write`) | 1 each | **I**: counts solid keys. Drop, or an atomic add a thread |
| Device atomic add | 382 | 1 | I: the same |
| Device atomic add | 366 | 1 | **I**: keys per tile row (`COUNT_ROWS`). Only the model's checks and tests read these words; no kernel does (searched) |
| Threadgroup memory | 307, 321, 337 | 3 | E, the scans (1.3) |
| 64-bit, overflow guards on coordinates | 76-88, 110-129, 182-189, 233-241 | 48 `long` | O: sums and differences of tile and pixel coordinates; 32 bits with a range argument or a clamp |
| 64-bit, key assembly | 355, 386-392 | | E as data: `uint2` |
| `nullptr` | 296 | 1 | O |
| Pointer arithmetic on a device pointer | 372 | 1 | O: an index |
| Parameters of later kernels written by a kernel | `place_given` 399-410 | | E in form: the key count goes into segment's and composite's parameter buffers, which must then be writable and later read as uniforms or storage |
| Threadgroup size | 256; `place_given` 1 | | |
| Buffers bound | 13 (`place_write`, 344-357) | | |
| Floats | none | 0 | |

### 1.7 `M/flat.metal` (only for fills prepared a second time, design/017)

| Feature | Lines | Uses | Judgement and replacement |
|---|---|---|---|
| 64-bit, the exact transform | 81-84: two 64-bit products, sums, an arithmetic shift by 39 | | **E**: R19b's bytes. Replacement: two-word signed multiply-add and shift; or do the transform on the CPU, which exists |
| 64-bit in a struct in a buffer | `FlatRow`: `long a[4]; long c[2]` at offset 32 of 80 bytes (`M/msl.rs:550-602`), read 128-131 | 6 fields | O: pairs of words |
| 64-bit, counting grid lines | 47-76 | | O: in-range values fit 32 bits; needs an argument |
| SIMD, atomics, threadgroup memory, barriers, floats | none (stated 40-41) | 0 | Its scans are 1.3's |

### 1.8 What n3 changes

Only `composite.metal`: coverage in 32 bits (int cover and area, a clamp
before scaling, wrapping subtraction for `i = x - dx`). After it, `ulong`
is left only for keys (n3's lines 19-31, 56, 71-73, 343, 390) and `long`
not at all. No other feature changes, and the bytes stay.

### 1.9 Used nowhere on the pipeline

`mulhi`, saturating operations, `packed_` types, textures, argument
buffers, function constants, 64-bit atomics, device-scope barriers inside
a kernel, dispatches of non-uniform threadgroups. Keys' bit fields are
masks and shifts from a header generated from the Rust layout, with
`static_assert` of size and offsets.

## 2. The Rust side

**Compiling.** `newLibraryWithSource` with no options, at start
(`M/metal.rs:191-196`, `S/metal.rs:517-519`): so the compiler's default
language version and math mode; no offline library or archive. The source
is concatenated with a generated header (`M/msl.rs`, `header()`) and, in
the sorter, `#define`s for the block size and path
(`S/metal.rs:589-624`). Libraries: composite; scan + place; scan +
rasterize; flat; sort. Making a pipeline panics if it cannot run its
threads (256) or needs over 16 KB of threadgroup memory
(`M/kernels.rs:90, 459-477`).

**Indirect dispatch.** Only in the sorter. `sort_setup` reads the key
count, a word an earlier kernel wrote, and writes three sets of
threadgroup counts; `sort_count_grouped`, `sort_scan_reduce`,
`sort_scan_down` and `sort_scatter_ranked` use them
(`dispatchThreadgroupsWithIndirectBuffer`, `S/metal.rs:1531`).
`sort_scan_chunks` and `sort_scan_digits` are direct. **O**: direct
dispatch at the bound known to the CPU, the kernels returning past the
count, as every other stage already does. Its cost is empty threadgroups
where the bound is loose.

**Counts written by kernels and read by later ones** (all plain buffer
reads, not indirect arguments): `rc` (`RC_KEYS`, `RC_RUNS`, `RC_ENTRIES`,
`RC_ITEMS`), `COUNT_TOTAL`, the parameters written by `place_given`, the
pool's state.

**Dispatch form.** One-dimensional, whole threadgroups. Small parameters
by `setBytes`; other buffers bound at offsets aligned to 256.

**Storage modes.**

- Private: a chain's scratch (`M/batch.rs:350-362`), the sorter's tables
  and indirect arguments (`S/metal.rs:735-745`), records, place's flags,
  positions and sums, tile ranges (`M/renderer.rs:1263-1269`), the flat
  stage's outputs (`M/flat.rs:1376-1381`).
- Shared: frame tables and counts, two sets (`M/renderer.rs:459-482`);
  staging tables, `rc` (1293-1297); flat rows and the path arena
  (`M/flat.rs:446-454, 1383`); piece and frame keys, both buffers
  (`M/raster.rs:190-233`, `M/renderer.rs:314-321`); the pool's entries,
  rows, headers, state (`M/batch.rs:1150-1168`); the target. The keys and
  the entries are shared for the tests and the model's stages; no
  render on the GPU path needs the CPU to touch them.
- No managed buffers, heaps, residency sets or purgeable memory.

**CPU reads of what the GPU wrote.**

| What | Where | Waits? |
|---|---|---|
| Error word of a frame | `M/renderer.rs:807-811`; when a frame slot is reused (524-540), when a render is waited on (1015-1033), in `render()` | The slot's reuse waits if that frame is still running |
| Target pixels | `render()` (`wait_all`, then `copy_damaged`); `InPlace::pixels` (1045-1056) | Yes |
| New rasters' headers, entry counts, pool state | `BatchPool::learn`, `M/batch.rs:1346-1368` | No: only values the timeline shows complete. `sync_pool` (renderer 2410) waits when an exact value is needed, e.g. before growth it cannot bound |
| Flat overflow words | `M/renderer.rs:2369-2388` | No; read when complete |
| Skip statistics | `skip_stats`, 2991 and its reader | Tests and reports only |
| Entry count of a chunk | `M/raster.rs`, `Chunks::run` (about 941) | Yes, only for a fill over the piece capacity whose merged bound reaches it |

An ordinary in-place frame needs no read-back to finish.

**Ordering.** One `MTLCommandQueue` (`M/kernels.rs:541`). Serial compute
encoders, so each dispatch sees the ones before it in its encoder;
between encoders and command buffers, Metal's hazard tracking of tracked
buffers (relied on in the comments at `S/metal.rs:953-960, 1009-1019` and
`M/renderer.rs:300-304`). No barrier, fence, event or shared event is
ever encoded. **So the code nowhere states its dependencies**: a port has
to insert them, and the plain reading is a barrier after almost every
dispatch, since each stage consumes the one before it. The CPU follows
completion by command buffer status and `waitUntilCompleted`
(`M/metal.rs:365-400`, `M/model/timeline.rs`, design/014), a counter that
maps to a timeline semaphore (memory). Two frames in flight.

**Lifetime.** Replaced buffers are dropped by the CPU while the GPU may
still use them; retained references in the command buffers keep them alive
(`S/metal.rs:1556-1559`). A port needs its own deferred release.

**Counter sampling.** `MTLCounterSampleBuffer` at stage boundaries around
one-thread marker dispatches (`M/renderer.rs:5015-5345`,
`S/metal/testing/timestamps.rs`), and command buffers' GPU start and end
times. **I**: tests and timings only. Timestamp queries (memory).

**Without a direct analogue** (memory): implicit hazard tracking and
retention, above; threadgroup size chosen at dispatch, not in the
pipeline (spec constants); null buffer arguments; `setBytes` beyond the
push-constant limit.

## 3. Does any result depend on float rounding?

**No.** Every kernel the renderer runs is free of float types. Floats
appear only in `M/composite.metal:193-228` (behind
`SPINEXT_LEVEL_FLOAT16`, built only for timing) and
`M/xform.metal:50-67` (experiment). Integer results therefore do not
depend on Metal's math mode or on a target's float controls. The float
work is on the CPU: flattening (R19) and the making of transform
coefficients.

Exactness rests on: two's-complement wrapping of `uint`, truncating
signed division, arithmetic right shift of negative `long` (flat 84) and
`int`, and signed products proven not to overflow.

## 4. The variations

### 4.1 The per-tile form (probe, `rx_*` kernels)

Kernels as the follow-up's sections 4 to 11 use them: clear, count, scan
(three), carry, write, list, args, coverage, then zcount, zscan, zwrite,
zsort, blend.

**Removes:** the piece sort, the run and entry reductions, the entry pool,
and the frame's radix sort of keys; with them `simd_ballot`, the width of
32, 64-bit keys, the 64-bit walk with its order test, and `fetch_min`,
`fetch_max`, `fetch_or` on fills.

**Adds:**

| Feature | Lines in `P` | Judgement |
|---|---|---|
| Device atomic add, unsigned: a slot's record count | 2200 | E: many segments a tile |
| Device atomic add, **signed**: 16 row carries a slot | 2218 | E (order-independent integer sums) |
| Device atomic add, returned value used as rank | 2202 (records), 3232 (z list), 2530 (non-empty list) | E in form. **Order within a slot and the list's order are not repeatable**, so buffers can no longer be compared byte for byte; only order-independent results can |
| Device atomic stores | 2245-2248, 3205 | O: a buffer fill, or plain stores |
| Device atomic loads | 2541, 3188, 3204 | O |
| Atomic add, tile's list count | 3167 | E |
| Atomic or, add on error and counters | 3179, 3259, 3419, 3716 | I |
| Indirect dispatch of coverage from `rx_args` | 2537-2546 | O: dispatch all slots; empty ones return |
| Threadgroup memory and barriers | scans 2268-2322 (1 KB); `rx_zscan` 3174-3211, **1,024 threads a group**, 4 KB; `rx_zsort` 3245-3291, bitonic, 16 KB, a barrier a step | E for scan and z sort; the size of 1,024 is a probe shortcut (use the 256-thread scan) |
| 64-bit | `rx_x_at` 2115-2127: a product and a **64-bit division** twice a (segment, tile row), for every segment that is not vertical | O: only a superset of columns is needed (2079-2082), so a 32-bit or conservative bound would do, if count and write get the same one |
| **8-bit storage buffer** | `cov` 2235, 3719, 3853 (written), 3410 (read) | O: 4 pixels a thread are 4 aligned bytes, one `uint` |
| 29 buffer slots declared for all kernels | 3126-3143 | O: a macro of the probe; each kernel uses fewer |
| SIMD-group operations | none | |

**What still needs a sort:** paint order. Each surface tile's list of
(z key, slot) is sorted by `rx_zsort`, at most 2,048 entries; a longer
list sets an error and stays unsorted, so a real design needs an answer
there. The keys are `uint2`, distinct, so the result is repeatable
whatever order the atomics gave. Records in a slot need no sort under an
integer rule.

**The coverage step by rule** (one threadgroup a slot, 4 pixels a thread;
none uses SIMD operations, atomics on the result, threadgroup memory or
barriers):

| | Today's rule | Integer rule I | Float |
|---|---|---|---|
| Kernel | `rx_cov_exact4_split` 3810, `d2_direct` 1885 | `rx_cov_int4` 3672, `rx3_rule_i` 3554 | `rx_cov_float4` 2438 |
| Arithmetic | 32-bit, up to 2 row and 5 column cuts, each a signed division | 32-bit, 2 signed and 1 unsigned division, **`mulhi`** (3539, 3657; umulExtended (memory)) | 32-bit float, 2 divisions, `rint` 2504 |
| 64-bit | Admission product 3835; fallback for abs(dx)·abs(dy) ≥ 2^30, with division | Comparisons on every record 3590-3594 and 3608 (O: skip them, or extended multiply); fallback for 2^30 or a piece ≥ 256 px wide in a row, with division 3541 | None in the coverage kernel |
| Bytes | Same as today: 0 pixels differ (follow-up) | Deterministic, but a new rule in the spec | Differ between runs: float sums follow the atomics' order |
| Same bytes on another GPU | Yes, integers | Yes, integers | No |
| Probe time, Paris at 1280 / 2048 (follow-up; today's pipeline 7.2 / 15.2 ms) | 8.55 / 15.2 ms | 6.25 / 10.9 ms | 4.09 / 8.07 ms |

Even with float coverage, `rx_count` and `rx_write` stay integer, with
`rx_x_at`'s 64 bits. The blend, `rx_blend`, is composite's integer blend.
Forms that lost in the probe (`rx_cov_tile*`, `rx_cov_acc`) add threadgroup
memory, barriers and signed threadgroup atomics (e.g. 3078-3086).

Not covered by the probe: retained rasters (its input is one frame's
segments), frame tables on the GPU, scenes with clips.

### 4.2 GPU flattening

Not designed. design/012 topic 2 (B) names it and sets it aside: its bits
would have to match R19's **through square roots**
(`design/012-spinext-retention.md:462-473`); design/017 and design/018
exclude it; the scaling findings call it a fast-mode variant (section 7.2).
What the documents imply: floats whose rounding reaches the result
(correctly rounded square root and division, no contraction), or a changed
rule; and output of unknown size, by count and scan or by a bump atomic
as in Vello.

## 5. Stage by stage on `spinext`

"Scan" is 1.3's three kernels: threadgroup memory 1 KB, barriers, 256
threads. "Keys" is 64-bit data that two words could hold.

| Stage | Kernels | Depends on |
|---|---|---|
| Flat transform (second preparation only) | `flat_transform`, scan, `flat_expand` | **real 64-bit** (multiply, shift); 64-bit struct fields; scan |
| Count pieces | `batch_init`, `raster_count`, scan | 32-bit division; **64-bit fallback with division**; scan; atomic stores (by type) |
| Emit pieces | `batch_emit` | as count; keys |
| Piece sort | `sort_setup`, then a pass per 8 bits: `sort_count_grouped`, `sort_scan_reduce`, `_chunks`, `_digits`, `_down`, `sort_scatter_ranked` | **ballot, width 32**, broadcast, all; threadgroup atomics; 10 KB threadgroup memory; 16-bit integers; barriers; indirect dispatch; keys |
| Reduce | `batch_heads`, scan, `raster_run_starts`, `raster_run_sums`, scan, `batch_compact`, `batch_prefix`, `batch_header`, `batch_row_words`, `batch_advance` | scan; keys; device atomic min, max, or |
| Pool upkeep | `pool_copy`, `pool_compact` | plain 32-bit |
| Oversized fills | `raster_*` twins, merges by the sorter | as emit, sort and reduce; one CPU wait in a rare case |
| Place | `place_count`, `place_reduce`, `_scan_sums`, `_scan_blocks`, `place_write`, `place_given` | scan; keys; 64-bit guards; SIMD sum and atomics for statistics only |
| Key sort | as the piece sort, on tile bits (usually two passes) | as the piece sort. Must be **stable** (paint order rides on it) |
| Segment | `segment` | keys; SIMD sum for statistics only |
| Composite | `composite` | keys; 64-bit coverage (gone with n3); private stack |

Read across, if a feature is missing:

| Missing | Rework |
|---|---|
| Subgroup ballot, or a fixed width of 32 | Piece sort and key sort: the scatter (and the count, cheaply). Drop two statistics in place and segment. Nothing else |
| 64-bit integers | Mechanical: keys in all stages, guards in place, coverage (n3). Real work: the walk's fallback, `flat_transform` |
| Threadgroup atomics | `sort_count_grouped` only |
| Device atomic min, max, or | `batch_prefix` (and the oversized twins) |
| 256 threads a group, or 10 KB of threadgroup memory | Sort (block and table sizes), the scans; composite's groups of 256 are only a grouping |
| 16-bit integers | Sort's ranked table, by widening |
| Indirect dispatch | Sort, by dispatching to the bound |
| Implicit ordering | Every stage: explicit barriers |

**Fewest unusual features.** By this inventory: the per-tile form. It has
no SIMD operation, no assumed width and no 64-bit keys. With float
coverage it needs the least (32-bit atomic add, small shared memory, and
one replaceable 64-bit division) but loses repeatable bytes. With an
integer rule it keeps them and needs in addition a 64-bit or two-word
fallback for large segments (and `mulhi` under rule I). Of what exists
today as a renderer, the same pipeline with the sorter's subgroup-free
kernels is the smallest change that removes the subgroup needs, at the
sort's cost above.

## 6. Not established

- The language version and math mode the default options select.
- The SIMD width Metal gives kernels other than the sorter's; none
  assumes one.
- The cost of each replacement judged O above. Only the sorter's paths
  were measured: the figures quoted are for whole sorts at 2^24 and 2^16
  keys with blocks of 256, not the renderer's 1024, and not in a frame.
- Whether the renderer's segments ever take the 64-bit walk in scenes
  other than Tiger and Paris.
- A proof that place's 64-bit guards fit 32 bits; they are judged by
  their operands' ranges only.
- Per-thread stack limits: Metal gives no query (`M/metal.rs:177-180`).
- How the per-tile form behaves on clips and on segments that need its
  64-bit paths: the probe's scenes have none (follow-up, section 7;
  `P` 3547). What it should do with more than 2,048 keys in a tile.
- What the barriers a port must insert would cost; Metal inserts its own
  and the code does not list them.
