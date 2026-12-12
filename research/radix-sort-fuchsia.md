# Findings: Fuchsia's `radix_sort` (Vulkan)

Status: Findings · Date: 2026-12-12
Commit read: `e6d45db4f47ad782e436af136eeead11dbfa268a` (Fuchsia checkout, read from history only)
Charter: [radix-sort.md](radix-sort.md) (section A)

Conventions. [V] means verified by the researcher in the source at the cited
location; [I] means inference. Citations are `path:line` at the commit above,
with these abbreviations:

- `rs/` = `src/graphics/lib/compute/radix_sort/platforms/vk/`
- `rs-README` = `src/graphics/lib/compute/radix_sort/README.md`
- `spn/` = `src/graphics/lib/compute/spinel/`

The notes describe behaviour and design in prose. They contain no code from the
source. Where a value depends on the per-vendor target, the 64-bit NVIDIA
target is used as the running example unless stated otherwise.

## Summary

- A least-significant-digit radix sort with a fixed 8-bit digit (256 bins). A
  sort of `k` key bits runs ceil(k/8) passes over whole bytes, taken from the
  most significant end of the keyval. [V] `rs/shaders/push.h:14-20`,
  `rs/radix_sort_vk.c:783-786`
- Keyvals are 32-bit or 64-bit unsigned integers; the width is fixed per
  compiled target, and the number of key bits is a per-call argument. Bits below
  the sorted bytes travel as payload. [V] `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:84-97,197-199`
- Partial digits are not masked: the whole last byte is sorted, so the result
  is a stable sort on 8·ceil(k/8) bits, not on exactly `k` bits. [V]
  `rs/shaders/scatter.glsl:234-239`, `rs/shaders/histogram.comp:144-149`
- Per sort: one histogram dispatch that counts all passes' digits in a single
  read of the keys, one prefix dispatch (one workgroup per pass), then one
  scatter dispatch per pass. The scatter uses a single-pass "decoupled
  lookback" (chained) scan, so a pass is one dispatch. [V] `rs/radix_sort_vk.c:746-762,890-1033`
- The sort ping-pongs between two caller buffers ("even" and "odd"); the result
  lands in "even" if the pass count is even, otherwise "odd", and the call
  reports which. [V] `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:191-195`, `rs/radix_sort_vk.c:788`
- The key count may live only on the GPU ("indirect" sort): a one-thread init
  dispatch reads it and writes the dispatch sizes for the later stages. The key
  bit count must be known on the host. [V] `rs/shaders/init.comp:95-189`, `rs/radix_sort_vk.c:1133-1142`
- The input buffer is padded in place with all-ones keyvals up to a block
  multiple; the caller must size both keyval buffers with the library's
  formula. [V] `rs/radix_sort_vk.c:155-180,829-838`
- Count limit is below 2^30, because the top 2 bits of each lookback counter
  hold a status tag. Not checked at run time. [V] `rs/shaders/push.h:8-12,22-55`;
  the limit constant is defined but never referenced (searched the tree).
- The lookback partitions are zeroed once per sort, not once per pass: even and
  odd passes use different status encodings, so the final state of one pass is
  the "invalid" state of the next. [V] `rs/shaders/push.h:37-55`, `rs/radix_sort_vk.c:849-851`
- Spinel calls only the indirect 64-bit sort, twice per frame path: 35 key bits
  on raster keys (TTRK) and 36 key bits on composition keys (TTCK), each up to
  2^20 keys, so 5 passes and the result in the odd buffer. [V]
  `spn/platforms/vk/raster_builder_impl.c:938-950`, `spn/platforms/vk/composition_impl.c:504-518`

## A1. What a caller provides and gets back

### Instance and target

- [V] A "target" is a prebuilt binary blob for one vendor architecture and one
  keyval width. It holds a configuration header plus the SPIR-V modules.
  `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:32-39`, `rs/target.h:22-72`
- [V] The caller first queries the target's Vulkan requirements (extensions and
  feature bits to enable at device creation) with
  `radix_sort_vk_target_get_requirements`, then creates an instance with
  `radix_sort_vk_create(device, allocator, pipeline cache, target)`, and frees it
  with `radix_sort_vk_destroy`. `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:43-106`
- [V] Keyval size is implied by the target. `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:87`

### Buffer sizes, alignment and padding

`radix_sort_vk_get_memory_requirements(rs, count, out)` takes the maximum
expected count and returns sizes and alignments for four buffers.
[V] `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:108-173`, implementation `rs/radix_sort_vk.c:118-230`.

Let N be the maximum count, K the keyval size in bytes (4 or 8), S the scatter
block size (scatter workgroup size × scatter rows) and H the histogram block
size (histogram workgroup size × histogram rows).

