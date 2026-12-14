# sort-3: the count read on the GPU (`sort_indirect`)

## Goal

Add the indirect form of design/004 to the Metal sorter: the key count
is a `u32` in a GPU buffer at a byte offset, read on the GPU when the
command buffer runs, never on the CPU. After this step the Metal sorter
passes the whole suite, indirect cases included.

Read `spinext/steps/sort-rules.md` (all rules; rule 10 applies),
`design/004-spinext-sort.md` ("Interface", "Algorithm", "Protecting
the machine"), and the crate as sort-2 left it at `fbde30e`
(`src/metal.rs`, `src/sort.metal`, `tests/metal.rs`, and in
`src/lib.rs` `check_indirect`, `read_count`, `clamp_count`).

## What to build

1. **`MetalSorter::sort_indirect(command_buffer, a, b, count_buffer,
   count_offset, lo)`**: checks its arguments with `check_indirect`
   before encoding anything, encodes the whole sort, returns the result
   buffer (known on the CPU from `lo`), and does not commit. `a` and `b`
   hold at least the sorter's maximum count.
2. **A setup kernel** that runs first: reads the `u32` at
   `count_offset`, clamps it to the sorter's maximum as `clamp_count`
   does, and writes what the later dispatches need into the sorter's
   own buffers: the clamped count, the block count, the scan's chunk
   count, and the arguments for each later dispatch. Later dispatches
   take their sizes from that buffer (Metal's indirect compute
   dispatch) and their per-pass parameters that depend on the count
   from a buffer the setup kernel wrote. The pass list (shift and
   width per pass) does not depend on the count and stays on the CPU.
   Check in Apple's documentation, not from memory: the indirect
   dispatch call and the layout of its arguments, whether a dispatch
   of zero threadgroups is allowed (a count of zero must sort nothing
   and write nothing, with no validation message), and the alignment
   required of `count_offset`. Say in your reply where you read each.
3. **No CPU read of the count anywhere on the indirect path**, in the
   sorter or in the suite adapter. The adapter copies the suite's
   `count_source` bytes into a shared buffer and passes it on. Remove
   the adapter's `has_indirect` override so the suite runs its
   indirect cases, and delete nothing from the suite.
4. **The direct form keeps working and keeps its checks.** Whether the
   two forms share kernels (the direct form writing the same parameter
   buffer from the CPU) or not is your choice; say which and why. The
   per-kernel tests and `tests/no_indirect.rs` must pass unchanged
   unless a signature they call changed, in which case change only the
   call.
5. **Kernel requirements as in sort-2**: every loop bounded before it
   starts, no atomics, no thread waits on another, nothing read or
   written past the clamped count in `A` or `B`. In addition: a count
   in the buffer larger than the maximum, up to `u32::MAX`, must not
   cause any read or write past the maximum, and arithmetic on it must
   not overflow before the clamp.
6. **Tests**, all in child processes with timeouts and validation as
   in sort-2:
   - the setup kernel alone: for counts 0, 1, a block size minus one,
     a block size, a block size plus one, the maximum, the maximum
     plus one and `u32::MAX`, at two block sizes and a nonzero
     `count_offset`, the buffer it writes equals what the CPU computes;
   - the suite at two block sizes with `SPINEXT_REQUIRE_METAL=1`: the
     only skips are sizes above the sorter's maximum;
   - a test that the bytes of the count buffer are unchanged by a sort;
   - one test where the count buffer is written by an earlier GPU
     dispatch in the same command buffer (a small kernel of the test's
     own that stores a number), which is the use Spinext has for this
     form. The sort must use the number that dispatch wrote.
7. Update the README.

Machine protection is as in sort-2: commit `wip sort-3: before the
first run of <kernel>` before a new kernel first runs (the one
exception to rule 3), start with a few keys, and **stop and report if
a GPU test times out twice on the same kernel**.

One thing learned in checking sort-2, for your mutation tests: masking
the top digit with 255 instead of its own width changes nothing,
because the shift already leaves only the digit's bits. That is an
equivalent mutant, not a gap.

## May change

`spinext/crates/spinext-sort/**` and `Cargo.lock`.

## Must pass

On Rust 1.100.1, from the worktree root:

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- the GPU tests three times in a row with the same result
- `git --no-pager diff --no-ext-diff fbde30e -- spinext/crates/spinext-sort/tests/faulty.rs spinext/crates/spinext-sort/tests/cpu_sorters.rs spinext/crates/spinext-sort/tests/arithmetic.rs`
  prints nothing
- no em-dash or Unicode ellipsis in the crate

In your reply also give: for each new test, a mutation of the kernel
or sorter you made that it caught (exact edit, test, first line of the
failure); the Apple documentation facts and where you read them; how
many `wip` commits; every new `unsafe` block's reason; any validation
message seen at any point.
