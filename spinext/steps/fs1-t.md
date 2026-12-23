# fs1-t: tests for step f1 of design/025, the timeline model with frame slots (test agent, D-19)

Design: `design/025-spinext-frame-slots.md` (**In review, not approved**;
built ahead on a side branch under D-83 item 3, never merged before the
owner approves it), sections 2 and 3, **the Steps table's row f1**; the
review `spinext/reports/review-025.md`, both passes. The step is called
`fs1` here, since design/019 has an f1.

Worktree `../spinext-fs` (branch `spinext-fs`). Write
`spinext-metal/tests/timeline_frames.rs`: every item of the must-pass, on
the CPU, completions delivered by the test, ignored for `fs1`; the
skeleton in `src/model/timeline.rs` that lets it compile (signatures with
`todo!()`, no behaviour changed for today's callers); generated streams
of slots as frames against slots as renders; the invariant I2 on every
write of a set; mutations for the builder to be checked with, as a list.
`tests/timeline_model.rs` and `tests/timeline_early.rs` are not edited.
No GPU, no kernel, nothing in `renderer.rs`.

Binding: `spinext/steps/night-rules.md`. Where the design is open, list
it with a proposal. Report under 350 words.