| Buffer | Size | Alignment | Source |
|---|---|---|---|
| keyvals "even" and keyvals "odd" (two, non-overlapping) | K × round_up(round_up(N, S), H) | K × histogram subgroup size | [V] `rs/radix_sort_vk.c:165-180` |
| internal | (K + ceil(N/S) − 1) × 1024 bytes, plus 4K bytes for per-pass workgroup counters (present unless compiled out) | 4 × max(histogram subgroup size, prefix subgroup size) | [V] `rs/radix_sort_vk.c:187-222` |
| indirect (indirect sort only) | 96 bytes | 16 | [V] `rs/radix_sort_vk.c:227-228`, layout `rs/shaders/push.h:57-109` |
| count (indirect sort only) | at least 4 bytes | 4 | [V] `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:278` |

- [V] For N = 0 all sizes are zero and only alignments are set. `rs/radix_sort_vk.c:140-148`
- [V] The internal buffer layout is: K histograms of 256 32-bit counters (one per
  key byte), then ceil(N/S) − 1 partitions of 256 counters (the last scatter
  workgroup never publishes, so it gets none), then K 32-bit "virtual workgroup
  id" counters (one per byte pass). `rs/radix_sort_vk.c:183-212`, `rs/shaders/init.comp:153-161`
- [V] Usage flags required: keyval and internal buffers need storage and
  device-address usage; the internal buffer also needs transfer-destination in
  direct mode (it is cleared with a buffer fill command); the indirect buffer
  needs storage, device-address and indirect-argument usage. `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:139-155`
- [V] All buffers are accessed through device addresses pushed as push
  constants; the pipelines have no descriptor sets. `rs/radix_sort_vk.c:427-443`
- [V] Padding: before sorting, the library writes all-ones keyvals into the
  "even" buffer from index `count` up to round_up(round_up(count, S), H). The
  caller's input buffer is therefore written beyond `count`. `rs/radix_sort_vk.c:809-838`,
  indirect equivalent `rs/shaders/init.comp:126-143` and `rs/shaders/fill.comp:118-143`
- [V] The histogram counts keys up to the H-rounded count, while the scatter
  only moves keys up to the S-rounded count. The surplus padding keys are all in
  digit 255 and sort last, so they do not move any real key. `rs/radix_sort_vk.c:170-177,818-826`
- [I] After the sort, the result buffer holds the `count` sorted keyvals,
  followed by all-ones padding up to the S-rounded count; slots beyond that in
  the result buffer are not written by the final pass.

Worked example [I, arithmetic from the formulas above]: 64-bit NVIDIA target
(S = H = 256 × 10 = 2560), N = 2^20: 410 scatter blocks; each keyval buffer
is 8 × 1,049,600 = 8,396,800 bytes; internal is (8 + 409) × 1024 + 32 =
427,040 bytes. AMD GCN3 64-bit (S = H = 3584): 293 blocks, keyval buffers
8,400,896 bytes, internal 307,232 bytes.

### Sorting calls

There are four entry points: direct and indirect, each with a
descriptor-buffer form and a device-address form.
[V] `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:175-301`, `rs/include/radix_sort/platforms/vk/radix_sort_vk_devaddr.h:91-136`

- `radix_sort_vk_sort` (direct): arguments are key bits, count (host value),
  even, odd, internal buffers. Returns immediately if count ≤ 1 or key bits is
  0, reporting "even" as the result. [V] `rs/radix_sort_vk.c:711-716`
- `radix_sort_vk_sort_indirect`: arguments are key bits (host value), a buffer
  holding the 32-bit count, even, odd, internal and indirect buffers. Returns
  immediately only if key bits is 0; a GPU count of 0 or 1 still runs the
  pipeline. [V] `rs/radix_sort_vk.c:1063-1067`
- The device-address forms take caller-supplied callbacks for "fill buffer"
  and "dispatch indirect", so the library can sit below a Vulkan driver that
  lacks pure device-address versions of those commands. [V]
  `rs/include/radix_sort/platforms/vk/radix_sort_vk_devaddr.h:22-89`
- [V] Key bits above the keyval width are clamped to the width. `rs/radix_sort_vk.c:785`
- [V] Count must be below 2^30 and no larger than the count used for the memory
  requirements. Neither is checked at run time; debug builds assert only
  alignment and, for direct sorts, count > 0. `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:201-202,262-263`, `rs/radix_sort_vk.c:647-680`
- [V] An `ext` chain allows an optional timestamp extension (one GPU timestamp
  per stage). `rs/radix_sort_vk_ext.h:43-61`, `rs/radix_sort_vk.c:722-744`
- [V] The calls only record commands (push constants, dispatches, barriers)
  into the caller's command buffer. The caller supplies barriers before and
  after. The direct sort begins with a transfer write or compute read of the
  internal and even buffers; the indirect sort begins with a compute read of
  the count buffer. Both end with a compute write of the internal and result
  buffers. `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:206-215,267-274`
