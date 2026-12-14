# Comparison: our sort and Fuchsia's `radix_sort`, read in both

Status: Findings · Date: 2026-12-14
Question: design/004's last step ("compare"): how `spinext-sort`
compares with Fuchsia's Vulkan radix sort, read in its source, and what
of Fuchsia's is worth trying on Apple GPUs.
Related: [../design/004-spinext-sort.md](../design/004-spinext-sort.md),
[radix-sort-fuchsia.md](radix-sort-fuchsia.md) (the earlier prose
notes, checked here), [radix-sort-gridwise.md](radix-sort-gridwise.md)
(its differences D1 to D5),
[../spinext/reports/sort.md](../spinext/reports/sort.md) (our
measurements).

## Result

Our look-back path is, in its skeleton, Fuchsia's sort with a fallback
added, though it was written without the source. Both use 8-bit
digits, least significant first; read the keys once for every pass's
histogram; run one scatter dispatch per pass in which 256-thread
threadgroups rank about 2,000 to 2,500 keys each with one SIMD-group
ballot per digit bit and then look back over earlier blocks' 256-word
status rows; tag each status word with a 2-bit state above a 30-bit
count; and, where block order is not guaranteed, take block indices
from a per-pass atomic ticket. The differences that design/004 chose
are all present and all work as intended: exactly the requested bits,
no writes past the count, a clamped GPU count, and bounded waits.

Three things matter most.

1. **Threadgroup memory.** Fuchsia's scatter needs about 1 KB for
   ranking and stages 64-bit keys one 32-bit half at a time, so its
   staged block of 2,560 keys (the NVIDIA target) fits in about 11 KB.
   Our staged block of 2,048 keys takes 19.5 KB: 8 KB of per-SIMD-group
   ranking counts and 8 bytes a key of staging. Our report found that
   threadgroup memory size changes speed, in both directions, without
   an explanation. Staging by halves is a small change that would bring
   our staged 2,048-key scatter to about 11.4 KB and let it run with
   shader validation on. Whether it is faster can only be measured.
2. **The walk.** Fuchsia's look-back is per digit with no threadgroup
   barrier: each of 256 threads walks its own digit, spins without
   bound, and posts that digit's inclusive value the moment it
   resolves. Ours walks the whole row in lock step, with a barrier per
   visited block, so that a fallback can be decided and run by the
   whole threadgroup, and posts inclusive values after every digit has
   resolved. The fallback forces some synchronization; how much of ours
   it forces, and what the barriers cost, is not established.
3. **Status memory.** Fuchsia keeps one status array per sort, zeroed
   once, by alternating the meaning of the 2-bit state between even and
   odd passes, and promotes a word from aggregate to inclusive with one
   atomic add. Ours keeps two arrays and re-zeroes one each pass,
   because our posts use atomic maximum (which the fallback needs) and
   a wrapping state cannot be ordered by maximum. At 2²⁴ keys and
   blocks of 2,048 that is 16 MiB against about 8 MiB, and about 3% more
   bytes written per pass; probably a memory saving more than a speed
   one.

One correction to the earlier note: an indirect sort issues 5 + P
compute dispatches (10 for Spinel's 5-pass sorts), not 4 + P (9).

Fuchsia's sort has no Metal port and was not run here; nothing below
is a claim about its speed on the M1 Max.

## Conventions

- **[V]**: verified by this reader in Fuchsia's source at commit
  `e6d45db4f47ad782e436af136eeead11dbfa268a`, read from history with
  `git show` and `git ls-tree`. **[I]**: inferred (arithmetic on
  verified values, or judgement). Every statement about Fuchsia's code
  carries one of the two.
- Fuchsia citations are `path:line` at that commit, with `rs/` for
  `src/graphics/lib/compute/radix_sort/platforms/vk/` and `rs-README`
  for `src/graphics/lib/compute/radix_sort/README.md`. Where a value
  depends on the vendor target, the 64-bit NVIDIA target (`sm35/u64`)
  is the example, as in the earlier note.
- Our citations are `path:line` at this branch's head (`24546ad`),
  relative to `spinext/crates/spinext-sort/` unless the path says
  otherwise.
- Nothing outside `src/graphics/lib/compute/radix_sort/` was read in
  Fuchsia's tree. Spinel's call sites, which the earlier note
  describes, were not checked.

Terms:

- **Block**: the contiguous run of keys one threadgroup (Vulkan:
  workgroup) handles in a pass. Fuchsia's block is workgroup size ×
  rows, where a **row** is one key per thread.
- **SIMD-group** (Vulkan: subgroup): 32 lanes on Apple GPUs and on
  Fuchsia's NVIDIA target.
- **Ranking**: giving each key of a block its stable position among
  the block's keys with the same digit.
- **Ballot match**: one SIMD-group ballot per digit bit, ANDed, giving
  each lane the mask of lanes holding its digit.
- **Status row** (Fuchsia: **partition**): the 256 words, one per
  digit, a block posts for later blocks to read. **Aggregate**
  (Fuchsia: reduction): the block's own count. **Inclusive** (Fuchsia:
  prefix): the count over this block and all earlier ones.
