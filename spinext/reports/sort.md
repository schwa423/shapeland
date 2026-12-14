# The first version of spinext-sort, measured

The measurement design/004 asks for in its testing plan ("Measurement"):
the first version of the sort (per pass a count, a scan and a scatter,
one GPU thread per block of keys) timed with bound kernels on the same
machine. This report states findings only.

## What was measured, and how

**Machine.** A MacBook Pro (`MacBookPro18,2`) with an **Apple M1 Max**,
64 GiB of memory, 10 CPU cores, macOS 26.6.2 (build 25G83), Rust 1.100.1.
design/004 and the brief say "the M1"; the machine is an M1 Max, and
every figure here is from that chip. The Metal device reports a
recommended working set (`recommendedMaxWorkingSetSize`) of
55,662,788,608 bytes. No configuration was started whose GPU buffers
exceeded a quarter of it (13,915,697,152 bytes). The largest, the sort
of 2²⁴ keys with blocks of 256, allocates two key buffers of 2²⁷ bytes,
two tables of 2²⁶ bytes and a few small buffers (`Config::gpu_bytes` in
the program), under 3% of that quarter.

**The machine was not idle.** Other agents' builds and tests and the
owner's applications were running. The data files record the load
averages and the summed CPU use of all processes before and after each
run (between 288% and 426% of one core, of 10 cores); whether other
processes used the GPU is not known. macOS's `pmset -g therm` reported
no thermal or performance warning before or after either run; the GPU's
clock and temperature were not read.

**Program.** `spinext/crates/spinext-sort/examples/measure.rs`. Each
configuration runs in a child process that is killed after 120 seconds.
Metal's API and shader validation are **off** in every timed run (every
`MTL_*` environment variable is removed from the children). Each child
runs its configuration once untimed and checks the output: the sort,
whole, against `sort_reference`, both as one command buffer and stage
by stage; each bound against its CPU expectation. It then times the
configuration 15 times, interleaving its measurements. The correctness
of the bound kernels and of the sort was also tested with validation
**on**, in `tests/metal.rs` (`bound_kernels_match_cpu`,
`sort_indirect_over_several_threadgroups_with_a_partial_last` and the
earlier cases). No run timed out; nothing was skipped. One full run took
100 seconds of wall time.

**Time.** A figure's GPU time is its command buffer's `GPUEndTime` less
its `GPUStartTime`, host times the driver records. "ms" is the median
of the 15 timed runs; "range" is the fastest and slowest of the 15, as
percentages below and above the median, rounded to whole percent (so
"-0/+0%" means both within half a percent).

**Bytes moved.** By design/004's formula: the sort moves 24 bytes per
key per pass (the count reads the key, the scatter reads and writes
it), 192 bytes per key at `lo` 0 (8 passes) and 120 at `lo` 28 (5
passes). The read bound moves 8 bytes per key; the copy and scatter
bounds 16. The formula leaves out the table: each pass writes and
reads one row of 256 four-byte counts per block several times (count,
scan, scatter), about 4 bytes per key per access at blocks of 256 and 1
at blocks of 1024.

**Configurations.**

- **Sizes:** every power of two from 2¹⁶ to 2²⁴ keys, design/004's
  range; nothing above 2²⁴ was run.
- **The sort:** `lo` of 0 and 28; uniform keys (every bit random) and
  Spinel-like keys (the suite's `spinel_like` distribution: tile Y and X
  in the top 18 bits, clustered around four random points, 16 layers, a
  prefix bit and a random 27-bit block id); blocks of 256 and of 1024
  keys. design/004 names no block size for the measurement; these two
  are the program's choice. Key buffers have shared storage, the table
  private storage.
- **The bounds** (`src/bounds.metal`), on uniform keys in shared
  buffers, one thread per key unless stated:
  - `read`: every key read (each thread reads 4 keys, so that each load
    of a SIMD-group is of consecutive keys); each SIMD-group writes the
    XOR of its keys, so no load can be removed.
  - `copy`: key `i` to `i`.
  - `copy_blocked`, **not in design/004**: one thread per block copies
    its block's keys in order, the thread layout of the sort's count
    and scatter kernels; at blocks of 256 and 1024.
  - `scatter_identity`, `scatter_shuffled`, `scatter_streams`: the
    three destination patterns of design/004, each computed from the
    key's index in the kernel (no position is loaded): the identity; a
    fixed permutation within each block of 256 or 1024 keys
    (`j * 167 + 89` modulo the block size); and 256 interleaved output
    streams (key `i` goes to stream `i mod 256`, each stream
    contiguous and in input order).
- **Stages:** the sort is also run with each stage (count, scan,
  scatter) of each pass in its own command buffer, each committed and
  waited for before the next. The stage times are summed over the
  passes. This removes any overlap between stages and adds a CPU round
  trip between them that the GPU times do not include; the "sum ms"
  and "whole ms" columns of Table 3 compare it with the sort in one
  command buffer.

## Reproducing the numbers

Both runs' data files are in `spinext/reports/sort-data/` (`run1.tsv`,
`run2.tsv`): one line per timed sample, with the machine, the settings
and the load in `#` lines at the top. From the worktree root:

```sh
# Every table below (the "Tables" section is this command's output for run1):
cargo run --release -p spinext-sort --example measure -- table spinext/reports/sort-data/run1.tsv
# The run-to-run comparison below:
cargo run --release -p spinext-sort --example measure -- compare spinext/reports/sort-data/run1.tsv spinext/reports/sort-data/run2.tsv
# A new run (about 100 seconds; validation off in the children):
cargo run --release -p spinext-sort --example measure -- run --out FILE
```

## Findings

All from Tables 1 to 3 (run 1).

- **At 2²⁴ keys** the sort reaches 66.4 to 231 million keys per second,
  12.7 to 27.8 GB/s by the formula. That is 0.033 to 0.072 of the copy
  bound's bytes per second (385 GB/s), 0.120 to 0.262 of the
  256-stream scatter's (106 GB/s), and 0.209 to 0.511 of the blocked
  copy at the same block size (64.8 GB/s at 256, 48.9 GB/s at 1024).
  The fastest row is `lo` 28, Spinel-like keys, blocks of 256 (72.5 ms);
  the slowest `lo` 0, uniform keys, blocks of 1024 (253 ms).
- **Spinel-like keys sort faster than uniform keys** in every row of
  Table 2, by most at 2²² keys and above; at 2²⁴ with `lo` 28, 72.5
  against 142 ms at blocks of 256. The difference is in the scatter stage (Table 3: 50.9
  against 120 ms).
- **The scatter stage takes most of the time at large sizes**: 70% to
  87% of the summed stage medians at 2²⁴, the count 13% to 25%, the scan
  1% to 5%. At 2¹⁶ and 2¹⁷ with blocks of 256 the three are about equal
  (29% to 32% for count and scan).
- **Splitting the stages into separate command buffers changes the
  total little**: "sum ms" and "whole ms" differ by at most 2 ms at 2²⁴
  (255 against 253). The sum exceeds the whole by at most 1% at 2¹⁹ keys
  and above, and by at most 3.9% (2¹⁷, `lo` 28, Spinel-like, blocks of
  256) below.
- **Cache-sized inputs.** The bounds reach their highest rates at 2²⁰ to
  2²² keys (copy 536 to 725 GB/s, read 463 to 692 GB/s) and fall to 385
  and 375 GB/s at 2²⁴. The sort with blocks of 256 reaches its highest
  bytes per second at 2²¹ (46.4 to 50.3 GB/s). That these sizes fit in a
  cache is the likely reading; the M1 Max's cache sizes were not
  verified here.
- **Small sizes measure fixed costs.** At 2¹⁶ every bound takes 13 to
  26 µs except the blocked copy, and the sort takes 3 to 7 ms whatever
  the key distribution; ratios to the bounds at these sizes compare
  launch and serial costs, not memory rates.
- **The one-thread-per-block layout alone is slow:** the blocked copy at
  2²⁴ moves 64.8 GB/s at blocks of 256 and 48.9 at 1024, against 385
  for the copy with one thread per key.

## Run-to-run variation

The measurement program was run twice in succession (run 1, then run
2, about 100 seconds each). For 215 of the 360 measurements, run 2's
median lies within run 1's range (fastest to slowest); for 145 it does
not. Of those 145, 100 differ from run 1's median by 5% or less: their
ranges are narrow (many under 0.5%), so small shifts fall outside. The
other 45, all in the list below with their change, are: the sort and
its stages at `lo` 28 with blocks of 256 at 2¹⁶, 2¹⁸, 2²⁰ and 2²¹ (run
2 slower by 10% to 55%); at `lo` 28, Spinel-like keys, blocks of 1024
at 2¹⁶ (10% to 24% slower); at `lo` 0, uniform keys, blocks of 256 at
2¹⁷ (6% to 15% slower); and six bounds, three at 2¹⁷ to 2²⁰ (122% to
200% slower; these bounds' ranges are wide in both runs, up to +234%
in Table 1, from a few slow samples) and three at 2²³ (12% to 13%
faster). Why run 2 was slower in those configurations is not known:
the GPU clock was not recorded. At 2²² keys and above every
sort median of run 2 is within 1% of run 1's.

The comparison, as `measure compare` prints it:

Medians of the second run outside the first run's range (minimum to maximum):

