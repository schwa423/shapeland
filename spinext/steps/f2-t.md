# f2-t: tests and skeletons for design/019 step f2 (the renderer's early flushes)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-019` (f0 `ba1dbe9`, f1 `c270ba6`).
Design: `design/019-spinext-flush-overlap.md` (Approved, D-95): the
Steps table's row f2; sections 1 (the trigger T1 only: T2 and
`TAIL_FLOOR` are f3), 2 (the guard, the early sets), 3 (order), 5
(waits, errors, an abandoned frame), 6 (the API: `set_early`,
`hold_early_set`, `early_set_bytes`, `EARLY_SETS`, `FlushLog`'s
`early` and `early_deferred`, `FlushTimes`'s `early`), 7 (bytes, logs,
the existing tests that must stand), and the Testing plan (the cases
marked f2, and its list of mutations).

The model is built (f1): `spinext-metal/src/model/timeline.rs`
(`early_flush`, `hold_early_set`, `early_records`,
`compaction_records`) with `tests/timeline_early.rs`. What its
builder says the renderer must match, for your cases:
- compare only a waiting caller's logs, or use `hold_early_set` for a
  deferral; otherwise k and the deferral follow GPU timing;
- a group closes at every flush that is not early, a `flush()` that
  commits nothing included; `raster_value` of a held raster closes
  nothing;
- k is the count of early flushes made in the group: a release does
  not reset it, and a deferral stops further early flushes until the
  close;
- at k = 0 the flush is deferred whenever the compaction would wait
  (for the settling or for its table): it never waits and then
  flushes;
- the closing flush of a group with an early flush skips the
  compaction, which stays due;
- the model's early flush does no growth, while section 3 lets a
  flush grow: `PoolLog::grows` against the model's `grows()` may
  differ around early flushes. Decide from the design what the
  renderer's test asserts there; if the design does not decide, stop
  and report.

Write:
- Skeletons of f2's names in the renderer and its hooks with the
  design's signatures: `set_early`, `hold_early_set`,
  `early_set_bytes`, whatever section 6 marks f2. Until the builder's
  work, behaviour is today's (early flushes off, every count as now)
  and every existing test passes unedited.
- The new file `spinext/crates/spinext-metal/tests/gpu_early.rs`, in
  the form of the crate's other `gpu_*.rs` files (child processes
  through `tests/harness`, a timeout a case, `SPINEXT_REQUIRE_METAL`),
  cases marked `#[ignore = "f2"]`: the Testing plan's f2 cases
  (Equality; No wait, with `hold_early_set` and the fill over the
  capacity; Order by reuse; Release before the render and Release
  between two T1s; Growth and a compaction due at the group's start;
  A refused batch after an early flush; The group's log), Glyph and
  Line, at a lowered capacity so the frames are small. Leave the f3
  parts (`set_tail_floor`, T2) out; f3-t adds them.
- For each case say which wrong renderer it catches, from the Testing
  plan's mutation list.
- The plan's `set_early(false)` in the units of the groups
  `flat-frame-metal`, `flat-frame-chains`, `flat-frame-gpu` is the
  builder's; do not edit `spinext-timing`'s workloads beyond what a
  skeleton needs to compile.

Kernels are not touched by f2 (section 7: kernels and dispatches are
unchanged). If a case seems to need a kernel change, stop and report.

Section 7's table lists the existing tests that must stand unedited.
With the skeletons in (early off), all of them pass. Whether they
still pass once early flushes are on by default is the builder's run;
if by reading you expect one of them to fail then, say which and why
in your report (it stops for the owner, D-16), but do not edit it.

Where the design leaves a name, a type, a default or a count open
that a test needs, stop and report it; do not invent an interface.

Keep the file's cost down: the full check runs it every time. Say how
long it takes with the cases ignored and (by a run with the
skeletons) roughly what the cases will cost.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-metal spinext-timing` with
the environment the prompt gives: every stage 0 with the new tests
ignored; and with `IGNORED="-p spinext-metal"`, the ignored cases
fail at a skeleton or at their assertion, not from a compile error or
a timeout.

## Report

Files; the skeletons with their lines; each case, what it asserts and
the wrong renderer it catches; both check runs' status lines and
totals; the cost in seconds; every reading of the design you had to
decide (mark each `READING` in the file); any existing test you
expect to fail once early flushes are on; what the builder needs to
know.