- **Look-back**, **walk**, **visit**, **fallback**, **staging**: as
  defined in radix-sort-gridwise.md.
- **P**: passes per sort. **Ours** below means the look-back path
  (`Ranking::LookBack`) unless the first version or the ranking path is
  named.

## 1. The two designs side by side

| | Fuchsia (64-bit NVIDIA target) | Ours (look-back path) |
|---|---|---|
| Digits and passes | 8-bit digits, whole bytes from the top of the key: P = ceil(key bits / 8), bytes K − P to K − 1, least significant first; the lowest byte is sorted whole even when the requested bits end inside it [V] `rs/radix_sort_vk.c:783-788`, `rs/shaders/scatter.glsl:234-239` | 8-bit digits upward from `lo`: P = ceil((64 − lo) / 8); the top digit is narrower and masked, so exactly bits `lo` to 63 are compared (`src/lib.rs:191`, `src/lookback.metal:256-259`) |
| Dispatches per sort | Direct: 2 buffer fills (pad, zero), histogram, prefix, P scatters [V] `rs/radix_sort_vk.c:831-1033`. Indirect: init, pad fill, zero fill, histogram, prefix, P scatters, 5 + P in all [V] `rs/radix_sort_vk.c:1182,1211,1238,1269,1297,1343` | Init, histogram, offsets, P scatters, 3 + P in both forms (`src/lookback.metal:149-287`, `src/metal.rs:1726-1760`) |
| What a pass dispatches | One scatter of ceil(n / 2,560) workgroups [V] `rs/radix_sort_vk.c:812-815,990` | One scatter of ceil(n / block) threadgroups; block 1 to 8,192, best measured 2,048 (`src/lookback.metal:311`, report "One more round of our own ideas") |
| Counts | One histogram dispatch for all passes: 256 threads × 10 rows = 2,560 keys a workgroup, keys kept in registers; per pass a 1 KB shared histogram, one shared atomic add per key, then one global atomic add per bin, zero bins included, and the shared histogram reused for the next pass [V] `rs/shaders/histogram.comp:156-165,240-289,339-355,370-400` | One histogram dispatch for all passes: 8,192 keys a threadgroup of 256; 8 KB of shared counters for all passes at once; a SIMD-group whose lanes share a digit adds once; nonzero bins only are added to the global histogram (`src/lookback.metal:217-271`, `src/metal.rs:141-144`) |
| Prefix over digits | One workgroup per pass, SIMD-group scans of the 256 counts [V] `rs/shaders/prefix.comp:148-190`, `rs/shaders/prefix.h:50-80` | One thread per pass, a serial loop over 256 digits (`src/lookback.metal:273-287`) |
| Prefix across blocks | Look-back within the scatter, unbounded spin; block 0 posts global digit offsets plus its counts, so no other block reads the global histogram; the last block posts nothing [V] `rs/shaders/scatter.glsl:731-841,931-1153,1161-1340` | Look-back within the scatter with Decoupled Fallback, at most R + 1 reads a word (R = 16 by default); each block adds the digit's global start itself (`src/lookback.metal:612-768`, `src/metal.rs:171`) |
| Ranking within a block | Each SIMD-group loads 10 consecutive rows of 32 keys; ballot match per row; then the SIMD-groups take turns, one at a time with a barrier between, folding their rows into one 256-word shared histogram, no atomics [V] `rs/shaders/scatter.glsl:464-722,1513-1542` | Keys taken round by round across the threadgroup (round r: keys r × 256 to r × 256 + 255); ballot match per round; per round a 256-column table of per-SIMD-group counts, a column prefix across SIMD-groups and two barriers (`src/lookback.metal:494-533`) |
| Write-out | Staged by default, after the walk: keys to shared memory at local sorted positions one 32-bit half at a time, read back in thread order, then written; not staged on Mali and SwiftShader [V] `rs/shaders/scatter.glsl:1390-1445,1749-1780` | Direct from registers by default; staged as an option, before the walk, whole 64-bit keys (`src/lookback.metal:575-610,799-830`) |
| Block and threadgroup size | Scatter 256 × 10 = 2,560; histogram 256 × 10 = 2,560; prefix 256 threads [V] `rs/targets/vendors/nvidia/sm35/u64/config.h:13-27` | Scatter threads = block rounded up to 32, at most 256; histogram 256 threads, 8,192 keys (`src/model.rs:105-110`, `src/metal.rs:141-144`) |
| Scatter threadgroup memory | 1 KB look-back sums + max(1 KB histogram + scan scratch, 4 bytes × block) = 11,264 bytes [V] `rs/shaders/scatter.glsl:278-285` (bytes [I]) | About 11 KB direct (README "Limits", lines 399-404); staged, 11,360 bytes at blocks up to 1,024 and 19,552 at 2,048 (README lines 520-545) |
| How the count reaches the GPU | Direct: a host value that sizes dispatches and padding; no shader sees it. Indirect: a one-thread init reads it and writes four dispatch-argument triples and two fill descriptors; not clamped [V] `rs/shaders/init.comp:95-189` | Direct: a constant to the init kernel. Indirect: the init kernel reads it and clamps it to the caller's maximum. Either way the init writes a control buffer of sizes and threadgroup counts that every later kernel reads (`src/lookback.metal:149-199`) |
| Partial last block | All-ones padding keys written into the input buffer up to a whole block; no bounds checks in the shaders [V] `rs/radix_sort_vk.c:812-838`, `rs/shaders/scatter.glsl:1579-1582` | Bounds checks per key; nothing at or past the count is read or written (`src/lookback.metal:419-423,799-830`) |
| Buffers and sizes | Two key buffers of 8 × n rounded up to the block; internal: (8 + blocks − 1) KB of histograms and one status array, plus 32 bytes of tickets; indirect: 96 bytes [V] `rs/radix_sort_vk.c:118-230` | Two key buffers of exactly 8 × n; two status arrays of blocks KB each; 8 KB of histograms; 8 tickets, 16 counters, a control buffer (`src/metal.rs:1001-1005`) |
| Block order | Hardware workgroup index on most targets; a per-pass atomic ticket on lavapipe and SwiftShader [V] `rs/shaders/scatter.glsl:376-398,1599-1640` | A per-pass atomic ticket always (`src/lookback.metal:386-388,415`) |
| Status words | 2-bit state over a 30-bit count; even passes 0 not posted, 1 aggregate, 2 inclusive; odd passes 2, 3, 0, so one pass's final state is the next one's "not posted" and the array is zeroed once per sort; aggregate posted by atomic store, promoted by an atomic add of (exclusive sum + one state step) [V] `rs/shaders/push.h:22-55`, `rs/shaders/scatter.glsl:901-917,1141-1148` | 2-bit state over a 30-bit count; 0 not posted, 1 aggregate, 2 inclusive in every pass; posts by atomic maximum; two arrays, each block zeroing its row of the other array every pass (`src/lookback.metal:28-31,565,755,770-775`) |
| Atomics on status | Acquire loads and release stores at queue-family scope [V] `rs/shaders/scatter.glsl:833-837,912-916,1115-1118,1143-1147` | Relaxed only; reads are an atomic add of zero (`src/lookback.metal:137-145`) |
| Per vendor or device | A compiled target per vendor and key width: SIMD-group size, workgroup sizes, rows, and switches (no 64-bit integers, no shared histogram, no staging, broadcast match, ticket block order) [V] `rs/targets/vendors/*/u64/config.h`, earlier note A4 | Apple only. SIMD-groups of 32 checked when the sorter is made; block size, re-read limit, post order and write-out chosen by the caller and compiled in as defines; threadgroup memory checked against the device limit (`src/metal.rs:642`, README lines 25-35, 540-545) |