| measurement | keys | lo | keys from | block | first median ms | first range ms | second median ms | change |
|---|---|---|---|---|---|---|---|---|
| copy | 2^16 | - | - | - | 0.0148 | 0.0147 to 0.0166 | 0.0146 | -1% |
| read | 2^19 | - | - | - | 0.0116 | 0.0114 to 0.0256 | 0.0257 | +122% |
| read | 2^23 | - | - | - | 0.192 | 0.170 to 0.238 | 0.168 | -13% |
| scatter_identity | 2^23 | - | - | - | 0.354 | 0.328 to 0.426 | 0.313 | -12% |
| scatter_shuffled | 2^16 | - | - | 256 | 0.0167 | 0.0166 to 0.0169 | 0.0165 | -1% |
| scatter_shuffled | 2^17 | - | - | 256 | 0.0103 | 0.0101 to 0.0235 | 0.0236 | +130% |
| scatter_shuffled | 2^23 | - | - | 256 | 0.419 | 0.367 to 0.510 | 0.366 | -13% |
| scatter_streams | 2^20 | - | - | - | 0.0692 | 0.0681 to 0.207 | 0.208 | +200% |
| scatter_streams | 2^24 | - | - | - | 2.54 | 2.53 to 2.54 | 2.54 | +0% |
| sort | 2^16 | 0 | spinel_like | 256 | 5.07 | 5.06 to 5.08 | 5.26 | +4% |
| sort | 2^16 | 0 | uniform | 256 | 5.15 | 5.13 to 5.68 | 5.13 | -0% |
| sort | 2^16 | 28 | spinel_like | 1024 | 3.87 | 3.86 to 3.88 | 4.78 | +24% |
| sort | 2^16 | 28 | spinel_like | 256 | 3.13 | 3.12 to 3.95 | 4.71 | +50% |
| sort | 2^16 | 28 | uniform | 1024 | 4.30 | 4.29 to 4.31 | 4.40 | +2% |
| sort | 2^16 | 28 | uniform | 256 | 3.18 | 3.18 to 3.89 | 4.46 | +40% |
| sort | 2^17 | 0 | uniform | 256 | 5.28 | 5.27 to 5.28 | 5.66 | +7% |
| sort | 2^17 | 28 | spinel_like | 1024 | 5.93 | 5.93 to 5.97 | 5.97 | +1% |
| sort | 2^18 | 0 | uniform | 256 | 5.16 | 5.15 to 5.17 | 5.42 | +5% |
| sort | 2^18 | 28 | spinel_like | 1024 | 9.12 | 9.11 to 9.12 | 9.12 | +0% |
| sort | 2^18 | 28 | spinel_like | 256 | 3.11 | 3.11 to 3.83 | 4.72 | +52% |
| sort | 2^18 | 28 | uniform | 256 | 3.17 | 3.16 to 3.23 | 4.67 | +47% |
| sort | 2^19 | 0 | spinel_like | 256 | 8.18 | 8.17 to 8.19 | 8.17 | -0% |
| sort | 2^19 | 28 | spinel_like | 1024 | 9.39 | 9.38 to 9.40 | 9.37 | -0% |
| sort | 2^19 | 28 | uniform | 1024 | 9.65 | 9.65 to 9.66 | 9.64 | -0% |
| sort | 2^19 | 28 | uniform | 256 | 5.22 | 5.22 to 5.23 | 5.24 | +0% |
| sort | 2^20 | 0 | spinel_like | 256 | 8.22 | 8.18 to 8.23 | 8.15 | -1% |
| sort | 2^20 | 28 | spinel_like | 256 | 4.92 | 4.91 to 4.95 | 6.43 | +31% |
| sort | 2^20 | 28 | uniform | 1024 | 9.88 | 9.87 to 9.89 | 9.87 | -0% |
| sort | 2^20 | 28 | uniform | 256 | 5.23 | 5.23 to 5.23 | 6.15 | +18% |
| sort | 2^21 | 0 | spinel_like | 256 | 8.31 | 8.30 to 8.38 | 8.27 | -0% |
| sort | 2^21 | 28 | spinel_like | 256 | 5.01 | 5.00 to 5.03 | 6.13 | +22% |
| sort | 2^22 | 0 | spinel_like | 256 | 22.4 | 22.4 to 22.6 | 22.3 | -0% |
| sort | 2^22 | 28 | spinel_like | 1024 | 17.4 | 17.4 to 17.4 | 17.4 | +0% |
| sort | 2^23 | 0 | spinel_like | 1024 | 58.0 | 58.0 to 58.1 | 58.0 | -0% |
| sort | 2^23 | 0 | uniform | 1024 | 88.2 | 88.2 to 88.3 | 88.3 | +0% |
| sort | 2^23 | 0 | uniform | 256 | 99.9 | 99.8 to 100.0 | 100 | +0% |
| sort | 2^24 | 0 | uniform | 1024 | 253 | 253 to 253 | 253 | +0% |
| sort | 2^24 | 0 | uniform | 256 | 238 | 238 to 238 | 238 | +0% |
| sort | 2^24 | 28 | spinel_like | 1024 | 80.5 | 80.4 to 80.6 | 80.3 | -0% |
| sort | 2^24 | 28 | uniform | 1024 | 144 | 144 to 144 | 144 | -0% |
| sort | 2^24 | 28 | uniform | 256 | 142 | 142 to 142 | 142 | -0% |
| stage_count | 2^16 | 0 | spinel_like | 256 | 1.50 | 1.50 to 1.51 | 1.57 | +4% |
| stage_count | 2^16 | 28 | spinel_like | 1024 | 1.46 | 1.46 to 1.47 | 1.72 | +17% |
| stage_count | 2^16 | 28 | spinel_like | 256 | 0.924 | 0.922 to 0.985 | 1.41 | +52% |
| stage_count | 2^16 | 28 | uniform | 1024 | 1.74 | 1.74 to 1.75 | 1.75 | +0% |
| stage_count | 2^16 | 28 | uniform | 256 | 0.941 | 0.939 to 0.944 | 1.33 | +41% |
| stage_count | 2^17 | 0 | spinel_like | 256 | 1.61 | 1.60 to 1.61 | 1.67 | +4% |
| stage_count | 2^17 | 0 | uniform | 256 | 1.65 | 1.65 to 1.66 | 1.91 | +15% |
| stage_count | 2^18 | 0 | spinel_like | 256 | 1.65 | 1.64 to 1.67 | 1.71 | +4% |
| stage_count | 2^18 | 0 | uniform | 256 | 1.70 | 1.69 to 1.70 | 1.76 | +4% |
| stage_count | 2^18 | 28 | spinel_like | 256 | 0.995 | 0.989 to 0.997 | 1.51 | +52% |
| stage_count | 2^18 | 28 | uniform | 256 | 1.04 | 1.03 to 1.04 | 1.54 | +49% |
| stage_count | 2^19 | 0 | spinel_like | 256 | 2.84 | 2.83 to 2.84 | 2.82 | -0% |
| stage_count | 2^20 | 28 | spinel_like | 256 | 1.73 | 1.73 to 1.73 | 2.36 | +37% |
| stage_count | 2^20 | 28 | uniform | 256 | 1.79 | 1.78 to 1.79 | 2.30 | +28% |
| stage_count | 2^21 | 0 | spinel_like | 256 | 2.84 | 2.84 to 2.86 | 2.83 | -1% |
| stage_count | 2^21 | 28 | spinel_like | 256 | 1.73 | 1.73 to 1.73 | 2.15 | +24% |
| stage_count | 2^21 | 28 | uniform | 1024 | 6.59 | 6.58 to 6.60 | 6.60 | +0% |
| stage_count | 2^21 | 28 | uniform | 256 | 1.79 | 1.79 to 1.80 | 2.20 | +23% |
| stage_count | 2^22 | 0 | spinel_like | 1024 | 10.5 | 10.5 to 10.5 | 10.5 | +0% |
| stage_count | 2^22 | 0 | spinel_like | 256 | 6.91 | 6.91 to 6.92 | 6.92 | +0% |
| stage_count | 2^22 | 0 | uniform | 256 | 7.25 | 7.24 to 7.26 | 7.26 | +0% |
| stage_count | 2^22 | 28 | spinel_like | 1024 | 6.42 | 6.42 to 6.43 | 6.43 | +0% |
| stage_count | 2^22 | 28 | uniform | 256 | 4.43 | 4.43 to 4.44 | 4.48 | +1% |
| stage_count | 2^23 | 0 | spinel_like | 256 | 15.2 | 15.2 to 15.2 | 15.1 | -1% |
| stage_count | 2^23 | 0 | uniform | 256 | 15.3 | 15.3 to 15.3 | 15.3 | +0% |
| stage_count | 2^23 | 28 | spinel_like | 256 | 9.36 | 9.34 to 9.42 | 9.34 | -0% |
| stage_count | 2^24 | 0 | spinel_like | 1024 | 31.2 | 30.9 to 31.3 | 30.8 | -1% |
| stage_count | 2^24 | 0 | uniform | 256 | 30.7 | 30.6 to 30.7 | 30.6 | -0% |
| stage_count | 2^24 | 28 | spinel_like | 1024 | 17.9 | 17.8 to 17.9 | 17.8 | -0% |
| stage_count | 2^24 | 28 | spinel_like | 256 | 18.5 | 18.5 to 18.6 | 19.0 | +2% |
| stage_count | 2^24 | 28 | uniform | 1024 | 19.6 | 19.5 to 20.0 | 19.5 | -0% |
| stage_count | 2^24 | 28 | uniform | 256 | 19.0 | 19.0 to 19.1 | 19.3 | +2% |
| stage_scan | 2^16 | 0 | spinel_like | 1024 | 0.518 | 0.518 to 0.519 | 0.520 | +0% |
| stage_scan | 2^16 | 0 | spinel_like | 256 | 1.65 | 1.65 to 1.65 | 1.67 | +2% |
| stage_scan | 2^16 | 0 | uniform | 1024 | 0.514 | 0.513 to 0.520 | 0.520 | +1% |
| stage_scan | 2^16 | 28 | spinel_like | 1024 | 0.321 | 0.320 to 0.321 | 0.354 | +10% |
| stage_scan | 2^16 | 28 | spinel_like | 256 | 1.03 | 1.03 to 1.03 | 1.41 | +37% |
| stage_scan | 2^16 | 28 | uniform | 1024 | 0.321 | 0.320 to 0.322 | 0.322 | +0% |
| stage_scan | 2^16 | 28 | uniform | 256 | 1.03 | 1.02 to 1.03 | 1.29 | +26% |
| stage_scan | 2^17 | 0 | spinel_like | 1024 | 0.892 | 0.891 to 0.894 | 0.906 | +2% |
| stage_scan | 2^17 | 0 | spinel_like | 256 | 1.59 | 1.59 to 1.59 | 1.61 | +1% |
| stage_scan | 2^17 | 0 | uniform | 1024 | 0.888 | 0.887 to 0.889 | 0.889 | +0% |
| stage_scan | 2^17 | 0 | uniform | 256 | 1.58 | 1.57 to 1.58 | 1.68 | +6% |
| stage_scan | 2^17 | 28 | spinel_like | 1024 | 0.557 | 0.557 to 0.564 | 0.568 | +2% |
| stage_scan | 2^17 | 28 | uniform | 1024 | 0.560 | 0.559 to 0.562 | 0.565 | +1% |
| stage_scan | 2^18 | 0 | spinel_like | 1024 | 1.64 | 1.64 to 1.64 | 1.65 | +0% |
| stage_scan | 2^18 | 0 | uniform | 1024 | 1.64 | 1.63 to 1.64 | 1.65 | +1% |
| stage_scan | 2^18 | 0 | uniform | 256 | 1.35 | 1.35 to 1.36 | 1.37 | +2% |
| stage_scan | 2^18 | 28 | spinel_like | 1024 | 1.03 | 1.03 to 1.03 | 1.03 | -0% |
| stage_scan | 2^18 | 28 | spinel_like | 256 | 0.856 | 0.850 to 0.864 | 1.16 | +35% |
| stage_scan | 2^18 | 28 | uniform | 1024 | 1.03 | 1.03 to 1.03 | 1.03 | -0% |
| stage_scan | 2^18 | 28 | uniform | 256 | 0.840 | 0.836 to 0.843 | 1.15 | +37% |
| stage_scan | 2^19 | 0 | spinel_like | 1024 | 1.60 | 1.59 to 1.60 | 1.57 | -2% |
| stage_scan | 2^19 | 0 | spinel_like | 256 | 1.25 | 1.24 to 1.25 | 1.25 | +0% |
| stage_scan | 2^19 | 0 | uniform | 1024 | 1.58 | 1.58 to 1.59 | 1.61 | +2% |
| stage_scan | 2^19 | 0 | uniform | 256 | 1.24 | 1.24 to 1.25 | 1.23 | -1% |
| stage_scan | 2^19 | 28 | spinel_like | 256 | 0.768 | 0.765 to 0.772 | 0.775 | +1% |
| stage_scan | 2^19 | 28 | uniform | 1024 | 1.01 | 1.00 to 1.01 | 0.992 | -2% |
| stage_scan | 2^20 | 0 | spinel_like | 256 | 1.26 | 1.24 to 1.28 | 1.23 | -2% |
| stage_scan | 2^20 | 28 | spinel_like | 1024 | 0.850 | 0.847 to 0.855 | 0.843 | -1% |
| stage_scan | 2^20 | 28 | spinel_like | 256 | 0.780 | 0.775 to 0.799 | 0.968 | +24% |
| stage_scan | 2^20 | 28 | uniform | 1024 | 0.836 | 0.833 to 0.838 | 0.832 | -0% |
| stage_scan | 2^20 | 28 | uniform | 256 | 0.771 | 0.771 to 0.776 | 0.924 | +20% |
| stage_scan | 2^21 | 0 | spinel_like | 1024 | 1.26 | 1.25 to 1.27 | 1.27 | +1% |
| stage_scan | 2^21 | 0 | spinel_like | 256 | 1.34 | 1.34 to 1.35 | 1.34 | -1% |
| stage_scan | 2^21 | 28 | spinel_like | 256 | 0.861 | 0.858 to 0.879 | 1.03 | +20% |
| stage_scan | 2^21 | 28 | uniform | 256 | 0.828 | 0.825 to 0.836 | 0.983 | +19% |
| stage_scan | 2^22 | 0 | spinel_like | 1024 | 1.34 | 1.33 to 1.34 | 1.35 | +1% |
| stage_scan | 2^22 | 0 | uniform | 1024 | 1.26 | 1.26 to 1.26 | 1.26 | -0% |
| stage_scan | 2^22 | 0 | uniform | 256 | 1.50 | 1.50 to 1.51 | 1.48 | -2% |
| stage_scan | 2^23 | 0 | spinel_like | 256 | 2.18 | 2.18 to 2.21 | 2.18 | -0% |
| stage_scan | 2^23 | 0 | uniform | 1024 | 1.33 | 1.33 to 1.33 | 1.33 | +0% |
| stage_scan | 2^23 | 0 | uniform | 256 | 2.11 | 2.11 to 2.12 | 2.09 | -1% |
| stage_scan | 2^23 | 28 | uniform | 256 | 1.36 | 1.35 to 1.37 | 1.34 | -1% |
| stage_scan | 2^24 | 0 | spinel_like | 1024 | 1.66 | 1.58 to 1.73 | 1.58 | -5% |
| stage_scan | 2^24 | 0 | uniform | 1024 | 1.48 | 1.48 to 1.49 | 1.49 | +1% |
| stage_scan | 2^24 | 28 | uniform | 256 | 3.30 | 3.29 to 3.36 | 3.27 | -1% |
| stage_scatter | 2^16 | 0 | spinel_like | 256 | 1.97 | 1.97 to 1.98 | 2.06 | +4% |
| stage_scatter | 2^16 | 28 | spinel_like | 1024 | 2.12 | 2.11 to 2.12 | 2.51 | +19% |
| stage_scatter | 2^16 | 28 | spinel_like | 256 | 1.21 | 1.21 to 1.22 | 1.84 | +52% |
| stage_scatter | 2^16 | 28 | uniform | 256 | 1.25 | 1.25 to 1.26 | 1.78 | +42% |
| stage_scatter | 2^17 | 0 | spinel_like | 256 | 2.03 | 2.03 to 2.04 | 2.11 | +4% |
| stage_scatter | 2^17 | 0 | uniform | 256 | 2.07 | 2.07 to 2.07 | 2.33 | +13% |
| stage_scatter | 2^18 | 0 | spinel_like | 256 | 2.19 | 2.14 to 2.25 | 2.30 | +5% |
| stage_scatter | 2^18 | 0 | uniform | 256 | 2.18 | 2.17 to 2.18 | 2.25 | +3% |
| stage_scatter | 2^18 | 28 | spinel_like | 256 | 1.34 | 1.30 to 1.34 | 1.92 | +43% |
| stage_scatter | 2^18 | 28 | uniform | 256 | 1.34 | 1.33 to 1.39 | 2.06 | +55% |
| stage_scatter | 2^19 | 28 | spinel_like | 256 | 2.43 | 2.43 to 2.44 | 2.47 | +2% |
| stage_scatter | 2^20 | 28 | spinel_like | 256 | 2.45 | 2.44 to 2.45 | 3.06 | +25% |
| stage_scatter | 2^20 | 28 | uniform | 256 | 2.70 | 2.70 to 2.71 | 3.00 | +11% |
| stage_scatter | 2^21 | 0 | spinel_like | 256 | 4.18 | 4.17 to 4.18 | 4.17 | -0% |
| stage_scatter | 2^21 | 28 | spinel_like | 256 | 2.46 | 2.45 to 2.46 | 2.92 | +19% |
| stage_scatter | 2^21 | 28 | uniform | 256 | 2.70 | 2.70 to 2.71 | 2.96 | +10% |
| stage_scatter | 2^22 | 0 | spinel_like | 1024 | 28.1 | 28.1 to 28.2 | 28.2 | +0% |
| stage_scatter | 2^22 | 0 | uniform | 1024 | 40.0 | 40.0 to 40.1 | 40.0 | -0% |
| stage_scatter | 2^22 | 0 | uniform | 256 | 18.3 | 18.2 to 18.3 | 18.3 | +0% |
| stage_scatter | 2^22 | 28 | uniform | 1024 | 21.9 | 21.9 to 21.9 | 21.9 | -0% |
| stage_scatter | 2^23 | 0 | spinel_like | 1024 | 46.3 | 46.2 to 46.3 | 46.2 | -0% |
| stage_scatter | 2^23 | 0 | uniform | 1024 | 76.4 | 76.4 to 76.5 | 76.5 | +0% |
| stage_scatter | 2^23 | 0 | uniform | 256 | 82.5 | 82.5 to 82.6 | 82.7 | +0% |
| stage_scatter | 2^23 | 28 | uniform | 1024 | 39.7 | 39.7 to 39.8 | 39.8 | +0% |
| stage_scatter | 2^24 | 0 | spinel_like | 1024 | 162 | 162 to 162 | 161 | -0% |
| stage_scatter | 2^24 | 0 | uniform | 1024 | 221 | 221 to 221 | 220 | -0% |
| stage_scatter | 2^24 | 0 | uniform | 256 | 202 | 202 to 202 | 202 | +0% |

215 medians inside the first run's range, 145 outside, of 360; of those outside, 100 within 5% of the first run's median.

## Rerun without builds running

The two runs above were taken while other cargo builds ran on the
machine. The main session ran the program twice more at commit
`c15d8f8` (the crate as at `e19234b`) with no build or test of its own running
(`sort-data/rerun1.tsv`, `rerun2.tsv`; the tables below are still
those of run 1). The machine was not idle then either: the one-minute
load average was 5.7 when the first rerun started and 8.1 when it
ended, from processes outside this work, and it did not fall below 3
in four minutes of waiting. `pmset -g therm` recorded no warning.

- **At 2²⁴ keys the reruns agree with run 1.** The eight sort medians
  are 1.0% to 3.4% slower than run 1's (73.4 to 256 ms against 72.5 to
  253 ms). The bounds: copy 370 GB/s (385 in run 1), 256-stream
  scatter 105 (106), blocked copy 62.7 at blocks of 256 and 48.8 at
  1024 (64.8 and 48.9).
- **The ratios hold:** the sort's bytes per second are 0.034 to 0.074
  of the copy bound's, 0.119 to 0.260 of the stream scatter's and
  0.209 to 0.507 of the blocked copy's. The stage shares are the
  same: scatter 70% to 87%, count 13% to 26%, scan 1% to 5%.
- **Between the two reruns,** 297 of 360 medians of the second lie in
  the first's range. Of the 63 outside, 54 are within 5% of the first
  median. The other nine are all bounds: eight at 2¹⁷ keys, where the
  second rerun was faster by 41% to 50%, and the read bound at 2²³ (5% faster). Every sort and stage
  median is within 5%.

So the findings at 2²² keys and above do not depend on whether builds
were running. The slowdowns of 10% to 55% that run 2 showed at small
sizes did not recur between the reruns; their cause is still unknown.

## The ranking scatter (second version, first step)

