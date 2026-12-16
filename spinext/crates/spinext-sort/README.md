# spinext-sort

A stable sort of 64-bit keys on the bits `lo` to 63, for Spinext's
`metal` implementation, as `design/004-spinext-sort.md` describes: an
LSD radix sort with 8-bit digits, each pass a count, a scan and a
scatter over fixed-size blocks, alternating between a key buffer `A`
and a scratch buffer `B`.

## Choosing a path, and what the caller provides

`MetalSorter::new(device, block size, maximum, path)` takes a `Path`
and nothing else chooses one; `Path` has no default. Its variants carry
only valid combinations:

- `Path::Reference`, the first version, which the suite was first run
  against. It is the slowest path measured at every size: on the M1
  Max, at 2^24 uniform keys, `lo` 0 and blocks of 256 it takes 238 ms
  where the look-back path at blocks of 2048 takes 32.7 ms, and at 2^16
  keys 5.32 ms against 0.400 ms.
- `Path::Ranking { count, write }`, the ranking scatter with the count
  kernel `count` (`Count::OneThread` or `Count::Threadgroup`) and the
  write-out `write` (`WriteOut::Direct` or `WriteOut::Staged`). With the
  first version's count it takes 69.2 ms at the same 2^24, with the
  threadgroup count 43.1 ms.
- `Path::LookBack(LookBackOptions { rereads, order, write })`, the
  look-back path; `LookBackOptions::default()` has
  `LookBackOptions::DEFAULT_REREADS` (16) re-reads,
  `PostOrder::RankThenPost` and `WriteOut::Direct`.

The fastest configurations by size are in `spinext/reports/sort.md`:
"One more round of our own ideas" (every path's whole sort by size, and
the paragraph after the table) and "The staged write-out" (the ranking
path with the threadgroup count, staged, at blocks of 1024: 27.2 ms at
2^24 uniform keys, the fastest measured for that input).
`new` refuses, with `CreateError::Unsupported`, only block sizes above
the path's limit and devices that cannot run the path; its message says
which.

A sort with the count on the CPU:

```rust
let sorter = MetalSorter::new(&device, 1024, maximum, Path::Ranking {
    count: Count::OneThread,
    write: WriteOut::Direct,
})?;
let result = sorter.sort(&command_buffer, &a, &b, count, lo)?;
```

and with the count read on the GPU, the `u32` at byte `offset` of
`count_buffer`, clamped to `max_count`:

```rust
let count = IndirectCount { buffer: &count_buffer, offset: 0, max_count };
let result = sorter.sort_indirect(&command_buffer, &a, &b, count, lo)?;
```

`result` names the buffer, `A` or `B`, that holds the sorted keys once
the command buffer completes.

**The caller's buffers.** `A` and `B` must be two different buffers
(`SortError::SameBuffer` otherwise, checked before anything is encoded),
and `A`, `B` and an indirect sort's count buffer must not overlap in
memory: two overlapping suballocations of one heap are not detected.
The sort sees earlier GPU writes to the keys and the count, and later
GPU work sees its result, only if Metal's hazard tracking orders them:
buffers are tracked unless made untracked, and resources from an
`MTLHeap` are untracked by default; for untracked buffers the caller
orders the sort with fences or events. Command buffers must retain
their references (every encoding method panics otherwise): the sorter
binds its own and the caller's buffers without the encoder retaining
them, and the command buffer's references are what keep them alive
until it completes.

## What exists

The arithmetic, the CPU sorters and the suite are plain Rust and build on
any host. The Metal sorter is built on macOS only, with `objc2`,
`objc2-foundation` and `objc2-metal` as its dependencies.

- **Shared arithmetic** (`src/lib.rs`): `SortedBits` (pass count
  `ceil((64 - lo) / 8)`, each pass's `Digit`, the result buffer: `A`
  when the pass count is even, `B` when odd), `MAX_COUNT` (2²⁸), and the
  argument checks `check_direct`, `check_indirect`, `check_maximum` and
  `read_count`, which return a `SortError` rather than panicking.
- **The oracle** `sort_reference`: `keys.sort_by_key(|k| k >> lo)`.
- **`suite`**: the `SorterUnderTest` trait, the seam every sorter is
  tested through, and `suite::run`, which returns a `Report` of named
  `Failure`s: sizes around the sorter's block size up to 2²⁰, eight
  values of `lo`, six seeded key distributions, stability, guard keys
  after the count in both buffers, reuse, indirect counts (zero,
  ordinary, above the maximum) and invalid arguments. A sorter whose
  `has_indirect` returns false has its indirect cases skipped, counted
  under their own skip reason.
- **`ReferenceSorter`**: the oracle behind the seam.
- **`model::ModelSorter`**: a CPU model of the kernels' algorithm, with
  the block size a parameter; `model::count`, `model::scan` and
  `model::scatter` each do what one dispatch does.