Our first version and ranking path differ from both columns: a count,
a four-dispatch scan and a scatter per pass, over a table of 256 counts
per block (`src/sort.metal:116-307`); they share the ranking
(`src/sort.metal:355-522`) with the look-back path.

## 2. Decision, accident, and convergence

### Different by decision (design/004 says so)

- **Which bits.** Fuchsia sorts whole bytes from the top, so a request
  for 36 bits sorts 40 [V] `rs/radix_sort_vk.c:783-786`. Ours sorts
  exactly bits `lo` to 63 with a masked top digit. design/004,
  "Alternatives considered".
- **No writes past the count.** Fuchsia pads the input buffer with
  all-ones keys up to a whole block [V] `rs/radix_sort_vk.c:831-838`,
  and its scatters, which have no bounds checks, also write padding
  into the other buffer up to the scatter-block-rounded count [I, from
  `rs/shaders/scatter.glsl:1579-1582` and the dispatch size]. Ours
  checks bounds per key. design/004, "What the caller must provide".
- **Bounded waits.** Fuchsia's look-back spins until the word is
  posted, with no bound [V] `rs/shaders/scatter.glsl:1113-1124`. Ours
  re-reads at most R times and then counts the stalled block itself.
  design/004, findings 1 and 2.
- **The GPU count is clamped.** Fuchsia's init uses the count as read
  [V] `rs/shaders/init.comp:103-116`; ours clamps it to the caller's
  maximum. design/004, "Count limit".