Step sort-5 added a second scatter kernel beside the first version's,
selectable when the sorter is made. The count and scan stages are the
same for both. In the first version one GPU thread walks a block of
keys in a loop. In the ranking scatter one threadgroup owns a block and
each thread takes one key a round: the 32 lanes of a SIMD-group find
which of them hold the same digit with `simd_ballot`, one thread per
digit then takes an exclusive prefix over the SIMD-groups in order, and
each key is written to its block's table entry plus that prefix plus its
rank in its SIMD-group. It uses threadgroup memory and barriers and no
atomics, and gives the same destinations as the first version (the
crate's README has the argument; the suite passes unchanged for both).

The data is `sort-data/ranked-run1.tsv`, one run by the step's builder
at wip commit `86aa1a2` plus the uncommitted measurement program that
this commit adds, while another cargo build ran on the machine (load
average 13.1 before, 6.6 after; no thermal warning). `measure table
spinext/reports/sort-data/ranked-run1.tsv` prints its Tables 1 to 6 in
full; Tables 4 to 6 are new and only the 2²⁴ rows are copied here. At
2²⁴ every median's range is -0/+0%. Below 2²² the ranges reach +30% to
+80%, so those rows are not used for the findings below.

**Whole sort at 2²⁴ keys, one command buffer** (Table 4):

| lo | keys | block | first ms | ranked ms | first/ranked | ranked Mkeys/s | ranked /copy | ranked /copy_blocked | ranked /scatter_streams |
|---|---|---|---|---|---|---|---|---|---|
| 0 | uniform | 256 | 238 | 69.2 | 3.44 | 243 | 0.121 | 0.720 | 0.442 |
| 0 | spinel_like | 256 | 165 | 59.4 | 2.78 | 283 | 0.141 | 0.839 | 0.514 |
| 28 | uniform | 256 | 142 | 40.7 | 3.49 | 412 | 0.128 | 0.765 | 0.469 |
| 28 | spinel_like | 256 | 72.4 | 31.2 | 2.32 | 538 | 0.168 | 0.999 | 0.612 |
| 0 | uniform | 1024 | 253 | 73.0 | 3.47 | 230 | 0.115 | 0.903 | 0.419 |
| 0 | spinel_like | 1024 | 193 | 56.5 | 3.41 | 297 | 0.148 | 1.166 | 0.540 |
| 28 | uniform | 1024 | 144 | 41.0 | 3.52 | 410 | 0.128 | 1.006 | 0.466 |
| 28 | spinel_like | 1024 | 80.3 | 25.7 | 3.13 | 654 | 0.203 | 1.605 | 0.744 |

**Stages at 2²⁴ keys, each in its own command buffer** (Table 5), as
count / scan / scatter in milliseconds summed over the passes:

| lo | keys | block | first | ranked | ranked shares % |
|---|---|---|---|---|---|
| 0 | uniform | 256 | 30.6 / 5.12 / 202 | 30.6 / 5.17 / 33.7 | 44 / 7 / 49 |
| 0 | spinel_like | 256 | 30.2 / 5.13 / 129 | 30.1 / 5.10 / 24.2 | 51 / 9 / 41 |
| 28 | uniform | 256 | 19.0 / 3.19 / 120 | 18.9 / 3.23 / 18.7 | 46 / 8 / 46 |
| 28 | spinel_like | 256 | 18.6 / 3.18 / 50.8 | 18.6 / 3.17 / 9.48 | 60 / 10 / 30 |
| 0 | uniform | 1024 | 32.3 / 1.48 / 221 | 32.3 / 1.48 / 39.4 | 44 / 2 / 54 |
| 0 | spinel_like | 1024 | 30.8 / 1.57 / 161 | 31.0 / 1.63 / 24.4 | 54 / 3 / 43 |
| 28 | uniform | 1024 | 19.5 / 0.959 / 125 | 19.6 / 0.944 / 20.6 | 48 / 2 / 50 |
| 28 | spinel_like | 1024 | 18.2 / 1.04 / 61.6 | 17.8 / 1.04 / 6.86 | 69 / 4 / 27 |

Findings, all at 2²⁴ keys:

- The ranking scatter makes the whole sort 2.32 to 3.52 times faster,
  and the scatter stage alone 5.3 to 9.0 times faster.
- The sort moves bytes at 0.115 to 0.203 of the copy bound (the first
  version: 0.033 to 0.072) and at 0.419 to 0.744 of the 256-stream
  scatter bound (0.121 to 0.263).
- It exceeds the blocked-copy bound in three of the eight rows. That
  bound copies with one thread per block, which is the first version's
  layout and not this one's, so it no longer bounds this path.
- The scatter stage's share of the three stages falls from 70% to 87%
  to 27% to 54%. The count stage, unchanged in time, is now 44% to 69%,
  and count and scan together 46% to 73%.

**Per-pass GPU timestamps** (Tables 5 and 6). The device has one
counter set, `timestamp`, sampled at stage boundaries only. With each
stage of each pass in its own compute pass of one command buffer:

- no sample in the run was zero or an error value;
- stage times from the samples agree with the separate-command-buffer
  times to about 1% at 2²⁴ (the table above against Table 5's sampled
  columns) and to about 10% at small sizes for the ranking path;
- `queryTimestampFrequency` states 24,000,000 ticks per second, but the
  resolved samples advance at 1.000000e9 ticks per second against the
  command buffer's own `GPUEndTime - GPUStartTime`, and the first
  sample read as nanoseconds equals `GPUStartTime`. The program
  measures the rate on each run and does not use the stated frequency.

What this section does not show: an idle-machine run, a second run of
the ranking path, or anything about Apple's documented behaviour of
`simd_ballot`, which was established by kernel tests against a CPU
model that simulates the lanes and by a check at sorter creation that
the device's thread execution width is 32.

## Look-back with Decoupled Fallback (second version, second step)

Step sort-6 added a third path, selectable beside the other two. One
read of the keys builds every pass's digit totals. Each pass is then
one dispatch: a threadgroup takes the next block in input order, ranks
its keys as the ranking scatter does, posts its 256 digit counts as
32-bit words (2 bits of state, 30 of count) with an atomic maximum,
walks back over the blocks before it adding their counts until it
meets words that already hold running totals, posts its own running
totals, and writes its keys. A block that finds an earlier block's
word unposted re-reads it at most 16 times, then counts that block's
keys itself from the pass's input and posts the counts for it (a
*fallback*). The crate's README has the scheme and its four arguments
(bounded work, equal posts, no reliance on a post being visible as a
unit, stability). The suite passes unchanged for this path in both
forms at blocks of 7, 256 and 1024, as do the forced-fallback,
withheld-post, delayed-block and repetition tests of design/004.

The data is `sort-data/three-paths-run1.tsv`, one run by the step's
builder at wip commit `d6bf579` plus the changes this commit adds,
validation off, 15 repeats, while another cargo build and a backup
agent ran (load average 2.5 to 6.5; no thermal warning). `measure
table` on that file prints Tables 1 to 9; Tables 7 to 9 are new and
only rows at 2²⁴ keys are copied here. The look-back medians' ranges at
2²⁴ are within -3% to +6%.

**Whole sort at 2²⁴ keys, one command buffer** (Table 7):

| lo | keys | block | first ms | ranked ms | look-back ms | ranked/look-back | look-back Mkeys/s |
|---|---|---|---|---|---|---|---|
| 0 | uniform | 256 | 248 | 70.8 | 123 | 0.58 | 136 |
| 0 | spinel_like | 256 | 169 | 61.0 | 122 | 0.50 | 138 |
| 28 | uniform | 256 | 147 | 41.8 | 76.5 | 0.55 | 219 |
| 28 | spinel_like | 256 | 73.6 | 31.9 | 76.8 | 0.42 | 219 |
| 0 | uniform | 1024 | 256 | 74.7 | 50.2 | 1.49 | 334 |
| 0 | spinel_like | 1024 | 195 | 57.4 | 45.5 | 1.26 | 368 |
| 28 | uniform | 1024 | 146 | 41.7 | 30.2 | 1.38 | 555 |
| 28 | spinel_like | 1024 | 81.6 | 26.1 | 25.7 | 1.01 | 652 |

**Stages and counters at 2²⁴ keys** (Tables 8 and 9). "Replaced" is the
ranking path's count and scan stages, which the histogram read and the
look-back stand in for. Fallbacks, blocks found already posted and
visits are per block-pass (blocks times passes); "status B/key" is the
bytes per key that status words and fallback reads move as Table 9
accounts them, beside the keys' own 8 + 16 P (136 at lo 0, 88 at lo
28).

| lo | keys | block | histogram ms | scatters ms | replaced ms | fallbacks | found posted | visits | status B/key |
|---|---|---|---|---|---|---|---|---|---|
| 0 | uniform | 256 | 1.30 | 121 | 36.8 | 0.244 | 0.090 | 9.0 | 404 |
| 0 | spinel_like | 256 | 1.30 | 119 | 36.4 | 0.245 | 0.092 | 9.0 | 404 |
| 28 | uniform | 256 | 1.12 | 75.1 | 22.9 | 0.243 | 0.090 | 9.0 | 255 |
| 28 | spinel_like | 256 | 1.11 | 75.0 | 22.2 | 0.250 | 0.095 | 9.0 | 254 |
| 0 | uniform | 1024 | 1.11 | 48.8 | 34.3 | 0.387 | 0.112 | 7.2 | 108 |

(The other three rows at blocks of 1024 are in Table 9: fallbacks 0.381
to 0.391, visits 6.8 to 7.3.)

Findings, all at 2²⁴ keys unless a size is given:

- At blocks of 1024 the look-back path is 1.01 to 1.49 times as fast
  as the ranking path. At blocks of 256 it takes 1.7 to 2.4 times as
  long.
- The histogram read takes 0.8 to 1.3 ms where the ranking path's
  count and scan take 19 to 37 ms. A look-back scatter pass takes
  about 15 ms at blocks of 256 and 4.7 to 6.3 ms at 1024; the ranking
  path's scatter pass takes 1.4 to 5.1 ms (its Table 5 sums over the
  passes).
- A block-pass visits 7 to 9 earlier blocks before it meets running
  totals, each visit reading 256 words. At blocks of 256 the status
  words and fallback reads move about three times the bytes the keys
  do; at 1024, somewhat less than the keys.
- With nothing withheld, 24% to 39% of block-passes start a fallback.
  From 2¹⁷ keys up the share is 24% to 63%; at 2¹⁶ keys with blocks of
  1024 it is 0. Every fallback that started completed, and the count
  of posts that disagreed with an earlier post for the same word was 0
  in every repeat.
- 9% to 13% of block-passes found their own counts already posted by
  a fallback. Nothing can be skipped in that case in this scheme: the
  block has its counts from ranking, and still walks back, posts its
  totals and writes its keys.
- Table 7's fractions of the bounds use this path's own bytes per key
  (8 + 16 P) and so are not comparable with the other paths' columns,
  which use 24 P. By time, the best row sorts 2²⁴ uniform 64-bit keys
  in 50.2 ms: 6.3 ms a pass, against about 0.7 ms for a copy of the
  same keys at the copy bound's rate.

**Smaller sorts** (Table 7; `lo` 28, Spinel-like keys, medians in
milliseconds). These are the sizes a Spinext frame would sort. The
look-back medians' ranges here reach +130%, so read them as one run's
medians and no more:

| keys | block | first | ranked | look-back |
|---|---|---|---|---|
| 2¹⁶ | 256 | 3.14 | 2.69 | 1.40 |
| 2¹⁶ | 1024 | 3.94 | 2.71 | 0.684 |
| 2¹⁸ | 256 | 3.12 | 2.01 | 1.31 |
| 2¹⁸ | 1024 | 9.14 | 4.60 | 0.648 |
| 2²⁰ | 256 | 4.98 | 3.07 | 4.86 |
| 2²⁰ | 1024 | 9.56 | 4.98 | 1.82 |
| 2²² | 256 | 12.4 | 7.74 | 18.7 |
| 2²² | 1024 | 17.6 | 9.19 | 6.91 |

- At 2¹⁶ to 2²⁰ keys with blocks of 1024 the look-back path's median
  is 2.7 to 7.1 times shorter than the ranking path's. It issues one
  dispatch a pass after three at the start, where the other two paths
  issue six a pass: a count, four for the scan, and a scatter. Which
  stage takes the ranking path's time here was measured, the dispatch
  count's share was not: with each stage of each pass in its own
  command buffer (this file, lo 28, Spinel-like keys, blocks of 1024,
  medians summed over the passes) the count, scan and scatter take
  2.12, 0.409 and 0.125 ms at 2¹⁶, 3.43, 1.05 and 0.178 ms at 2¹⁸,
  and 3.69, 0.876 and 0.486 ms at 2²⁰, so the count is 73% to 80% of
  the three. With the threadgroup count of the third step the scan is
  the largest stage: 0.558 of 0.789 ms at 2¹⁶ (lo 0, uniform keys,
  blocks of 1024, `sort-data/sort7-run2.tsv.gz`).

**Reads of another threadgroup's words.** With the re-read done by
`atomic_load_explicit` (with or without `coherent(device)` on the
buffer), a re-read mostly returned the value first seen: at a re-read
limit of 64, 73% to 84% of block-passes fell back, against 0.1% to 5%
when the re-read is an atomic add of 0, at about the same sort time
(exploration runs, not in the data file). The kernel reads with the add
of 0. Whether the cause is caching or timing was not established.

What this section does not show: an idle-machine run or a second run;
why a walk visits so many blocks, or why so many fallbacks start; any
tuning of the re-read limit beyond 8, 16, 32, 64 and 1024, or of block
sizes other than 256 and 1024; behaviour on another Apple GPU.

## Tables

The output of `measure table spinext/reports/sort-data/run1.tsv`, unchanged.

Machine and run:

- program: spinext/crates/spinext-sort/examples/measure.rs
- date: 2026-12-13T16:37:45Z
- commit: f319c9d
- uncommitted changes in the crate: M spinext/crates/spinext-sort/README.md;  M spinext/crates/spinext-sort/src/metal.rs; ?? spinext/crates/spinext-sort/examples/
- machine: MacBookPro18,2
- chip: Apple M1 Max
- memory bytes: 68719476736
- os: 26.6.2
- os build: 25G83
- rustc: rustc 1.100.1 (20ddd0171 2026-11-25)
- metal device: Apple M1 Max
- recommended working set bytes: 55662788608
- buffer limit bytes (a quarter of it): 13915697152
- validation: off: MTL_* variables removed from every child's environment
- storage: keys in shared buffers; tables in private buffers
- repeats: 15 timed after 1 untimed
- load before: 8:37  up 101 days, 22:49, 27 users, load averages: 6.56 12.91 16.54
- cores: 10
- cpu use before (100% is one core): all processes 303%, rustc and cargo 0%
- thermal before: Note: No thermal warning level has been recorded; Note: No performance warning level has been recorded; Note: No CPU power status has been recorded
- load after: 8:39  up 101 days, 22:51, 27 users, load averages: 8.13 11.39 15.52
- cpu use after (100% is one core): all processes 426%, rustc and cargo 0%
- thermal after: Note: No thermal warning level has been recorded; Note: No performance warning level has been recorded; Note: No CPU power status has been recorded
- wall seconds: 100

Table 1. Bounds: GPU time (median of the repeats and the range around it), keys per second and bytes moved per second (8 bytes a key for read, 16 for the others).

