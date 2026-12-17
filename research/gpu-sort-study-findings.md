# Findings: published GPU sorts and renderers' sorts, for Spinext's sort

Status: Findings (2026-12-17)
Charter: [gpu-sort-study.md](gpu-sort-study.md) (D-36, D-42; fetch
list D-43) · Feeds: the sort design that follows

## Summary

At 20 to 70,000 keys Spinext's sort pays for dependent dispatches
(about 5 µs each, 1 + 6P per sort), not for bytes. Ranked:

1. **Sort only the tile fields; input order supplies the instance.**
   Place writes keys in instance order, so a stable sort on (row,
   column) gives the same bytes: Glyph T16 goes from 4 passes to 2.
   Checked on the CPU model ("Technique 1, checked"): identical on
   every pass without clip groups; with clip groups it needs clip
   items placed before their first instance.
2. **One-threadgroup sort below a threshold the CPU picks** from the
   candidate count (1 to 2 dispatches, no read-back). Confirm: a
   harness sweep at 20 to 16,384 keys.
3. **Fewer dispatches per pass above it:** look-back (3 + P) or a
   one-threadgroup scan (1 + 3P). Confirm: F2's packed-key baseline.
4. **A persistent index merged by Merge Path** saves bytes, which
   matter little here; it pays through place and dispatches (Q7).

## Conventions

[V] means verified in the source itself at the location cited; [I]
means inferred, or taken from a secondary description. "Survey" is
[radix-sort-survey.md](radix-sort-survey.md); "audit" is
[spinext-metal-cost-audit.md](spinext-metal-cost-audit.md);
"s4-timing" is
[../spinext/reports/s4-timing.md](../spinext/reports/s4-timing.md).
Fuchsia paths are at commit
`e6d45db4f47ad782e436af136eeead11dbfa268a`, read from history (Spinel
is no longer in that checkout's working tree), abbreviated `spn/` for
`src/graphics/lib/compute/spinel/`. Vello paths are in
`~/.cargo/git/checkouts/vello-348d5f1672e79ca5/9f56470/`, abbreviated
`VELLO/`. Terms: a *pass* is one digit of an LSD (least significant
digit first) radix sort; a *dispatch* is one compute kernel launch; a
*dependent dispatch* is one that must wait for the previous one; *w*
is bytes per key (8 for Spinext); *P* is the number of digit passes;
*n* is the key count.

## Spinext's sort, restated for this study

- The chosen path (`Path::Ranking`, threadgroup count, blocks of 1024)
  runs per pass a count, a scan of four dispatches and a ranking
  scatter, after a one-thread setup kernel that reads the GPU-written
  count: 1 + 6P dispatches, in one serial encoder, no read-back [V,
  `spinext/crates/spinext-sort/src/metal.rs:17-41`; audit §1c].
- The look-back path runs an init kernel, one histogram read of all
  digit places, an offsets kernel and one scatter per pass with
  Decoupled Fallback: 3 + P dispatches [V, `metal.rs`, `lookback_front`
  and `lookback_scatter`, about lines 1100-1272;
  `spinext-sort/src/lookback.metal:1-30`].
- The ranking scatter uses threadgroups of up to 8 SIMD-groups with
  16-bit per-SIMD-group digit counts, 8 KB of threadgroup memory
  [V, `spinext-sort/src/sort.metal:313-319`].
- Measured fixed cost: one key sorted in 6 passes takes 190 µs, so
  about 5.1 µs per dispatch over 37 dispatches [I, from audit §5].
  The audit's micro-measurements give 3.4 µs of GPU time per
  dependent pass and 3.0 µs more per indirect dispatch [V, audit §3].
- Proportional cost: 69,529 random keys at 6 passes take 389 µs on
  the chosen path, so about 200 µs is proportional to keys [I, from
  s4-timing item 4]. At the scenes' largest counts the two halves are
  equal; below about 10,000 keys the fixed half dominates.
- Packed keys (design/007): 24 to 26 sorted bits on Glyph, 3 or 4
  passes; the frame's sort stage takes 131 to 480 µs over the 78
  frames [V, s4-timing item 4]. The packed sort alone has not been
  timed (s4.md F2).

## Answers

### Q1. Which designs fit 10^4 to 10^6 keys, and 20 to 10^4?

**Conclusion: from 10^4 to 10^6 keys an LSD sort with a pass count
fixed by key bits and dispatches fixed per pass fits (Onesweep-style
look-back with Decoupled Fallback, or reduce-then-scan); from 20 to
10^4 keys the designs that fit run in one threadgroup and one
dispatch. Merge sorts fit neither bar unless capped, because their
dispatch count grows with log n.**

- 10^4 to 10^6, 21 to 64 bits, Apple GPUs: Gridwise's Onesweep with
  Decoupled Fallback is the only portable chained-scan sort measured
  on an M1 Max (survey; radix-sort-gridwise.md). Reduce-then-scan
  designs (FidelityFX, vulkan_radix_sort, VkRadixSort's multi
  variant, Spinext's chosen path) need no progress between
  threadgroups and take a count from a GPU buffer (FidelityFX and
  vulkan_radix_sort support indirect dispatch) [V, each record below].
  forge-sort is the only native Metal sort with published Apple
  figures; it loses to a CPU sort below about 100K keys on an M4 Pro
  [V, forge-sort record].
- 20 to 10^4: VkRadixSort's single-workgroup variant (one dispatch,
  "performs well for fewer than about 10k elements" on an RTX 3070),
  MLX's block sort (one dispatch up to 1,024 8-byte or 2,048 4-byte
  elements), ModernGPU's and CUB's block and warp sorts used inside
  their segmented sorts [V, records below]. None was measured on an
  Apple GPU at these sizes.
- Merge sorts (MLX multi-block, ModernGPU, CUB merge sort) take
  1 + 2⌈log2(n / tile)⌉ dispatches [V, MLX and ModernGPU records], so
  their dispatch count grows with n. With a capacity bound they can
  be encoded for the largest n and given zero threadgroups by an
  indirect dispatch when n is smaller; what an empty indirect
  dispatch costs on Apple GPUs is not measured [I].
- Apple specifics that shape the fit: 32 KB of threadgroup memory
  holds 4,096 64-bit keys or 8,192 32-bit keys; SIMD width 32; no
  documented progress between threadgroups [V, survey "Apple"].

### Q2. Passes and dispatches as a function of n and key bits