- **`metal`** (macOS), the Metal sorter's interface: `MetalSorter`
  (`new`, `sort`, `sort_indirect`, and the accessors `block_size`,
  `max_count` and `path`); `Path` and its option types `Count`,
  `WriteOut`, `PostOrder` and `LookBackOptions`; `IndirectCount`;
  `ResultBuffer`; the errors `SortError` and `CreateError`; and the
  type names `Device`, `Buffer` and `CommandBuffer` its signatures use.
  `new` compiles the path's kernels and allocates its buffers (for the
  first two paths a table of `ceil(maximum / block size) * 256` words).
  `sort` checks its arguments, encodes the whole sort into a command
  buffer the caller supplies, and returns the buffer that will hold the
  result; the caller commits. On the first version each pass is a
  count, a scan of four dispatches (column sums per chunk of table
  rows, a prefix over chunks, a prefix over digits, the positions), and
  a scatter. The rows per chunk are chosen from the block count: the
  smallest power of two, at least 16, whose square is at least the
  block count (`scan_rows`), so that a thread's walk down a chunk and
  the walk over the chunks are each at most that long; the kernels
  enforce a maximum of 2^14 rows. One GPU thread owns one block and
  processes its keys in order; every loop has a bound fixed before it
  starts, and nothing is read or written at or after the count.
  `sort_indirect` takes the count from a GPU buffer instead, as an
  `IndirectCount`: a `u32` at a byte offset (a multiple of 4), read
  when the command buffer runs and never on the CPU, clamped to the
  caller's maximum count, which `A` and `B` must hold. Its first
  dispatch is a one-thread setup kernel that reads and clamps the count
  and writes a control buffer of fourteen words: the count, block size,
  block count, scan chunk count and rows per chunk, then the
  threadgroup counts of the dispatches over blocks, over the scan's
  chunk columns, and of one threadgroup per block (the ranking
  scatter's). The later dispatches are the same kernels the direct form
  runs; they read their sizes from the control buffer and are
  dispatched with `dispatchThreadgroupsWithIndirectBuffer`, at least
  one threadgroup each, with threads past the work returning at once.
  Only each pass's digit comes from the CPU. A count of zero sorts
  nothing and writes nothing; the count buffer is only read.
- **`metal::testing`** (macOS), for this crate's tests and measurement
  program and not a stable interface: the `Hooks` trait on
  `MetalSorter` (`encode_setup`, `encode_count`, `encode_scan` and
  `encode_scatter`, which encode one stage alone; `sort_sampled` and
  `stages`; the look-back path's `encode_lookback_stage`,
  `encode_lookback_pass` and `lookback_counters`; `group_width`,
  `ranking` and `scatter_threadgroup_memory`); `Ranking`, the scatter of
  each path, with `Ranking::path`; `TestOptions` and
  `with_test_options`, the look-back path's fault switches; the layout
  of the control buffer (`CONTROL_WORDS` and the offsets of its
  indirect arguments) and `scan_rows` with `SCAN_MIN_ROWS`;
  `SuiteSorter`, the Metal sorter behind the suite's seam, copying the
  suite's slices (and an indirect sort's count bytes) into shared
  buffers and the keys back, which runs the suite's indirect cases; the
  buffer helpers `shared_buffer`, `read_shared` and `write_shared`,
  `commit_and_wait`, and `gpu_seconds`, a completed command buffer's
  GPU time (`GPUEndTime - GPUStartTime`); `CommandQueue` and
  `MTLCreateSystemDefaultDevice`; and two modules:
  - `testing::bounds`: the bound kernels of design/004's measurement,
    in `src/bounds.metal`: read every key (each SIMD-group writes the
    XOR of its keys), copy every key (one thread per key, and
    `copy_blocked`, one thread per block as the sort's kernels read),
    and scatter every key, one thread per key, to a destination
    computed from its index: the identity, a fixed permutation within
    each block of a power-of-two size, or 256 interleaved output
    streams (key `i` to stream `i mod 256`, each stream contiguous and
    in input order). `destination` and `read_expected` give what each
    must write. No atomics; every loop has a bound fixed before it
    starts.
  - `testing::timestamps`: GPU timestamps at the start and end of
    compute passes (see "Per-stage GPU timestamps").

## Ranking by the threadgroup (second version, first step)

`Path::Ranking { count: Count::OneThread, write: WriteOut::Direct }`
selects a second scatter kernel, `sort_scatter_ranked`;
`Path::Reference` is the first version's. Count and scan are the
same kernels in both, so the table means the same: entry
`table[block][digit]` is the output position of the block's first key
with that digit. Both forms (`sort` and `sort_indirect`) use the
selected scatter.

**The scheme.** One threadgroup owns one block. It has `T` threads,
the block size rounded up to a multiple of 32 and at most 256, so `T /
32` SIMD-groups of 32 lanes. The block's `n` keys are taken in
`ceil(n / T)` rounds; in round `r`, lane `l` of SIMD-group `s` takes the
key at position `r * T + s * 32 + l` within the block, if that is below
`n`. In each round:

1. **Within a SIMD-group.** Each lane computes its key's digit. One
   `simd_ballot` per digit bit (at most 8), each ANDed with the bit or
   its complement, and with the ballot of lanes holding a key, gives
   every lane the mask of lanes in its SIMD-group holding the same
   digit. The lane's rank in the SIMD-group is the number of set bits
   of that mask below its own lane; the SIMD-group's count for the
   digit is the mask's population. The lowest lane with each digit
   (rank 0) writes that count to a threadgroup array, one row of 256
   counts per SIMD-group. Barrier.
2. **Across SIMD-groups and rounds.** For each digit (threads take
   digits `t, t + T, ...`), one thread turns that digit's column into
   an exclusive prefix over SIMD-groups in SIMD-group order, starting
   from the number of keys with the digit in the block's earlier
   rounds, and adds the column's total to that number. The same
   threads clear the other of two count arrays, which the next round
   uses. Barrier.
3. **Write.** Each key goes to `table[block][digit] + column entry for
   its SIMD-group and digit + its rank in the SIMD-group`.

**Why it is stable.** A key's rank in the block is the sum of three
counts of keys with the same digit: those in earlier rounds, those in
earlier SIMD-groups of its round, and those at lower lanes of its
SIMD-group. Positions are ordered by round, then SIMD-group, then lane,
so these three sets are exactly the block's earlier keys with that
digit, each counted once. The rank is therefore the key's stable rank
among the block's keys with its digit, and the destination is the one
the first version computes. Nothing depends on the order in which
threads run: no atomics, and every value a thread reads was written
before a barrier it has passed.

**Limits.** Blocks of at most 2¹⁶ keys (the column entries are 16-bit);
10 KB of threadgroup memory (two arrays of 8 × 256 16-bit counts, and
256 32-bit table positions and running counts); SIMD-groups of 32 lanes,
checked when the sorter is created. Every loop has a bound fixed before
it starts: the round count, 256 / `T`, the SIMD-group count, or the
digit width. Barriers are inside one threadgroup only, and every thread
of a threadgroup reaches each one, since the round count depends only
on the block. The kernel does not change the table, unlike the first
version's scatter, which advances each block's row.

The model of the scheme is `model::rank_block` and
`model::ranked_scatter`; `tests/ranking.rs` checks the model's ranks
against the stable rank computed directly, and `tests/metal.rs` checks
the kernel's output for one pass against the model on adversarial
blocks.

## Look-back with Decoupled Fallback (second version, second step)

`Path::LookBack(options)` selects a third path, `options` setting the
re-read limit, post order and write-out. The first two stay as they
were. Both forms (`sort` and
`sort_indirect`) use it. Blocks hold 1 to 1024 keys (up to 8192 with
more rounds, since step 3; see "Three experiments" below), so that each
thread of a threadgroup of at most 256 holds at most 4 of its block's
keys in registers. A look-back sorter does not allocate the first
version's table, chunk totals, digit totals or control buffer; one word
stands in for each.

**The scheme.** A sort is these dispatches, in one serial compute
encoder:

1. **Init** (one threadgroup): zeroes the `P` digit histograms, the
   per-pass block tickets and the counters, and writes a control
   buffer: count, block size, block count, histogram tile count, and
   the threadgroup counts of the next two kernels. The indirect form's
   init reads and clamps the count first, as `sort_setup` does.
2. **Histogram** (one threadgroup per tile of 8192 keys): reads each
   key once and adds 1 to its digit's count for every pass, in
   threadgroup memory, then adds the tile's nonzero counts to the `P`
   global histograms with device atomic adds. It also sets every word
   of the first pass's status array to zero.
3. **Offsets** (one thread per pass): each pass's histogram becomes an
   exclusive prefix over digits, the digit's first output position.
4. **One scatter per pass** (one threadgroup per block). The pass's
   status array has 256 words per block, one per digit. Each word is a
   state in its top 2 bits (0 not posted, 1 aggregate, 2 inclusive) and
   a count in its low 30 bits. Passes alternate between two status
   arrays. A threadgroup:
   - takes its block index from the pass's ticket counter (atomic add
     by one thread), so blocks start in index order;
   - ranks its keys as `sort_scatter_ranked` does, keeping each key and
     its rank in registers; this gives the block's 256 digit counts;
   - posts each digit's count as an aggregate, with `atomic_fetch_max`
     (block 0 posts its counts as inclusive values, since no block
     precedes it);
   - looks back over blocks `b - 1, b - 2, ..., 0`. At block `j`, each
     thread reads the word of each of its digits not yet resolved, and
     re-reads it at most `R` times while it is not posted (`R` is the
     re-read limit, a compile-time constant of the sorter, 16 by
     default). Each read is an atomic add of zero (see "Atomics"). An
     aggregate adds its count to the digit's sum; an inclusive value
     adds its count and resolves the digit. At block 0 every digit is
     resolved, since block 0's aggregate is its inclusive value. If any
     digit of block `j` is still not posted after `R` re-reads, the
     whole threadgroup **falls back**: it reads block `j`'s keys from
     the pass's input, counts their digits in threadgroup memory, and
     for each unposted digit posts that count as block `j`'s aggregate
     with `atomic_fetch_max`, which returns the word it replaced. If
     that word was inclusive (block `j` posted meanwhile), the reader
     uses that inclusive value and the digit is resolved; otherwise it
     adds the count it computed. The walk ends when no digit is
     unresolved, or after block 0;
   - posts each digit's inclusive value (its sum plus its own count)
     with `atomic_fetch_max`;
   - writes each key to the digit's first output position + the sum
     over earlier blocks + its rank in the block;
   - zeroes its 256 words in the other status array, which the next
     pass uses and no block of this pass reads.