- **Count limit.** Fuchsia's is 2³⁰ − 1, defined and never checked
  [V] `rs/shaders/push.h:12` (no other reference in the directory); ours
  is 2²⁸, checked at the call (`src/lib.rs:33`).
- **One platform.** Fuchsia's per-vendor configuration matrix has no
  counterpart; design/004 "Non-goals".
- **The first version and the ranking path** exist because design/004
  staged the work; Fuchsia has only the one-sweep design.

### Different by accident of being written without the source

- **Ranking.** Fuchsia loads SIMD-group-blocked (each SIMD-group a
  contiguous run of 320 keys) and folds once per block, SIMD-group by
  SIMD-group, into a single shared histogram [V]
  `rs/shaders/scatter.glsl:694-721,1513-1542`. Ours loads round-major
  and prefixes across SIMD-groups every round through an 8 × 256 table
  of 16-bit counts (two of them, alternating). The earlier note
  described Fuchsia's fold correctly but not its cost or its memory.
- **Staging width and timing.** Fuchsia stages each 32-bit half of a
  key in turn, so the staging area is 4 bytes a key, and stages after
  the walk, keeping keys in registers through it [V]
  `rs/shaders/scatter.glsl:1401-1424,1749-1774`. Ours stages whole keys
  (8 bytes a key) and, in the look-back path, before the walk.
- **The walk's synchronization and the inclusive post.** Fuchsia
  walks each digit independently and posts each inclusive value as it
  resolves [V] `rs/shaders/scatter.glsl:1097-1152`. Ours meets a barrier
  at each visit and posts after the walk. Part of this follows from the
  fallback, which needs the whole threadgroup to count a stalled block
  [I]; posting each digit as it resolves does not conflict with it [I].
- **Status array lifetime.** Fuchsia: one array, zeroed once per sort,
  by alternating state meanings [V] `rs/shaders/push.h:37-55`,
  `rs/radix_sort_vk.c:849-876`. Ours: two arrays, re-zeroed per pass.
  The earlier note recommended keeping Fuchsia's scheme; ours could not
  keep it as it stands, because a word that wraps from 3 to 0 cannot be
  ordered by atomic maximum [I]. So this one is a consequence of the
  fallback decision more than an accident.
- **Global digit offsets.** Fuchsia folds them into block 0's post
  [V] `rs/shaders/scatter.glsl:731-841`; ours has every block add them
  (`src/lookback.metal:764-766`). 256 cached reads a block; negligible
  [I].
- **Histogram details.** Fuchsia: 2,560 keys a workgroup, a 1 KB shared
  histogram reused per pass with barriers, one shared atomic per key,
  every bin flushed [V] `rs/shaders/histogram.comp:370-400`. Ours: 8,192
  keys, 8 KB for all passes, SIMD-group aggregation, nonzero bins only.
  Neither is measured against the other; ours does no more work [I].
