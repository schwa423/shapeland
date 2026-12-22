# f3-t: tests and skeletons for design/019 step f3 (T2 and the tail floor)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-019` (f2 `98c7dfa`, its test fix after
it). Design: `design/019-spinext-flush-overlap.md` (Approved, D-95):
the Steps table's row f3 (and its condition: f3 is kept only if its
own `compare` establishes a judged row faster and Tiger's line under
Predictions holds, which is the main session's run, not a test);
section 1's T2 and `TAIL_FLOOR`; section 6's `set_tail_floor`; the
Testing plan's f3 parts (Equality "At f3, `set_tail_floor` under that
chain: `early` = 4, the render flushes nothing"; The group's log "At
f3, T2 under the floor: the logs of a frame without it; over: one
flush; then a second batch; then `flush()`: the group's log"; the
mutation "T2 ignoring the floor").

What f2's builder says f3 needs (for your skeletons and cases):
T2 belongs at the end of `rasterize_all`, `rasterize_placed_all` and
`rasterize_checked_all`; the queue's bound after an early flush is
the open chains' pieces; `early_guard` already counts deferrals and
`early_flush` panics on an empty queue; a `tail_floor` beside
`early_set`, default `TAIL_FLOOR`, set by `set_tail_floor`.

Write:
- Skeletons: `TAIL_FLOOR` with the design's value, the hook
  `set_tail_floor` with the design's signature, body `todo!` or a
  value that leaves behaviour as f2's (T2 never fires).
- Further cases in `spinext/crates/spinext-metal/tests/gpu_early.rs`,
  marked `#[ignore = "f3"]`, for the plan's f3 parts, in the form of
  its f2 cases (forced capacities, Glyph and Line where the plan says
  so). Existing cases of the file are not edited. If an f2 case of
  the file would change its counts once T2 is on by default (its tail
  is over `TAIL_FLOOR`), say which and why, and propose the smallest
  remedy that keeps what it proves (for example the case setting the
  floor above its tail explicitly): **do not make that edit; report
  it** (the file's f2 cases are committed tests).
- For each case, the wrong renderer it catches.

Existing tests outside the file: section 7's table must stand. One
is already known to change at f3: `spinext-timing/tests/
gpu_flush_overlap_rows.rs::gpu_flush_apart_rows` pins f0's values on
the `joined` block at Tiger 2048 × 2048, where the design says T2
fires. Do not edit it (asked of the owner). List any other existing
test you expect T2 to change, by reading.

Kernels are not touched. Where the design leaves a name, a default or
a count open that a test needs, stop and report it.

## Must pass

`spinext/scripts/check.sh fast OUT spinext-metal` with the environment
the prompt gives: every stage 0 with the new cases ignored; with
`IGNORED="-p spinext-metal"`, the ignored cases fail at a skeleton or
at their assertion, not from a compile error or a timeout.
(`spinext-timing` is untouched by this step's tests; its one known
failure on this branch is `gpu_bench_paced_rows`.)

## Report

Files; skeletons with lines; each case, what it asserts and the
wrong renderer it catches; the check's status lines and totals; cost
in seconds; every `READING`; f2 cases and other existing tests you
expect T2 to change; what the builder needs to know.