- [V] Output: the call returns which of the two buffers holds the sorted
  result (even if the pass count is even, else odd). `rs/radix_sort_vk.c:788,1142,1451-1453`

### How the count reaches the GPU

- Direct: the count is a host value used to size dispatches and the padding
  fill; it does not reach the shaders as a number. The scatter and histogram
  shaders learn the work size from the dispatch size only. [V] `rs/radix_sort_vk.c:809-916`
- Indirect: a single-invocation init shader reads the 32-bit count from the
  caller's address and writes into the 96-byte indirect buffer: four dispatch
  argument triples (pad fill, zero fill, histogram, scatter) and two fill
  descriptors (start block, first dword, dword span). [V] `rs/shaders/init.comp:95-189`,
  layout `rs/shaders/push.h:57-109`. The prefix stage is still a direct
  dispatch of `passes` workgroups because the pass count is a host value. [V]
  `rs/radix_sort_vk.c:1283-1298`
- [V] The indirect path uses its own compute "fill" shader in place of the
  transfer fill, since the pad and zero extents depend on the GPU count.
  `rs/shaders/fill.comp:98-144`

## A2. Which bits are sorted; partial digits; stability

### Bit selection

- [V] The keyval is an unsigned integer of 32 or 64 bits. A 64-bit keyval is
  stored as two 32-bit words with the low word first (little-endian), and
  digit `i` (byte `i`, counting from the least significant byte) is taken from
  word i/4 at bit offset 8·(i mod 4). `rs/shaders/histogram.comp:144-149`, `rs/radix_sort_vk.c:968,972`
- [V] "Key bits" names the most significant bits of the keyval.
  `rs/include/radix_sort/platforms/vk/radix_sort_vk.h:197`
- [V] With P = ceil(key_bits / 8) passes, the passes sort bytes K−P through
  K−1, least significant first, where K is the keyval size in bytes. The
  starting byte index is K − P and increments each pass. `rs/radix_sort_vk.c:859-860,988-1033`
- Number of passes for 64-bit keyvals [V by formula at `rs/radix_sort_vk.c:786`]:

| key bits | passes | bits actually sorted | result buffer |
|---|---|---|---|
| 1–8 | 1 | 56–63 | odd |
| 9–16 | 2 | 48–63 | even |
| 17–24 | 3 | 40–63 | odd |
| 25–32 | 4 | 32–63 | even |
| 33–40 | 5 | 24–63 | odd |
| 41–48 | 6 | 16–63 | even |
| 49–56 | 7 | 8–63 | odd |
| 57–64 | 8 | 0–63 | even |

### Partial digit

- [V] Digit extraction always takes a full 8-bit field; there is no mask for a
  partial digit in either the histogram or the scatter shader.
  `rs/shaders/histogram.comp:122-151`, `rs/shaders/scatter.glsl:204-241`
- [V] Consequently, when key_bits is not a multiple of 8, the 8·P − key_bits
  bits immediately below the requested bits are also sorted. Example: 36 key
  bits sorts bits 24–63, so bits 24–27 are compared too.
- [I] The result is a stable sort on the top 8·P bits. It is not a stable sort
  on exactly the requested bits: two keyvals that are equal in the requested
  bits but differ in the extra bits come out ordered by the extra bits rather
  than in input order.

### Stability

- [V] The README advertises stable sorting. `rs-README:7`
- [V] Mechanism, within a scatter workgroup: each subgroup loads a contiguous
  run of keys, lane `i` taking the `i`-th key of each row, rows in order
  (`rs/shaders/scatter.glsl:1513-1542`). A key's rank among equal digits in its
  row is the count of lanes at or below it with the same digit (via the
  "less-or-equal" lane mask, `rs/shaders/scatter.glsl:561-563,609,682`). Rows are
  then folded into the workgroup's shared 256-bin histogram one subgroup at a
  time, in subgroup order, row by row (`rs/shaders/scatter.glsl:694-721`). Ranks
  therefore follow input order.
- [V] Across workgroups: each workgroup's block position in the input and its
  partition index are the same workgroup index (`rs/shaders/scatter.glsl:1519,1716`),
  and the lookback sums the counts of all lower-index partitions
  (`rs/shaders/scatter.glsl:931-1153`). Lower-index blocks precede higher-index
  ones in each digit bucket.
- [V] When the device does not launch workgroups in index order, the scatter
  takes a "virtual" block index from an atomic counter instead of the hardware
  workgroup id, and uses it for both the input block and the partition.
  `rs/shaders/scatter.glsl:373-398,1592-1640`
- [I] Ties therefore keep input order because LSD radix sort is stable if and
  only if each pass is a stable counting sort, and each pass here preserves
  lane order, row order, subgroup order and block order.
- [V] Padding relies on stability: padding keys are all ones and follow all
  real keys in the input, so they remain after any real all-ones key.
  `rs/radix_sort_vk.c:170-173`