**Conclusion: every radix design studied keeps dispatches independent
of n when the count is read on the GPU; none needs a read-back between
passes. Dispatches per sort range from 1 (one-threadgroup sorts) to
1 + 6P (Spinext's chosen path). Merge-based sorts grow with log n.
CUB's segmented sort and Stehle and Jacobsen's MSD sort are the only
designs whose launch shape depends on the data.**

b = sorted bits, d = digit bits, P = ⌈b/d⌉, T = keys per tile.

| Design | Passes | Dispatches per sort | Read-back |
|---|---|---|---|
| Spinext chosen (ranking scatter) | ⌈b/8⌉ | 1 + 6P | none [V] |
| Spinext look-back (Decoupled Fallback) | ⌈b/8⌉ | 3 + P | none [V] |
| Onesweep / Gridwise | ⌈b/8⌉ | 2 + P plus buffer clears (histogram of all places, scan, P passes) | none [V radix-sort-gridwise.md §2] |
| Satish et al. 2009 | ⌈b/4⌉ | 4P | none stated [V survey] |
| FidelityFX Parallel Sort | ⌈b/4⌉ | 5 steps per pass, 5P (plus indirect setup) | none [I, step count V on GPUOpen page] |
| VkRadixSort multi | ⌈b/8⌉ | 2P (histogram, scatter) | none [V README] |
| VkRadixSort single | ⌈b/8⌉ inside the kernel | 1 | none [V README] |
| vulkan_radix_sort | not stated | upsweep, spine, downsweep per pass [V]; 3P [I] | none; count buffer supported [V] |
| forge-sort (MSD + fused LSD) | 1 MSD + 3 fused (32-bit) | 4 | none in the sort [V README] |
| AppleNumericalComputing (2-bit) | 16 for 32-bit | about 22 per shift, about 350 [V README] | none stated |
| MLX merge sort | n/a | 1 if n ≤ block, else 1 + 2⌈log2(n / block)⌉ | none [V host source] |
| ModernGPU mergesort | n/a | 1 + 2⌈log2(n / 1792)⌉ | none stated [V docs] |
| CUB segmented sort | per group | several kernels, group sizes found on GPU | not stated [V docs, PR #357] |
| Stehle and Jacobsen MSD | data dependent | data dependent | not established |

Notes: with d = 8 and Spinext's packed keys (b = 24 to 26), P is 3 or
4, so the chosen path is 19 or 25 dispatches and the look-back path 6
or 7 [I]. The pass count is the lever; at the fixed cost of about
5 µs per dispatch the chosen path's dispatches alone are 95 to 125 µs
[I].

### Q3. What sets the fixed-cost floor, and where are the crossovers?

**Conclusion: the floor is set by the number of dependent dispatches;
on Spinext's measurements about 5 µs each. The published crossovers
put a one-threadgroup sort ahead of multi-block sorts up to about
10^3 to 10^4 keys, and every multi-block sort's fixed cost exceeds
its proportional cost below about 10^4 to 10^5 keys. Choosing the
path by size needs a bound known before encoding, which Spinext's CPU
has (the candidate count).**

- Spinext: one key costs 190 µs at 6 passes and random 5,986 keys
  274 µs, so 69% of the time is fixed [V audit §5]. Below 1,000 keys
  the look-back path (9 dispatches unpacked) takes 0.40 to 0.53 of
  the chosen path's time (37 dispatches) [V s4-timing item 4]: the
  ratio follows the dispatch counts more than the work [I].
- forge-sort, M4 Pro, random u32: 0.67 ms at 10K keys and 0.72 ms at
  100K, against 0.08 and 0.96 ms for the CPU's `sort_unstable`; the
  README puts "GPU dispatch overhead" at about 0.6 ms and the
  crossover with the CPU at about 100K [V]. Those times include a
  blocking wait and copies (the README says sorts are synchronous)
  [V], so most of the 0.6 ms is command-buffer submission and wait,
  which Spinext's in-frame sort does not pay [I].
- VkRadixSort, RTX 3070, 1M u32: the single-workgroup sort took
  18.973 ms, the multi-workgroup sort 30.04 ms with 3,907 workgroups
  and 20.91 ms with one; the author's best setting (123 workgroups)
  is reported only in charts, and the single variant is recommended
  below about 10K elements [V README].
- MLX: one threadgroup sorts the whole row when it fits in one block
  (threads chosen from 32 to 512 by size, 4 elements per thread, 256
  threads at most for elements wider than 4 bytes), otherwise
  multi-block merge [V, `mlx/backend/metal/sort.cpp`].
- CUB segmented sort: segments are partitioned into size groups on
  the GPU; small ones go to a warp-scope merge sort, large ones to a
  block radix sort; a tuning example uses a threshold of 300 items
  between groups; one CTA per segment when there are few segments [V,
  CUB PR #357 and the API page; threshold from a search summary, I].
- ModernGPU: a CTA-level blocksort is "often quicker" than radix
  passes on small inputs, and its merge passes exit early on sorted
  tiles [V, mergesort.html].
- AppleNumericalComputing on an M1: the C++ standard sort is fastest
  at about 32 elements, a CPU block sort from 512 to 128K, and the
  Metal radix sort only at 8M and above [V README]. Its sort is a
  2-bit, roughly 350-dispatch design, so it measures dispatch cost
  more than sorting [I].
- Fused passes: forge-sort fuses three LSD passes into one dispatch
  per MSD bucket, keeping 4 dispatches for any 32-bit key [V]. Spinel
  and Spinext do not fuse passes [V radix-sort-fuchsia.md A3; I for
  Spinext from `metal.rs`].

How Spinext could pick a path by size with no read-back [I]: design/007
grows the key buffers to the candidate count, which the CPU computes
before encoding (design/007, "Capacity without a measuring pass"). The
count of keys is at most the candidate count, so the CPU can encode
the one-threadgroup path when the candidate count is under its
threshold and the multi-block path otherwise. The choice is
conservative (a frame with many candidates but few keys takes the
larger path) and needs no GPU-to-CPU value.

### Q4. Digit width against threadgroup memory and occupancy

**Conclusion: 8-bit digits are the consensus for tuned sorts since
2017, chosen to balance passes against in-tile ranking work and
histogram memory; 4-bit digits survive in portable designs (FidelityFX,
Satish). On Apple's 32 KB a 256-digit design fits comfortably with
16-bit per-SIMD-group counts; wider digits are not attractive for
Spinext because narrowing the sorted bits (technique 1) removes more
passes than wider digits would.**

| Design | d | Why, as stated |
|---|---|---|
| Satish 2009 | 4 | chosen empirically; tiles of 1,024 [V survey] |
| Merrill, Grimshaw 2010 | 4 | d ≥ 5 reduced occupancy on GT200 [V survey] |
| Stehle, Jacobsen 2017 | 8 | 9 to 11 bits cut worst-case transaction efficiency from 80% to 66.66%, 50%, 33.33% [V survey] |
| Onesweep 2022 | 8 | 9-bit digits cost more per bit than 8 (Table 2) [V survey] |
| FidelityFX | 4 | RDNA-tuned; 16 buckets [V GPUOpen] |
| VkRadixSort | 8 | 256 bins [V README] |
| AppleNumericalComputing | 2 | Ha et al.'s 4-way sort [V README] |
| Spinext | 8 | design/004; 8 KB of counts per threadgroup [V sort.metal:313-319] |

Packed frame keys carry 24 to 26 sorted bits (design/007). At d = 8
that is 3 to 4 passes; d = 9 would give 3 passes for up to 27 bits and
512 counts per SIMD-group (16 KB at 8 SIMD-groups of 16-bit counts)
[I]. Technique 1 brings the same frames to 11 to 15 bits, 2 passes at
d = 8 [I, Q5 and ranking].

### Q5. Key-only 64-bit, 32 + 32, or indirect: which moves fewer bytes?

**Conclusion: for Spinext's keys all three move 8 bytes per key per
pass today; a 32-bit key-only sort halves that once the sorted bits
plus the record index fit in 32 bits, which technique 1 makes
possible on frames up to the whole surface if the record index is
narrowed to the frame's count. The byte saving matters little at these
sizes; the threadgroup-memory saving (twice the keys per block, twice
the one-threadgroup threshold) matters more.**

- Today: the sorted part is 24 to 26 bits above a 21-bit record index
  (design/007), so 45 to 47 meaningful bits: a 64-bit key-only word
  (8 B per key per pass) and a 32-bit key with a 32-bit payload (8 B)
  move the same bytes [I]. An indirect sort (sort 32-bit keys with
  their index, gather after) adds a gather of w bytes per key and
  helps only when the payload exceeds the index [I].
- After technique 1: (tile row, tile column) is 11 bits at 640 × 400,
  T16, and 13 bits on the whole Glyph surface at T16 (6 + 7 bits,
  audit §5 table) [I]. The record index is the key's position, below
  the key count; at 69,529 keys 17 bits suffice. 13 + 17 = 30 bits
  fit a 32-bit word [I]. A 32-bit key-only sort then moves 4 B per key
  per pass.
- Fuchsia's sort packs key and value into one 64-bit keyval, which
  vulkan_radix_sort's README credits for Fuchsia's 3% lead on
  key-value sorts at 2^25 [V README].
- forge-sort's own figures show 64-bit types at about a third of
  32-bit throughput at 16M (918 against 2,802 Mk/s) [V README].

### Q6. Which designs are stable, and at what cost?

**Conclusion: every LSD design is stable by construction and so are
the merge sorts that break ties toward the first run; MSD designs that
scatter with atomics are not. No source measures the cost of
stability separately. Spinext needs stability: technique 1 rests on
it, and so do clip-key ties (design/006, Stage 2).**

- Stable: Onesweep, CUB LSD, Gridwise, Spinext's paths, VkRadixSort
  [I, LSD], ModernGPU mergesort (odd-even transposition in the
  blocksort, A before B on ties) [V docs], CUB `StableSort*` [V docs],
  MLX (takes from the second run only on strict less-than) [I, from
  the kernel as read].
- Not stable or not stated: Stehle and Jacobsen (unstable, V survey),
  forge-sort (atomic scatter, not stated, V; likely unstable, I), CUB
  `DeviceSegmentedSort::SortKeys` and `DeviceMergeSort::SortKeys`
  ("not guaranteed to be stable") [V docs], FidelityFX (not stated)
  [V].
- Cost: stable in-tile ranking uses one SIMD-group ballot per digit
  bit (Onesweep's warp-level multisplit after Ashkiani et al.) [V
  survey; Ashkiani §5.4]. Spinext already pays this [V sort.metal].

### Q7. What a mostly unchanged input allows (D-33)

**Conclusion: merging a sorted delta into a retained sorted run moves
fewer bytes than a full sort when the delta is below about a third to
a half of the run, but at Spinext's sizes bytes are not the main cost.
The delta path pays only if it also uses fewer dependent dispatches
than the full sort it replaces: against the chosen path (19 to 25
dispatches) it does; against a two-pass look-back sort (5 dispatches)
it saves little in sort time. Its larger saving is in place, which is
outside this study. Reading a damaged range out of a retained index
is a search, not a sort.**

Techniques found:

- **Merge Path** (Odeh et al. 2012; Green, McColl, Bader 2012):
  merging sorted A and B is a staircase path through an |A| × |B|
  grid; p equally spaced cross diagonals cut it into p equal pieces,
  each found by a binary search of O(log n) comparisons, and each
  piece is merged independently and lock-free; time O(n/p + log n),
  work O(n + p log n) [V, Green et al. §1.3, §2.1]. On the GPU one
  kernel finds the partitions and a second merges, each block moving
  a window of Z elements per step through shared memory [V, Green et
  al. §2.2 to §2.4, §3.1]. The partition kernel's time is negligible
  against the merge (Figure 4, 1M to 10M elements, Fermi) [V].
  The method merges arrays of different sizes; the paper measures
  only equal sizes [V §3].
- **ModernGPU merge**: the same structure, partition kernel then
  merge kernel, tiles of NT × VT (128 × 11 in the example), ties
  taken from A first, throughput "greater than half peak bandwidth"
  [V merge.html].
- **Locality sort** (ModernGPU): mergesort with early exit for tiles
  already in order; for nearly sorted input [V segsort.html].
- **Spinel's own note**: the place kernel's header says raster keys
  are already sorted in YX order, which would let the composition's
  sort become "a merging problem" and let place bin keys [V,
  `spn/platforms/vk/shaders/place_ttpk.comp:12-26`]. Spinel never
  built it: every seal sorts all TTCKs again (Q8).

**Cost model** [I throughout]. N = keys in the retained run, D =
inserted keys (new or moved instances' keys), R = removed keys,
w = 8 B, P = passes, δ = dependent-dispatch cost (about 5 µs),
B = effective bandwidth of the kernels concerned.

Full sort of the N keys every frame:

```
chosen path:   dispatches 1 + 6P   bytes 3wPN
look-back:     dispatches 3 + P    bytes wN + 2wPN
```

Delta path, three steps:

```
(a) sort the D keys        as above with D for N, or 1 to 2
                           dispatches in one threadgroup if D is small
(b) drop the R stale keys  flag, scan, compact: 2 to 4 dispatches,
    from the run           about 2wN bytes (read N, write N - R)
(c) merge run and delta    partition + merge: 2 dispatches,
    (Merge Path)           2w(N - R + D) bytes; partition reads
                           about (N + D)/T · log2(N + D) keys
```

Totals, with (a) on the same path as the full sort and R ≈ D:

```
bytes, chosen path:  4wN + (3P + 2)wD   against 3wPN
  crossover  D/N < (3P - 4)/(3P + 2)  : P=2 0.25, P=3 0.45, P=4 0.57
bytes, look-back:    4wN + (2P + 3)wD   against (2P + 1)wN
  crossover  D/N < (2P - 3)/(2P + 3)  : P=2 0.14, P=3 0.33, P=4 0.45
dispatches:          d(a) + 4 to 6      against d(full)
```

Time: t = δ · dispatches + bytes / B. Worked instance at N = 70,000,
P = 4, D = 0.05 N, look-back on both sides: bytes fall from 5.0 MB
to 2.5 MB; at B = 50 GB/s (the sort's proportional rate above) that
is about 50 µs saved, at the 385 GB/s copy bound about 6 µs; the
dispatches rise from 7 to between 7 and 13, 0 to 30 µs added. Against
the chosen path the dispatch count falls from 25 to under 13, about
60 µs or more saved before bytes. A delta small enough for one
threadgroup gives d(a) = 1 to 2 [I].

Conditions the model leaves out: on a scroll or drag every moved
instance changes its tile fields, so D approaches N and the delta path
loses; keys are packed per frame (design/007), so a retained run needs
a packing that is stable across frames; and finding which retained
keys are stale needs a per-instance changed flag or a second sort of
removals.

**Sorting only the damaged range.** If the index holds keys sorted by
(tile row, tile column, instance), the keys of a damage box are one
contiguous range per tile row of the box: 2 binary searches per row
(one dispatch, about log2 N reads each) give the ranges, which
segment and composite can read in place or a copy kernel can gather
(1 dispatch, w bytes per key in the damage) [I]. Spinext today already
places only the damage box's keys (design/006 Stage 3; place.rs), so
this saves only the sort of those keys, at the price of maintaining
the index.

**A k-way merge of place's runs instead of a sort.** Each place item's
keys are written in row-major tile order [V, place.rs:12-13], so
place's output is M sorted runs, one per item. Merging M runs pairwise
takes ⌈log2 M⌉ merge rounds of 2 dispatches, 24 dispatches for
Glyph's 2,223 instances [I], more than the radix sort. This is not a
gain at Spinext's item counts.

### Q8. What renderers do instead of or around a global sort

**Conclusion: Spinel and Gaussian splatting do what Spinext does (one
global radix sort of (tile, depth) keys, then per-tile runs found by
comparing neighbours). Vello's compute pipeline replaces the sort with
binning that keeps draw order without sorting, at the cost of a fixed
bin structure and buffer sizes estimated ahead of time.
`vello_hybrid`, Forma's CPU path and Rive sort on the CPU. No
renderer studied keeps a sorted index between frames.**

- **Spinel.** Raster builder: one indirect radix sort of TTRK keys per
  flush, with an 11-bit cohort field so a batch of rasters shares one
  sort; composition: place writes TTCK keys, the seal sorts all of
  them (5 passes, capacity 2^20) and then segments them into per-tile
  runs [V radix-sort-fuchsia.md A5; `spn/platforms/vk/composition_impl.c`
  lines 29-34 and 484-518]. Unsealing to place more rasters does not
  reset the keys, and the next seal sorts the whole array again [V,
  `composition_impl.c:799-812` and 484-518]. Gives up: nothing
  incremental; every seal pays the full sort.
- **Vello, compute pipeline.** No key sort. The binning stage takes
  draw objects 256 per workgroup, sets one bit per (object, bin) in
  workgroup bitmaps (bins of 16 × 16 tiles of 16 pixels), allocates
  each bin's chunk with one atomic add per bin and workgroup, and
  writes object indices in bit order, so each chunk is in draw order
  [V, `VELLO/vello_shaders/shader/binning.wgsl:41-52, 133-199`;
  `shared/config.wgsl:46-51`]. Coarse visits a bin's chunks in
  partition order, prefix-sums their counts and reads them back in
  draw order [V, `coarse.wgsl:213-261`]. Draw order per bin is
  deterministic; the chunk addresses are not, since they come from
  an atomic [I]. Gives up: buffer sizes are estimated on the CPU;
  overflow sets failure flags, and the "robust" mode reads the bump
  counters back to resize [V, `VELLO/vello/src/render.rs:131-134,
  528-530`]. design/007's claim that binning gives up deterministic
  order holds for memory layout, not for the order coarse consumes
  [I].
- **`vello_hybrid`** (this checkout has `sparse_strips/vello_hybrid`,
  not `vello_gpu`). Tiles of a path are sorted on the CPU with an
  unstable sort of 64-bit (y, x, line) words; the comment notes only
  (y, x) is needed for correctness [V,
  `VELLO/sparse_strips/vello_common/src/tile.rs:375-385, 477-481`].
  No global sort across paths: commands are appended per row in draw
  order [V, `vello_cpu/src/coarse/bucketer.rs:26-60`; I that
  `vello_hybrid` shares this scheme].
- **Forma.** CPU: every frame rasterizes all lines to pixel segments
  and sorts them in parallel with an unstable sort by (tile y, tile x,
  layer) [V, `third_party/fuchsia/surpass/src/rasterizer/mod.rs:121-131`;
  `third_party/fuchsia/forma/src/renderer/cpu.rs:139-145`]; a per-tile
  cache skips painting unchanged tiles, not sorting [V, cpu.rs:147-170].
  GPU: the backend calls a `renderer` crate at `../gpu/renderer`
  (`forma/Cargo.toml:7`), which is not in the Fuchsia checkout's
  working tree; whether it sorts on the GPU is not known.
- **Rive.** Draws get 64-bit sort keys sorted with `std::sort` on the
  CPU; no GPU sort [V via rive-renderer.md items 7 and "Against
  design/007"; not re-read].
- **Gaussian splatting (Kerbl et al. 2023).** Each Gaussian is
  duplicated per overlapped 16 × 16 tile; keys are 64-bit with depth
  in the low 32 bits and the tile index above; one global CUB radix
  sort per frame; each tile's range is found by one thread per key
  comparing its tile with its neighbours' [V, arXiv 2308.04079 §6,
  §7.1, Appendix C]. No sort timing is reported [V].

### Q9. Fastest published figures, normalized

**Conclusion: the best published rate is Onesweep's, about 0.73 of a
V100's measured copy bandwidth by the traffic model; on Apple GPUs the
best measured sort is Spinext's own ranked path at 2^24 (0.203 of the
M1 Max's copy bound) and Gridwise's 64-bit pass (0.29 of its copy).
At Spinext's sizes the normalization means little: at 69,529 keys the
chosen path runs at about 0.07 of copy because fixed cost dominates.**

Normalization [I]: modelled bytes per key are the survey's (w + 2wP
for Onesweep, 3wP for reduce-then-scan); fraction of copy = keys/s ×
bytes per key / the device's copy bandwidth as measured by the source
or its companion; keys/s at 385 GB/s = keys/s × 385 / that copy
bandwidth. Rows with no measured copy bandwidth are left blank;
nominal figures stated by a source are marked.

| Source | Hardware | Keys | n | Reported | Copy BW (source) | B/key | Fraction of copy | Keys/s at 385 GB/s |
|---|---|---|---|---|---|---|---|---|
| Onesweep (GTC 2020) | V100-SXM2 | 32-bit | 64M | 16.615 GKey/s | 808 GB/s (Gridwise docs) | 36 | 0.74 | 7.92 G |
| Onesweep (GTC 2020) | V100-SXM2 | 64-bit | 64M | 4.319 GKey/s | 808 GB/s (Gridwise docs) | 136 | 0.73 | 2.06 G |
| CUB before Onesweep | V100-SXM2 | 64-bit | 64M | 2.324 GKey/s | 808 GB/s | not modelled | | 1.11 G |
| Onesweep | A100-80GB | 32-bit | 256M | 29.4 GKey/s | not measured | 36 | | |
| Gridwise pass | V100 | 64-bit key + 32-bit value | 2^24 | 308 GB/s per pass | 808 GB/s | 24 per pass | 0.38 | |
| Gridwise pass | M1 Max | 64-bit key + 32-bit value | 2^24 | about 100 GB/s per pass | 360 to 370 GB/s | 24 per pass | 0.29 | |
| Spinext ranked, lo 28, Spinel-like | M1 Max | 64-bit, 5 passes | 2^24 | 654 Mkeys/s | 385 GB/s | 120 | 0.203 | 0.654 G |
| Spinext ranked, lo 0, uniform | M1 Max | 64-bit, 8 passes | 2^24 | 230 Mkeys/s | 385 GB/s | 192 | 0.115 | 0.230 G |
| Spinext chosen, random | M1 Max | 64-bit, 6 passes | 69,529 | 389 µs (0.179 Gkeys/s) | 385 GB/s | 144 | 0.067 | 0.179 G |
| Merrill, Grimshaw TR | GTX 285 | 32-bit | ≥ 16M | 550 Mkeys/s | 136 to 149 GB/s, stated device maximum | 96 | 0.35 to 0.39 (nominal) | 1.42 to 1.56 G (nominal) |
| forge-sort | M4 Pro 20-core | u64 | 16M | 1,174 Mk/s (no copy) | 273 GB/s stated, not measured | not modelled | | 1.66 G (nominal) |
| Stehle, Jacobsen | Titan X Pascal | 64-bit | 2 GB | about 3.8 to 4.0 GKey/s | not measured | data dependent | | |
| vulkan_radix_sort | RTX 5080 | 32-bit | 2^25 | 16.59 GItems/s | not measured | | | |
| Multisplit radix sort | GTX 1080 | 32-bit | not stated | about 3.0 Gkeys/s | not measured | | | |
| VkRadixSort single | RTX 3070 | u32 | 1M | 18.973 ms (52.7 Mkeys/s) | not measured | | | |
| Satish et al. | GTX 280 | 32-bit float | not stated | 187 Mkeys/s | not measured | | | |
| Decoupled Fallback scan (reference, not a sort) | M1 Max | 32-bit scan | 2^25 | 98.4% of memcpy | own memcpy | 8 | 0.98 | |

Sources: survey comparison table and Gridwise figures; sort.md Table 4;
s4-timing item 4; forge-sort, vulkan_radix_sort and VkRadixSort
READMEs; Ashkiani et al. abstract. Spinext's B/key for the 2^24 rows
is 3wP (the chosen structure).

## Techniques ranked

Ranked by expected gain on Spinext's frames (20 to 70,000 frame keys,
3 to 4 packed passes; batch piece sorts at about 2^15) against risk.
Gains are [I] until measured by design/009's harness.

**1. Sort only the tile fields; carry instance order in the input.**
- What: place writes candidates numbered by item, items being clip
  groups in group order and then instances in ascending k, tiles
  row-major within an item [V, `spinext-metal/src/model/place.rs:9-13,
  234-262`]. On a frame without clip groups the input is therefore
  already in ascending k within every tile, and a stable sort on
  (tile row, tile column) alone yields the same bytes as the sort on
  (row, column, k, slot) [I]. With clip groups it holds only if each
  clip item is placed just before its first instance's item (ties by
  R13's outermost-first order) [I]; today clip items come first.
- Gain: 26 to 13 sorted bits on Glyph at T16 (4 to 2 passes), 24 to
  11 at 640 × 400 (3 to 2), and fewer on small typing damage boxes
  [I, field widths from audit §5]. At about 31 µs per chosen-path
  pass that is 31 to 62 µs per frame plus the passes' share of
  proportional time; it also enables the 32-bit key of Q5.
- Replaces: the k and slot fields in the sorted range; nothing in the
  sorter (only `lo` changes).
- Risk: low; it changes place's item order only for clip groups.
- Confirm: byte equality of the sorted buffer with
  `sort_reference(keys, full lo)` on every corpus frame including
  clipped ones; then the frame's sort stage time at the new `lo`.
- Does not apply to the piece sort: its least significant sorted
  field (column) is not in input order [I].

**2. One-threadgroup sort below a CPU-chosen threshold.**
- What: one threadgroup holds the keys (4,096 64-bit or 8,192 32-bit
  in 32 KB, more if they stream from device memory as the ranking
  scatter does) and runs all P passes inside one dispatch, with no
  cross-threadgroup communication (VkRadixSort single; MLX block sort
  as the comparison-based alternative) [V records]. The CPU picks it
  when the candidate count is under the threshold (Q3).
- Gain: typing frames (20 to 2,587 keys, sort stage 131 to 321 µs) and
  median piece sorts fall to 1 to 2 dispatches; expected tens of µs
  [I, not measured on any Apple GPU].
- Replaces: the whole pass chain for small frames.
- Risk: low to moderate; a second sort path to keep byte-identical.
- Confirm: harness sweep of the one-threadgroup sort against the
  look-back path at 20 to 16,384 keys and 1 to 4 passes on packed
  keys; the crossover sets the threshold.

**3. Fewer dispatches per pass for large frames.**
- (a) The look-back path, already built: 3 + P dispatches, 0.40 to
  0.93 of the chosen path's time on unpacked keys [V s4-timing item
  4]. Risk: moderate (Decoupled Fallback correctness; tested in the
  crate). Confirm: F2, the three paths on packed keys at each frame's
  `lo`.
- (b) A reduce-then-scan pass whose scan is one threadgroup: at
  70,000 keys and blocks of 1,024 the count table is 69 × 256 words,
  which one threadgroup can scan, so a pass is count, scan, scatter:
  1 + 3P dispatches, with no waiting between threadgroups [I; the
  four-dispatch scan is `metal.rs:17-20`]. Risk: low. Confirm: same
  harness run.
- Replaces: the four-dispatch scan, or count and scan together.

**4. MSD split with a fused in-threadgroup finish.**
- What: forge-sort's shape: histogram, prefix, scatter into 256
  buckets, then each bucket sorted in one threadgroup: 4 dispatches
  for any key width it handles [V README]. For frame keys the MSD
  digit would be the tile row [I].
- Gain: over technique 1 plus 3(a) (5 dispatches), about 1 dispatch.
- Risk: high; forge-sort's scatter uses atomics (not stable), buckets
  can exceed a threadgroup on skewed rows (its README notes narrow
  ranges are slower), and its licence is AGPL-3.0.
- Confirm: a skew test with all keys in one tile row.

**5. Binning in draw order (Vello) for the tile fields.**
- What: once only the tile fields are sorted (technique 1), a
  bitmap-and-chunk binning by damaged tile, read back in partition
  order, replaces the radix passes [V Vello record; I for Spinext].
- Gain: uncertain; about the same dispatch count as a two-pass sort.
- Risk: high; output layout not byte-identical, so stage checks would
  compare per-tile order, not buffers.
- Confirm: only if technique 1 plus 3 leaves sort dominant.

**6. Persistent index with Merge Path (D-33).**
- Gain to the sort: per Q7, positive against the chosen path, small
  against a two-pass look-back sort; the main saving is place's.
- Risk: high (state across frames, stale-key removal, packing stable
  across frames).
- Confirm: the flattening design's own measurement; for the sort,
  time a merge of D sorted keys into N at D/N from 0.01 to 0.5.

Lower: wider digits (Q4; superseded by technique 1); a k-way merge of
place's runs (Q7; more dispatches).

## Technique 1, checked on the CPU model

**Conclusion:** the claim holds. A stable sort on (tile row, tile
column) alone is byte-identical to the sort on all four fields on
every pass of every frame without clip groups; with clip groups it
differs only in tiles that hold a clip key, and placing each clip item
just before its first instance's item removes the difference. Only
`lo` changes: the fields run from the top bit down as row, column, k,
slot, so the restricted sort is `sort_reference(keys, key.tile_lo())`.

The check ([gpu-sort-study-probe/sort_fields.rs](gpu-sort-study-probe/sort_fields.rs),
a test file run in a scratch copy of `spinext-metal/tests/`, 6.2 s in
release) takes the keys the packed model's place stage emits and
compares A, the reference sort on the full range, with B, the same
sort on the tile fields only. Counts are frame × tile size renders
(T4, T8, T16), whole-surface damage, then banded passes.

| group | frames | whole passes, identical / different | banded passes, identical / different |
|---|---|---|---|
| corpus, no clip groups | 1551 | 1551 / 0 | 7810 / 0 |
| corpus, clip groups | 444 | 199 / 245 | 1531 / 701 |
| generated, no clip groups | 222 | 222 / 0 | 379 / 0 |
| generated, clip groups | 120 | 95 / 25 | 259 / 73 |
| multi-app plain | 45 | 45 / 0 | 225 / 0 |
| multi-app rounded (all clipped) | 45 | 0 / 45 | 6 / 219 |
| per-stage scenes, no clip groups | 24 | 24 / 0 | 62 / 0 |
| per-stage scenes, clip groups | 24 | 6 / 18 | 21 / 54 |

- **Why clip groups differ.** Place emits clip items first, so a clip
  key (k = its first instance f, slot 0) lands ahead of instance keys
  with k < f in the same tile. On rounded Glyph at T4, A gives
  (k 1, slot 1), (k 101, slot 0) where B gives them reversed. The
  difference reaches the pixels: B's composite differs on all 45
  whole-surface rounded passes.
- **The item order that removes it.** Each clip item moved to just
  before its first instance's item, ties in group order, run through
  the model's own `place_packed`: on all 3,220 passes with clip groups
  the sorted fields, the records' contents, the counts and the
  composite's pixels equal A's. The key bytes are not identical,
  because record indices are renumbered; segment and composite do not
  depend on the numbering (read in `composite.rs`, `segment_packed`
  and `place_with`).
- **Bands** change nothing: each band rebuilds its items in the same
  order.
- **Bits and passes** (minimum / median / maximum where given):

| group | A bits | B bits | A passes | B passes |
|---|---|---|---|---|
| corpus | 6 to 19 | 3 to 12 | 1 to 3 | 1 to 2 |
| multi-app, whole surface | 18 / 21 / 26 | 10 / 12 / 15 | 3 / 3 / 4 | 2 / 2 / 2 |
| generated | at most 13 | at most 8 | at most 2 | at most 1 |

  The tests' Glyph scene is 640 × 400 (a 25 × 40 tile box at T16):
  there A is 21 bits and 3 passes (22 bits rounded) and B 11 bits and
  2 passes. The 26 to 13 bits of technique 1's entry is the 1280 × 800
  scene, which this check did not run.
- **The check can fail.** With B run on reversed input it reports
  differences on 45 of 45 multi-app passes, 390 of 1,539 corpus passes
  without clip groups and 67 of 91 generated ones; a pass in which no
  tile holds two keys cannot differ.

Not checked: the GPU's place stage (its keys equal the model's byte
for byte in the stage tests, so the order is the same by those tests);
the time saved, which needs the harness.

## Source records

Template: algorithm; pass structure; memory; dispatches (n, bits);
read-backs; reported performance; fit to Metal on Apple GPUs and to
Spinext's packed keys; licence.

### Renderers

**Spinel** (Fuchsia, `spn/`)
- Algorithm: Fuchsia's `radix_sort`, indirect, 64-bit keyvals [V
  radix-sort-fuchsia.md A5].
