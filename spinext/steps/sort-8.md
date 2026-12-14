# sort-8: staged write-out (second version, step 4, the last before review)

Read `spinext/steps/sort-rules.md` (binding), `design/004-spinext-sort.md`,
`research/radix-sort-gridwise.md` (sections "D1", "D3" and item 1 of
"What we could adopt"; it is prose written for builders), the last
section of `spinext/reports/sort.md`, the crate's README, and
`src/{sort.metal,lookback.metal,metal.rs,model.rs}`. The clean-room bar
stands: you read no sort or scan implementation, anywhere, and not the
paper's artifact. The research note is all you have of other people's
sorts; if you need more than it gives, stop and say what is missing.

## Why

At 2²⁴ uniform keys a look-back pass at blocks of 2048 takes about
3.9 ms. Our bounds put a plain copy of the same bytes at 0.70 ms and a
scatter into 256 streams at 2.54 ms. After the walk, each thread writes
its own keys straight to their final positions, so the 32 lanes of one
store instruction write to about 30 different places. The note's
largest suspected cost (D1) is this write pattern: a sort that first
places a block's keys at their sorted positions inside threadgroup
memory, then writes them out in that local order, has neighbouring
threads writing neighbouring addresses.

## What to build and measure, in this order

1. **A bound for the staged pattern.** A bound kernel beside the
   existing ones that writes N keys as, per block of B keys, 256 runs
   whose keys are written by consecutive lanes in local order (the
   pattern a staged scatter produces), with no ranking and no status
   traffic. Measure it at B = 1024 and 2048 beside the copy bound and
   the 256-stream bound. Report this table before deciding anything;
   if the staged bound is not clearly below the 256-stream bound, say
   so plainly, and still build item 2 so the sort itself is measured.
2. **Staged write-out in the look-back scatter.** An option, selectable
   beside every existing path and not the default: the block's keys are
   placed in threadgroup memory at their local sorted positions (a
   key's local position is its stable rank within the block), then
   written out in local order, each digit's run going to that digit's
   global start. State what bounds the block size (threadgroup memory
   is 8 bytes a key on top of what the kernel already uses; give the
   numbers) and support every block size that fits. With the option
   off, the shader source the driver sees must be byte for byte what it
   is now, as the earlier options do it.
3. **The same in the ranking scatter,** if its kernel writes from
   registers in the same way and the change is as contained. If it is
   not contained, do not start it; say why.

Both post orders (rank then post; count, post, rank) must work with the
staged option. Stability must hold: say in a comment why it does.

## Tests

The existing suite, model comparisons and design/004's four look-back
tests (forced fallback, withheld, delayed, repetitions) run for each
staged variant at each block size it supports, including a block count
that spans several threadgroups with a remainder and a last block
shorter than a SIMD-group. Existing tests keep their content. One
mutation per new kernel or option, output read, restored byte for byte
(`cmp`), reported with the test that failed.

## Measurement

Extend `examples/measure.rs` so one run gives, at the same sizes, keys
and `lo` as today: the three existing paths, the ranking path with the
new count, and the look-back variants at each block size, with stage
times (separate command buffers and timestamps, as today) and the
look-back counters. Keep the existing tables' output for existing
rows; add tables after them. Write the data to the scratchpad and say
where; the main session copies it into the report. State the machine's
load. Small sizes matter as much as 2²⁴: Spinext frames sort about
2¹⁶ to 2²⁰ keys, so report 2¹⁶, 2¹⁸, 2²⁰ and 2²⁴ in the reply.

For this step add: the staged bound (item 1) beside the existing
bounds, and each staged variant beside its unstaged twin at the same
block size and post order, so every staged row has the row it is to be
compared with. Run the measurement twice and say which run you report
and why. The debug-build GPU tests already take about 27 minutes: keep
new cases to what the lists above need, and say how long both builds
take now.

Reply with, besides what `sort-rules.md` asks: the bound table; staged
against unstaged whole-sort medians at 2¹⁶, 2¹⁸, 2²⁰ and 2²⁴ for lo 0
uniform and lo 28 Spinel-like keys; the per-pass time at 2²⁴; the
look-back counters for the staged rows; what bounds the block size;
and anything you could not establish.

## Safety rules for GPU work

As sort-6: every GPU test runs in a child process with a timeout, with
API and shader validation on. Make a `wip sort-8:` commit before the
first run of each new kernel. If a test times out twice on the same
kernel, stop and report: do not raise the timeout, and do not "fix" a
lock-up by adding waiting. Every loop in a kernel has a bound known
before it starts. No size may use more than a quarter of the device's
recommended working set. Do not repeat sort-6's mutation that removes
the clamp on the indirect key count (it makes an enormous dispatch);
if a mutation run does not end within its test's timeout, kill only
the test processes you started and say so.

## May change

`spinext/crates/spinext-sort/src/**` (not `suite.rs`),
`spinext/crates/spinext-sort/tests/metal.rs` and new test files,
`spinext/crates/spinext-sort/examples/measure.rs`,
`spinext/crates/spinext-sort/README.md`. Not the protected test files,
not `suite.rs`, not the reports, not `design/`.

## Must pass

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort`
- the measurement program runs to the end for every path
- for each new kernel or variant, a mutation that a test catches,
  restored byte for byte (read the test output before recording it)