- [V] The bundled benchmark verifies only full-width sorts against a CPU
  stable sort by byte comparison of whole keyvals, so it does not exercise
  partial key bits or tie order among distinct keyvals.
  `rs/tests/radix_sort_vk_bench/radix_sort_vk_bench.c:1499,1519,1725`, `rs/tests/radix_sort_vk_bench/cpu_sort.cc:49,72`

## A3. Structure of a pass and the dispatch sequence

### Direct sort sequence

[V] `rs/radix_sort_vk.c:746-1048`

1. Transfer fill of the even buffer's tail with all-ones (only if padding is
   needed). `:829-838`
2. Transfer fill with zero of one contiguous internal range: the P histograms
   in use, the partitions, and the per-pass virtual-id counters. The used
   histograms are "right-justified" at the end of the histogram array so that
   this range is contiguous. `:841-876`
3. Barrier (transfer write to compute read). `:890`
4. HISTOGRAM: ceil(round_up(N,S)/H) workgroups. `:897-916`
5. Barrier (compute to compute). `:928`
6. PREFIX: P workgroups, one per pass. `:930-944`
7. Barrier. `:954`
8. SCATTER, P times, each ceil(N/S) workgroups, with a compute-to-compute
   barrier between consecutive scatters. Between passes only the histogram
   address (advanced by 1 KB) and the bit offset are re-pushed, and the
   pipeline is switched. `:956-1033`

Totals [I from the above]: 2 transfer fills, 2 + P compute dispatches, P + 2
barriers.

### Indirect sort sequence

[V] `rs/radix_sort_vk.c:1097-1407`

1. INIT: one workgroup of one invocation. `:1162-1183`
2. Barrier (compute write to indirect-argument and compute read). `:1189`
3. PAD fill (indirect dispatch) and ZERO fill (indirect dispatch), with no
   barrier between them (disjoint memory). `:1191-1241`
4. Barrier. `:1247`
5. HISTOGRAM (indirect). `:1249-1272`
6. Barrier. `:1278`
7. PREFIX (direct, P workgroups). `:1280-1298`
8. Barrier. `:1304`
9. SCATTER × P (indirect), barriers between. `:1306-1392`

Totals [I]: 4 + P compute dispatches and P + 3 barriers. For Spinel's 5-pass
sorts: 9 dispatches and 8 barriers.

### Histogram stage

- [V] One dispatch builds all P histograms. Each invocation loads its rows of
  keyvals into registers once (`rs/shaders/histogram.comp:329-355`), then for each
  byte from the most significant downward it counts digits and adds the counts
  into that byte's global 256-bin histogram, stopping after P bytes
  (`:372-448`, early return at `:397,421`).
- [V] Default variant: count into a 256-bin histogram in workgroup shared
  memory with shared atomics, then add each bin to global memory with one
  global atomic add per bin per workgroup. Zeroing and flushing of the shared
  histogram use the same thread-to-bin assignment, so no barrier is needed
  between the flush of one byte and the zeroing for the next.
  `rs/shaders/histogram.comp:156-318`
- [V] Alternative variant (selected on Mali and SwiftShader): one global atomic
  add per key per byte, no shared memory. `rs/shaders/histogram.comp:402-424`
- [V] The per-byte loop is unrolled by hand; the source states this also works
  around a Mali driver issue. `rs/shaders/histogram.comp:363-369`

### Prefix stage

- [V] P workgroups; workgroup g scans histogram of byte K−1−g in place into an
  exclusive prefix (global start offset of each digit for that pass).
  `rs/shaders/prefix.comp:148-190`
- [V] Workgroup size may not exceed 256. `rs/shaders/prefix.comp:72-78`
- [V] With a one-subgroup workgroup the scan is a serial loop of
  subgroup-inclusive scans over 256/subgroup-size chunks, carrying the running
  total. With several subgroups it is a multi-level scan through shared memory
  (one to three levels depending on subgroup width 64/32/16, 8 or 4).
  `rs/shaders/prefix.h:47-347`
- [I] This stage costs little: it reads and writes P × 1 KB.

### Scatter stage (one dispatch per pass)

Per workgroup, in order [V] `rs/shaders/scatter.glsl:1588-1792`:

1. Optional: take a virtual block index from the per-pass atomic counter.
   `:1599-1640`
2. Load the block's keyvals into registers (rows × subgroup size per
   subgroup, contiguous per subgroup). `:1513-1542`
3. Zero the shared 256-bin histogram. `:413-455`
4. Rank: for each row, find the lanes holding the same digit ("match"), giving
   each key its 1-based rank among equal digits in the row and the row's count
   for that digit. Three variants: (a) default, eight subgroup ballots, one per
   digit bit, intersected; (b) "broadcast match", the digit of each lane
   broadcast in turn and compared, stated to win for narrow subgroups; (c) an
   NVIDIA match intrinsic, stated to perform poorly and used by no target.
   An optional early exit for the ballot variant exists but no target enables
   it. `:457-692`