**The four arguments.**

1. *Every loop has a bound fixed before it starts, and no thread waits
   on another threadgroup being scheduled.* The bounds: the look-back
   visits at most `b` blocks (its loop runs `step < b`); each word is
   read at most `R + 1` times; a fallback counts one block of at most
   1024 keys (8192 for larger blocks); ranking runs at most 4 rounds
   (`LB_MAX_ROUNDS`, at most 32, for larger blocks); every other loop is over
   256 digits, 8 passes, a tile's keys or a grid-stride range of the
   status array, each bound known before the loop starts. A thread
   reads another threadgroup's post at most `R + 1` times and then
   computes what it needed from the pass's input, which is complete
   before the dispatch starts (it is the previous dispatch's output, or
   the caller's keys) and which no thread of the dispatch writes, since
   input and output are different buffers (`sort` and `sort_indirect`
   refuse the same buffer as `A` and `B` with `SortError::SameBuffer`;
   overlapping suballocations of one heap are the caller's to avoid). So a threadgroup finishes
   after a bounded amount of its own work whether or not any other
   threadgroup is ever scheduled. Barriers are within a threadgroup
   only, and every thread reaches each one: the round count, the
   decision to fall back and the decision to stop are values every
   thread reads from threadgroup memory after a barrier. The ticket
   counter is an atomic add, which returns at once.
2. *A post made by a fallback and the block's own post carry the same
   values, so it does not matter which lands, or in what order.* A
   fallback for block `j` posts, for digit `d`, aggregate | (number of
   keys of block `j` with digit `d`), counted from the same keys block
   `j` ranks; block `j` posts aggregate | the same count (its column
   total after ranking). Integer counts do not depend on the order of
   counting, so the two words are equal. The words only grow under
   `atomic_fetch_max`, and the encoding orders not posted < aggregate
   < inclusive, so the sequence of values of a word is: zero, then
   aggregate | count (written by the block or by any number of
   fallbacks, all equal), then inclusive | (sum over blocks `0..j` of
   the count), which only block `j` writes. Once inclusive, a fallback's
   aggregate cannot replace it. Block 0's own post is inclusive | count
   and a fallback's for block 0 is aggregate | the same count; readers
   at block 0 use the count either way. Every reader therefore takes
   from a word either block `j`'s count (state aggregate) or block
   `j`'s inclusive value (state inclusive), and nothing else. The
   kernel counts words whose replaced value had a different count
   (`mismatches`), which must stay zero.
3. *A reader never uses a half-written post.* A block's post of 256
   words is not made visible as one unit, and readers need not care:
   each word carries its own state and its own count, and each digit's
   sum is a separate chained scan that reads only that digit's words.
   A reader uses a word only when that word's state says posted, and
   the state and the count are written by one 32-bit atomic, so no
   reader sees a state without its count. A reader that finds some of
   block `j`'s digits posted and others not uses the posted ones and
   falls back for the block, posting only the unposted ones (the
   fallback counts all 256 digits, which costs nothing extra, and
   offers its count to every unposted word). This is the paper's
   one-word message; no 64-bit atomic and no fence is needed, because
   no reader relies on the order in which two different words become
   visible, only on each word's own history, which atomic operations
   on one location give.
4. *The result is the stable sort the suite checks, whatever the
   interleaving.* For each digit `d` and block `b`, the sum a block
   obtains is the sum over blocks `0..b - 1` of their counts of `d`:
   each block `j < b` contributes either its count (aggregate), or, at
   the first inclusive word met, the sum over `0..j` (which is the sum
   of the remaining blocks), and the walk stops there; by argument 2
   each contribution is the right number whichever writer it came
   from. Block indices are tickets taken in dispatch order and keys
   `[b * block, (b + 1) * block)` belong to block `b`, so blocks are
   in input order regardless of which threadgroup runs which. The key's
   destination is then the number of keys with a smaller digit + the
   keys with its digit in earlier blocks + its stable rank in its block
   (as for the ranking scatter): its position in a stable sort by that
   digit. Each pass is therefore the same permutation the first
   version computes, and the passes alternate buffers as before. The
   status array a pass reads was zeroed by the previous dispatch (the
   histogram, or the previous pass's blocks), and every block of the
   previous pass ran to completion before this pass starts.

**Atomics.** All 32-bit, all relaxed, on device or threadgroup memory:
`atomic_fetch_max` (posts), `atomic_fetch_add` (tickets, histograms,
counters, and reads of other blocks' words as an add of zero),
`atomic_load`, `atomic_store` and `atomic_exchange`. Their existence on
this GPU is established by the compiler accepting them, and their
behaviour by `tests/metal.rs`'s `atomics_behave` (each fetch-add
returns a distinct earlier value; fetch-max keeps the unsigned maximum
of words with the top bits set; exchange hands each value on once;
threadgroup atomics count every thread), besides the look-back tests.
Reads use an add of zero rather than a load because, on the M1 Max
this was built on, re-reading a word with `atomic_load` mostly kept
returning what the first read returned: at 2^24 keys and a limit of 64
re-reads, 73% to 84% of block-passes fell back with loads (with or
without the `coherent(device)` qualifier on the status pointer), and
0.1% to 5% with an atomic read-modify-write; the time of the sort was
about the same either way. Nothing in the arguments below depends on
which read is used: a stale read can only show an earlier state of the
word, which costs a fallback or a longer walk (every pass's status array
was last written in an earlier dispatch or zeroed in one, and Metal
makes a serial encoder's earlier dispatches' writes visible to later
ones).

**What is skipped and what is not.** A block whose own aggregate post
finds its words already posted by a fallback (`found_posted`) cannot
skip anything of substance in this scheme: a fallback posts only the
block's counts, which the block has already computed (ranking gives
them), and the block still needs its own look-back (its sum over
earlier blocks), its inclusive post (which only it makes, and which
cuts later blocks' walks short) and its writes. Skipping the
aggregate post saves 256 atomic operations per such block, but the
block learns that the words are posted only from the atomic itself, so
there is nothing to skip. Letting a fallback post inclusive values on
a stalled block's behalf would let that block skip its look-back, but
it changes argument 2 (two writers of inclusive values) and is not
built.

**Counters**, per sort, read back with `testing::Hooks::lookback_counters`
after the command buffer completes: fallbacks started, fallbacks
completed (every started fallback completes unless the kernel is
stopped), insertions (fallback posts that found the word unposted, an
upper bound on real stalls), blocks that found their own words already
posted by a fallback, mismatches (a replaced word with a different
count), and visits (earlier blocks the look-backs visited). The test
variant adds re-reads, words still unposted after `R` re-reads, words
whose first read found them unposted, and `delays`, the block-passes in
which a fault's busy loop ran (counter word 10), which the
delayed-blocks tests check is one per delayed block and pass.
The counters other than the test variant's are updated in the measured
kernel too, and their cost is not within noise: a scratch build without
them sorted 2^20 to 2^24 keys in 0.77 to 0.80 of the time at blocks of
256 and in 1.09 to 1.26 of it at blocks of 2048 (rank then post), and
in 0.89 to 0.91 and 0.96 to 1.02 (count, post, rank staged). They are
kept; `spinext/reports/sort.md` ("After the review") has the figures.

**Test-only switches.** `testing::TestOptions::faults`, given to
`testing::with_test_options`, holds one word of
flags per block index: withhold every post, a bounded busy loop
before the block posts, a bounded busy loop before every digit's post
but digit 0's, posting digit 0 only, and posting each count plus one
as the block's aggregate (`FAULT_POST_PLUS_ONE`, in the model too), so
that a fallback's post for the block and its own mismatch and
`lookback_mismatch_counted` can see the mismatch counter above zero. A
sorter made with faults
compiles the kernels with `#define LB_TEST 1`; without it (the
measured path) the switches and their buffer do not exist in the
kernel source the compiler sees. The define lines the sorter puts
before the shader sources come from one function that needs no device
(`kernel_source` in `src/metal.rs`), whose unit test checks them
exactly for every look-back option.

**Limits.** Blocks of at most 1024 keys (8192 with more rounds, below).
Status arrays of `2 * blocks
* 256` words (8 bytes per key at blocks of 256: 512 KB per 2^16 keys). Counts in a word
are at most the count, below 2^30. Threadgroup memory: about 11 KB in
the scatter (the ranking's 8 KB of 16-bit counts, the digit totals and
the fallback's counts) and 8 KB in the histogram.

## Three experiments beside the paths (second version, step 3)

None of these changes a path as it was: `Path::Ranking` with
`Count::OneThread` keeps the first version's count, and a look-back
sorter with blocks of at most 1024 keys
in the default order compiles the same kernel source as before.

**A threadgroup count for the ranking path.**
`Path::Ranking { count: Count::Threadgroup, write }` replaces each pass's `sort_count` with `sort_count_grouped`: one
threadgroup of `rank_threads(block size)` threads per block, which zeroes
256 threadgroup atomic counters, takes the block's keys in rounds of one
key per thread (key `r * threads + tid` in round `r`), adds each key's
digit to its counter (a SIMD-group whose valid lanes all hold one digit
adds their number once from lane 0; otherwise each lane adds 1), and
after a barrier writes the 256 counts to the block's row of the table.
The table is the one `sort_count` writes, so scan and scatter are
unchanged. No atomics on device memory; the loops are bounded by the
round count `ceil(n / threads)` and by 256 / threads. It is dispatched
with one threadgroup per block, directly or from the indirect arguments
the setup kernel already writes for the ranking scatter. Only
`Path::Ranking` carries a count, so no other scatter can be given it.

**Larger look-back blocks.** The look-back path takes blocks of up to
`MAX_LARGE_LOOKBACK_BLOCK` (8192) keys. Above 1024 the sorter compiles
the scatter with `#define LB_MAX_ROUNDS ceil(block size / 256)` (8, 16
or 32 at 2048, 4096 and 8192): each of the threadgroup's 256 threads
takes one key a round and keeps every key it took and its rank in two
arrays of that length, and the running count of each digit over the
block's earlier rounds is carried from round to round in threadgroup
memory, as the ranking scatter does. What bounds the block size:

- each thread's arrays, `LB_MAX_ROUNDS` 64-bit keys and 32-bit ranks
  (384 bytes a thread at 8192), which the compiler keeps in registers or
  spills to the thread's stack; this is the bound chosen (32 rounds);
- the 16-bit entries of the ranking's per-SIMD-group counts, which hold
  a digit's count over the block's earlier keys: below 2^16 keys;
- threadgroup memory, which does not grow with the block (the ranking's
  two arrays of 8 x 256 16-bit counts are per round), so it does not
  bound it; keeping keys or ranks there instead would (8192 keys of 8
  bytes are 64 KB, above the 32 KB a threadgroup has);
- a fallback for an earlier block reads that block's keys, so its cost
  grows with the block.

Everything else (status words, the walk, the four arguments) is as for
blocks of 1024; the status arrays shrink with the block count.

**Post earlier, walk later.** `LookBackOptions::order` selects the
order of a block's steps before its walk back (`PostOrder`):

- `RankThenPost`, the default: rank, then post the counts the ranking
  gives.
- `CountPostRank` (`#define LB_ORDER 2`): read the block's keys into the
  thread's array in the positions the ranking takes them, count their
  digits with threadgroup atomics (as `sort_count_grouped` does), post
  those counts, then rank from the array. Blocks after it can find its
  post while it ranks.
- `CountRankPost` (`#define LB_ORDER 1`): the same count, then rank,
  then post the counted values. It does the extra work of
  `CountPostRank` with the post where it was, so that the cost of the
  count and the effect of posting earlier can be told apart.

The keys are read once in every order. In both new orders the posted
values are integer counts of the same keys the ranking ranks, so they
equal the ranking's column totals and argument 2 holds as before; the
ranking touches no status word, so arguments 1, 3 and 4 do not depend on
where it falls. The fault switches act at the post wherever it is.

## Staged write-out (second version, step 4)

`WriteOut::Staged` is an option of the ranking scatter
(`Path::Ranking { count, write: WriteOut::Staged }`) and of the
look-back scatter (`LookBackOptions::write`), in every post order. A
sorter with the option off prepends no new define,
and its kernel source after preprocessing is byte for byte what it was
before this option (checked with the C preprocessor on the default, test,
larger-block and other-order configurations; the source text itself
holds the new code inside `#ifdef`s, as the earlier options do).

**The scheme.** Ranking is unchanged: it gives each key its stable rank
among the block's keys with its digit, and the block's count of each
digit. Then:

1. Each digit's first position within the block is the exclusive prefix
   of the block's digit counts: one SIMD-group takes each group of 32
   digits (`simd_prefix_exclusive_sum`, `simd_sum`), then each digit adds
   the totals of the groups before it. Two barriers.
2. Each key is written to threadgroup memory at its local sorted position,
   its digit's first position plus its rank.
3. After a barrier, thread `t` reads local positions `t, t + threads, ...`
   and writes each key to its digit's output start for the block plus
   (local position - the digit's first local position). For the ranking
   scatter the output start is the table entry; for the look-back scatter
   it is the digit's start for the pass plus the sum the walk found.

In the look-back scatter, steps 1 and 2 come before the walk (after the
post in the rank-then-post orders, after the ranking in count, post,
rank), so the keys and ranks need not stay in registers through it; step
3 replaces the write from registers after the walk. In the ranking
scatter, each round keeps its key and rank in the thread's arrays
(`RANK_STAGE_ROUNDS` long, `ceil(block / threads)`) instead of writing it,
and steps 1 to 3 follow the last round.

**Why it is stable.** A key's local position is its digit's first
position in the block plus its stable rank among the block's keys with
that digit, so local order is the block's keys ordered by digit and,
within a digit, by input order. Step 3 maps each digit's run of local
positions, in order, onto consecutive output positions from the digit's
output start, so each key lands where the unstaged write puts it, and
each pass is the same permutation as before.

**Threadgroup memory, and what bounds the block size.** The staged keys
take 8 bytes a key. They share their memory with the ranking's two count
arrays (8 KB), which are dead once ranking ends, so the kernel needs
`max(8 x block, 8192)` bytes there, plus 1 KB of first positions and 32
bytes of group totals. Reported by the compiled pipelines on the M1 Max
(`testing::Hooks::scatter_threadgroup_memory`), without validation: the
ranking scatter 11,296 bytes for blocks of up to 1024 keys and 19,488 at
2048; the look-back scatter 11,360 and 19,552 in rank then post and in
count, post, rank, and, by its declarations, 1 KB more (12,384 and
20,576) in count, rank, post, which does not share.
In count, post, rank the block's own digit counts (`early`, 1 KB) and
the first positions share memory: `early` is last read by the post,
before the ranking, and the first positions are first written after it.
Without the sharing that kernel took 12,384 and 20,576 bytes, and at
blocks of 2048 it was 25% to 44% slower than its unstaged twin; with it,
the same size as rank then post, it sorts 2^20 to 2^24 keys at blocks of
2048 in 0.76 to 0.78 of the time it took, and at blocks of 1024 (12,384
to 11,360 bytes) in 1.01 to 1.09 of it (`spinext/reports/sort.md`,
"After the review"). So the size of threadgroup memory governs speed
here well below the bound on what compiles, and not in one direction.
A threadgroup has 32,768, so the largest staged block is about 3700
keys (3708 ranking, 3700 look-back rank then post and count, post, rank,
3572 count, rank, post); `model::MAX_STAGED_BLOCK` (4096) is
refused before compiling, and anything between that does not fit is refused with
`CreateError::Unsupported` when the pipeline is made or its size is
checked against the device's `maxThreadgroupMemoryLength`.

Metal's shader validation, which every GPU test turns on, about doubles
the threadgroup memory a pipeline uses (22,592 bytes reported for the
ranking scatter at 1024, against 11,296 without). With it, staged blocks
fit only up to about 1650 keys (1520 for count, post, rank), and a
dispatch above the limit stops at an API assertion. So the GPU tests
cover staged blocks of 7 to 1280 keys, and blocks of 2048 are checked
only by the measurement program's untimed run of each configuration
against `sort_reference` (validation off).

**Tests.** `staged_bound_matches_cpu`; for the ranking scatter with the
threadgroup count, staged (`ranked_staged_*`): the threadgroup memory and
refusals at each block size, the scatter alone against the model on the
per-kernel configurations and on blocks of 1280, 1024 and 256 with a last
block shorter than a SIMD-group, adversarial blocks, sorts and indirect
sorts of a few keys and over several threadgroups, and the suite with
blocks of 7, 256, 1024 and 1280; for the look-back path rank then post and
count, post, rank, staged (`lookback_staged_*`,
`lookback_post_first_staged_*`): one pass against the model on the same
configurations, sorts and indirect sorts, the suite at 7, 256, 1024 and
1280, and design/004's four tests at blocks of 7 to 1280.

The bound `bound_scatter_staged` (`Bounds::encode_scatter_staged`,
`bounds::staged_destination`) writes each whole block of B keys as 256
runs of B / 256 consecutive keys, run `s` to output stream `s` after the
same stream's runs from earlier blocks, one thread per key: the write
pattern of a staged scatter whose digits are evenly spread, with no
ranking and no status traffic.

## Per-stage GPU timestamps

`testing::Hooks::sort_sampled` encodes the same sort as `sort`, with each
stage of each pass (count, scan, scatter) in its own compute pass and a
counter sample buffer attached, in one command buffer;
`metal::testing::timestamps` makes the sample buffer, reports what the device
supports, and resolves the samples. The measurement program reports
the per-stage times from these samples beside the stage times from
separate command buffers.

On the M1 Max this was built on, the device has one counter set,
`timestamp`, and samples only at stage boundaries (not at draw,
dispatch, tile dispatch or blit boundaries). The samples are not zero.
`queryTimestampFrequency` states 24,000,000 ticks per second, but the
resolved samples count nanoseconds: a sampled command buffer's span of
timestamps equals its `GPUEndTime - GPUStartTime` at 10⁹ ticks per
second, and its first timestamp read as nanoseconds equals its
`GPUStartTime`. The measurement program measures the rate in every run
rather than assuming it.

`tests/faulty.rs` holds faulty versions of the model, one fault each
(unstable, comparing bits below `lo`, dropping the last partial block,
the wrong result buffer, writing past the count, indirect counts not
clamped or not read, state left from an earlier sort, and others), and
checks that the suite fails each with the check named for its fault.
`tests/no_indirect.rs` checks that a sorter declaring no indirect form
fails the same direct checks with each fault.

## Running the suite

The GPU file, `tests/metal.rs`, runs its cases only when
`SPINEXT_REQUIRE_METAL=1` is set (decision D-21). Without it, as in
`scripts/presubmit.sh` and CI, each GPU case prints one skip line
naming the variable and passes, the file finishes in seconds, and the
rest of the suite runs as usual:

```sh
cargo test -p spinext-sort            # GPU cases skipped
```

With it set, the GPU cases run, and fail if there is no Metal device.
On the M1 Max the GPU file then takes nearly all of the time: about 7
minutes in release and about 37 in debug, with validation on.

```sh
SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release
```

To run everything but the GPU file, name the other files:

```sh
cargo test -p spinext-sort --test arithmetic --test cpu_sorters \
  --test faulty --test lookback_model --test no_indirect --test ranking --lib
```

GPU tests run one at a time, and while others share the GPU run the
whole GPU file in release only; in debug run named tests only, for
example `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --test metal
lookback_forced_fallback`.

To run it on another sorter, implement `suite::SorterUnderTest` and
call `suite::run` on a newly created sorter (the reuse cases run first,
on its first use). `report.passed()` says whether every check passed,
and the report's `Display` lists each failure with its check, case and
first differing index.

## Measurement

`examples/measure.rs` times the sort and the bound kernels on this
machine's GPU, each configuration in a child process with a timeout and
with Metal validation off, and writes every sample to a data file;
`spinext/reports/sort.md` describes it and holds the tables.

```sh
cargo run --release -p spinext-sort --example measure -- run --out FILE
cargo run --release -p spinext-sort --example measure -- table FILE
cargo run --release -p spinext-sort --example measure -- compare FIRST SECOND
cargo run --release -p spinext-sort --example measure -- counters
```

Each sort configuration is run with all three paths (the ranking
scatter's measurements are named with the prefix `ranked_`, the
look-back path's with `lookback_`), and each three ways: whole, stage
by stage in separate command buffers, and stage by stage in sampled
compute passes of one command buffer. The look-back path's stages are
the histogram read and each pass's scatter, and its counters are
recorded after each whole sort. Tables 1 to 3 are the first version's;
Tables 4 to 6, printed when a data file holds the ranking scatter, set
the two side by side, give each stage's share both ways, and check the
tick rate; Tables 7 to 9, printed when it holds the look-back path, set
the three side by side, give the look-back path's stages (each pass's
scatter from the timestamps) and its counters with the status-word
traffic. After the three paths, each size also runs the ranking
scatter with the threadgroup count (prefix `rankedtg_`, path
`threadgroup_count`), the look-back path at blocks of 2048, 4096 and
8192, and the look-back path in its two other orders (prefixes
`lbcount_` and `lbpost_`, paths `lookback_count_first` and
`lookback_post_first`) at blocks of 256 to 8192. Tables 10 to 13 give
the two counts side by side, the look-back path by block size with its
counters, the three orders side by side with their counters, and every
path's whole-sort medians by size; Tables 1 to 9 print the same rows as
before. Last come the staged variants: the ranking scatter with the
threadgroup count, staged (prefix `rankedtgs_`, path
`threadgroup_count_staged`) at blocks of 256 and 1024, and the look-back
path staged rank then post (`lbstaged_`, `lookback_staged`) and count,
post, rank (`lbpoststaged_`, `lookback_post_first_staged`) at blocks of
256, 1024 and 2048; the bounds add `scatter_staged` at blocks of 1024 and
2048. Tables 14 to 17 give the staged bound beside the copy and
256-stream bounds, each staged variant beside its unstaged twin, the
scatter per pass at the largest size, and the look-back counters of the
staged variants and their twins; Tables 1 to 13 print the same rows as
before. Each threadgroup scatter's child at the smallest size, lo 0 and
uniform keys notes its scatter kernel's threadgroup memory.
`run` takes `--rereads N` (the look-back path's re-read limit)
and `--path NAME` (one path only), and `--min-log2`.

## GPU tests

`tests/metal.rs` runs each GPU case in a child process: the test binary
again, with `SPINEXT_SORT_GPU_CASE` naming the case. The parent turns
on Metal API and shader validation in the child's environment
(`MTL_DEBUG_LAYER=1`, `MTL_SHADER_VALIDATION=1`, with shader validation
checking every device memory access, reporting to standard error and
stopping the child at its first error), kills the child when the case's
timeout expires, and fails on a timeout, a crash, a validation message,
or a command buffer that ends in an error. The cases run one at a time:
each kernel alone on one block, then each against the model's function
at several block sizes and digit widths, a few whole sorts; the setup
kernel alone against the CPU's control words for counts from zero to
`u32::MAX`; a few indirect sorts; indirect sorts that must leave the
count buffer's bytes unchanged; an indirect sort whose count an earlier
dispatch in the same command buffer stores; indirect sorts whose blocks
span more than one threadgroup with a partial last one; each bound kernel
against its CPU expectation; and the suite, indirect
cases included, with blocks of 7 and of 1024 keys. The ranking
scatter has its own cases: alone on one block, against the model at the
same configurations as the first scatter, against the model on
adversarial blocks (all digits equal, all distinct, two alternating,
runs, random, a partial last block, a block of one key) with the table
checked unchanged, sorts and indirect sorts of a few keys, indirect
sorts over several threadgroups, and the suite with blocks of 7, 256
and 1024. A sampled sort with each path is checked against the
oracle, with every timestamp nonzero and every pass ending no earlier
than it starts. On every path, `sort_indirect` must check its
arguments in the documented order, refusing each before encoding
anything; and every `Path` value must create a sorter that reports it,
whose scatter is the ranking scatter exactly when the path carries a
count and a write-out.

The look-back path has its own cases: `atomics_behave` (the atomic
operations it uses, from 64 threadgroups at once); one pass alone
(init and scatter) against the model on the per-kernel configurations
and digits, with the default and a zero re-read limit and, in the test
variant, with withheld and partly posted blocks, comparing the whole
destination and both status arrays (the pass's against
`model::lookback_final_status`, the other zeroed); sorts and indirect
sorts of a few keys and over several threadgroups; the suite with
blocks of 7, 256 and 1024, counters printed; and design/004's four
required tests, each against the oracle byte for byte:
`lookback_forced_fallback` (re-read limit zero, measured kernel at up
to 2^20 keys in both forms, then the test variant with withheld blocks,
where no re-read may happen), `lookback_withheld_posts` (every k-th
block for k of 2 and 7, a seeded random set, the first, and every
third posting digit 0 only; both forms; at least one insertion per
unposted block and pass), `lookback_delayed_blocks` (busy loops before
whole posts or before every word but digit 0's, on every third block,
a seeded random set and the first, at three re-read limits and delays)
and `lookback_repetitions` (88 sorts at 2^20 to 2^24 keys, counters
per configuration). Every one checks that no post mismatched and every
fallback completed; the test variant's also check the re-read limit.
`tests/lookback_model.rs` tests the CPU model: one pass under in-order,
reverse and random interleavings, re-read limits of 0, 1 and 4 and
every fault pattern against the first version's pass and the final
status words; whole sorts against the oracle; and partial posts.

The experiments of step 3 have their own cases. The threadgroup count
(`grouped_count_*`): the count alone against `model::count` on the
per-kernel configurations and on adversarial blocks (whole table, one
untouched row after it), sorts and indirect sorts of a few keys and
over several threadgroups, and the suite with blocks of 7, 256 and
1024. Larger look-back blocks (`lookback_large_*` and the suites with
blocks of 2048, 4096 and 8192): one pass against the model on
configurations of whole, partial and several blocks of 2048 to 8192
keys, and design/004's four tests at those block sizes. Each of the two
other orders (`lookback_count_first_*`, `lookback_post_first_*`): one
pass against the model on the per-kernel and the large configurations,
sorts and indirect sorts of a few keys and over several threadgroups,
the suite with blocks of 7, 256, 1024, 2048, 4096 and 8192, and
design/004's four tests at blocks from 7 to 8192.

```sh
SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --test metal
```

Without `SPINEXT_REQUIRE_METAL=1` these tests print a skip line and
pass. With it, they fail if there is no Metal device (no default
device, or not macOS).