- **Digit extraction.** Fuchsia compiles a separate scatter for the low
  and the high 32-bit word of the key and shifts within it [V]
  `rs/shaders/scatter.glsl:234-239`, `rs/radix_sort_vk.c:298-306`; ours
  shifts a 64-bit value. Likely a few ALU operations a key [I].

### Arrived at the same thing

- 8-bit LSD digits; one read of the keys for every pass's histogram;
  one scatter per pass with look-back [V] `rs/radix_sort_vk.c:746-762`.
- 256-thread threadgroups, 32-lane SIMD-groups, blocks of 2,048 to
  2,560 keys held in registers, 8 to 10 keys a thread [V]
  `rs/targets/vendors/nvidia/sm35/u64/config.h:18-27`.
- Ballot match with one ballot per digit bit, a key's rank from the
  population count of matching lanes below it [V]
  `rs/shaders/scatter.glsl:566-610`.
- Fewer than 2¹⁶ keys a block, because ranks are 16-bit [V]
  `rs/shaders/scatter.glsl:153-158`; ours `src/model.rs:100`.
- A 2-bit state over a 30-bit count in one 32-bit word, so that a
  reader never needs two words to agree [V]
  `rs/shaders/scatter.glsl:133-137`.
- Per-pass ticket block indices (Fuchsia only on targets marked
  non-sequential) [V] `rs/shaders/scatter.glsl:1599-1640`.
- An init kernel that writes the later dispatches' sizes, so the count
  can stay on the GPU [V] `rs/shaders/init.comp:95-189`.
- Ping-pong buffers, the result's buffer fixed by the parity of P [V]
  `rs/radix_sort_vk.c:788`.
- Staged writes in which thread t writes local positions t, t + 256,
  and so on (our staged option) [V]
  `rs/shaders/scatter.glsl:1418-1421,1579-1582`.

## 3. What Fuchsia has and ours lacks, on Apple GPUs

Each item is an inference about Apple GPUs from Fuchsia's structure;
none of Fuchsia's choices was tuned on Apple hardware. Where nothing
can be concluded without measuring, that is said.

**3.1 Stage in 32-bit halves.** Fuchsia writes the low halves of a
block's keys to shared memory, barrier, reads them back in thread
order, barrier, then the same for the high halves [V]
`rs/shaders/scatter.glsl:1401-1424`. The staging area is 4 bytes a key,
half of ours. For our staged look-back scatter at 2,048 keys the area
would be 8 KB, equal to the ranking count arrays it already shares
memory with, so the kernel would fall from 19,552 to about 11,360
bytes, its size at blocks of 1,024 [I]. Consequences: the largest
staged block would rise from about 3,700 keys to about 7,000; staged
blocks of 2,048 would
fit under shader validation's doubling (about 22.7 KB against 32 KB),
so the GPU tests could cover them [I]. Cost: two more barriers and a
second pass of 32-bit shared stores and loads a block [I].
To try: a `WriteOut` variant, or a define on the existing staged code,
that splits the staging loop by halves. To measure: per-pass scatter
time from timestamps (report Table 16) and whole-sort medians at 2²⁰ to
2²⁴, blocks of 1,024, 2,048 and 4,096, both orders, against the current
staged and direct kernels, with each pipeline's threadgroup memory
recorded. This is also the cheapest controlled test of whether
threadgroup memory size governs speed (section 4).

**3.2 Rank into one histogram, SIMD-group by SIMD-group.** Fuchsia's
ranking needs 1 KB of shared memory and one barrier per SIMD-group (8
at 256 threads) per block, with no shared atomics and no per-round
cross-SIMD-group prefix [V] `rs/shaders/scatter.glsl:694-721`. While
one SIMD-group folds, the other seven wait at a barrier; the source
says this was a speed win "on the tested architectures" [V]
`rs/shaders/scatter.glsl:694-697`. Ours at 2,048 keys runs 8 rounds of
two barriers each, with about 26 shared reads and writes a thread a
round [I, from `src/lookback.metal:494-533`], in 8 KB. Fuchsia's
scheme requires SIMD-group-blocked loading so that SIMD-group order is
input order [I]. Its memory saving is in the unstaged kernel (from
about 11 KB to about 4 KB) and in staged blocks under 2,048 keys; with
3.1 at 2,048 keys the 8 KB staging area sets the size either way [I].
Which ranking is
faster on Apple GPUs cannot be concluded without measuring: one is
serial and light, the other parallel and heavier. To try: an
alternative ranking in `sort_scatter_ranked` first (the ranking path,
no look-back to confound it), then in `lb_scatter`. To measure: the
ranking path's scatter stage per pass at 2²⁰ to 2²⁴ and blocks of 256,
1,024 and 2,048, beside the threadgroup memory each pipeline reports.

