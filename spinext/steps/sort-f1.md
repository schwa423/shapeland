# sort-f1: review fixes, code and documentation (round 1)

Read `spinext/steps/sort-rules.md` (binding), then in the ledger
`/Users/josh/code/shapeland/private/reviews/spinext-sort/ledger.md` the
items named below: each has its sites, evidence, recommendation and
options, and a `Decision:` line that says what was chosen. The ledger's
citations are to commit `327e8d3`; the crate has not changed since. Do
not read anything else in that review directory.

## Items

Do what each item's recommendation (or the option its `Decision:` line
names) says, and nothing more.

- **D1, code and documentation only:** `SortError::SameBuffer`, checked
  in every entry point the item lists before anything is encoded; its
  place in the documented check order; the doc comments and README on
  what the caller's buffers must be (two different buffers; hazard
  tracking as the item says). Write no test for it: another agent
  writes the test afterwards.
- **D4:** a look-back sorter does not allocate the first version's
  table and scan buffers at full size; the measurement program's buffer
  budget follows.
- **C1, C2, C3, C4, C5, C6, C7, C8, C10.**
- **C9, in part:** the timings, the shared-GPU rule and the wording
  that describes the crate as of an early step. Leave the inventory of
  public items as it is (a later step rewrites it once).
- **D6, D8, D9, E1, E2: option 1's documentation only.** For each, the
  sentences option 1 asks for now (which combinations each constructor
  refuses; how much slower the default path is and where the report
  says which is fastest; why command buffers must retain references).
  Change no signature, no type, no default and no error variant for
  these five.

Not yours: B1 to B5, C11 to C15, D2, D3, D5, D7, F1, and the test for D1.

## Constraints

- No kernel's algorithm changes. C6 changes one dispatch's width; D4
  changes what is allocated, never what a kernel that runs reads or
  writes. If D4 would bind a stand-in buffer to a kernel that can run,
  stop and say so.
- Every existing test passes unchanged. If a test file must change for
  `SortError`'s new variant to compile (an exhaustive match), make only
  that change and report it.
- GPU safety as `sort-rules.md` rule 10 and design/004 "Protecting the
  machine". No new kernel is added in this step, so no wip commit is
  needed; do not commit.

## May change

`spinext/crates/spinext-sort/src/**` (not `suite.rs`),
`spinext/crates/spinext-sort/README.md`,
`spinext/crates/spinext-sort/Cargo.toml` (the description line, C9),
`spinext/crates/spinext-sort/examples/measure.rs` (D4's budget only).
Not `tests/` (but see the exhaustive-match exception), not the reports,
not `design/`.

## Must pass

- `cargo fmt --all --check`
- `cargo clippy -p spinext-sort --all-targets -- -D warnings`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort --release`
- `SPINEXT_REQUIRE_METAL=1 cargo test -p spinext-sort` (debug, shader
  validation on; about 40 minutes: run it in the background, once,
  after everything else passes)
- `cargo run --release -p spinext-sort --example measure -- run` at a
  small size for a look-back configuration and a first-version one,
  after D4 (say what you ran)
- a mutation for D1's check (remove it; show with a scratch test or
  example that you delete afterwards that the same-buffer call then
  returns `Ok`), restored byte for byte

## Reply (at most 350 words)

Per item, one line; the Must pass results; the memory a look-back
sorter no longer allocates at a maximum of 2^24 with blocks of 256
(D4); anything left undone and why; `Friction:` lines.