| keys | bound | block | ms | range | Gkeys/s | GB/s |
|---|---|---|---|---|---|---|
| 2^16 | read | - | 0.0132 | -1/+1% | 4.98 | 39.8 |
| 2^16 | copy | - | 0.0148 | -1/+12% | 4.42 | 70.7 |
| 2^16 | copy_blocked | 256 | 0.395 | -1/+1% | 0.166 | 2.65 |
| 2^16 | copy_blocked | 1024 | 0.467 | -1/+0% | 0.140 | 2.25 |
| 2^16 | scatter_identity | - | 0.0158 | -1/+1% | 4.16 | 66.6 |
| 2^16 | scatter_shuffled | 256 | 0.0167 | -1/+1% | 3.91 | 62.6 |
| 2^16 | scatter_shuffled | 1024 | 0.0219 | -2/+3% | 3.00 | 47.9 |
| 2^16 | scatter_streams | - | 0.0255 | -1/+3% | 2.57 | 41.1 |
| 2^17 | read | - | 0.00667 | -4/+117% | 19.7 | 157 |
| 2^17 | copy | - | 0.00933 | -2/+125% | 14.0 | 225 |
| 2^17 | copy_blocked | 256 | 0.126 | -1/+225% | 1.04 | 16.7 |
| 2^17 | copy_blocked | 1024 | 0.330 | -1/+225% | 0.398 | 6.36 |
| 2^17 | scatter_identity | - | 0.00963 | -2/+123% | 13.6 | 218 |
| 2^17 | scatter_shuffled | 256 | 0.0103 | -1/+129% | 12.8 | 205 |
| 2^17 | scatter_shuffled | 1024 | 0.0130 | -1/+156% | 10.1 | 161 |
| 2^17 | scatter_streams | - | 0.0152 | -2/+163% | 8.59 | 138 |
| 2^18 | read | - | 0.00817 | -4/+127% | 32.1 | 257 |
| 2^18 | copy | - | 0.0124 | -3/+133% | 21.1 | 338 |
| 2^18 | copy_blocked | 256 | 0.126 | -1/+225% | 2.08 | 33.2 |
| 2^18 | copy_blocked | 1024 | 0.464 | -1/+230% | 0.565 | 9.04 |
| 2^18 | scatter_identity | - | 0.0127 | -2/+123% | 20.7 | 331 |
| 2^18 | scatter_shuffled | 256 | 0.0140 | -3/+135% | 18.7 | 300 |
| 2^18 | scatter_shuffled | 1024 | 0.0183 | -2/+175% | 14.3 | 229 |
| 2^18 | scatter_streams | - | 0.0237 | -1/+182% | 11.1 | 177 |
| 2^19 | read | - | 0.0116 | -2/+121% | 45.3 | 362 |
| 2^19 | copy | - | 0.0189 | -2/+119% | 27.8 | 444 |
| 2^19 | copy_blocked | 256 | 0.217 | -1/+228% | 2.42 | 38.7 |
| 2^19 | copy_blocked | 1024 | 0.475 | -0/+232% | 1.10 | 17.7 |
| 2^19 | scatter_identity | - | 0.0193 | -2/+116% | 27.1 | 434 |
| 2^19 | scatter_shuffled | 256 | 0.0214 | -3/+136% | 24.5 | 392 |
| 2^19 | scatter_shuffled | 1024 | 0.0292 | -3/+186% | 17.9 | 287 |
| 2^19 | scatter_streams | - | 0.0394 | -1/+192% | 13.3 | 213 |
| 2^20 | read | - | 0.0181 | -2/+135% | 57.9 | 463 |
| 2^20 | copy | - | 0.0313 | -1/+111% | 33.5 | 536 |
| 2^20 | copy_blocked | 256 | 0.223 | -1/+218% | 4.70 | 75.2 |
| 2^20 | copy_blocked | 1024 | 0.474 | -0/+232% | 2.21 | 35.4 |
| 2^20 | scatter_identity | - | 0.0265 | -1/+153% | 39.6 | 633 |
| 2^20 | scatter_shuffled | 256 | 0.0291 | -2/+175% | 36.0 | 576 |
| 2^20 | scatter_shuffled | 1024 | 0.0459 | -1/+217% | 22.9 | 366 |
| 2^20 | scatter_streams | - | 0.0692 | -2/+199% | 15.1 | 242 |
| 2^21 | read | - | 0.0259 | -1/+187% | 80.9 | 647 |
| 2^21 | copy | - | 0.0463 | -1/+154% | 45.3 | 725 |
| 2^21 | copy_blocked | 256 | 0.217 | -0/+227% | 9.65 | 154 |
| 2^21 | copy_blocked | 1024 | 0.840 | -0/+234% | 2.50 | 39.9 |
| 2^21 | scatter_identity | - | 0.0468 | -1/+151% | 44.8 | 717 |
| 2^21 | scatter_shuffled | 256 | 0.0505 | -1/+176% | 41.5 | 664 |
| 2^21 | scatter_shuffled | 1024 | 0.0849 | -1/+225% | 24.7 | 395 |
| 2^21 | scatter_streams | - | 0.123 | -1/+220% | 17.1 | 274 |
| 2^22 | read | - | 0.0485 | -1/+196% | 86.5 | 692 |
| 2^22 | copy | - | 0.0971 | -1/+124% | 43.2 | 691 |
| 2^22 | copy_blocked | 256 | 0.661 | -2/+138% | 6.34 | 101 |
| 2^22 | copy_blocked | 1024 | 0.841 | -0/+234% | 4.99 | 79.8 |
| 2^22 | scatter_identity | - | 0.101 | -1/+116% | 41.3 | 661 |
| 2^22 | scatter_shuffled | 256 | 0.123 | -0/+107% | 34.1 | 545 |
| 2^22 | scatter_shuffled | 1024 | 0.177 | -1/+199% | 23.7 | 379 |
| 2^22 | scatter_streams | - | 0.239 | -1/+221% | 17.6 | 281 |
| 2^23 | read | - | 0.192 | -12/+23% | 43.6 | 349 |
| 2^23 | copy | - | 0.346 | -10/+21% | 24.2 | 388 |
| 2^23 | copy_blocked | 256 | 2.31 | -18/+34% | 3.64 | 58.2 |
| 2^23 | copy_blocked | 1024 | 2.16 | -61/+22% | 3.89 | 62.2 |
| 2^23 | scatter_identity | - | 0.354 | -8/+20% | 23.7 | 379 |
| 2^23 | scatter_shuffled | 256 | 0.419 | -12/+22% | 20.0 | 320 |
| 2^23 | scatter_shuffled | 1024 | 0.819 | -53/+23% | 10.2 | 164 |
| 2^23 | scatter_streams | - | 1.47 | -37/+19% | 5.71 | 91.4 |
| 2^24 | read | - | 0.358 | -1/+21% | 46.8 | 375 |
| 2^24 | copy | - | 0.697 | -0/+18% | 24.1 | 385 |
| 2^24 | copy_blocked | 256 | 4.14 | -0/+52% | 4.05 | 64.8 |
| 2^24 | copy_blocked | 1024 | 5.48 | -1/+27% | 3.06 | 48.9 |
| 2^24 | scatter_identity | - | 0.694 | -0/+3% | 24.2 | 387 |
| 2^24 | scatter_shuffled | 256 | 0.721 | -0/+1% | 23.3 | 372 |
| 2^24 | scatter_shuffled | 1024 | 0.755 | -0/+4% | 22.2 | 356 |
| 2^24 | scatter_streams | - | 2.54 | -0/+0% | 6.61 | 106 |

