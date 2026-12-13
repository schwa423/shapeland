# sort-7: one more round from our own ideas (second version, step 3)

Read `spinext/steps/sort-rules.md` (binding), `design/004-spinext-sort.md`,
`spinext/reports/sort.md` (the last two sections above all: the ranking
scatter and look-back with Decoupled Fallback), the crate's README, and
`src/{sort.metal,lookback.metal,metal.rs,model.rs}`. The clean-room bar
stands: you read no sort or scan implementation, anywhere, and not the
paper's artifact.

## Why

Measured at 2²⁴ keys (one busy-machine run each):

- **Ranking path:** its count stage is 44% to 69% of the time. That
  kernel (`sort_count`) is the first version's: one thread walks a
  whole block. The look-back path's histogram kernel reads all the
  keys once and builds eight passes' totals in about 1 ms, with a
  threadgroup per tile.
- **Look-back path:** 1.01 to 1.49 times the ranking path's speed at
  blocks of 1024, 0.42 to 0.58 at 256. Each block-pass visits 7 to 9
  earlier blocks (256 words each) and 24% to 39% start a fallback, so
  status words and fallback reads cost about 13 bytes per key per pass
  at blocks of 1024 and about 50 at 256, beside the keys' 16.
- At 2¹⁶ to 2²⁰ keys the look-back path is 2.7 to 7.1 times faster
  than the ranking path, which issues three dispatches a pass.

Josh asked for one more round from our own ideas before a researcher
reads other implementations, and asked in particular whether the
dispatch or the kernel can be changed so a block more often finds the
block before it already posted.

## What to build and measure

Three experiments. Each is selectable beside the paths that exist;
the three existing paths and the default stay as they are and keep
passing every test. Each new variant passes the whole suite in both
forms (count on the CPU, count read on the GPU) at every block size it
supports, and the look-back variants pass design/004's four tests
(forced fallback, withheld posts, delayed blocks, repetitions).

1. **A threadgroup count for the ranking path.** A count kernel with a
   threadgroup per block (or per several blocks) that writes the same
   per-block table `sort_count` writes, using the techniques the crate
   already has (SIMD-group ballots, or threadgroup-local atomic counts
   as `lb_histogram` uses), no atomics on device memory. Selectable
   with the ranking scatter. Measure the count stage and the whole
   sort against the ranking path as it is.
2. **Larger blocks for the look-back path.** Today a block is at most
   `LB_MAX_ROUNDS` (4) keys per thread. Let a threadgroup handle 2048,
   4096 and 8192 keys (more rounds, with the running counts carried
   inside the threadgroup from round to round), so one post, one walk
   and one zeroing serve more keys. Say what bounds the block size
   (thread-local storage for keys and ranks, 16-bit counts, rank
   memory) and what you chose. Measure 1024, 2048, 4096 and 8192, with
   the counters.
3. **Post earlier, walk later.** Today a block ranks its keys, posts
   its counts, walks back at once, then writes. Build a variant where
   a block first counts its digits as cheaply as it can and posts
   them, then does the ranking, then walks back, then writes: the
   blocks before it get the time of the ranking to post. Measure the
   fallback share, the visits, and the time, against today's order at
   the same block sizes. Report what the extra count costs.

Then, from the data and without building more: say whether any other
change to how blocks are handed out or ordered would raise the chance
that an earlier block has posted, and why or why not (tickets already
hand blocks out in start order). Findings and reasoning only.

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

## Safety rules for GPU work

As sort-6: every GPU test runs in a child process with a timeout, with
API and shader validation on. Make a `wip sort-7:` commit before the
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

Reply with: what each experiment built and what bounds it; files
changed; every `unsafe` block added; tests and their mutations; for
each of 2¹⁶, 2¹⁸, 2²⁰ and 2²⁴ keys (lo 0 uniform and lo 28
Spinel-like) one table of whole-sort medians for every path and
variant; the count stage old against new; for the look-back variants
the fallback share, visits and status bytes per key at each block
size, and for experiment 3 the same before and after; your reasoning
on block hand-out; anything you stopped on, any timeout, and anything
you could not verify. Report findings only; do not recommend what to
build next.
