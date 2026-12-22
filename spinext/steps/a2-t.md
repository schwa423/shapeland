# a2-t: tests and skeletons for design/020 step a2 (the text page, glyph ids, `app-counts text`)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-020` (a0 `5e7dd9e`, a1 `49daff2`).
Design: `design/020-spinext-application-blocks.md` (Approved, D-98):
the Steps table's row a2; section 2's `app-counts text` part
(`quality.tsv`, the two criteria, `concat.tsv`); section 3 as far as
it defines the page (`spinext-testkit/src/textpage.rs`: `PageConfig`,
`Placement`, whatever it names, and `multiapp/text.rs`'s `Glyph::id`,
`prose` made `pub(crate)`), not its `text` blocks, which are a4 on;
sections 7 and 8 (a2's allotment of test time: 1.3 s under the
feature; `textpage` and its tests are always compiled, in the
testkit); the Testing plan's lines for a2. Read `spinext/steps/a1-t.md`
with its rulings for how a1 handled names the design leaves open,
and `spinext-timing/src/workloads/app_counts.rs` as built.

Write:
- Skeletons with the design's names and types: the `textpage` module
  in the testkit (always compiled), `Glyph::id`, and `app-counts
  text` in `workloads::app_counts` behind `app-blocks`, bodies
  `todo!()` or values that fail the tests for the right reason.
  Existing behaviour does not change: every existing test passes
  unedited (adding the `id` field must not change any existing
  golden, fixture or recording: if it would, stop and report).
- Tests, `#[ignore = "a2"]` where they cannot pass yet, for the row's
  Must pass and the Testing plan's a2 lines: `Glyph { 4 }` and `Line`
  pens equal `multiapp`'s `layout`; `Exact` against itself differs
  nowhere; the pen error is at most 1/(2P) px at P = 1, 2, 4; a
  joined fill's `raster_value` equals its parts' translated sum (the
  concatenation count's core) on a small hand-checkable page, with a
  case where two glyphs of a line overlap; the tables' columns in the
  design's order; glyph ids from the font equal the face's glyph
  indices and are 0 when synthetic; `app-counts text`'s bad arguments.
  Small surfaces and few ems in tests: the 4096 × 2048 page over
  sixteen ems is a recorded run for the builder, not a test.
- Each test should fail under a plausible wrong implementation; say
  which, per test. Check them against a reference of your own, then
  restore the skeletons.

Rulings carried over: code-level names the design does not give are
proposed by you in the report **before** you depend on them only if
they are more than obvious helpers; for plain helpers follow a1's
pattern (`*_COLUMNS` constants in the design's order, a row struct
with a field a column, `pub fn` entry points the command calls) and
mark each `READING`. Where a column's meaning is ambiguous, stop and
report.

No existing test, protected file, renderer crate, default set, check
script or corpus file changes; `Cargo.lock` unchanged; nothing
downloaded (the font is the corpus's Noto Sans, read through the
testkit as `multiapp` does).

## Must pass

`TIMING_DEFAULT=1 FEATURES=baselines,app-blocks TESTS="--lib"
spinext/scripts/check.sh fast OUT spinext-testkit spinext-timing` with
the environment the prompt gives: every stage 0 with the new tests
ignored; and with `IGNORED` set for the crates you touched (`--lib`),
the ignored tests fail at a skeleton or at their assertion, not from
a compile error. If the testkit's change could affect other crates'
tests (the `Glyph` struct is used by `multiapp`'s recordings), also
run `cargo test --offline --release -p spinext-testkit` whole and say
so.

## Report

Files; skeletons with lines; each test, what it pins and the wrong
implementation it catches; the check's status lines and totals;
seconds added (testkit, always compiled, and under the feature);
every `READING`; what you stopped on, if anything; what the builder
needs to know.