Table 2. The sort, one command buffer: GPU time, keys per second, bytes moved per second (24 bytes a key a pass: 5 passes at lo 28, 8 at lo 0), and the sort's bytes per second as a fraction of each bound's at the same size (the blocked copy and the shuffled scatter at the sort's block size).

| keys | lo | keys from | block | ms | range | Mkeys/s | GB/s | /read | /copy | /copy_blocked | /scatter_identity | /scatter_shuffled | /scatter_streams |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 2^16 | 0 | uniform | 256 | 5.15 | -0/+10% | 12.7 | 2.44 | 0.061 | 0.035 | 0.921 | 0.037 | 0.039 | 0.059 |
| 2^16 | 0 | spinel_like | 256 | 5.07 | -0/+0% | 12.9 | 2.48 | 0.062 | 0.035 | 0.935 | 0.037 | 0.040 | 0.060 |
| 2^16 | 28 | uniform | 256 | 3.18 | -0/+22% | 20.6 | 2.47 | 0.062 | 0.035 | 0.932 | 0.037 | 0.039 | 0.060 |
| 2^16 | 28 | spinel_like | 256 | 3.13 | -0/+26% | 21.0 | 2.51 | 0.063 | 0.036 | 0.948 | 0.038 | 0.040 | 0.061 |
| 2^16 | 0 | uniform | 1024 | 7.19 | -0/+0% | 9.11 | 1.75 | 0.044 | 0.025 | 0.778 | 0.026 | 0.036 | 0.043 |
| 2^16 | 0 | spinel_like | 1024 | 6.84 | -0/+0% | 9.58 | 1.84 | 0.046 | 0.026 | 0.819 | 0.028 | 0.038 | 0.045 |
| 2^16 | 28 | uniform | 1024 | 4.30 | -0/+0% | 15.2 | 1.83 | 0.046 | 0.026 | 0.813 | 0.027 | 0.038 | 0.044 |
| 2^16 | 28 | spinel_like | 1024 | 3.87 | -0/+0% | 16.9 | 2.03 | 0.051 | 0.029 | 0.905 | 0.031 | 0.042 | 0.049 |
| 2^17 | 0 | uniform | 256 | 5.28 | -0/+0% | 24.8 | 4.77 | 0.030 | 0.021 | 0.286 | 0.022 | 0.023 | 0.035 |
| 2^17 | 0 | spinel_like | 256 | 5.14 | -0/+16% | 25.5 | 4.89 | 0.031 | 0.022 | 0.293 | 0.022 | 0.024 | 0.036 |
| 2^17 | 28 | uniform | 256 | 3.24 | -0/+61% | 40.4 | 4.85 | 0.031 | 0.022 | 0.291 | 0.022 | 0.024 | 0.035 |
| 2^17 | 28 | spinel_like | 256 | 3.17 | -0/+55% | 41.3 | 4.96 | 0.032 | 0.022 | 0.297 | 0.023 | 0.024 | 0.036 |
| 2^17 | 0 | uniform | 1024 | 9.79 | -0/+0% | 13.4 | 2.57 | 0.016 | 0.011 | 0.404 | 0.012 | 0.016 | 0.019 |
| 2^17 | 0 | spinel_like | 1024 | 9.72 | -0/+0% | 13.5 | 2.59 | 0.016 | 0.012 | 0.407 | 0.012 | 0.016 | 0.019 |
| 2^17 | 28 | uniform | 1024 | 6.05 | -0/+0% | 21.6 | 2.60 | 0.017 | 0.012 | 0.408 | 0.012 | 0.016 | 0.019 |
| 2^17 | 28 | spinel_like | 1024 | 5.93 | -0/+1% | 22.1 | 2.65 | 0.017 | 0.012 | 0.417 | 0.012 | 0.016 | 0.019 |
| 2^18 | 0 | uniform | 256 | 5.16 | -0/+0% | 50.8 | 9.75 | 0.038 | 0.029 | 0.294 | 0.029 | 0.033 | 0.055 |
| 2^18 | 0 | spinel_like | 256 | 5.10 | -1/+26% | 51.4 | 9.87 | 0.038 | 0.029 | 0.297 | 0.030 | 0.033 | 0.056 |
| 2^18 | 28 | uniform | 256 | 3.17 | -0/+2% | 82.6 | 9.91 | 0.039 | 0.029 | 0.298 | 0.030 | 0.033 | 0.056 |
| 2^18 | 28 | spinel_like | 256 | 3.11 | -0/+23% | 84.3 | 10.1 | 0.039 | 0.030 | 0.304 | 0.031 | 0.034 | 0.057 |
| 2^18 | 0 | uniform | 1024 | 15.1 | -0/+0% | 17.4 | 3.34 | 0.013 | 0.010 | 0.370 | 0.010 | 0.015 | 0.019 |
| 2^18 | 0 | spinel_like | 1024 | 14.8 | -0/+0% | 17.7 | 3.40 | 0.013 | 0.010 | 0.376 | 0.010 | 0.015 | 0.019 |
| 2^18 | 28 | uniform | 1024 | 9.31 | -0/+0% | 28.2 | 3.38 | 0.013 | 0.010 | 0.374 | 0.010 | 0.015 | 0.019 |
| 2^18 | 28 | spinel_like | 1024 | 9.12 | -0/+0% | 28.8 | 3.45 | 0.013 | 0.010 | 0.382 | 0.010 | 0.015 | 0.020 |
| 2^19 | 0 | uniform | 256 | 8.63 | -0/+0% | 60.7 | 11.7 | 0.032 | 0.026 | 0.301 | 0.027 | 0.030 | 0.055 |
| 2^19 | 0 | spinel_like | 256 | 8.18 | -0/+0% | 64.1 | 12.3 | 0.034 | 0.028 | 0.318 | 0.028 | 0.031 | 0.058 |
| 2^19 | 28 | uniform | 256 | 5.22 | -0/+0% | 100 | 12.0 | 0.033 | 0.027 | 0.311 | 0.028 | 0.031 | 0.057 |
| 2^19 | 28 | spinel_like | 256 | 4.89 | -0/+8% | 107 | 12.9 | 0.036 | 0.029 | 0.332 | 0.030 | 0.033 | 0.060 |
| 2^19 | 0 | uniform | 1024 | 15.7 | -0/+0% | 33.4 | 6.41 | 0.018 | 0.014 | 0.363 | 0.015 | 0.022 | 0.030 |
| 2^19 | 0 | spinel_like | 1024 | 15.4 | -0/+0% | 34.1 | 6.55 | 0.018 | 0.015 | 0.371 | 0.015 | 0.023 | 0.031 |
| 2^19 | 28 | uniform | 1024 | 9.65 | -0/+0% | 54.3 | 6.52 | 0.018 | 0.015 | 0.369 | 0.015 | 0.023 | 0.031 |
| 2^19 | 28 | spinel_like | 1024 | 9.39 | -0/+0% | 55.8 | 6.70 | 0.019 | 0.015 | 0.379 | 0.015 | 0.023 | 0.031 |
| 2^20 | 0 | uniform | 256 | 8.69 | -1/+0% | 121 | 23.2 | 0.050 | 0.043 | 0.308 | 0.037 | 0.040 | 0.096 |
| 2^20 | 0 | spinel_like | 256 | 8.22 | -0/+0% | 128 | 24.5 | 0.053 | 0.046 | 0.326 | 0.039 | 0.043 | 0.101 |
| 2^20 | 28 | uniform | 256 | 5.23 | -0/+0% | 200 | 24.1 | 0.052 | 0.045 | 0.320 | 0.038 | 0.042 | 0.099 |
| 2^20 | 28 | spinel_like | 256 | 4.92 | -0/+0% | 213 | 25.6 | 0.055 | 0.048 | 0.340 | 0.040 | 0.044 | 0.106 |
| 2^20 | 0 | uniform | 1024 | 16.1 | -0/+0% | 65.0 | 12.5 | 0.027 | 0.023 | 0.352 | 0.020 | 0.034 | 0.051 |
| 2^20 | 0 | spinel_like | 1024 | 15.7 | -0/+0% | 66.6 | 12.8 | 0.028 | 0.024 | 0.361 | 0.020 | 0.035 | 0.053 |
| 2^20 | 28 | uniform | 1024 | 9.88 | -0/+0% | 106 | 12.7 | 0.028 | 0.024 | 0.360 | 0.020 | 0.035 | 0.053 |
| 2^20 | 28 | spinel_like | 1024 | 9.41 | -0/+0% | 111 | 13.4 | 0.029 | 0.025 | 0.378 | 0.021 | 0.037 | 0.055 |
| 2^21 | 0 | uniform | 256 | 8.69 | -0/+0% | 241 | 46.4 | 0.072 | 0.064 | 0.300 | 0.065 | 0.070 | 0.169 |
| 2^21 | 0 | spinel_like | 256 | 8.31 | -0/+1% | 252 | 48.4 | 0.075 | 0.067 | 0.314 | 0.068 | 0.073 | 0.177 |
| 2^21 | 28 | uniform | 256 | 5.28 | -0/+16% | 397 | 47.6 | 0.074 | 0.066 | 0.308 | 0.066 | 0.072 | 0.174 |
| 2^21 | 28 | spinel_like | 256 | 5.01 | -0/+0% | 419 | 50.3 | 0.078 | 0.069 | 0.326 | 0.070 | 0.076 | 0.184 |
| 2^21 | 0 | uniform | 1024 | 30.3 | -0/+0% | 69.2 | 13.3 | 0.021 | 0.018 | 0.333 | 0.019 | 0.034 | 0.049 |
| 2^21 | 0 | spinel_like | 1024 | 28.6 | -0/+0% | 73.4 | 14.1 | 0.022 | 0.019 | 0.353 | 0.020 | 0.036 | 0.052 |
| 2^21 | 28 | uniform | 1024 | 18.4 | -0/+0% | 114 | 13.7 | 0.021 | 0.019 | 0.343 | 0.019 | 0.035 | 0.050 |
| 2^21 | 28 | spinel_like | 1024 | 16.9 | -0/+0% | 124 | 14.9 | 0.023 | 0.020 | 0.372 | 0.021 | 0.038 | 0.054 |
| 2^22 | 0 | uniform | 256 | 27.0 | -0/+0% | 156 | 29.9 | 0.043 | 0.043 | 0.294 | 0.045 | 0.055 | 0.106 |
| 2^22 | 0 | spinel_like | 256 | 22.4 | -0/+1% | 187 | 36.0 | 0.052 | 0.052 | 0.354 | 0.054 | 0.066 | 0.128 |
| 2^22 | 28 | uniform | 256 | 16.6 | -0/+1% | 253 | 30.4 | 0.044 | 0.044 | 0.299 | 0.046 | 0.056 | 0.108 |
| 2^22 | 28 | spinel_like | 256 | 12.1 | -0/+1% | 347 | 41.6 | 0.060 | 0.060 | 0.410 | 0.063 | 0.076 | 0.148 |
| 2^22 | 0 | uniform | 1024 | 52.0 | -0/+0% | 80.7 | 15.5 | 0.022 | 0.022 | 0.194 | 0.023 | 0.041 | 0.055 |
| 2^22 | 0 | spinel_like | 1024 | 39.8 | -0/+0% | 105 | 20.2 | 0.029 | 0.029 | 0.253 | 0.031 | 0.053 | 0.072 |
| 2^22 | 28 | uniform | 1024 | 29.2 | -0/+1% | 143 | 17.2 | 0.025 | 0.025 | 0.216 | 0.026 | 0.045 | 0.061 |
| 2^22 | 28 | spinel_like | 1024 | 17.4 | -0/+0% | 241 | 29.0 | 0.042 | 0.042 | 0.363 | 0.044 | 0.076 | 0.103 |
| 2^23 | 0 | uniform | 256 | 99.9 | -0/+0% | 84.0 | 16.1 | 0.046 | 0.042 | 0.277 | 0.043 | 0.050 | 0.176 |
| 2^23 | 0 | spinel_like | 256 | 71.3 | -0/+0% | 118 | 22.6 | 0.065 | 0.058 | 0.388 | 0.060 | 0.071 | 0.247 |
| 2^23 | 28 | uniform | 256 | 61.1 | -0/+0% | 137 | 16.5 | 0.047 | 0.042 | 0.283 | 0.043 | 0.051 | 0.180 |
| 2^23 | 28 | spinel_like | 256 | 33.7 | -0/+0% | 249 | 29.9 | 0.086 | 0.077 | 0.514 | 0.079 | 0.093 | 0.327 |
| 2^23 | 0 | uniform | 1024 | 88.2 | -0/+0% | 95.1 | 18.3 | 0.052 | 0.047 | 0.294 | 0.048 | 0.111 | 0.200 |
| 2^23 | 0 | spinel_like | 1024 | 58.0 | -0/+0% | 145 | 27.8 | 0.080 | 0.072 | 0.446 | 0.073 | 0.169 | 0.304 |
| 2^23 | 28 | uniform | 1024 | 47.2 | -0/+0% | 178 | 21.3 | 0.061 | 0.055 | 0.343 | 0.056 | 0.130 | 0.234 |
| 2^23 | 28 | spinel_like | 1024 | 17.9 | -0/+0% | 468 | 56.2 | 0.161 | 0.145 | 0.903 | 0.148 | 0.343 | 0.615 |
| 2^24 | 0 | uniform | 256 | 238 | -0/+0% | 70.5 | 13.5 | 0.036 | 0.035 | 0.209 | 0.035 | 0.036 | 0.128 |
| 2^24 | 0 | spinel_like | 256 | 165 | -0/+0% | 102 | 19.5 | 0.052 | 0.051 | 0.301 | 0.050 | 0.052 | 0.184 |
| 2^24 | 28 | uniform | 256 | 142 | -0/+0% | 118 | 14.2 | 0.038 | 0.037 | 0.219 | 0.037 | 0.038 | 0.134 |
| 2^24 | 28 | spinel_like | 256 | 72.5 | -0/+0% | 231 | 27.8 | 0.074 | 0.072 | 0.429 | 0.072 | 0.075 | 0.262 |
| 2^24 | 0 | uniform | 1024 | 253 | -0/+0% | 66.4 | 12.7 | 0.034 | 0.033 | 0.260 | 0.033 | 0.036 | 0.120 |
| 2^24 | 0 | spinel_like | 1024 | 193 | -0/+0% | 87.0 | 16.7 | 0.045 | 0.043 | 0.341 | 0.043 | 0.047 | 0.158 |
| 2^24 | 28 | uniform | 1024 | 144 | -0/+0% | 116 | 13.9 | 0.037 | 0.036 | 0.285 | 0.036 | 0.039 | 0.132 |
| 2^24 | 28 | spinel_like | 1024 | 80.5 | -0/+0% | 208 | 25.0 | 0.067 | 0.065 | 0.511 | 0.065 | 0.070 | 0.236 |

Table 3. The sort stage by stage: each stage of each pass in its own command buffer, waited for before the next is committed; GPU time summed over the passes (median and range of the repeats), the three stages' medians summed, the one-command-buffer sort's median, and each stage's share of the summed medians.

| keys | lo | keys from | block | count ms | range | scan ms | range | scatter ms | range | sum ms | whole ms | count % | scan % | scatter % |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 2^16 | 0 | uniform | 256 | 1.52 | -0/+8% | 1.65 | -0/+3% | 2.04 | -0/+7% | 5.20 | 5.15 | 29 | 32 | 39 |
| 2^16 | 0 | spinel_like | 256 | 1.50 | -0/+0% | 1.65 | -0/+0% | 1.97 | -0/+0% | 5.13 | 5.07 | 29 | 32 | 39 |
| 2^16 | 28 | uniform | 256 | 0.941 | -0/+0% | 1.03 | -0/+0% | 1.25 | -0/+0% | 3.22 | 3.18 | 29 | 32 | 39 |
| 2^16 | 28 | spinel_like | 256 | 0.924 | -0/+7% | 1.03 | -0/+0% | 1.21 | -1/+0% | 3.17 | 3.13 | 29 | 32 | 38 |
| 2^16 | 0 | uniform | 1024 | 3.03 | -0/+0% | 0.514 | -0/+1% | 3.72 | -0/+0% | 7.26 | 7.19 | 42 | 7 | 51 |
| 2^16 | 0 | spinel_like | 1024 | 2.79 | -0/+0% | 0.518 | -0/+0% | 3.59 | -0/+1% | 6.90 | 6.84 | 41 | 8 | 52 |
| 2^16 | 28 | uniform | 1024 | 1.74 | -0/+0% | 0.321 | -0/+0% | 2.27 | -0/+0% | 4.33 | 4.30 | 40 | 7 | 52 |
| 2^16 | 28 | spinel_like | 1024 | 1.46 | -0/+0% | 0.321 | -0/+0% | 2.12 | -0/+0% | 3.90 | 3.87 | 37 | 8 | 54 |
| 2^17 | 0 | uniform | 256 | 1.65 | -0/+0% | 1.58 | -0/+0% | 2.07 | -0/+0% | 5.30 | 5.28 | 31 | 30 | 39 |
| 2^17 | 0 | spinel_like | 256 | 1.61 | -0/+0% | 1.59 | -0/+0% | 2.03 | -0/+0% | 5.23 | 5.14 | 31 | 30 | 39 |
| 2^17 | 28 | uniform | 256 | 1.02 | -0/+52% | 1.01 | -0/+33% | 1.28 | -0/+49% | 3.30 | 3.24 | 31 | 31 | 39 |
| 2^17 | 28 | spinel_like | 256 | 0.989 | -1/+50% | 0.984 | -1/+35% | 1.32 | -6/+43% | 3.30 | 3.17 | 30 | 30 | 40 |
| 2^17 | 0 | uniform | 1024 | 4.00 | -0/+0% | 0.888 | -0/+0% | 4.97 | -0/+0% | 9.85 | 9.79 | 41 | 9 | 50 |
| 2^17 | 0 | spinel_like | 1024 | 4.00 | -0/+0% | 0.892 | -0/+0% | 4.89 | -0/+0% | 9.78 | 9.72 | 41 | 9 | 50 |
| 2^17 | 28 | uniform | 1024 | 2.46 | -0/+0% | 0.560 | -0/+0% | 3.07 | -0/+0% | 6.09 | 6.05 | 40 | 9 | 50 |
| 2^17 | 28 | spinel_like | 1024 | 2.42 | -0/+0% | 0.557 | -0/+1% | 2.99 | -0/+0% | 5.97 | 5.93 | 41 | 9 | 50 |
| 2^18 | 0 | uniform | 256 | 1.70 | -0/+0% | 1.35 | -1/+0% | 2.18 | -0/+0% | 5.23 | 5.16 | 32 | 26 | 42 |
| 2^18 | 0 | spinel_like | 256 | 1.65 | -0/+2% | 1.34 | -0/+4% | 2.19 | -2/+3% | 5.18 | 5.10 | 32 | 26 | 42 |
| 2^18 | 28 | uniform | 256 | 1.04 | -0/+0% | 0.840 | -0/+0% | 1.34 | -0/+4% | 3.21 | 3.17 | 32 | 26 | 42 |
| 2^18 | 28 | spinel_like | 256 | 0.995 | -1/+0% | 0.856 | -1/+1% | 1.34 | -3/+0% | 3.19 | 3.11 | 31 | 27 | 42 |
| 2^18 | 0 | uniform | 1024 | 5.60 | -0/+0% | 1.64 | -0/+0% | 7.87 | -0/+0% | 15.1 | 15.1 | 37 | 11 | 52 |
| 2^18 | 0 | spinel_like | 1024 | 5.56 | -0/+0% | 1.64 | -0/+0% | 7.68 | -0/+0% | 14.9 | 14.8 | 37 | 11 | 52 |
| 2^18 | 28 | uniform | 1024 | 3.47 | -0/+0% | 1.03 | -0/+0% | 4.85 | -0/+0% | 9.35 | 9.31 | 37 | 11 | 52 |
| 2^18 | 28 | spinel_like | 1024 | 3.42 | -0/+0% | 1.03 | -0/+0% | 4.71 | -0/+0% | 9.16 | 9.12 | 37 | 11 | 51 |
| 2^19 | 0 | uniform | 256 | 2.90 | -0/+0% | 1.24 | -1/+1% | 4.55 | -0/+0% | 8.70 | 8.63 | 33 | 14 | 52 |
| 2^19 | 0 | spinel_like | 256 | 2.84 | -0/+0% | 1.25 | -1/+0% | 4.17 | -0/+0% | 8.26 | 8.18 | 34 | 15 | 51 |
| 2^19 | 28 | uniform | 256 | 1.79 | -0/+1% | 0.765 | -1/+0% | 2.71 | -0/+0% | 5.26 | 5.22 | 34 | 15 | 51 |
| 2^19 | 28 | spinel_like | 256 | 1.72 | -0/+0% | 0.768 | -0/+1% | 2.43 | -0/+0% | 4.92 | 4.89 | 35 | 16 | 49 |
| 2^19 | 0 | uniform | 1024 | 6.10 | -0/+0% | 1.58 | -0/+1% | 8.06 | -0/+0% | 15.7 | 15.7 | 39 | 10 | 51 |
| 2^19 | 0 | spinel_like | 1024 | 5.94 | -0/+0% | 1.60 | -0/+0% | 7.91 | -0/+0% | 15.5 | 15.4 | 38 | 10 | 51 |
| 2^19 | 28 | uniform | 1024 | 3.74 | -0/+0% | 1.01 | -0/+0% | 4.97 | -0/+0% | 9.72 | 9.65 | 38 | 10 | 51 |
| 2^19 | 28 | spinel_like | 1024 | 3.61 | -0/+0% | 1.00 | -0/+0% | 4.85 | -0/+0% | 9.46 | 9.39 | 38 | 11 | 51 |
| 2^20 | 0 | uniform | 256 | 2.92 | -0/+0% | 1.26 | -3/+1% | 4.54 | -0/+0% | 8.72 | 8.69 | 33 | 14 | 52 |
| 2^20 | 0 | spinel_like | 256 | 2.83 | -0/+0% | 1.26 | -2/+1% | 4.15 | -0/+0% | 8.24 | 8.22 | 34 | 15 | 50 |
| 2^20 | 28 | uniform | 256 | 1.79 | -0/+0% | 0.771 | -0/+1% | 2.70 | -0/+0% | 5.27 | 5.23 | 34 | 15 | 51 |
| 2^20 | 28 | spinel_like | 256 | 1.73 | -0/+0% | 0.780 | -1/+2% | 2.45 | -0/+0% | 4.96 | 4.92 | 35 | 16 | 49 |
| 2^20 | 0 | uniform | 1024 | 6.25 | -0/+0% | 1.33 | -0/+0% | 8.60 | -0/+0% | 16.2 | 16.1 | 39 | 8 | 53 |
| 2^20 | 0 | spinel_like | 1024 | 6.11 | -0/+0% | 1.36 | -1/+0% | 8.34 | -0/+0% | 15.8 | 15.7 | 39 | 9 | 53 |
| 2^20 | 28 | uniform | 1024 | 3.82 | -0/+0% | 0.836 | -0/+0% | 5.25 | -0/+0% | 9.91 | 9.88 | 39 | 8 | 53 |
| 2^20 | 28 | spinel_like | 1024 | 3.66 | -0/+0% | 0.850 | -0/+1% | 4.94 | -0/+0% | 9.45 | 9.41 | 39 | 9 | 52 |
| 2^21 | 0 | uniform | 256 | 2.92 | -0/+0% | 1.31 | -0/+0% | 4.54 | -0/+0% | 8.77 | 8.69 | 33 | 15 | 52 |
| 2^21 | 0 | spinel_like | 256 | 2.84 | -0/+1% | 1.34 | -0/+0% | 4.18 | -0/+0% | 8.37 | 8.31 | 34 | 16 | 50 |
| 2^21 | 28 | uniform | 256 | 1.79 | -0/+1% | 0.828 | -0/+1% | 2.70 | -0/+0% | 5.32 | 5.28 | 34 | 16 | 51 |
| 2^21 | 28 | spinel_like | 256 | 1.73 | -0/+0% | 0.861 | -0/+2% | 2.46 | -0/+0% | 5.05 | 5.01 | 34 | 17 | 49 |
| 2^21 | 0 | uniform | 1024 | 10.7 | -0/+0% | 1.24 | -1/+1% | 18.4 | -0/+0% | 30.3 | 30.3 | 35 | 4 | 61 |
| 2^21 | 0 | spinel_like | 1024 | 10.5 | -0/+0% | 1.26 | -1/+1% | 17.0 | -0/+0% | 28.8 | 28.6 | 36 | 4 | 59 |
| 2^21 | 28 | uniform | 1024 | 6.59 | -0/+0% | 0.785 | -1/+1% | 11.1 | -0/+0% | 18.5 | 18.4 | 36 | 4 | 60 |
| 2^21 | 28 | spinel_like | 1024 | 6.43 | -0/+0% | 0.805 | -2/+2% | 9.83 | -0/+0% | 17.1 | 16.9 | 38 | 5 | 58 |
| 2^22 | 0 | uniform | 256 | 7.25 | -0/+0% | 1.50 | -0/+0% | 18.3 | -0/+0% | 27.0 | 27.0 | 27 | 6 | 68 |
| 2^22 | 0 | spinel_like | 256 | 6.91 | -0/+0% | 1.59 | -0/+0% | 13.9 | -0/+0% | 22.4 | 22.4 | 31 | 7 | 62 |
| 2^22 | 28 | uniform | 256 | 4.43 | -0/+0% | 0.951 | -0/+0% | 11.2 | -0/+0% | 16.5 | 16.6 | 27 | 6 | 67 |
| 2^22 | 28 | spinel_like | 256 | 4.21 | -0/+0% | 1.06 | -0/+1% | 6.77 | -0/+0% | 12.0 | 12.1 | 35 | 9 | 56 |
| 2^22 | 0 | uniform | 1024 | 10.7 | -0/+0% | 1.26 | -0/+0% | 40.0 | -0/+0% | 52.0 | 52.0 | 21 | 2 | 77 |
| 2^22 | 0 | spinel_like | 1024 | 10.5 | -0/+0% | 1.34 | -0/+0% | 28.1 | -0/+0% | 40.0 | 39.8 | 26 | 3 | 70 |
| 2^22 | 28 | uniform | 1024 | 6.62 | -0/+0% | 0.806 | -0/+2% | 21.9 | -0/+0% | 29.3 | 29.2 | 23 | 3 | 75 |
| 2^22 | 28 | spinel_like | 1024 | 6.42 | -0/+0% | 0.926 | -1/+1% | 10.2 | -0/+0% | 17.5 | 17.4 | 37 | 5 | 58 |
| 2^23 | 0 | uniform | 256 | 15.3 | -0/+0% | 2.11 | -0/+0% | 82.5 | -0/+0% | 99.9 | 99.9 | 15 | 2 | 83 |
| 2^23 | 0 | spinel_like | 256 | 15.2 | -0/+0% | 2.18 | -0/+1% | 54.1 | -0/+0% | 71.5 | 71.3 | 21 | 3 | 76 |
| 2^23 | 28 | uniform | 256 | 9.52 | -0/+1% | 1.36 | -1/+1% | 50.3 | -0/+0% | 61.2 | 61.1 | 16 | 2 | 82 |
| 2^23 | 28 | spinel_like | 256 | 9.36 | -0/+1% | 1.44 | -1/+1% | 23.0 | -0/+0% | 33.8 | 33.7 | 28 | 4 | 68 |
| 2^23 | 0 | uniform | 1024 | 10.8 | -0/+0% | 1.33 | -0/+0% | 76.4 | -0/+0% | 88.5 | 88.2 | 12 | 2 | 86 |
| 2^23 | 0 | spinel_like | 1024 | 10.6 | -0/+0% | 1.43 | -0/+0% | 46.3 | -0/+0% | 58.3 | 58.0 | 18 | 2 | 79 |
| 2^23 | 28 | uniform | 1024 | 6.70 | -1/+1% | 0.857 | -0/+0% | 39.7 | -0/+0% | 47.3 | 47.2 | 14 | 2 | 84 |
| 2^23 | 28 | spinel_like | 1024 | 6.45 | -0/+0% | 0.963 | -0/+0% | 10.5 | -0/+0% | 17.9 | 17.9 | 36 | 5 | 59 |
| 2^24 | 0 | uniform | 256 | 30.7 | -0/+0% | 5.23 | -0/+0% | 202 | -0/+0% | 238 | 238 | 13 | 2 | 85 |
| 2^24 | 0 | spinel_like | 256 | 30.2 | -0/+2% | 5.42 | -4/+8% | 130 | -0/+0% | 165 | 165 | 18 | 3 | 78 |
| 2^24 | 28 | uniform | 256 | 19.0 | -0/+0% | 3.30 | -0/+2% | 120 | -0/+0% | 142 | 142 | 13 | 2 | 84 |
| 2^24 | 28 | spinel_like | 256 | 18.5 | -0/+0% | 3.27 | -1/+1% | 50.9 | -0/+0% | 72.7 | 72.5 | 25 | 5 | 70 |
| 2^24 | 0 | uniform | 1024 | 32.3 | -0/+0% | 1.48 | -0/+0% | 221 | -0/+0% | 255 | 253 | 13 | 1 | 87 |
| 2^24 | 0 | spinel_like | 1024 | 31.2 | -1/+0% | 1.66 | -4/+4% | 162 | -0/+0% | 195 | 193 | 16 | 1 | 83 |
| 2^24 | 28 | uniform | 1024 | 19.6 | -0/+2% | 0.951 | -0/+7% | 125 | -0/+0% | 145 | 144 | 13 | 1 | 86 |
| 2^24 | 28 | spinel_like | 1024 | 17.9 | -0/+0% | 1.04 | -0/+1% | 61.6 | -0/+0% | 80.5 | 80.5 | 22 | 1 | 76 |

## What this does not show

- **Thermal state and clocks.** `pmset` reported no thermal warning, but
  the GPU's frequency, power state and temperature were not read. Each
  run lasts about 100 seconds; longer or hotter conditions were not
  measured.
- **Run-to-run variation beyond two runs**, minutes apart, on a busy
  machine. The 45 medians above that moved by more than 5% show that a
  single run's range does not bound the next run's median at small
  sizes. The main session plans two more runs in a quiet window.
- **One machine.** An M1 Max, whose memory system is several times
  wider than a base M1's (the survey's 60 GB/s figure is for an M1; the
  copy bound here measured 385 GB/s at 2²⁴). Ratios to the bounds may
  differ on another chip, and design/004's orientation figure for an M1
  does not apply to these numbers.
