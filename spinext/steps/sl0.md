# sl0: build step s0 of design/027, shared flats in the retention layer (builder)

Design: `design/027-spinext-shared-levels.md` (**In review, not
approved**; built ahead on `spinext-sl` under D-83 item 3, never merged
before the owner approves it), row s0 and its sections; both passes of
`spinext/reports/review-027.md`. The skeleton in `spinext-retain` and
`tests/flat_layer_shared.rs` are the test agent's; the rulings at the
end of `spinext/steps/sl0-t.md` bind you. Do not read its scratch
folder: it holds a reference.

Build the `todo!("sl0")` bodies in `spinext-retain`, nothing else. With
the setting off the layer does what it does today at the same cost: no
existing line changes, `flat_segments.clear()` stays, and nothing is
looked up, counted or removed that is not today (review P1). In the test
file you only remove `#[ignore]` lines; a test you believe wrong is
reported, not edited. No renderer, kernel, `SPEC.md` or core change.

Binding: `spinext/steps/night-rules.md`; suites: all of
`spinext-retain`, clippy with warnings denied; then the mutations of the
test agent's list (in the file's doc comments and in the prompt).
Report under 300 words.