5. Fold row results into the shared histogram one subgroup at a time; each
   key's rank becomes its 1-based rank within the block among equal digits.
   `:694-721`
6. Publish and look back (decoupled lookback, one 256-entry partition per
   block):
   - Single-workgroup dispatch: skip the lookback and add the global digit
     offsets directly. `:1672-1681`
   - Block 0: write, per digit, the global exclusive offset (from the prefix
     stage) plus its own count, tagged PREFIX. The global offsets are thus
     folded into partition 0 and no later block reads the global histogram.
     `:731-841`
   - Middle blocks: write own counts tagged REDUCTION, then look back. `:846-920`
   - Last block: look back only; it never writes a partition. `:1161-1340`
   - Lookback: each of the 256 digits is handled by its own invocation,
     independently. It reads the preceding partition's entry for that digit;
     spins while the tag is INVALID; adds the count; continues to the next
     earlier partition while the tag is REDUCTION; stops at PREFIX. It then
     stores the exclusive sum in shared memory and atomically adds the sum
     plus one status increment to its own entry, which turns REDUCTION into
     PREFIX. The walk-back is one partition at a time per digit. `:931-1153`
   - Atomics use queue-family scope with release on publish and acquire on
     read. `:765-769,953-956,981-985`
7. Local reorder (default): exclusive-scan the shared histogram to get each
   digit's start in the block; compute each key's 1-based position in the
   block's locally sorted order; write keyvals (one 32-bit word at a time) to
   shared memory at that position and read them back in thread order; do the
   same for each key's rank. After this, consecutive threads hold consecutive
   keys of each digit run. `:1342-1445,1749-1774`
8. Global index = (lookback exclusive sum for the digit) + rank − 1; store each
   keyval to the output buffer at that index. `:1544-1583`

- [V] Without reorder (Mali, SwiftShader), step 7 is skipped and stores go
  straight from register order to their global positions. `rs/shaders/scatter.glsl:1775-1780`
- [V] Rank and local index are packed into 16-bit halves of one word, so a
  scatter block must hold fewer than 65,536 keyvals. `rs/shaders/scatter.glsl:153-158,1356`
- [V] Shared memory per scatter workgroup is max(256 + 256 + scan scratch,
  256 + block size) 32-bit words (1 KB lookback, 1 KB histogram, up to 336 bytes
  scan scratch; reorder area overlays the histogram). `rs/shaders/scatter.glsl:249-291`
  [I] For the 64-bit NVIDIA target this is 256 + 2560 words, about 11 KB.
- [V] A source note proposes aligned, combined write-out to cut memory
  transactions as future work. `rs/shaders/scatter.glsl:1576-1577`, `rs-README:58-62`

### What is shared across passes

- [V] The P histograms are computed once, before any scatter, and scanned once.
  `rs/radix_sort_vk.c:897-944`
- [V] The partitions are zeroed once. Status tags for the even pipelines are
  0 invalid, 1 reduction, 2 prefix; for odd pipelines 2 invalid, 3 reduction,
  0 prefix. Every written partition ends a pass in the prefix state, which is
  the next pass's invalid state; the "+1 status" step from 3 wraps to 0 by
  32-bit overflow. `rs/shaders/push.h:22-55`, `rs/radix_sort_vk.c:849-851`
- [V] Pipelines for one 64-bit target: init, fill, histogram, prefix, and four
  scatters (low word even, low word odd, high word even, high word odd). The
  word holding the digit and the even/odd tags and buffer direction are
  compile-time constants of each scatter pipeline; the bit offset in the word
  is a push constant. `rs/radix_sort_vk.c:298-306,970-1033`,
  `rs/shaders/scatter_0_even.comp:11-20`, `rs/shaders/scatter_1_odd.comp:11-20`,
  `rs/targets/gn/radix_sort_vk_target.gni:42-65`
- [V] The first scatter is always an even pipeline reading the even buffer.
  `rs/radix_sort_vk.c:962-986`

### Memory traffic per sort [I]

Keyval bytes moved, excluding the small internal buffer: one read of N·K for
the histogram, then a read and a write of N·K per pass, so N·K·(1 + 2P) plus
the padding fill. For Spinel's case (K = 8, P = 5) that is 88 bytes per key.

## A4. Per-vendor configurations

### What a configuration sets

[V] `rs/target.h:26-59` and each target's `config.h` and `header.c`:

- keyval width (1 or 2 words);
- workgroup size of the fill shader and rows per fill invocation;
- histogram workgroup size, subgroup size, and rows (keys per invocation);
- prefix workgroup size and subgroup size;
- scatter workgroup size, subgroup size, and rows;
- compile switches: no 64-bit integers in shaders (addresses handled as two
  32-bit words, `rs/shaders/bufref.h:16-139`); no shared-memory histogram; no
  scatter reorder; broadcast match in place of ballot match; non-sequential
  dispatch (virtual block ids);