**3.3 One status array, zeroed once.** Fuchsia's alternating states
[V] `rs/shaders/push.h:37-55` halve status memory and remove the
per-pass zeroing. For ours at 2²⁴ keys and blocks of 2,048: 16 MiB to
about 8 MiB, beside 256 MiB of key buffers, and 1 KB of zero stores a
block-pass (about 0.5 bytes a key against 16 bytes a key of key
traffic) [I, arithmetic]. Our posts must stay ordered by atomic
maximum, which a wrapping state breaks; an encoding that numbers states
by pass would need more tag bits than a count of up to 2²⁸ leaves [I].
So adopting this means redesigning the post protocol and re-arguing
the README's argument 2. Expected speed effect small; a memory saving
of a few percent of the sort's buffers [I]. Not recommended before
3.1 and 3.2. To measure if tried: status bytes per key (Table 11) and
per-pass scatter time.

**3.4 A walk without per-visit barriers, posting each digit as it
resolves.** Fuchsia's walk has no barrier and each thread posts its
digit's inclusive value as soon as its walk ends [V]
`rs/shaders/scatter.glsl:1097-1152`. Ours visits about 5 blocks a
block-pass at 2,048 keys (report, "One more round of our own ideas"),
one or two barriers each. A design that keeps the fallback: each
thread walks its digits independently with bounded re-reads; a single
barrier then decides whether any digit stalled, and only then does the
threadgroup fall back together; inclusive values are posted per digit
as they resolve [I]. Whether barriers or the late post cost anything
measurable on Apple GPUs cannot be concluded without measuring. To
measure: per-pass scatter time and visits per block-pass (Table 11) at
blocks of 1,024 and 2,048, where walks are 5 to 7 visits.

**Not worth trying for speed** [I]: folding global offsets into block
0, skipping the last block's post, a 32-bit digit extraction, padding
instead of bounds checks, and Fuchsia's histogram (ours already avoids
per-key shared atomics where a SIMD-group agrees and skips zero bins).

## 4. Fuchsia on D1 to D5 and on our two open results

- **D1, staged write-out.** Fuchsia stages by default and writes in
  thread order [V] `rs/shaders/scatter.glsl:1749-1774`; Mali and
  SwiftShader targets turn it off [V]
  `rs/targets/vendors/arm/bifrost8/u64/config.h:37-40`. Its author still
  listed "accumulating stores that share the same transaction
  boundary" as future work [V] `rs-README:58-62`,
  `rs/shaders/scatter.glsl:1576-1577`, which agrees with our finding
  that at 2²⁴ keys the staged write pattern costs as much as 256
  interleaved streams [I].
- **D2, prefix across SIMD-groups once per block.** Fuchsia is with
  Gridwise: once per block, after SIMD-group-blocked loading, but by a
  serial fold rather than shared atomics (3.2) [V].
- **D3, keys through the walk.** Fuchsia is with ours (direct path):
  keys and ranks stay in registers through the walk, and staging comes
  after it [V] `rs/shaders/scatter.glsl:1645-1774`. Gridwise stages
  before the walk.
- **D4, how status words are read.** Fuchsia uses a plain atomic load
  with acquire semantics at queue-family scope and re-reads without
  bound [V] `rs/shaders/scatter.glsl:1113-1124`. It was never run on
  Apple GPUs, so it says nothing about the stale re-reads we saw with
  `atomic_load_explicit` on the M1 Max. If those re-reads behave as our
  README reports, an unbounded spin built on them is the hazard
  design/004 avoided [I].
- **D5, inclusive posts.** Fuchsia posts each digit as it resolves,
  like Gridwise [V] `rs/shaders/scatter.glsl:1141-1148` (3.4).