- **The bounds are this crate's own kernels**, not an independent memory
  benchmark. A better-tuned read or copy (more keys per thread, wider
  loads, private storage) may run faster, which would lower every
  ratio. The `read` bound's 4 keys per thread was not tuned.
- **The 256-stream scatter is a regular pattern** (key `i` to stream
  `i mod 256`). A real pass sends each key to the stream of its digit,
  in no fixed order; that pattern was not measured as a bound.
- **The bytes-moved formula leaves out the table**, so the GB/s figures
  understate the sort's real memory traffic, most at blocks of 256.
- **Two block sizes only**, both the program's choice; other block
  sizes, and threadgroup widths other than the 256 the sorter uses,
  were not measured.
- **The direct form only.** `sort_indirect` was not timed; it adds one
  one-thread dispatch and dispatches sized from a GPU buffer.
- **Shared storage for the keys.** Private storage for the key buffers
  was not measured.
- **The stage split** is measured in separate command buffers, each
  waited for; it says how the GPU time divides, not what the stages
  cost when they share a command buffer, though the sums match the
  whole sort within 3.9% (within 1% from 2¹⁹ keys up).

## One more round of our own ideas (second version, third step)

Three experiments, each selectable beside the existing paths, none the
default. Figures are from the second of two runs (load average 1.4
before, 3.5 after); the first ran beside another build and its small
sizes are up to three times slower. At 2^24 keys the two agree within
about 2%. The data is `sort-data/sort7-run2.tsv.gz` and every table
the measurement program prints is `sort-data/sort7-run2-tables.md`
(tables 10 to 13 are new).

**A count by the threadgroup.** `sort_count_grouped` gives each block
a threadgroup that counts digits into threadgroup atomics and writes
the block's row after a barrier. It uses no atomics on device memory.
Against `sort_count`, where one thread walks a block, the count stage
is 6.3 to 9.1 times faster at 2^24 keys (30.4 ms to 4.48 ms at blocks
of 256, uniform keys, lo 0) and 8 to 62 times faster at 2^16 to 2^20.
The count's share of the ranking path's three stages falls from 44% to
69% to 8% to 22%, and the whole sort is 1.6 to 2.5 times faster at
2^24.

**Larger look-back blocks.** Blocks of 2048, 4096 and 8192 keys, where
each of the 256 threads keeps 8, 16 or 32 keys and ranks. At 2^24 keys
in today's order (lo 0 uniform, then lo 28 Spinel-like):

| block | fallbacks started per block-pass | earlier blocks visited | status bytes per key |
|---|---|---|---|
| 256 | 0.20 / 0.19 | 9.0 / 9.1 | 401 / 253 |
| 1024 | 0.33 / 0.34 | 6.7 / 6.5 | 100 / 62 |
| 2048 | 0.011 / 0.001 | 5.1 / 5.2 | 34 / 21 |
| 4096 | 0.38 / 0.27 | 4.9 / 5.3 | 40 / 22 |
| 8192 | 1.26 / 0.90 | 9.0 / 7.1 | 93 / 43 |

