# sort-f3: review fixes, performance and the report (round 1)

Read `spinext/steps/sort-rules.md` (binding), then in the ledger
`/Users/josh/code/shapeland/private/reviews/spinext-sort/ledger.md` the
items D2, D3, D5 and C11 to C14: sites, evidence, options, tests, and a
`Decision:` line naming the option taken (option 1 for D2, D3 and D5).
The ledger cites commit `327e8d3`; steps sort-f1 and sort-f2 have
since changed comments, argument checks and tests, so line numbers
have moved. Do not read anything else in that review directory. Then
read `spinext/reports/sort.md` (its method section and the sections
the four C items name) and `examples/measure.rs`.

## What to do, in this order

1. **Baseline.** Before changing anything, one measurement run of the
   rows the later steps change (the first version and the ranking path
   at blocks of 256 and 1024; staged look-back, both post orders, at
   blocks of 1024 and 2048; plain look-back at 256 and 2048), at 2¹⁶,
   2¹⁸, 2²⁰, 2²² and 2²⁴, lo 0 uniform and lo 28 Spinel-like keys.
   State the machine's load.
2. **D2:** the scan's rows per chunk chosen from the block count at
   run time, carried in `Sizes` and in the control words the setup
   kernel writes; the stale comment; `setup_case()`'s expected layout
   extended, every existing check kept; the test case and the mutation
   the item names. This changes kernels: make a commit whose message
   starts `wip sort-f3:` before the first GPU run of each changed
   kernel.
3. **D3:** `early` and `first` share threadgroup memory in the
   count-post-rank order, with the comment on why that is safe; the
   mutation the item names. A `wip sort-f3:` commit before its first
   run.
4. **D5:** measure once what the diagnostic counter updates cost, in a
   scratch copy of the kernel, as the option says; then the comment
   and README sentence, or option 2 if the difference is outside
   noise (say which, with the figures).
5. **Re-measure** the same rows as the baseline, twice, and say which
   run you report and why. Write the data and tables to
   `/private/tmp/claude-501/s/206079216828/scratchpad/sort-f3/` and
   say where; the main session copies them into
   `spinext/reports/sort-data/`.
6. **The report.** Add a section to `spinext/reports/sort.md`, "After
   the review: the scan and the staged kernel's memory", with before
   and after for D2 and D3 and D5's figures; and correct the four
   statements C11 to C14 name where they stand, to what the data
   supports. Change no other figure or sentence. Every number you
   write comes from a data file you name; findings only, as the
   report's opening says.

## Constraints

- Every loop in a kernel has a bound fixed before it starts, and D2's
  run-time chunk size has a stated maximum the kernel enforces. Nothing
  is read or written at or after the count.
- The sort's results do not change: the suite and every existing test
  pass with their content unchanged (apart from `setup_case()`'s added
  word).
- If a test times out twice on the same kernel, stop and report. Do
  not raise a timeout. No size may use more than a quarter of the
  device's recommended working set.
- You are alone on the machine and the GPU. Run one GPU command at a
  time.

## May change

`spinext/crates/spinext-sort/src/**` (not `suite.rs`),
`spinext/crates/spinext-sort/tests/metal.rs`,
`spinext/crates/spinext-sort/examples/measure.rs`,
`spinext/crates/spinext-sort/README.md`,
`spinext/reports/sort.md` (as item 6 says). Not sort-1's tests, not
`design/`, not existing data files.

## Must pass

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort` (debug; in the
  background, once, after everything else passes)
- D2's and D3's mutations, each with the test that failed, restored
  byte for byte

## Reply (at most 400 words)

Whole-sort medians before and after at 2¹⁶, 2¹⁸, 2²⁰ and 2²⁴ for the
first version and the ranking path (D2) and for staged look-back at
2048 (D3), lo 0 uniform and lo 28 Spinel-like; the chunk-size rule you
chose and its bounds; any size where D2 made things slower; D5's
figures and what you did; the four report corrections in one line
each; Must pass results; machine load; anything not established;
`Friction:` lines.