- **Threadgroup memory moving speed in opposite directions** at blocks
  of 1,024 and 2,048 (report lines 1345-1377). Fuchsia's structure does
  not explain it: its sizes are fixed per target and it says nothing
  about occupancy. It does offer the controlled experiment of 3.1,
  which changes the size by about 8 KB at 2,048 keys with the same
  ranking and walk [I].
- **Removing the diagnostic counters slowing blocks of 2,048** (report
  lines 1379-1404). Fuchsia has no counters and nothing in its
  structure bears on this.

## 5. Corrections to radix-sort-fuchsia.md

1. **Indirect dispatch count.** A3, "Indirect sort sequence", totals:
   the sequence is init, pad fill, zero fill, histogram, prefix and P
   scatters, so 5 + P compute dispatches, 10 for Spinel's sorts, not
   4 + P and 9 [V] `rs/radix_sort_vk.c:1182,1211,1238,1269,1297,1343`.
   The barrier count, P + 3, is right.
2. **Writes past the count go to both buffers.** A1 says the input
   buffer is written beyond `count`. The other buffer is too: every
   scatter, unchecked, writes the padding keys moved from the input up
   to the scatter-block-rounded count [I, from
   `rs/shaders/scatter.glsl:1579-1582` and `rs/radix_sort_vk.c:990`].
   The note's "[I] After the sort ..." line is consistent with this
   but does not say it of the odd buffer in even passes.
3. **Fences.** The recommendation that publish and look-back "need
   explicit device-memory fences" in Metal is not supported by
   Fuchsia's own structure: each status word carries its state and its
   count together, and a reader uses nothing else whose visibility the
   post would have to order (the keys it reads are the previous
   dispatch's output) [I]. Our look-back path runs with relaxed atomics
   and no fences on this argument (README "The four arguments", 3).
4. **Broadcast match selection.** A4 says broadcast match "is selected
   for subgroups of 16 or fewer" citing a comment. It is a per-target
   switch in each `config.h`, set on exactly the targets with
   subgroups of 16 or fewer [V]
   `rs/targets/vendors/intel/gen8/u64/config.h:33`,
   `rs/shaders/scatter.glsl:619-626`; no rule in the shader selects it.

Where the note is silent and the source matters for us:

- The ranking fold runs one SIMD-group at a time with a barrier
  between, and uses one 1 KB histogram, no per-SIMD-group table [V]
  `rs/shaders/scatter.glsl:694-722`.
- Keys stay in registers through the walk; staging follows it [V]
  `rs/shaders/scatter.glsl:1645-1774`.
- The staging area is 4 bytes a key because halves are staged in turn,
  which is what keeps the scatter near 11 KB [V]
  `rs/shaders/scatter.glsl:278-285,1401-1424`.
- The histogram flushes every bin, zeros included, with a global atomic
  add per workgroup per pass [V]
  `rs/shaders/histogram.comp:240-289`.
- The walk has no barrier; each thread posts its digit's inclusive
  value when its own walk ends [V] `rs/shaders/scatter.glsl:1097-1152`.

Checked and found right: the worked buffer sizes (410 blocks,
8,396,800 and 427,040 bytes for NVIDIA at 2²⁰; 293 blocks, 8,400,896 and
307,232 for AMD), the per-target block sizes and switches, the status
encoding and its wrap, the single-workgroup shortcut, the last block's
missing post, the direct dispatch and barrier counts, and the
benchmark's full-width-only verification [V] at the note's citations.

## 6. What could not be established

- Fuchsia's speed on any GPU: the README's benchmark images were not
  read, and nothing was run.
- Whether Fuchsia's shaders are compiled under the Vulkan memory model:
  the pragma is commented out [V] `rs/shaders/scatter.glsl:5`, while
  the targets require the memory-model feature [V]
  `rs/target_requirements.h:71-75`. What the acquire loads guarantee in
  practice was not traced.
- How threadgroup memory size maps to threadgroups resident per core on
  the M1 Max, which would decide whether 3.1 and 3.2 help.
- Whether Fuchsia's serial fold, or its barrier-free walk, would be
  faster than ours on an Apple GPU; both need building and measuring.
- Spinel's call sites and key layouts (outside the directory this step
  may read).
