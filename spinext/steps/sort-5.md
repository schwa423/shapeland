# sort-5: in-block ranking by the threadgroup (second version, step 1)

design/004 "Second version", first step. Read
`spinext/steps/sort-rules.md` (binding), `design/004-spinext-sort.md`
whole, `spinext/reports/sort.md`, and in the two findings docs
(`research/radix-sort-fuchsia.md`, `research/radix-sort-survey.md`)
everything on ranking keys within a block or tile. The clean-room bar
stands: you read no sort implementation, anywhere.

## Why

sort-4's table: a copy with the sort's thread layout (one thread walks
a block of keys) runs at about a sixth of a copy with one thread per
key, and the sort reaches a fifth to a half of that. The scatter stage
takes 70 to 87% of the time. So the first thing to change is who ranks
a block's keys: the whole threadgroup, not one thread.

## What to build

1. **A second scatter path, selectable, beside the first.** One
   threadgroup owns one block. Its threads together compute, for every
   key of the block, the key's stable rank among the block's keys with
   the same digit, and write the key to
   `table[block][digit] + rank`, the same destination the first
   version computes. Count and scan are unchanged, so the table means
   what it means today. The first version stays in the crate,
   selectable, and stays the default until the measurements say
   otherwise.
2. **You choose the ranking scheme,** from the notes and from what
   Metal on this GPU family offers. State the scheme in prose in the
   crate's README before you write the kernel, with the reason it is
   stable. Limits to respect: at most 1024 threads and 32 KB of
   threadgroup memory per threadgroup; no 64-bit atomics; no wait on
   another threadgroup, ever; every loop has a bound fixed before it
   starts; barriers only inside one threadgroup. Whether Metal's
   SIMD-group functions (ballot, prefix sums, shuffles) exist and do
   what you expect is something to establish from Apple's pages and
   from a kernel test against the CPU model, not to assume. If the
   notes do not give you enough to design a stable ranking, stop and
   say what is missing.
3. **Block size.** The block is what one threadgroup ranks, and it must
   stay the count kernel's block. Support at least two sizes (for
   example 256 and 1024 keys) so the measurements can compare them.
4. **Both forms.** The count known on the CPU and the count read on
   the GPU (`sort` and `sort_indirect`) both get the new path.
5. **A CPU model of the ranking** in `src/model.rs`, and a kernel test
   that compares the kernel's ranks, or its scattered output for one
   pass, with the model on adversarial blocks: all keys equal, all
   digits distinct, two digits alternating, a partial last block, a
   block with one key.
6. **The suite, unchanged, passes for the new path** in both forms.
   `src/suite.rs` and the protected tests do not change.
7. **Measurements.** Extend `examples/measure.rs` so one run measures
   both paths at the same sizes, keys and `lo` values, and the table
   shows them side by side with the same bounds, plus the share of
   time per stage for each. Run it once to see that it works. Do not
   write conclusions into `spinext/reports/sort.md`: the main session
   reruns on a quiet machine and updates the report. Give your own
   run's headline in your reply, marked as taken on a busy machine.

8. **Per-pass GPU timestamps.** Read `research/metal-profiling.md`
   (items on counter sample buffers). Give each stage of each pass its
   own compute pass with a counter sample buffer attached, all in one
   command buffer, and report per-stage times from those samples
   beside the existing separate-command-buffer stage times, so the
   table shows whether the two agree. First print what the device
   supports (counter sets and sampling points) and check that the
   samples are not zero: the note cites a report of zeros on an M1. If
   the device does not support it or the samples are unusable, say so
   in the table's notes and keep the existing method. How ticks
   convert to seconds is to be established (the note marks it as
   recalled), by comparing a pass's sampled duration with its command
   buffer's `GPUStartTime` to `GPUEndTime`.
9. **Timing does not need an idle machine at large sizes.** Reruns
   without builds running agreed with the first run within 3.4% at
   2²⁴ keys (`spinext/reports/sort.md`, "Rerun without builds
   running"). Record `uptime` and `pmset -g therm` with each run as
   the program does today.

## Safety rules for GPU work (as in sort-2 and sort-3)

Every GPU test runs in a child process with a timeout, with API and
shader validation on. Make a `wip sort-5:` commit before the first run
of each new kernel. If a test times out twice on the same kernel, stop
and report. No size may use more than a quarter of the device's
recommended working set.

## May change

`spinext/crates/spinext-sort/**` except `src/suite.rs`,
`tests/faulty.rs`, `tests/cpu_sorters.rs`, `tests/arithmetic.rs`;
`Cargo.lock` only if a feature of an already approved crate is needed
(say which). No new dependency.

## Must pass

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort`
- the measurement program runs to the end for both paths
- for each new test, a mutation of the kernel or model that fails it,
  restored byte for byte

Reply with: the ranking scheme and why it is stable; what you
established about Metal's SIMD-group functions and how; files changed;
tests and their mutations; every `unsafe` block added; the busy-machine
headline for both paths; anything you stopped on or could not verify.
