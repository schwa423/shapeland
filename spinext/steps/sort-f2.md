# sort-f2: review fixes, tests (round 1)

Read `spinext/steps/sort-rules.md` (binding), then in the ledger
`/Users/josh/code/shapeland/private/reviews/spinext-sort/ledger.md` the
items B1 to B5 and D1: each has its sites, evidence, recommendation,
options, the mutation that must fail afterwards, and a `Decision:` line
naming the option taken. The ledger cites commit `327e8d3`; step
sort-f1 has since changed comments, added `SortError::SameBuffer` and
named the look-back counter words in `src/metal.rs` (ledger item C5),
so line numbers have moved. Do not read anything else in that review
directory.

You write tests. The code they test was written by other agents; where
a test needs a hook in the code, the ledger item says which, and you
add exactly that.

## Items

- **B1:** the delay is counted in the test variant of the look-back
  kernel, read out, and asserted by the delayed-blocks tests.
- **B2, option 1:** the kernel source assembly as a function with no
  device, and a test of its define lines.
- **B3, option 1:** suite runs and one-pass model comparisons for the
  two untested staged combinations; tests of the count refusal.
- **B4:** guard keys after the count in the look-back sort tests, both
  buffers, checked unchanged.
- **B5, option 1:** the fault that posts a count plus one, in the model
  and in the test variant of the kernel, and tests in which the
  mismatch counter must be above zero.
- **D1's test:** every entry point that checks for the same buffer as
  A and B returns `SortError::SameBuffer` and encodes nothing (the
  buffer's contents are unchanged after the command buffer completes).

## Constraints

- Hooks go in the test variant only (`LB_TEST`, the test-only options):
  the production kernels' source, as assembled for a sorter without
  faults or delays, must be byte-identical before and after this step.
  Show that with B2's function, or by another check you describe.
- No existing test, suite case or assertion is weakened, skipped or
  deleted. `src/suite.rs` and the tests of step sort-1
  (`tests/arithmetic.rs`, `tests/cpu_sorters.rs`, `tests/faulty.rs`)
  do not change.
- A new GPU test follows the existing ones: a child process, a
  timeout, validation on, one at a time.
- **Kernel hooks are new kernel code.** Before the first GPU run of a
  kernel you changed, make a commit whose message starts
  `wip sort-f2:` (this one kind of commit is allowed; nothing else is
  committed). Every loop keeps a bound fixed before it starts; B1's
  delay must stay the bounded busy loop it is. If a test times out
  twice on the same kernel, stop and report.
- For every test you add or strengthen, make the mutation its ledger
  item names, read the output, see the named test fail, restore byte
  for byte (`cmp`), and write a "Mutation checked" sentence in the
  test's doc comment. B1's mutation is switching the delay off; B5's
  is making the fallback not count a mismatch; D1's is removing the
  check in one entry point at a time.

## May change

`spinext/crates/spinext-sort/tests/metal.rs`,
`tests/lookback_model.rs`, new test files,
`src/lookback.metal` and `src/sort.metal` (test-variant code only),
`src/metal.rs` (the hooks' plumbing, B2's function, the counters
readout), `src/model.rs` (B5's fault flag),
`spinext/crates/spinext-sort/README.md` (a sentence per new hook).
Not `suite.rs`, not sort-1's tests, not the reports, not `design/`.

## Must pass

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort` (debug, shader
  validation on; about 40 minutes or more with the new tests: in the
  background, once, after everything else passes)
- each mutation above, with the failing test named

## Reply (at most 350 words)

Per item: the tests added, the hook if any, and the test that failed
under the mutation. How you showed the production kernel source is
unchanged. The Must pass results. Anything left undone and why.
`Friction:` lines.