- Passes: 5 for both TTRK (raster builder) and TTCK (composition)
  sorts [V ibid.].
- Memory: capacity 2^20 keyvals; even buffer inside the TTCK buffer
  after its header, odd buffer separate [V ibid.].
- Dispatches: Fuchsia's sequence (radix-sort-fuchsia.md A3), then
  segment dispatch and segment [V `composition_impl.c:484-570`].
- Read-backs: none; count read on the GPU [V].
- Performance: none published.
- Fit: same structure as Spinext; its author's comment on merging
  sorted raster keys is the only incremental idea found [V
  `place_ttpk.comp:12-26`].
- Licence: BSD-style (Fuchsia) [V file headers].

**Vello compute** (`VELLO/vello_shaders/shader/`)
- Algorithm: binning plus per-bin merge of partitions in coarse; no
  sort [V].
- Passes: binning (one workgroup per 256 draw objects), tile
  allocation, coarse [V file list; binning.wgsl; coarse.wgsl].
- Memory: per-workgroup bitmaps of 8 slices × 256 bins; per-bin chunk
  headers per partition [V binning.wgsl:45-52].
- Dispatches: fixed per frame [V; I for the count].
- Read-backs: none in the default path; the robust path reads bump
  counters [V render.rs:131-134, 528-530].
