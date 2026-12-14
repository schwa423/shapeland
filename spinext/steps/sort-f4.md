# sort-f4: review fixes, round 2 (tests and wording)

Read `spinext/steps/sort-rules.md` (binding), then in the ledger
`/Users/josh/code/shapeland/private/reviews/spinext-sort/ledger.md` the
items B6 to B13 and C16 to C21: each has its sites, evidence,
recommendation, the mutation that must fail afterwards, and a
`Decision:` line. The ledger cites commit `4bd2f35`, which is the
crate as it is now. Do not read anything else in that review
directory.

## Items

- **Tests: B6, B7, B8, B9, B10, B11, B12.** Add what each item's
  recommendation names. B8's case (a maximum of 257 blocks, a sort of
  256) must run under shader validation, so it belongs with the tests
  that run in a debug build; say where you put it.
- **B13:** the recommended default: say at the site what the test
  depends on. No new fault.
- **Wording and small fixes: C16, C17** (the report: correct the two
  statements where they stand, from the data files the section names;
  change no other figure), **C18** (README), **C19** (doc), **C20**
  (the measurement program's two ignored options), **C21** (reword the
  comment; no code change).

## Constraints

- You write tests and wording. The only non-test code that may change
  is what C19 and C20 name, and, for B9, a test-variant hook
  (`#ifdef LB_TEST`) if the item says the inclusive site cannot be
  reached without one. The production kernels are unchanged: with the
  `LB_TEST` sections removed, `lookback.metal` is byte-identical before
  and after (`unifdef -ULB_TEST` on both; show it), and `sort.metal`
  does not change.
- No existing test, suite case or assertion is weakened, skipped or
  deleted. `src/suite.rs`, `tests/arithmetic.rs`,
  `tests/cpu_sorters.rs`, `tests/faulty.rs` do not change.
- A new GPU test follows the existing ones: a child process, a
  timeout, validation on in debug, one at a time. If you change the
  test variant of a kernel, make a commit whose message starts
  `wip sort-f4:` before its first GPU run; nothing else is committed.
  If a test times out twice on the same kernel, stop and report.
- For every test you add, make the mutation its ledger item names,
  read the output, see the named test fail, restore byte for byte
  (`cmp`), and write a "Mutation checked" sentence naming exactly the
  mutation made (one site at a time for B9). B8's mutation produces an
  out-of-bounds store: run it only in a debug build, where shader
  validation stops it, and only on the one named test.

## May change

`spinext/crates/spinext-sort/tests/metal.rs`,
`tests/lookback_model.rs`, new test files, `src/metal.rs` (unit tests,
C19's doc), `src/model.rs` (C19's doc, unit tests),
`src/lookback.metal` (C21's comment; a test-variant hook for B9 if
needed), `examples/measure.rs` (C20), `README.md` (C18, a sentence per
new hook), `spinext/reports/sort.md` (C16, C17 only). Not `suite.rs`,
not sort-1's tests, not `sort.metal`, not `design/`, not data files.

## Must pass

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort` (debug; in the
  background, once, after everything else passes)
- each mutation above, with the failing test named

## Reply (at most 350 words)

Per item: what you added and the test that failed under its mutation.
How you showed the production kernel source is unchanged. Must pass
results. Anything left undone and why. `Friction:` lines.
