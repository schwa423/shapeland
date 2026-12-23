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

## Rulings (2026-12-22 21:01 PST; design/025 is in review, so its text follows 1 and 5)

1. Only the frame's first render call may compact, whether or not it
   flushes; pin this.
2. `flush()` and `raster_value` in a begun frame: as today, without
   using up the frame's turn.
3. The model keeps its order (slot before flush); that it cannot show
   where a first render's wait is counted is written in its doc comment
   and left to f2.
4. A closing render with no damage closes without waiting for its images
   and returns no token.
5. `set_waits` counts waits for a staging set only. A blocked reuse of
   a table set counts in `waits` and in `set_reuses`, not in
   `set_waits`; a waited render's own wait counts in `waits`. The tests
   as written hold.
6. As tested. 7. `abandon_frame` with no frame open does nothing.