- Fit: technique 5.
- Licence: Apache-2.0 OR MIT OR Unlicense (shaders) [V headers].

**`vello_hybrid` / sparse strips** (`VELLO/sparse_strips/`)
- CPU unstable sort of 64-bit tile words per path; GPU draws strips
  [V tile.rs:375-385, 477-481]. No GPU sort [V, no sort in
  `vello_sparse_shaders/shaders`]. Licence Apache-2.0 OR MIT [V].

**Forma** (`third_party/fuchsia/`)
- CPU parallel unstable sort of pixel segments by (tile y, tile x,
  layer) every frame [V surpass rasterizer/mod.rs:121-131]. GPU
  backend source absent locally. Licence BSD-style
  (`third_party/fuchsia/LICENSE`) [V].

**Gaussian splatting**, Kerbl et al. 2023, arXiv 2308.04079 (ar5iv
HTML read)
- One global 64-bit (tile, depth) CUB radix sort per frame; per-tile
  ranges by neighbour comparison [V §6, Appendix C]. No timing.
  Licence of the paper's code not checked.

### Small-n and merge sources

**MLX sort** (`ml-explore/mlx`, `mlx/backend/metal/kernels/sort.h`,
`mlx/backend/metal/sort.cpp`; GitHub, read 2026-12-17)
- Algorithm: merge sort after CUB's, credited in a header comment;
  each thread sorts its elements with an odd-even transposition
  network, then threadgroup merges double the run length using a
  merge-path partition and a serial merge per thread [V sort.h].
