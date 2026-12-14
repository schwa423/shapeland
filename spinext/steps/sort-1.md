# sort-1: the crate, the reference, and the test suite

## Goal

Create `spinext/crates/spinext-sort` with everything that needs no GPU:
the parts of the interface that are plain arithmetic, the CPU oracle,
and the test suite that later steps run against the Metal sort. The
suite is shown to work here by running it against the reference
(must pass) and against deliberately faulty sorts (each must fail,
naming its fault). No Metal code and no `objc2` dependency in this
step: the crate must build and test on Linux as well as macOS.

Read `design/004-spinext-sort.md` whole, then the "Testing plan"
section again. Names are yours to settle within what it says.

## What to build

1. **Arithmetic the callers and kernels share.** The pass count for a
   lowest sorted bit `lo` (`P = ceil((64 - lo) / 8)`), the width of
   each pass's digit, which buffer holds the result (`A` when `P` is
   even, `B` when odd), the count limit (2^28) and the checks on
   arguments (`lo` in 0 to 63, count within the sorter's maximum).
   Invalid arguments are errors a caller can match on, not panics.
2. **`sort_reference`**: `keys.sort_by_key(|k| k >> lo)`, the oracle.
3. **The seam the suite tests through.** A trait (or equivalent) for
   "a sorter under test" that the Metal sorter will implement in
   sort-2 and CPU sorters implement here. It must let the suite:
   - give two buffers that are longer than `count`, so guard keys sit
     after `count` in both;
   - ask for a direct sort (count known) and an indirect sort (the
     count comes from a value the sorter reads as the GPU would, with
     a separate maximum count given by the caller);
   - learn the sorter's block size and maximum count, to pick sizes;
   - be told which buffer holds the result and read both back.
4. **The suite**, as a public module of the crate so that sort-2's
   tests and sort-4's measurement can call it. It covers every bullet
   of the design's testing plan except the measurement: sizes, bit
   ranges, key distributions (all seeded, from a small generator of
   your own, since the crate has no dependencies), stability, guard
   keys, reuse, and the indirect cases (zero, ordinary, and a count
   above the maximum, which must sort exactly the maximum). Each
   check has a name. A failure reports the check's name, the case
   (size, `lo`, distribution, seed) and the first differing index with
   both values. The suite returns its failures as data; it does not
   panic on the first one. Cap the failures kept per check, and report
   how many were dropped.
   Sizes are chosen from the sorter's block size: 0, 1, 2; one below,
   at and one above one block; the same around several blocks; and
   2^20. A sorter may declare a smaller maximum; sizes above it are
   skipped, and the suite says how many cases it skipped and why.
5. **A CPU reference sorter** implementing the seam with
   `sort_reference`, which the suite must pass in full.
6. **A CPU model of the algorithm**: count, scan and scatter over
   blocks, pass by pass, alternating buffers, exactly as the design's
   "Algorithm" section describes, with the block size a parameter. It
   is the executable statement of what the kernels will do, and the
   suite must pass it at block sizes of at least 1, 7, 256 and 1024.
7. **Faulty sorters**, each a small change to the model or the
   reference, each with a test asserting the suite fails it and that
   the failures include the check named for that fault:
   - unstable (ties come out in another order);
   - compares bits below `lo`;
   - drops the last partial block;
   - reports the wrong result buffer;
   - writes past `count` (a guard key changes), in each buffer;
   - an indirect sort that does not clamp a count above the maximum;
   - an indirect sort that ignores the count it read;
   - a sorter whose second use differs from its first (state left
     over from an earlier sort);
   - a top digit handled as if it were 8 bits wide when it is
     narrower (use a `lo` where that changes the result; if no
     self-consistent fault of this kind changes any output, say so in
     your reply and leave it out).
   Where a fault is caught by more than one check, the test names the
   one it must be caught by. A fault that trips the per-check cap must
   not hide another check's failures.
8. **Unit tests** for item 1: every `lo` from 0 to 63 against the
   formulas written out independently in the test, and each argument
   error.
9. **A crate README** of a page or less: what the crate is, what
   exists after this step, how to run the suite.

## May change

`spinext/crates/spinext-sort/**` and `Cargo.lock`. Nothing else: the
workspace's `members` glob already picks the crate up.

## Must pass

On Rust 1.100.1, from the worktree root:

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `cargo test -p spinext-sort`
- `cargo test -p spinext-sort --release`
- `cargo build -p spinext-sort --target-dir target` produces no
  warning
- `grep -rn "objc2\|metal" spinext/crates/spinext-sort/Cargo.toml`
  prints nothing
- no em-dash or Unicode ellipsis in the crate

In your reply, list for each faulty sorter the check that catches it,
and say how long the debug test run takes.