Blocks of 2048 are the fastest at 2^24 in three of the four
configurations; for lo 28 Spinel-like keys blocks of 8192 are faster
(13.1 ms against 16.3). Fallbacks are not monotone in
the block size; why they are near zero at 2048 and rise again above it
was not established (the per-thread arrays may spill at 16 and 32
rounds; the compiler's output was not inspected). No repeat produced a
mismatch.

**Count and post first, then rank, then walk.** A block posts its
digit counts before it ranks, so later blocks more often find it
posted. A control that makes the same extra count but posts where
today's order does separates the cost of the count from the effect of
posting early. At 2^24 keys, fallbacks started per block-pass fall
from 0.20 to 0.013 (blocks of 256), 0.33 to 0.006 (1024), 0.38 to
0.031 (4096) and 1.26 to 0.27 (8192); the control's match today's. The
whole sort is 4% to 10% faster at those sizes and unchanged at 2048,
where there were no fallbacks to remove. The walk is not shorter at
256 or 1024 (6.6 to 9.4 earlier blocks visited). The extra count costs
0% to 7% of the sort at 2^24.

**Block hand-out.** Blocks are already handed out in start order, and
any other order lets some block start before one it must read. With
posts made first, 0.5% to 1.4% of block-passes at blocks of 256 and
1024 find a predecessor unposted. What remains is the walk, whose
length is set by how many earlier blocks have not yet posted their
inclusive totals; a block can post that only after its own walk, so no
hand-out order makes it arrive sooner.

**Every path, whole sort in one command buffer** (medians, ms;
`threadgroup_count` is the ranking path with the new count,
`lookback_count_first` the control, `lookback_post_first` the new
order):

| keys | path | block | lo 0 uniform ms | lo 0 spinel_like ms | lo 28 uniform ms | lo 28 spinel_like ms |
|---|---|---|---|---|---|---|
| 2^16 | one_thread | 256 | 5.32 | 5.26 | 3.30 | 3.25 |
| 2^16 | one_thread | 1024 | 7.36 | 6.98 | 4.35 | 3.94 |
| 2^16 | threadgroup | 256 | 3.42 | 3.41 | 2.13 | 2.10 |
| 2^16 | threadgroup | 1024 | 3.71 | 3.45 | 2.15 | 1.87 |
| 2^16 | lookback | 256 | 0.736 | 0.737 | 0.472 | 0.460 |
| 2^16 | lookback | 1024 | 0.699 | 0.350 | 0.239 | 0.289 |
| 2^16 | lookback | 2048 | 0.400 | 0.387 | 0.264 | 0.327 |
| 2^16 | lookback | 4096 | 0.568 | 0.554 | 0.364 | 0.353 |
| 2^16 | lookback | 8192 | 0.929 | 0.923 | 0.622 | 0.585 |
| 2^16 | threadgroup_count | 256 | 1.92 | 1.88 | 1.18 | 1.13 |
| 2^16 | threadgroup_count | 1024 | 0.723 | 0.713 | 0.470 | 0.428 |
| 2^16 | lookback_count_first | 256 | 0.755 | 0.723 | 0.469 | 0.471 |
| 2^16 | lookback_count_first | 1024 | 0.369 | 0.355 | 0.235 | 0.240 |
| 2^16 | lookback_count_first | 2048 | 0.399 | 0.393 | 0.255 | 0.256 |
| 2^16 | lookback_count_first | 4096 | 0.566 | 0.567 | 0.364 | 0.370 |
| 2^16 | lookback_count_first | 8192 | 1.04 | 1.04 | 0.662 | 0.661 |
| 2^16 | lookback_post_first | 256 | 0.715 | 0.705 | 0.469 | 0.448 |
| 2^16 | lookback_post_first | 1024 | 0.363 | 0.356 | 0.242 | 0.239 |
| 2^16 | lookback_post_first | 2048 | 0.390 | 0.506 | 0.256 | 0.255 |
| 2^16 | lookback_post_first | 4096 | 0.571 | 0.574 | 0.373 | 0.365 |
| 2^16 | lookback_post_first | 8192 | 1.04 | 1.04 | 0.661 | 0.660 |
| 2^17 | one_thread | 256 | 5.38 | 5.27 | 3.32 | 3.26 |
| 2^17 | one_thread | 1024 | 9.91 | 9.82 | 6.16 | 6.04 |
| 2^17 | threadgroup | 256 | 3.50 | 3.45 | 2.19 | 2.10 |
| 2^17 | threadgroup | 1024 | 5.10 | 5.15 | 3.18 | 3.14 |
| 2^17 | lookback | 256 | 1.19 | 1.20 | 0.744 | 0.749 |
| 2^17 | lookback | 1024 | 0.715 | 0.704 | 0.439 | 0.459 |
| 2^17 | lookback | 2048 | 0.476 | 0.477 | 0.307 | 0.302 |
| 2^17 | lookback | 4096 | 0.589 | 0.594 | 0.378 | 0.377 |
| 2^17 | lookback | 8192 | 0.961 | 0.954 | 0.611 | 0.596 |
| 2^17 | threadgroup_count | 256 | 2.01 | 1.97 | 1.22 | 1.22 |
| 2^17 | threadgroup_count | 1024 | 1.19 | 1.20 | 0.749 | 0.737 |
| 2^17 | lookback_count_first | 256 | 1.21 | 1.22 | 0.787 | 0.785 |
| 2^17 | lookback_count_first | 1024 | 0.754 | 0.714 | 0.486 | 0.464 |
| 2^17 | lookback_count_first | 2048 | 0.492 | 0.490 | 0.314 | 0.309 |
| 2^17 | lookback_count_first | 4096 | 0.603 | 0.608 | 0.389 | 0.388 |
| 2^17 | lookback_count_first | 8192 | 1.07 | 1.05 | 0.680 | 0.674 |
| 2^17 | lookback_post_first | 256 | 1.15 | 1.15 | 0.734 | 0.749 |
| 2^17 | lookback_post_first | 1024 | 0.683 | 0.687 | 0.441 | 0.450 |
| 2^17 | lookback_post_first | 2048 | 0.491 | 0.486 | 0.315 | 0.310 |
| 2^17 | lookback_post_first | 4096 | 0.612 | 0.609 | 0.389 | 0.392 |
| 2^17 | lookback_post_first | 8192 | 1.07 | 1.07 | 0.680 | 0.673 |
| 2^18 | one_thread | 256 | 5.22 | 5.14 | 3.21 | 3.15 |
| 2^18 | one_thread | 1024 | 15.3 | 15.1 | 9.45 | 9.25 |
| 2^18 | threadgroup | 256 | 3.39 | 3.36 | 2.08 | 2.39 |
| 2^18 | threadgroup | 1024 | 7.67 | 7.63 | 4.77 | 4.71 |
| 2^18 | lookback | 256 | 2.12 | 2.12 | 1.34 | 1.33 |
| 2^18 | lookback | 1024 | 1.01 | 1.05 | 0.659 | 0.631 |
| 2^18 | lookback | 2048 | 0.991 | 0.766 | 0.489 | 0.480 |
| 2^18 | lookback | 4096 | 0.705 | 0.698 | 0.448 | 0.436 |
| 2^18 | lookback | 8192 | 0.965 | 0.958 | 0.608 | 0.611 |
| 2^18 | threadgroup_count | 256 | 1.92 | 1.92 | 1.20 | 1.20 |
| 2^18 | threadgroup_count | 1024 | 2.13 | 2.13 | 1.33 | 1.32 |
| 2^18 | lookback_count_first | 256 | 2.14 | 2.14 | 1.36 | 1.36 |
| 2^18 | lookback_count_first | 1024 | 1.06 | 1.05 | 0.675 | 0.666 |
| 2^18 | lookback_count_first | 2048 | 0.807 | 0.796 | 0.512 | 0.500 |
| 2^18 | lookback_count_first | 4096 | 0.740 | 0.730 | 0.591 | 0.457 |
| 2^18 | lookback_count_first | 8192 | 1.07 | 1.06 | 0.680 | 0.670 |
| 2^18 | lookback_post_first | 256 | 2.05 | 2.04 | 1.29 | 1.28 |
| 2^18 | lookback_post_first | 1024 | 0.948 | 0.944 | 0.605 | 0.586 |
| 2^18 | lookback_post_first | 2048 | 0.803 | 0.790 | 0.505 | 0.499 |
| 2^18 | lookback_post_first | 4096 | 0.738 | 0.727 | 0.464 | 0.455 |
| 2^18 | lookback_post_first | 8192 | 1.07 | 1.06 | 0.681 | 0.674 |
| 2^19 | one_thread | 256 | 8.70 | 8.26 | 5.29 | 4.94 |
| 2^19 | one_thread | 1024 | 15.9 | 15.6 | 9.78 | 9.50 |
| 2^19 | threadgroup | 256 | 4.70 | 4.61 | 2.91 | 2.87 |
| 2^19 | threadgroup | 1024 | 8.30 | 8.11 | 5.10 | 4.94 |
| 2^19 | lookback | 256 | 3.90 | 3.92 | 2.46 | 2.47 |
| 2^19 | lookback | 1024 | 1.79 | 1.67 | 1.07 | 1.06 |
| 2^19 | lookback | 2048 | 1.15 | 1.12 | 0.714 | 0.699 |
| 2^19 | lookback | 4096 | 1.50 | 1.50 | 0.945 | 0.931 |
| 2^19 | lookback | 8192 | 1.10 | 1.06 | 0.690 | 0.650 |
| 2^19 | threadgroup_count | 256 | 2.01 | 2.00 | 1.25 | 1.26 |
| 2^19 | threadgroup_count | 1024 | 2.26 | 2.26 | 1.40 | 1.38 |
| 2^19 | lookback_count_first | 256 | 4.00 | 4.00 | 2.53 | 2.50 |
| 2^19 | lookback_count_first | 1024 | 1.80 | 1.78 | 1.12 | 1.10 |
| 2^19 | lookback_count_first | 2048 | 1.20 | 1.18 | 0.747 | 0.729 |
| 2^19 | lookback_count_first | 4096 | 1.57 | 1.58 | 0.967 | 0.975 |
| 2^19 | lookback_count_first | 8192 | 1.23 | 1.19 | 0.769 | 0.727 |
| 2^19 | lookback_post_first | 256 | 3.72 | 3.74 | 2.34 | 2.36 |
| 2^19 | lookback_post_first | 1024 | 1.45 | 1.44 | 0.924 | 0.919 |
| 2^19 | lookback_post_first | 2048 | 1.19 | 1.17 | 0.747 | 0.731 |
| 2^19 | lookback_post_first | 4096 | 1.51 | 1.51 | 0.945 | 0.926 |
| 2^19 | lookback_post_first | 8192 | 1.23 | 1.19 | 0.771 | 0.729 |
| 2^20 | one_thread | 256 | 8.70 | 8.23 | 5.29 | 4.97 |
| 2^20 | one_thread | 1024 | 16.2 | 15.8 | 9.92 | 9.48 |
| 2^20 | threadgroup | 256 | 5.20 | 5.09 | 3.21 | 3.11 |
| 2^20 | threadgroup | 1024 | 8.39 | 8.29 | 5.16 | 5.02 |
| 2^20 | lookback | 256 | 7.44 | 7.46 | 4.66 | 4.68 |
| 2^20 | lookback | 1024 | 2.92 | 2.92 | 1.82 | 1.84 |
| 2^20 | lookback | 2048 | 1.93 | 1.91 | 1.20 | 1.19 |
| 2^20 | lookback | 4096 | 2.74 | 2.73 | 1.69 | 1.69 |
| 2^20 | lookback | 8192 | 1.60 | 1.47 | 0.961 | 0.867 |
| 2^20 | threadgroup_count | 256 | 2.60 | 2.58 | 1.62 | 1.59 |
| 2^20 | threadgroup_count | 1024 | 2.34 | 2.32 | 1.44 | 1.42 |
| 2^20 | lookback_count_first | 256 | 7.61 | 7.63 | 4.74 | 4.80 |
| 2^20 | lookback_count_first | 1024 | 2.99 | 3.01 | 1.87 | 1.88 |
| 2^20 | lookback_count_first | 2048 | 2.03 | 2.01 | 1.26 | 1.24 |
| 2^20 | lookback_count_first | 4096 | 2.88 | 2.88 | 1.80 | 1.78 |
| 2^20 | lookback_count_first | 8192 | 1.75 | 1.63 | 1.06 | 0.963 |
| 2^20 | lookback_post_first | 256 | 7.08 | 7.11 | 4.44 | 4.46 |
| 2^20 | lookback_post_first | 1024 | 2.54 | 2.55 | 1.59 | 1.59 |
| 2^20 | lookback_post_first | 2048 | 2.00 | 1.99 | 1.25 | 1.24 |
| 2^20 | lookback_post_first | 4096 | 2.58 | 2.58 | 1.61 | 1.60 |
| 2^20 | lookback_post_first | 8192 | 1.71 | 1.59 | 1.04 | 0.947 |
| 2^21 | one_thread | 256 | 8.79 | 8.37 | 5.34 | 5.06 |
| 2^21 | one_thread | 1024 | 30.4 | 28.7 | 18.4 | 17.0 |
| 2^21 | threadgroup | 256 | 6.19 | 6.11 | 3.81 | 3.78 |
| 2^21 | threadgroup | 1024 | 13.4 | 13.2 | 8.28 | 8.12 |
| 2^21 | lookback | 256 | 14.5 | 14.6 | 9.07 | 9.18 |
| 2^21 | lookback | 1024 | 5.37 | 5.37 | 3.34 | 3.36 |
| 2^21 | lookback | 2048 | 3.53 | 3.50 | 2.19 | 2.16 |
| 2^21 | lookback | 4096 | 4.72 | 4.71 | 2.92 | 2.92 |
| 2^21 | lookback | 8192 | 3.46 | 3.19 | 2.08 | 1.84 |
| 2^21 | threadgroup_count | 256 | 3.90 | 3.90 | 2.41 | 2.39 |
| 2^21 | threadgroup_count | 1024 | 3.01 | 3.00 | 1.82 | 1.86 |
| 2^21 | lookback_count_first | 256 | 14.8 | 14.8 | 9.30 | 9.31 |
| 2^21 | lookback_count_first | 1024 | 5.54 | 5.56 | 3.45 | 3.46 |
| 2^21 | lookback_count_first | 2048 | 3.68 | 3.65 | 2.28 | 2.25 |
| 2^21 | lookback_count_first | 4096 | 4.99 | 4.97 | 3.10 | 3.08 |
| 2^21 | lookback_count_first | 8192 | 3.63 | 3.50 | 2.15 | 2.14 |
| 2^21 | lookback_post_first | 256 | 13.9 | 13.9 | 8.69 | 8.71 |
| 2^21 | lookback_post_first | 1024 | 4.79 | 4.80 | 3.00 | 3.00 |
| 2^21 | lookback_post_first | 2048 | 3.66 | 3.64 | 2.27 | 2.24 |
| 2^21 | lookback_post_first | 4096 | 4.50 | 4.53 | 2.79 | 2.80 |
| 2^21 | lookback_post_first | 8192 | 3.74 | 3.29 | 2.20 | 1.92 |
| 2^22 | one_thread | 256 | 27.0 | 22.5 | 16.6 | 12.2 |
| 2^22 | one_thread | 1024 | 52.0 | 39.9 | 29.3 | 17.5 |
| 2^22 | threadgroup | 256 | 12.6 | 12.4 | 7.80 | 7.61 |
| 2^22 | threadgroup | 1024 | 14.9 | 14.7 | 9.18 | 9.01 |
| 2^22 | lookback | 256 | 28.9 | 29.0 | 18.1 | 18.2 |
| 2^22 | lookback | 1024 | 10.4 | 10.4 | 6.46 | 6.42 |
| 2^22 | lookback | 2048 | 6.92 | 6.86 | 4.30 | 4.22 |
| 2^22 | lookback | 4096 | 9.17 | 9.11 | 5.67 | 5.66 |
| 2^22 | lookback | 8192 | 7.75 | 6.85 | 4.08 | 3.72 |
| 2^22 | threadgroup_count | 256 | 6.70 | 6.69 | 4.16 | 4.12 |
| 2^22 | threadgroup_count | 1024 | 5.10 | 5.03 | 3.13 | 3.06 |
| 2^22 | lookback_count_first | 256 | 29.5 | 29.6 | 18.5 | 18.5 |
| 2^22 | lookback_count_first | 1024 | 10.6 | 10.6 | 6.69 | 6.63 |
| 2^22 | lookback_count_first | 2048 | 7.18 | 7.09 | 4.44 | 4.37 |
| 2^22 | lookback_count_first | 4096 | 9.56 | 9.55 | 5.92 | 5.92 |
| 2^22 | lookback_count_first | 8192 | 8.21 | 7.31 | 4.96 | 4.05 |
| 2^22 | lookback_post_first | 256 | 27.5 | 27.6 | 17.2 | 17.3 |
| 2^22 | lookback_post_first | 1024 | 9.44 | 9.45 | 5.90 | 5.89 |
| 2^22 | lookback_post_first | 2048 | 7.12 | 7.07 | 4.43 | 4.36 |
| 2^22 | lookback_post_first | 4096 | 8.65 | 8.63 | 5.36 | 5.35 |
| 2^22 | lookback_post_first | 8192 | 7.98 | 6.84 | 4.61 | 3.81 |
| 2^23 | one_thread | 256 | 100.0 | 71.4 | 61.2 | 33.6 |
| 2^23 | one_thread | 1024 | 88.0 | 58.1 | 47.3 | 18.0 |
| 2^23 | threadgroup | 256 | 29.0 | 27.0 | 17.6 | 15.6 |
| 2^23 | threadgroup | 1024 | 25.9 | 21.5 | 14.9 | 10.8 |
| 2^23 | lookback | 256 | 57.9 | 57.9 | 36.3 | 36.3 |
| 2^23 | lookback | 1024 | 21.4 | 20.8 | 13.2 | 12.6 |
| 2^23 | lookback | 2048 | 14.3 | 13.8 | 8.78 | 8.27 |
| 2^23 | lookback | 4096 | 18.3 | 17.9 | 11.3 | 10.9 |
| 2^23 | lookback | 8192 | 20.0 | 15.1 | 11.4 | 6.93 |
| 2^23 | threadgroup_count | 256 | 16.1 | 14.3 | 9.65 | 7.66 |
| 2^23 | threadgroup_count | 1024 | 17.3 | 12.9 | 9.53 | 5.62 |
| 2^23 | lookback_count_first | 256 | 58.9 | 59.0 | 36.9 | 36.9 |
| 2^23 | lookback_count_first | 1024 | 21.8 | 21.3 | 13.5 | 12.9 |
| 2^23 | lookback_count_first | 2048 | 14.6 | 14.2 | 9.00 | 8.55 |
| 2^23 | lookback_count_first | 4096 | 18.8 | 18.7 | 11.7 | 11.4 |
| 2^23 | lookback_count_first | 8192 | 22.5 | 16.4 | 11.6 | 7.39 |
| 2^23 | lookback_post_first | 256 | 55.1 | 55.1 | 34.5 | 34.4 |
| 2^23 | lookback_post_first | 1024 | 19.6 | 19.2 | 12.1 | 11.6 |
| 2^23 | lookback_post_first | 2048 | 14.6 | 14.2 | 8.99 | 8.55 |
| 2^23 | lookback_post_first | 4096 | 17.2 | 16.9 | 10.6 | 10.4 |
| 2^23 | lookback_post_first | 8192 | 20.0 | 15.3 | 11.3 | 6.68 |
| 2^24 | one_thread | 256 | 238 | 165 | 142 | 72.5 |
| 2^24 | one_thread | 1024 | 253 | 193 | 144 | 80.5 |
| 2^24 | threadgroup | 256 | 69.2 | 59.5 | 40.8 | 31.2 |
| 2^24 | threadgroup | 1024 | 73.0 | 56.5 | 41.0 | 25.7 |
| 2^24 | lookback | 256 | 118 | 117 | 73.6 | 72.0 |
| 2^24 | lookback | 1024 | 47.4 | 43.4 | 28.7 | 24.6 |
| 2^24 | lookback | 2048 | 32.7 | 29.2 | 19.5 | 16.3 |
| 2^24 | lookback | 4096 | 38.6 | 36.3 | 23.4 | 21.2 |
| 2^24 | lookback | 8192 | 45.8 | 33.0 | 25.1 | 13.1 |
| 2^24 | threadgroup_count | 256 | 43.1 | 33.7 | 24.9 | 15.5 |
| 2^24 | threadgroup_count | 1024 | 44.6 | 29.6 | 24.0 | 10.2 |
| 2^24 | lookback_count_first | 256 | 120 | 119 | 74.9 | 73.1 |
| 2^24 | lookback_count_first | 1024 | 47.4 | 44.0 | 28.8 | 25.3 |
| 2^24 | lookback_count_first | 2048 | 32.6 | 29.8 | 19.7 | 16.8 |
| 2^24 | lookback_count_first | 4096 | 39.0 | 37.4 | 23.8 | 22.2 |
| 2^24 | lookback_count_first | 8192 | 46.6 | 34.8 | 25.8 | 14.1 |
| 2^24 | lookback_post_first | 256 | 113 | 111 | 70.2 | 68.1 |
| 2^24 | lookback_post_first | 1024 | 43.5 | 40.1 | 26.4 | 23.0 |
| 2^24 | lookback_post_first | 2048 | 32.4 | 29.6 | 19.5 | 16.9 |
| 2^24 | lookback_post_first | 4096 | 34.6 | 33.7 | 21.4 | 20.2 |
| 2^24 | lookback_post_first | 8192 | 42.9 | 32.1 | 24.2 | 12.3 |

At 2^24 keys the fastest path for uniform keys on all 64 bits is
look-back at blocks of 2048 (32.4 to 32.7 ms; the first version takes
238), and for Spinel-like keys on the top 36 bits it is the ranking
path with the threadgroup count at blocks of 1024 (10.2 ms; the best
look-back variant takes 12.3). The small sizes rest on one quiet run.

Not established: the cause of the fallbacks at 4096 and 8192, anything
on an idle machine or another GPU, and the debug-build time per case
(the GPU tests take about 26 minutes in a debug build, against 9
before this step).

## The staged write-out (second version, fourth step)

Gridwise's sort writes each block's keys to threadgroup memory in
their local sorted order first, and then to the output, so that
consecutive threads write consecutive addresses within each digit's
run ([research/radix-sort-gridwise.md](../../research/radix-sort-gridwise.md),
difference D1). This step builds that as an option on the ranking
scatter and on the look-back scatter, with a bound kernel that writes
the same address pattern with no sorting work. Data: the second of two
runs (`sort-data/sort8-run2.tsv.gz`, tables in
`sort-data/sort8-run2-tables.md`; load average 13 falling to 6; the
first run started at load 43 and is not used). Medians, M1 Max.

**The bound.** One pass's write, in milliseconds (table 14):

| keys | copy | 256 streams | staged, blocks of 1024 | staged, blocks of 2048 |
|---|---|---|---|---|
| 2^16 | 0.0150 | 0.0255 | 0.0190 | 0.0186 |
| 2^18 | 0.0132 | 0.0245 | 0.0147 | 0.0147 |
| 2^20 | 0.0659 | 0.207 | 0.0906 | 0.0906 |
| 2^22 | 0.0990 | 0.239 | 0.128 | 0.127 |
| 2^23 | 0.311 | 1.23 | 1.07 | 1.06 |
| 2^24 | 0.698 | 2.54 | 2.53 | 2.56 |

Up to 2^22 keys the staged pattern costs 0.42 to 0.74 of what 256
interleaved streams cost, falling from 0.74 at 2^16 to 0.42 to 0.53
from 2^19 to 2^22 (medians of `scatter_staged` over `scatter_streams`
at each size in the data file, blocks of 1024 and 2048). At 2^23 it costs 0.86 of it and at 2^24 the
same. So at the largest size the order in which a block's keys are
written is not what the write costs; the estimate of 0.5 to 1.5 ms a
pass in the Gridwise note does not hold there.

**The whole sort, staged against direct** (table 15; lo 0 with uniform
keys, then lo 28 with Spinel-like keys; milliseconds):

| keys | variant | block | lo 0 direct | lo 0 staged | lo 28 direct | lo 28 staged |
|---|---|---|---|---|---|---|
| 2^16 | ranking, threadgroup count | 1024 | 0.745 | 0.884 | 0.446 | 0.464 |
| 2^18 | ranking, threadgroup count | 1024 | 2.11 | 2.18 | 1.31 | 1.35 |
| 2^20 | ranking, threadgroup count | 1024 | 3.77 | 3.85 | 2.44 | 1.60 |
| 2^24 | ranking, threadgroup count | 1024 | 44.6 | 27.2 | 10.2 | 13.0 |
| 2^16 | look-back, rank then post | 2048 | 0.452 | 0.545 | 0.261 | 0.277 |
| 2^18 | look-back, rank then post | 2048 | 0.771 | 0.802 | 0.476 | 0.510 |
| 2^20 | look-back, rank then post | 2048 | 1.92 | 2.09 | 1.18 | 1.31 |
| 2^24 | look-back, rank then post | 2048 | 32.6 | 30.6 | 16.3 | 17.3 |
| 2^24 | look-back, rank then post | 1024 | 47.4 | 44.1 | 24.6 | 23.3 |
| 2^24 | look-back, count, post, rank | 2048 | 32.3 | 40.4 | 16.9 | 23.6 |

- Staging is not a general gain. For look-back it depends on the
  block size (staged over direct medians in the data file, all four
  configurations, both orders). From 2^20 keys up: at blocks of 256
  staging is 2% to 7% faster; at 1024 it is 2% to 40% faster (3% to 9%
  from 2^21 up, apart from 22% and 33% for rank then post at lo 28 at
  2^22); at 2048 rank then post ranges from 12% faster to 11% slower,
  and count, post, rank is 25% to 43% slower. At 2048 the staged
  scatters use 19,552 (rank then post) and 20,576 bytes (count, post,
  rank) of threadgroup memory; the section after this one measures
  that effect. Below 2^20 the ratios swing from 64% faster to 67%
  slower between neighbouring sizes and configurations, where the
  ranges are wide, and support no statement.
- It helps one case a great deal: the ranking scatter with the
  threadgroup count at blocks of 1024, on uniform keys at 2^24 (44.6
  to 27.2 ms, the fastest time measured for that input; look-back at
  2048 takes 30.6 to 32.6). The same variant is slower staged on
  Spinel-like keys over 36 bits (10.2 to 13.0 ms), where the direct
  form is still the fastest measured.
- The count, post, rank order of look-back is 25% to 42% slower staged
  at blocks of 2048. The cause was not established.
- Per pass at 2^24 and blocks of 2048, the look-back scatter takes
  3.94 ms direct and 3.68 staged (lo 0, uniform), and 3.10 and 3.30
  (lo 28, Spinel-like) (table 16). Gridwise's 3.8 to 4.0 ms a pass
  carries a 32-bit payload as well, so the paths remain about level.

**Look-back counters, staged** (table 17). No mismatch anywhere. At
blocks of 2048 no fallback starts; a block visits about 5.0 earlier
blocks per pass with rank then post and 3.4 with count, post, rank
(5.1 to 5.25 direct). At 256 and 1024, staging raises the visits by 1
to 1.4.

**What bounds the block size.** The staged keys share threadgroup
memory with the ranking's count arrays, so a block costs
max(8 × B, 8192) + 1056 bytes against a limit of 32,768: about 3,700
keys at most (3,572 for count, post, rank). A larger block is refused
when the sorter is created.

Not established or not tested:

- Shader validation roughly doubles the threadgroup memory a pipeline
  needs, so staged blocks of 2048 cannot run with validation on. The
  GPU tests cover staged blocks of 7 to 1,280 keys. Blocks of 2048 are
  checked only by the measurement program's untimed sort against the
  CPU reference, with validation off.
- The count, rank, post order has no staged test or measurement,
  though a sorter with it can be created.
- With the option off, the preprocessed kernel source is identical to
  the previous step's in the six configurations the builder compared;
  the text handed to the compiler is not, since the staged code sits
  inside `#ifdef`s.
- Why count, post, rank slows down when staged, and anything on an
  idle machine or another GPU.

## After the review: the scan and the staged kernel's memory

Step sort-f3 made two changes that alter timings and measured a third
without keeping it. All figures are medians of 15 timed sorts in one
command buffer (the "whole sort"), in milliseconds, on the machine
above, with validation off; "lo 0 uniform" is uniform keys sorted on all
64 bits, "lo 28 Spinel-like" Spinel-like keys sorted on the top 36. The
*first version* is `one_thread`, the *ranking path* `threadgroup` (the
ranking scatter with the one-thread count) and the *threadgroup-count
path* `threadgroup_count` (the ranking scatter with the count by the
threadgroup). The data files are in `sort-data/` under the names below,
each stored compressed (`.tsv.gz`); the scripts that made the tables are
in `sort-data/sort-f3-scripts/` and the tables in
`sort-data/sort-f3-tables.md`. `measure run --select` chooses the rows
the files hold.

**How the runs were chosen.** The GPU's speed drifted during this step.
Run back to back without pauses, the same configuration's median varied
by up to 3.6 times between runs a few minutes apart
(`sort-f3-discarded/`); with
a pause of 90 to 120 seconds before each run, repeated runs agree within
1% to 2% in most rows. Within a long run the last rows, the look-back
rows at 2²⁴ keys, were still up to 3.4 times as slow as in short runs
of those rows alone. So:

- `sort-f3-baseline.tsv`, the run before any change (load average 2.3),
  is not used for before figures: its look-back rows at 2²⁴ have ranges
  up to +135%.
- The before and after figures come from runs of the program built at
  the commit before this step (`before`) and at this step's code
  (`after`), alternated with pauses. The `before` program is an
  export of commit `0541e15` with this step's measurement program, so
  its files record no commit; the `after` program was built at commit
  `d9d4b71` (the comment its files list as uncommitted was added after
  the build). The runs: `sort-f3-before1.tsv`,
  `sort-f3-after1.tsv`, `sort-f3-before2.tsv`, `sort-f3-after2.tsv`
  (every row, load average 1.5 to 2.8), and for the look-back rows at
  2²² and 2²⁴ the short runs `sort-f3-lookback-before1.tsv` to
  `sort-f3-lookback-after2.tsv` (load average 1.1 to 2.6).
- The tables use the first pair. The second agrees with it except where
  a run was disturbed: the machine went to sleep before `after2`, whose
  2¹⁶ rows are up to 3.0 times slower than `after1`'s; `before2`'s 2²⁴
  rows are up to 2.8 times slower than `before1`'s; `after1`'s staged
  look-back rows at 2²⁴ are up to 1.4 times slower than `after2`'s, and
  are not used. From 2¹⁸ to 2²², `after1` and `after2` differ by at most
  14% in any row. In the look-back runs the two pairs agree within 2% in
  every row.

**The scan's rows per chunk (D2).** The scan of the three paths above
sums the table, one row of 256 counts per block, in *chunks* of rows:
one thread walks a chunk's rows for one digit, and one thread per digit
then walks the chunks. The chunk had 256 rows whatever the block count.
It now has the smallest power of two, at least 16, whose square is at
least the block count, so that both walks are at most that long (at
most 2¹⁴ rows, which the kernels enforce). The indirect form's setup
kernel computes it from the count it reads.

| keys | path | block | lo 0 uniform before | after | lo 28 Spinel-like before | after |
|---|---|---|---|---|---|---|
| 2¹⁶ | first version | 256 | 5.34 | 3.87 | 3.21 | 2.33 |
| 2¹⁶ | first version | 1024 | 7.35 | 7.05 | 3.96 | 3.78 |
| 2¹⁶ | ranking | 256 | 3.42 | 1.97 | 2.11 | 1.18 |
| 2¹⁶ | ranking | 1024 | 3.76 | 3.36 | 1.92 | 2.39 |
| 2¹⁶ | threadgroup count | 256 | 1.95 | 0.410 | 1.20 | 0.248 |
| 2¹⁶ | threadgroup count | 1024 | 0.746 | 0.386 | 0.469 | 0.238 |
| 2¹⁸ | first version | 256 | 5.22 | 4.28 | 3.16 | 2.55 |
| 2¹⁸ | first version | 1024 | 15.2 | 13.8 | 9.13 | 8.33 |
| 2¹⁸ | ranking | 256 | 3.30 | 2.40 | 2.01 | 1.47 |
| 2¹⁸ | ranking | 1024 | 7.67 | 6.21 | 4.71 | 3.79 |
| 2¹⁸ | threadgroup count | 256 | 1.92 | 0.871 | 1.19 | 0.539 |
| 2¹⁸ | threadgroup count | 1024 | 2.12 | 0.642 | 1.52 | 0.404 |
| 2²⁰ | first version | 256 | 8.72 | 8.11 | 4.98 | 4.65 |
| 2²⁰ | first version | 1024 | 16.2 | 15.2 | 9.49 | 8.81 |
| 2²⁰ | ranking | 256 | 5.18 | 4.50 | 3.11 | 2.74 |
| 2²⁰ | ranking | 1024 | 8.38 | 7.47 | 5.02 | 4.40 |
| 2²⁰ | threadgroup count | 256 | 2.59 | 1.99 | 1.59 | 1.22 |
| 2²⁰ | threadgroup count | 1024 | 2.32 | 1.38 | 1.42 | 0.833 |
| 2²² | first version | 1024 | 51.9 | 53.6 | 17.5 | 17.1 |
| 2²² | threadgroup count | 1024 | 5.03 | 4.42 | 3.04 | 2.65 |
| 2²⁴ | first version | 256 | 238 | 238 | 72.3 | 72.4 |
| 2²⁴ | first version | 1024 | 253 | 246 | 80.2 | 77.1 |
| 2²⁴ | ranking | 256 | 69.1 | 69.1 | 31.2 | 31.1 |
| 2²⁴ | ranking | 1024 | 73.0 | 73.7 | 25.7 | 25.7 |
| 2²⁴ | threadgroup count | 256 | 43.0 | 43.0 | 15.5 | 15.5 |
| 2²⁴ | threadgroup count | 1024 | 44.6 | 44.4 | 10.2 | 10.0 |

- The whole sort is faster at every size from 2¹⁶ to 2²⁰ in every
  configuration measured but one, by up to 4.8 times (the
  threadgroup-count path at blocks of 256, 2¹⁶). The exception, the
  ranking path at blocks of 1024 at 2¹⁶ on lo 28 Spinel-like keys
  (1.92 to 2.39), is 1.72 in `after2`; its range in `after1` is
  -30/+15%.
- With each stage in its own command buffer, the threadgroup-count
  path's scan, summed over the passes, falls from 0.564 to 0.243 ms at
  2¹⁶ and from 1.78 to 0.296 ms at 2¹⁸ (lo 0 uniform, blocks of 1024),
  and its share of the three stages from 71% and 81% to 52% and 42%.
- At 2²² the threadgroup-count path at blocks of 1024 is 12% and 13%
  faster. Every other row at 2²² and 2²⁴ in the data files changes by
  4% or less, and two are slower in both after runs against both before
  runs: the first version
  at blocks of 1024, 2²², lo 0 uniform (51.9 to 53.6, 3%; its scan
  stage falls from 1.30 to 0.74 ms but its scatter stage, which this
  change does not touch, rises from 39.9 to 42.2 ms; why was not
  established) and the first version at blocks of 256, 2²⁴, lo 28
  Spinel-like (72.3 to 72.4, 0.1%). The ranking path at blocks of
  1024, 2²⁴, lo 0 uniform (73.0 to 73.7, 1%) is slower than `before1`
  only; `before2`'s 2²⁴ rows were disturbed.
- The paths compare differently at small sizes now. At blocks of 1024
  the threadgroup-count path sorts 2¹⁸ keys in 0.642 and 0.404 ms and
  2²⁰ in 1.38 and 0.833, against 0.772 and 0.481, and 1.93 and 1.18 for
  look-back at blocks of 2048 in the same runs; at 2¹⁶ it is 3% and 9%
  faster (0.386 and 0.238 against 0.398 and 0.260); at 2²² it takes
  4.42 and 2.65 against 6.91 and 4.21. At 2²⁴ look-back at 2048 stays
  faster on lo 0 uniform keys (32.6 against 44.4) and slower on lo 28
  Spinel-like keys (16.3 against 10.0).

**The staged count, post, rank kernel's memory (D3).** In the
look-back order count, post, rank (`lookback_post_first_staged`), the
block's own digit counts and the staged write-out's first positions
now share 1 KB of threadgroup memory: the counts are last read when the
block posts, before it ranks, and the first positions are first written
after the ranking. The compiled scatter's threadgroup memory falls from
20,576 to 19,552 bytes at blocks of 2048 and from 12,384 to 11,360 at
1024, the sizes of the rank-then-post staged scatter (the child notes of
`sort-f3-before1.tsv` and `sort-f3-after1.tsv`).

| keys | block | lo 0 uniform before | after | lo 28 Spinel-like before | after |
|---|---|---|---|---|---|
| 2¹⁶ | 2048 | 0.438 | 0.441 | 0.275 | 0.283 |
| 2¹⁸ | 2048 | 0.832 | 0.845 | 0.529 | 0.536 |
| 2²⁰ | 2048 | 2.83 | 2.21 | 1.76 | 1.38 |
| 2²² | 2048 | 9.83 | 7.53 | 6.10 | 4.69 |
| 2²⁴ | 2048 | 40.4 | 31.6 | 23.6 | 18.0 |
| 2²⁰ | 1024 | 2.46 | 2.48 | 1.54 | 1.55 |
| 2²² | 1024 | 9.01 | 9.17 | 5.61 | 5.73 |
| 2²⁴ | 1024 | 39.3 | 43.0 | 21.7 | 22.7 |

(2²² and 2²⁴ from the look-back runs, the rest from the first pair.)

- At blocks of 2048 the sort of 2²⁰ to 2²⁴ keys takes 0.76 to 0.78 of
  the time it took. Against the same order unstaged
  (`lookback_post_first`: 2.01 and 1.23 at 2²⁰, 7.09 and 4.35 at 2²²,
  32.3 and 16.9 at 2²⁴) it is now 2% faster to 12% slower, where it was
  25% to 44% slower in the before runs.
- At blocks of 1024 the same sharing made it slower: 1% at 2²⁰, 2% at
  2²², and 9% and 5% at 2²⁴. Less threadgroup memory was faster at one
  block size and slower at the other, so what governs the speed is not
  a single size threshold; what does was not established.
- At blocks of 2048, at 2¹⁶ and 2¹⁸, the differences are 1% to 3%.

**The look-back kernel's diagnostic counters (D5).** The measured
look-back scatter adds its counters (blocks visited, fallbacks started
and completed, mismatches, insertions, words found posted) to device
memory once per block-pass. A scratch build with those adds removed
(not kept) was run against the kernel as it is, alternately, four
times each, with a pause before each run (`sort-f3-counters-with1.tsv`
to `-with4.tsv`, `sort-f3-counters-without1.tsv` to `-without4.tsv`;
load average 2.2 to 4.9). The four ratios of each row agree within 2%,
except at blocks of 2048 in rank then post, where they spread by up to
7%. Time without the counters over time with them (for each row the
median of its four ratios; the range over 2²⁰, 2²² and 2²⁴ keys and
both configurations):

| path | block | without / with |
|---|---|---|
| look-back, rank then post | 256 | 0.77 to 0.80 |
| look-back, rank then post | 2048 | 1.09 to 1.26 |
| look-back, count, post, rank, staged | 256 | 0.89 to 0.91 |
| look-back, count, post, rank, staged | 2048 | 0.96 to 1.02 |

- The difference is outside the noise, and of both signs: removing the
  adds makes the sort a fifth faster at blocks of 256, where there are
  eight times as many block-passes, and 9% to 26% slower at blocks of
  2048 in rank then post. Why removing work makes that kernel slower
  was not established.
- The counters were kept in the measured kernel, unchanged, so every
  figure in this report is of the kernel with them.

Not established: why the GPU slowed during long or back-to-back runs
(no thermal warning was recorded); the cause of the 3% at 2²² for the
first version; why threadgroup memory size moves speed in opposite
directions at blocks of 1024 and 2048; and anything on another GPU.