- Pass structure: one block sort; for larger rows, per doubling one
  partition kernel and one merge kernel [V sort.cpp].
- Memory: block of threads × 4 elements in threadgroup memory [V].
- Dispatches: 1 if n ≤ block (≤ 1,024 8-byte or ≤ 2,048 4-byte),
  else 1 + 2⌈log2(n / block)⌉ [V sort.cpp].
- Read-backs: none; sizes from array shapes on the CPU [V].
- Performance: none found.
- Fit: the one-dispatch block sort fits technique 2 below 1,024
  64-bit keys; the multi-block path grows with n.
- Licence: MIT, Apple [V LICENSE].

**ModernGPU** (1.0 documentation, moderngpu.github.io merge.html,
mergesort.html, segsort.html)
- Algorithm: Merge Path partition then merge; mergesort = CTA
  blocksort (NT 256, VT 7, 1,792 keys) plus global merge passes;
  segmented and locality sorts on the same base with early exit [V].
- Dispatches: mergesort 1 + 2⌈log2(n / 1792)⌉; segmented sort per
  pass a partition kernel and a merge kernel draining work queues [V].
- Read-backs: none stated.
- Performance: mergesort about half the fastest radix sort on large
  32-bit arrays; merge above half of peak bandwidth; hardware not
  stated in the text [V].
