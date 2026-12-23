# fs1: build step f1 of design/025, frame slots in the timeline model (builder)

Design: `design/025-spinext-frame-slots.md` (**In review, not approved**;
built ahead on `spinext-fs` under D-83 item 3, never merged before the
owner approves it), sections 2 and 3 and row f1. The tests
(`spinext-metal/tests/timeline_frames.rs`) and the skeleton in
`src/model/timeline.rs` are the test agent's; the rulings at the end of
`spinext/steps/fs1-t.md` bind you. Do not read the test agent's scratch
folder: it holds a reference implementation.

Build the bodies in the model. Today's callers see no change;
`tests/timeline_model.rs` and `tests/timeline_early.rs` pass unedited.
Nothing in `renderer.rs`, no kernel, no GPU. In the new test file you
only remove `#[ignore]` lines; a test you believe wrong is reported, not
edited.

Binding: `spinext/steps/night-rules.md`; suites: the three timeline test
files, the crate's other CPU-side tests, clippy with warnings denied.
Report under 300 words.