- required Vulkan extensions and features: always buffer device address,
  Vulkan memory model and its device scope; 64-bit shader integers where used;
  subgroup-size control on Intel. The library can also list
  pipeline-executable-properties and the NVIDIA partition extension, but no
  target selects them. `rs/target_requirements.h:33-35,67-75`
- [V] When subgroup-size control is enabled, the histogram, prefix and scatter
  pipelines are created with the configured subgroup size required.
  `rs/radix_sort_vk.c:467-535`

### 64-bit targets

Block sizes are workgroup size × rows. Config lines are `config.h:13-27`
(sizes) and `:31-41` (switches) in each target directory under
`rs/targets/vendors/`; feature bits in `header.c:21-28`. [V]

| Target | Subgroup | Histogram wg × rows = block | Prefix wg | Scatter wg × rows = block | Fill wg × rows | Switches | Features |
|---|---|---|---|---|---|---|---|
| NVIDIA sm35 | 32 | 256 × 10 = 2560 | 256 | 256 × 10 = 2560 | 128 × 8 | none | int64 |
| AMD GCN3 | 64 | 256 × 14 = 3584 | 256 | 256 × 14 = 3584 | 128 × 8 | none | int64 |
| Intel Gen8 | 16 | 128 × 20 = 2560 | 256 | 128 × 6 = 768 | 32 × 8 | broadcast match | int64, subgroup-size control |
| Mesa lavapipe | 8 | 128 × 80 = 10240 | 256 | 128 × 8 = 1024 | 16 × 4 | broadcast match, non-sequential dispatch | int64 |
| ARM Bifrost8 | 8 | 8 × 22 = 176 | 128 | 64 × 9 = 576 | 8 × 32 | no int64, no smem histogram, no reorder, broadcast match | — |
| ARM Bifrost4 | 4 | 4 × 11 = 44 | 128 | 32 × 7 = 224 | 4 × 32 | same as Bifrost8 | — |
| SwiftShader | 4 | 4 × 16 = 64 | 4 | 32 × 16 = 512 | 4 × 12 | same as Bifrost, plus non-sequential dispatch | — |

### 32-bit targets, for comparison

| Target | Histogram block | Scatter block | Difference from 64-bit |
|---|---|---|---|
| NVIDIA sm35 | 256 × 15 | 256 × 15 | more rows |
| AMD GCN3 | 256 × 17 | 256 × 17 | more rows |
| Intel Gen8 | 128 × 36 | 128 × 8 | more rows |
| lavapipe | 128 × 80 | 128 × 12 | more scatter rows |
| Bifrost8 | 8 × 32 | 64 × 11 | prefix wg 256 |
| Bifrost4 | 4 × 24 | 32 × 10 | same prefix wg |
| SwiftShader | 4 × 32 | 32 × 32 | fill 4 × 16 |

### How and why they differ

- [V] Subgroup size follows the hardware: 64 on GCN, 32 on NVIDIA, 16 on Intel,
  8 or 4 on Mali Bifrost and the software rasterizers. The README lists RDNA
  and Intel Xe as supported, but no separate target directories exist for
  them at this commit. `rs-README:20-30`
- [I] Rows per invocation shrink when keyvals double in size, which keeps the
  register footprint of a block roughly constant (NVIDIA 15 → 10, AMD 17 → 14).
- [V] The Mali and SwiftShader targets drop 64-bit integers, the
  shared-memory histogram and the reorder; the source comments list these
  choices but do not state reasons. `rs/targets/vendors/arm/bifrost4/u64/config.h:30-39`
  [I] The likely reasons are weak shared-memory atomics and small register
  files on those GPUs, and the lack of a memory-coalescing benefit on CPU
  emulation.
- [V] Broadcast match is selected for subgroups of 16 or fewer; the source
  states that broadcasts win for narrow subgroups. `rs/shaders/scatter.glsl:621-624`
- [V] lavapipe and SwiftShader are marked as not dispatching workgroups in
  index order and use virtual block ids. `rs/targets/vendors/mesa/lavapipe/u64/config.h:30-35`,
  `rs/targets/vendors/google/swiftshader/u64/config.h:30-41`
- [V] The Bifrost8 64-bit values carry a note that they were not tested or
  tuned. `rs/targets/vendors/arm/bifrost8/u64/config.h:9`
- [V] Spinel's NVIDIA sm75 target reuses the sm35 sort target.
  `spn/platforms/vk/targets/vendors/nvidia/sm75/BUILD.gn:12`

## A5. How Spinel calls it

- [V] Spinel links only the 64-bit target of each vendor.
  `spn/platforms/vk/targets/gn/spinel_vk_target.gni:142-145`, vendor `BUILD.gn:12` files
