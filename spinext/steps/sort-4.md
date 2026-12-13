# sort-4: the bound kernels and the measurement table

## Goal

Measure the first version of the sort on this machine (an M1) against
the bounds design/004 names, and commit the table. This step judges
nothing and tunes nothing: it produces numbers a reader can trust and
reproduce. Design/004's "Second version" is decided from this table,
by Josh, so say what the table does not show as plainly as what it
does.

Read `spinext/steps/sort-rules.md` (all rules; rule 10 applies),
`design/004-spinext-sort.md` ("Algorithm", "Second version",
"Protecting the machine", and "Measurement" in the testing plan, which
defines the table: follow it exactly), and the crate at `51e054d`.

## What to build

1. **The bound kernels** design/004's "Measurement" names (for example
   a plain copy of the keys, and a scatter with precomputed
   positions), each with the same bounded-loop and no-atomics rules as
   the sort's kernels, each tested for its output before it is timed.
2. **A measurement program** (an example or a binary in the crate,
   not a test): for each size, key distribution, `lo` and block size
   design/004 lists, it runs the sort and each bound in a child
   process with a timeout, takes GPU time from the command buffer's
   own start and end times (this needs the `objc2-core-foundation`
   feature of `objc2-metal`; that crate must already be in
   `Cargo.lock`, and if it is not, stop and say so), repeats each
   measurement and reports the median and the spread, and writes a
   data file and prints the table. The largest size is the one
   design/004 gives; do not go above it. Verify the sort's output
   against `sort_reference` once per configuration, outside the timed
   region, and fail if it differs.
3. **The table**, committed as `spinext/reports/sort-measurements.md`
   with the data file beside it and a script or the program itself
   able to reproduce every number from the data file: keys per second
   and bytes moved per second for the sort and for each bound, the
   ratio of the sort to each bound, and per-stage time (count, scan,
   scatter) if the command buffer's times allow it by encoding stages
   in separate command buffers (say how the split was measured and
   what that changes). State the machine, OS, toolchain, date, whether
   validation was on (it must be off for timed runs and on for the
   correctness runs), and what else was running if you can tell.
4. **One more correctness test** found missing when sort-3 was
   checked: an indirect sort whose blocks span more than one
   threadgroup with a partial last one (count such that
   `blocks > group width` and `blocks % group width != 0`), compared
   with `sort_reference`. Show that it fails when the setup kernel
   rounds the threadgroup count down.
5. A section of the report, "What this does not show": at least
   thermal state and run-to-run variation, that one machine was
   measured, that the bounds are this crate's own kernels and not an
   independent memory benchmark, and anything else you noticed.
   No recommendation about the second version: findings only.

## Protecting the machine

As in sort-2 and sort-3: child processes with timeouts; `wip sort-4:`
commit before a new kernel first runs; start small and grow the size
one step at a time, checking each size finishes well inside its
timeout before the next; **stop and report if a run times out twice**.
Timed runs at the largest size use a large share of GPU memory for a
moment: compute the buffer sizes first, and do not start a size whose
buffers exceed a quarter of the device's recommended working set
(read it from the device; say what it is).

## May change

`spinext/crates/spinext-sort/**`, `Cargo.lock`,
`spinext/reports/sort-measurements.md` and its data and script files
under `spinext/reports/sort-data/`.

## Must pass

On Rust 1.100.1, from the worktree root:

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort`
- the measurement program run twice: every median of the second run
  within the spread you report for the first, or the report says
  which are not
- every number in the report reproduced from the committed data file
  by the script or program, with the command given in the report
- the diff of `tests/faulty.rs`, `tests/cpu_sorters.rs`,
  `tests/arithmetic.rs` and `src/suite.rs` against `51e054d` prints
  nothing
- no em-dash or Unicode ellipsis in changed files

In your reply: the table's headline rows; the spread; anything that
timed out or was skipped and why; the working-set figure; new `unsafe`
blocks; and what a reader should not conclude from the table.
