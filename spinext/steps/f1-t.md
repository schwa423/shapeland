# f1-t: tests and skeletons for design/019 step f1 (the timeline model)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-019` (f0 is committed there as
`ba1dbe9`). Design: `design/019-spinext-flush-overlap.md` (Approved,
D-95): the Steps table's row f1; section 6 (the model: its names
`Early`, `EarlyRecord`, `CompactionRecord`, `Model::early_flush()`,
and whatever else it names); sections 2 to 5 for the rules the model
must hold (the guard that an early flush never waits, the deferral
that ends a group's early flushes, the four early staging sets with
the k-th early flush of a group writing set k, only a group's first
flush starting a compaction); the invariants I9, I10 and I11 where the
design states them.

Read the model as it is: `spinext/crates/spinext-metal/src/model/`
(the `timeline` module) and its existing tests
`spinext/crates/spinext-metal/tests/timeline_model.rs` (and the step
tl1's brief under `spinext/steps/` for how its seeded runs are built).

Write:
- Skeletons of section 6's names in `model::timeline`, with the
  design's signatures and bodies of `todo!()` (or values that make the
  tests fail for the right reason). The existing model's behaviour and
  its existing tests' outcomes do not change: every existing test
  passes unedited.
- The new test file `spinext/crates/spinext-metal/tests/timeline_early.rs`,
  cases marked `#[ignore = "f1"]`: seeded runs as tl1's, with
  `early_flush` and releases interleaved at every point of a group;
  I9 (`tally_waits` is 0 for an early flush), I10 (the `Write`
  events of the early sets: the k-th early flush of a group writes set
  k and nothing else writes it while it is in use), I11
  (`flush_in_group` is 0 where the design says so); the deferral (a
  flush whose buffers are busy is deferred, and the group makes no
  further early flush); the compaction rule (only the first flush of a
  group may start one; a release between two early flushes of one
  group does not let the second start one); the cap of four; and that
  with no `early_flush` call the model's events are exactly those of
  the existing model (compare with a run of the existing sequences).
- Each test should fail under a plausible wrong model; say which, per
  test (for example: the guard missing, set k chosen by a counter that
  a release resets, a compaction allowed on every early flush, the
  deferral not ending the group's early flushes).

Where the design leaves a name, a type or an invariant's exact
statement open that a test needs, stop and report it; do not invent
an interface.

This step is CPU-only: no kernel, no renderer change, no GPU test is
added. No existing test, protected file or approved design changes.
Keep the new file cheap (a few seconds at most; say how long it takes).

## Must pass

`spinext/scripts/check.sh fast OUT spinext-metal` with the environment
the prompt gives: every stage 0 with the new tests ignored; and with
`IGNORED="-p spinext-metal"`, the ignored tests fail at a skeleton or
at their assertion, not from a compile error.

## Report

Files added or changed; the tests, what each pins and which wrong
model it catches; both check runs' status lines and totals; seconds
the new file takes; names or statements you had to stop on; what the
builder needs to know.
