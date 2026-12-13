# spinext-sort

A stable sort of 64-bit keys on the bits `lo` to 63, for Spinext's
`metal` implementation, as `design/004-spinext-sort.md` describes: an
LSD radix sort with 8-bit digits, each pass a count, a scan and a
scatter over fixed-size blocks, alternating between a key buffer `A`
and a scratch buffer `B`.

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
- **`metal::MetalSorter`** (macOS): created for a device, a block size
  and a maximum count; compiles the kernels of `src/sort.metal` and
  allocates its table (`ceil(maximum / block size) * 256` words).
  `sort` checks its arguments, encodes the whole sort into a command
  buffer the caller supplies, and returns the buffer that will hold the
  result; the caller commits. Each pass is a count, a scan of four
  dispatches (column sums per chunk of 256 table rows, a prefix over
  chunks, a prefix over digits, the positions), and a scatter. One GPU
  thread owns one block and processes its keys in order; every loop has
  a bound fixed before it starts, and nothing is read or written at or
  after the count.
  `sort_indirect` takes the count from a GPU buffer instead: a `u32` at
  a byte offset (a multiple of 4), read when the command buffer runs and
  never on the CPU, clamped to the caller's maximum count, which `A`
  and `B` must hold. Its first dispatch is a one-thread setup kernel
  that reads and clamps the count and writes a control buffer of
  thirteen words: the count, block size, block count and scan chunk
  count, then the threadgroup counts of the dispatches over blocks, over
  the scan's chunk columns, and of one threadgroup per block (the
  ranking scatter's). The later dispatches are the same kernels the
  direct form runs; they read their sizes from the control buffer and
  are dispatched with `dispatchThreadgroupsWithIndirectBuffer`, at least
  one threadgroup each, with threads past the work returning at once.
  Only each pass's digit comes from the CPU. A count of zero sorts
  nothing and writes nothing; the count buffer is only read.
  `encode_setup`, `encode_count`, `encode_scan` and `encode_scatter`
  encode one stage alone, for tests.
- **`metal::SuiteSorter`** (macOS): the Metal sorter behind the suite's
  seam, copying the suite's slices (and an indirect sort's count bytes)
  into shared buffers and the keys back. It runs the suite's indirect
  cases.

- **`metal::bounds`** (macOS): the bound kernels of design/004's
  measurement, in `src/bounds.metal`: read every key (each SIMD-group
  writes the XOR of its keys), copy every key (one thread per key, and
  `copy_blocked`, one thread per block as the sort's kernels read), and
  scatter every key, one thread per key, to a destination computed from
  its index: the identity, a fixed permutation within each block of a
  power-of-two size, or 256 interleaved output streams (key `i` to
  stream `i mod 256`, each stream contiguous and in input order).
  `destination` and `read_expected` give what each must write. No
  atomics; every loop has a bound fixed before it starts.
- **`metal::gpu_seconds`** and **`metal::write_shared`** (macOS): a
  completed command buffer's GPU time (`GPUEndTime - GPUStartTime`), and
  a copy into a buffer of shared storage.

## Ranking by the threadgroup (second version, first step)

`MetalSorter::with_ranking(device, block size, maximum,
Ranking::Threadgroup)` selects a second scatter kernel,
`sort_scatter_ranked`; `MetalSorter::new` keeps the first version
(`Ranking::OneThread`), which stays the default. Count and scan are the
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

## Per-stage GPU timestamps

`MetalSorter::sort_sampled` encodes the same sort as `sort`, with each
stage of each pass (count, scan, scatter) in its own compute pass and a
counter sample buffer attached, in one command buffer;
`metal::timestamps` makes the sample buffer, reports what the device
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

```sh
cargo test -p spinext-sort            # about 3 minutes in debug
cargo test -p spinext-sort --release  # under 30 s
```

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

Each sort configuration is run with both scatters (the ranking
scatter's measurements are named with the prefix `ranked_`), and each
three ways: whole, stage by stage in separate command buffers, and
stage by stage in sampled compute passes of one command buffer. Tables
1 to 3 are the first version's; Tables 4 to 6, printed when a data file
holds the ranking scatter, set the two side by side, give each stage's
share both ways, and check the tick rate.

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
and 1024. A sampled sort with each scatter is checked against the
oracle, with every timestamp nonzero and every pass ending no earlier
than it starts.

```sh
SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --test metal
```

Without a Metal device (no default device, or not macOS) the GPU tests
print a message and pass. With `SPINEXT_REQUIRE_METAL=1` they fail
instead.
