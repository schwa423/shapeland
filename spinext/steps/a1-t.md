# a1-t: tests and skeletons for design/020 step a1 (damage counts)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-020` (a0 is committed there). Design:
`design/020-spinext-application-blocks.md` (Approved, D-98): the Steps
table's row a1, section 1 (the `tile-copy` group, `app-counts`, the
feature `app-blocks`), section 2's damage part (`app-counts damage`:
its rows, `window_rects`, the `--s2` self-check, the rule "in time",
`tile-copy`), section 7 (what is committed) and section 8 (the test
cycle: unit tests in the module, no new test executable, a1's
allotment of test time). Read `research/app-damage-swapchain.md`
proposals 1, 3 and 5 for what the counts are for, and
`spinext/reports/s2-data/frames.tsv` for the recordings the self-check
is against.

Write:
- Skeletons, behind `#[cfg(feature = "app-blocks")]` as section 1
  says: the `app-counts` command with its `damage` subcommand, the
  `tile-copy` unit and group, `MultiApp::window_rects` in the testkit,
  each with the names and types the design gives and bodies of
  `todo!()` (or a value that makes the tests fail for the right
  reason). Where the design leaves a name or a type open that a test
  needs, stop and report it; do not invent an interface.
- Tests, marked `#[ignore = "a1"]` where they cannot pass yet: the
  Steps table's Must pass (hand-made frames whose own, inherited and
  leftover tile sets and keys are worked by hand in the test's
  comments; the table's columns and header; `window_rects` against the
  recordings' window geometry; the `tile-copy` rows and that the unit
  is in no default set and is refused without the feature), and
  whatever else of section 2's damage part can be pinned without a
  GPU. The `--s2` check over all 27 recordings is a recorded run for
  the builder, not a test.
- Each test should fail under a plausible wrong implementation; say
  which, per test.

No existing test, protected file, renderer crate, default set, check
script or corpus file changes. Test time added: within a1's allotment
in section 8.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-testkit spinext-timing` with
`FEATURES=baselines,app-blocks` and the environment the prompt gives:
every stage 0 with the new tests ignored where marked; and with
`IGNORED` set for the crates you touched, the ignored tests fail at a
skeleton or at their assertion, not from a compile error.

## Report

Files added or changed; the tests, what each pins and which wrong
implementation it catches; both check runs' status lines and totals;
seconds the new tests take; names or types you had to stop on; what
the builder needs to know.