- [V] Spinel uses only `radix_sort_vk_sort_indirect`; the count is produced on
  the GPU by earlier stages. Two call sites:

| Call | Keys | Key bits requested | Passes / bits sorted | Count location | Capacity | When |
|---|---|---|---|---|---|---|
| Raster builder | TTRK | 35 (X 12 + Y 12 + cohort 11) | 5 / bits 24–63 | 4th word of a dispatch-argument vector in the TTRK buffer header | 2^20 | once per raster-builder flush (per dispatch, several in flight) |
| Composition | TTCK | 36 (layer 18 + X 9 + Y 9) | 5 / bits 24–63 | 4th word of the segment dispatch-argument vector in the TTCK buffer header | 2^20 | once per composition seal |

Sources [V]: `spn/core.h:497-519` (TTRK layout and bit counts),
`spn/core.h:641-680` (TTCK layout and bit counts),
`spn/platforms/vk/raster_builder_impl.c:598,917-950` (flush record and the call),
`spn/platforms/vk/composition_impl.c:470-518` (seal record and the call),
capacities `spn/platforms/vk/targets/vendors/amd/gcn3/header.c:115,127`
(the same 2^20 in every vendor's `header.c`).

- [V] The even buffer is a sub-range of a larger buffer that starts with a
  header holding the count and dispatch arguments; the odd buffer is a
  separate allocation of the library's keyval size.
  `spn/platforms/vk/raster_builder_impl.c:926-946`, `spn/platforms/vk/composition_impl.c:1308-1336`
- [V] Spinel asserts that the library's alignments do not exceed its own
  member alignment limit, and allocates internal and indirect buffers per
  in-flight dispatch for the raster builder.
  `spn/platforms/vk/raster_builder_impl.c:1931-2000`
- [V] Spinel reads the returned result buffer and passes its address to the
  next stage (segmentation). `spn/platforms/vk/raster_builder_impl.c:948-954`,
  `spn/platforms/vk/composition_impl.c:514-523`
- [V] TTRK bit layout, least significant first: block id 27, "new Y" 1, "new X"
  1, X low 3, X high 9, Y 12, cohort 11. The 35 key bits are bits 29–63. With 5
  passes, bits 24–28 (top 3 bits of the block id and the two "new" flags) are
  also sorted. The layout comment marks the two flags as zero at this stage.
  `spn/core.h:497-503`
- [V] TTCK bit layout: block id 27, prefix flag 1, layer 18, X 9, Y 9. The 36 key
  bits are bits 28–63. With 5 passes, bits 24–27 (top 3 bits of the block id and
  the prefix flag) are also sorted. `spn/core.h:647-656`
- [I] Spinel therefore receives TTCKs ordered within a (layer, X, Y) group by
  the prefix flag and the top block-id bits, then by input order.

## A6. Notable design points and the constraints behind them

- [V] Onesweep-style structure: the README cites Merrill and Garland's
  decoupled lookback and Adinets' GTC 2020 talk "A Faster Radix Sort
  Implementation". `rs-README:64-67`. [I] The structure matches that talk:
  one upfront histogram pass for all digits and one lookback scatter per digit.
- [V] Forward-progress assumption: lookback spins on earlier partitions, which
  is only safe if lower-index workgroups have started. By default the scatter
  assumes the device launches workgroups in index order ("sequential
  dispatch"); targets that do not use an atomic counter per pass to hand out
  block indices in start order. `rs/shaders/scatter.glsl:373-398,1592-1640`,
  `rs/radix_sort_vk.c:193-196`. [I] Vulkan gives no forward-progress guarantee
  across workgroups, which is why this switch exists.
- [V] Status tags in the top 2 bits of a 32-bit counter, giving the 2^30 limit,
  and parity-alternating tag values so partitions need zeroing once per sort.
  `rs/shaders/push.h:8-55`
- [V] Global digit offsets enter only through partition 0, so the lookback
  result already includes them. `rs/shaders/scatter.glsl:725-770`
- [V] Per-digit independent lookback by 256 invocations, with no cooperation
  between them. `rs/shaders/scatter.glsl:947-949`
- [V] Shared-memory reorder before the global write, for coalesced stores.
  `rs/shaders/scatter.glsl:1387-1445`
- [V] Pure buffer-device-address design: no descriptor sets, everything through
  push constants, and a "devaddr" API with callbacks for fill and indirect
  dispatch so it could run below a driver. `rs/radix_sort_vk.c:427-443`,
  `rs/include/radix_sort/platforms/vk/radix_sort_vk_devaddr.h:22-56`
- [V] Shaders are compiled per target with constants baked in; a target is a
  binary archive with a magic number and a header checked at creation.
  `rs/radix_sort_vk.c:311-383`
- [V] 64-bit address arithmetic is done with 32-bit pairs on devices without
  64-bit integers, and offsets use extended 32 × 32 multiply to avoid overflow
  past 4 GB. `rs/shaders/bufref.h:16-139`, `rs/shaders/scatter.glsl:1523-1528`
- [V] The 8-bit digit is assumed in several places; changing it is not
  supported. `rs/shaders/push.h:14-18`, `rs/shaders/scatter.glsl:120-127`
- [V] Subgroup operations required: basic, ballot, arithmetic (inclusive add),
  vote, plus memory-scope semantics. `rs/shaders/scatter.glsl:10-17`, `rs/shaders/prefix.comp:11-16`
- [V] Debug builds enable robust buffer access. `rs/target_requirements.c:183-185`
- [V] A note records that an attempt to balance histogram work across
  subgroups was implemented, reverted, and should be revisited.
  `rs/radix_sort_vk.c:882-884`
- [V] A note records that a ring of partitions (less zeroing, less memory) was
  tried and removed. `rs/shaders/scatter.glsl:927-929`

## Open points

- Throughput: the README's benchmark results are images; this researcher did
  not extract numbers from them. `rs-README:32-56`
- Whether Spinel depends on the extra low bits that the partial digit sorts
  (TTCK prefix flag, top block-id bits; TTRK "new" flags), or would be equally
  correct with a sort on exactly 35 or 36 bits. The callers do not say.
- Why the Mali targets drop the shared-memory histogram and reorder. The config
  comments state what, not why.
- Whether any driver actually violated in-order workgroup launch on the
  "sequential" targets; the source asserts the property without evidence.
- What happens if the GPU count exceeds the capacity used for the memory
  requirements: the library does not clamp it; whether Spinel clamps upstream
  was not traced.
- Memory-model behaviour of the spin loop (whether a compiler may hoist the
  atomic load) relies on Vulkan memory-model semantics; a source comment notes
  the memory-model pragma caused a validation error and is commented out.
  `rs/shaders/scatter.glsl:5`

## Recommendations

All items in this section are inference by the researcher [I].

Keep:

- 8-bit digits, LSD order, an upfront histogram of all passes in one read,
  one prefix dispatch, and one lookback scatter dispatch per pass. This keeps
  traffic near N·K·(1 + 2P).
- Ping-pong buffers with the call reporting which holds the result, and the
  "key bits from the top" interface.
- The indirect form: a one-thread init kernel that reads the GPU count and
  writes the threadgroup counts for later stages. Metal's indirect
  threadgroup dispatch fits this.
- Parity-alternating status tags so partitions are cleared once per sort, and
  folding global digit offsets into partition 0.
- Padding with all-ones keys to a whole block, with the caller sizing buffers
  by a library formula, or else bounds checks in the last block. Padding
  removes per-key bounds checks.
- The shared-memory reorder before the global write.

Reconsider:

- Forward progress. Apple does not document in-order threadgroup launch or
  forward progress across threadgroups. Use virtual block ids from a per-pass
  atomic counter by default; it costs one atomic per threadgroup.
- Memory ordering. The source relies on acquire and release atomics at device
  scope. Metal's documented device atomics are relaxed-only, so publish and
  lookback need explicit device-memory fences. The design doc should state the
  fence placement and test the spin loop under load.
- Partial digits. Decide whether the sort promises exact-bit stability. Either
  mask the last digit (a few instructions) or document that 8·ceil(k/8) bits
  are sorted, as Fuchsia does. The oracle must match whichever is chosen.
- The serial walk-back of one partition per digit. With roughly 400 blocks at
  2^20 keys this is acceptable; measure lookback stalls before changing it.
- Testing. Fuchsia's benchmark checks only full-width sorts by byte
  comparison. Spinext's oracle should use keyvals with distinct payload bits,
  partial key widths, counts around block boundaries (0, 1, S − 1, S, S + 1),
  and many duplicate keys, so that stability and padding are exercised.

Drop:

- Per-vendor SPIR-V target archives and their configuration matrix. One
  configuration for Apple GPUs, with tunable constants (threadgroup size, rows
  per thread) as function constants, should suffice.
- The no-64-bit-integer path, the broadcast-match and NVIDIA-match variants,
  and the global-atomic histogram variant. Apple SIMD-groups are 32 wide and
  have ballot, so the default ballot match applies.
- The device-address callback API. It exists to sit below a Vulkan driver.
- The 32-bit keyval variant, per the charter.

Apple-specific notes:

- A SIMD-group width of 32 places Apple GPUs nearest the NVIDIA configuration
  (256-thread workgroups, about 10 rows for 64-bit keyvals, about 11 KB of
  threadgroup memory per scatter threadgroup). That is a starting point for
  tuning, not a measured optimum.
- Unified memory does not change the algorithm. The bound is still keyval
  traffic per pass, which charter question B4 covers.
