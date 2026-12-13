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
  that reads and clamps the count and writes a control buffer of ten
  words: the count, block size, block count and scan chunk count, then
  the threadgroup counts of the dispatches over blocks and over the
  scan's chunk columns. The later dispatches are the same kernels the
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
```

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
cases included, with blocks of 7 and of 1024 keys.

```sh
SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --test metal
```

Without a Metal device (no default device, or not macOS) the GPU tests
print a message and pass. With `SPINEXT_REQUIRE_METAL=1` they fail
instead.