- Fit: blocksort is a model for technique 2; merges for Q7.
- Licence: BSD 2-clause, Sean Baxter 2016 [V LICENSE.md]. The 2.0
  repository's contents were not confirmed to include mergesort [V
  README silent].

**CUB segmented and merge sorts** (CCCL API pages; NVIDIA/cub PR #357)
- Segmented: segments partitioned on the GPU into small, medium and
  large groups; warp-scope merge sort (virtual sub-warps) for small,
  block radix sort for large; separate kernels so large segments do
  not limit occupancy; one CTA per segment when segments are few;
  stable only in `StableSort*` [V]. A100 median 61× over
  `DeviceSegmentedRadixSort` on sparse-matrix segment sizes [V PR].
- Merge sort: stable only in `StableSort*`; slower than radix sort for
  arithmetic types per the page [V].
- Read-backs: not described.
- Licence: not verified (CCCL's licence not opened).

**Merge Path** (Odeh, Green, Mwassi, Shmueli, Birk, IPDPS Workshops
2012, pp. 1611-1618, DOI 10.1109/IPDPSW.2012.202) exists as described
[V search]; its PDF did not yield text to the fetch tool, so its
content is taken from Green et al. §1.3 and §2.1 [I].

**GPU Merge Path** (Green, McColl, Bader, ICS 2012, pp. 331-340,
https://www.cs.ucdavis.edu/~amenta/f15/GPUmp.pdf)
- Two kernels (partition, merge); w-wide binary search on the
  diagonals; windows of 512 merged elements per 128-thread block on
  Fermi; 112 blocks best for 1M floats [V §2.2, §3, Figure 3].
- Performance: about 10× Thrust's merge and 20× to 50× a serial x86
  merge, Tesla C1060 and Fermi M2070 (150.3 GB/s), 1M to 100M
  elements per array [V abstract, §3, Table 1]; absolute rates only
  in figures.
- Fit: Q7's merge step. Licence: n/a (paper).

**Ashkiani et al., GPU Multisplit** (extended version, arXiv 1701.01189
via ar5iv, of PPoPP 2016)
- Stable partition into up to 256 buckets; warp ballots, one per
  bucket-ID bit; prescan, scan, postscan; GTX 1080: 18.93 Gkeys/s
  multisplit, about 3.0 Gkeys/s for a multisplit radix sort of 32-bit
  keys [V abstract, §4.1, §5.4]. Results sections not read.
- Fit: the ranking primitive Spinext already uses.

**Schmid, Pisani, Cáceres, Borin 2022**, "An evaluation of fast
segmented sorting implementations on GPUs", Parallel Computing, DOI
10.1016/j.parco.2021.102889: exists [V via search listing]; compares
merge-based and "fix sort" segmented sorts on seven GPUs; full text
not read.

### Implementations

**VkRadixSort** (Mirco Werner, GitHub README)
- 8-bit LSD, 256-thread workgroups; single variant one dispatch,
  multi variant histogram and scatter per pass (8 dispatches for
  32-bit); u32 keys, 64-bit needs shader changes; based on Embree's
  sorting kernel [V]. RTX 3070, 1M u32: 18.973 ms single, 30.04 ms
  and 20.91 ms multi at two settings [V]. Stability not stated.
- Fit: technique 2's structure. Licence: MIT [V].

**GPUSorting** (Thomas Smith, GitHub README)
- DeviceRadixSort (reduce-then-scan) and OneSweep (chained scan),
  after CUB; SplitSort, a hybrid radix-merge segmented sort, "proof
  of concept"; OneSweep at "your own risk", not for Apple [V].
  Figures only in images. Licence MIT [V survey].

**FidelityFX Parallel Sort** (GPUOpen page)
- 4-bit digits, five steps per pass, 32-bit keys with optional
  32-bit payload, direct and indirect execution, RDNA-tuned; no
  figures; stability not stated [V]. Licence MIT [V].

**vulkan_radix_sort** (jaesung-cs, GitHub README)
- Reduce-then-scan (upsweep, spine, downsweep); count from a GPU
  buffer bounded by a CPU maximum; 32-bit keys and pairs; RTX 5080,
  2^25: 16.59 GItems/s keys, 9.96 key-value; CUB 22.55 and 11.74;
  Fuchsia 15.77 and 10.22 [V]. Lineage unknown (survey). Licence MIT
  [V].

**forge-sort** (docs.rs README)
- MSD histogram, prefix, atomic scatter into 256 buckets, fused
  three-pass LSD per bucket: 4 dispatches, one encoder; about 22 KB
  of threadgroup memory; M4 Pro, random u32: 0.67 ms at 10K, 0.72 ms
  at 100K, 1.28 ms at 1M, 6.21 ms at 16M; u64 918 Mk/s at 16M (1,174
  without copies); GPU dispatch overhead about 0.6 ms; slower on
  narrow ranges [V]. Stability not stated. Lineage unknown.
- Licence: AGPL-3.0 or commercial [V].

**AppleNumericalComputing, 05_radix_sort** (README)
- Ha et al. 2-bit sort, 16 shifts, about 22 dispatches per shift,
  M1 Mac mini; CPU sorts win below 8M; uncoalesced writes cost little
  on Metal; early-out adds 25% to 70% (50% to 100% in another
  section) [V]. Licence not stated on the page read; MIT per the
  survey.

**Gridwise** and **Decoupled Fallback**: not re-read; see
radix-sort-gridwise.md and the survey. Apache-2.0 and MIT [V survey].

### Papers covered by the survey, not re-read

Satish et al. 2009; Merrill and Grimshaw 2010; Stehle and Jacobsen
2017; Onesweep 2022; Decoupled Fallback 2025: the survey's records
stand. Its gaps relevant here (small-n behaviour) are not filled by
these papers as summarized, so they were not fetched again. Merrill
and Garland 2016 was located (NVIDIA technical report NVR-2016-002,
research.nvidia.com) and not read.

## Not known / unread

- **Measurements.** Every gain above is unmeasured. Needed from the
  design/009 harness: F2 (the paths on packed keys); a
  one-threadgroup sort at 20 to 16,384 keys; the cost of an indirect
  dispatch with zero threadgroups (decides whether merge passes can
  be capped); a merge of D into N; the frame sort at technique 1's
  `lo`.
- **Not existing as described.** `vello_gpu`: the checkout has
  `vello_hybrid`, whose tile sort is on the CPU, not the GPU. Forma's
  GPU sort: the GPU `renderer` crate is not in the Fuchsia checkout;
  Forma's GitHub repository is not on the fetch list and would answer
  whether it sorts on the GPU.
- **Not found or not read.** Odeh et al. full text (PDF not readable
  by the fetch tool); Stehle and Jacobsen's local-sort threshold
  (ar5iv page empty); Schmid et al. full text (publisher DOI not on
  the list as a page; it would give the fix-sort and merge crossovers
  by segment size); Merrill and Garland 2016 (located, not read);
  Multisplit results sections; CUB's source and CCCL's licence; CUB
  segmented sort's default thresholds (the 300 is from a search
  summary); ModernGPU 2.0 source; GPUSorting, FidelityFX and
  vulkan_radix_sort sources (READMEs and pages only); chart-only
  figures in GPUSorting, VkRadixSort, ModernGPU and
  AppleNumericalComputing; MLX sort timings (none found).
- **Inferred, to check.** That place's input order makes the k field
  redundant (technique 1) on every frame without clip groups; that
  the MLX merge is stable; that forge-sort's 0.6 ms is mostly
  submission and wait.
