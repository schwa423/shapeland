# p3a: tests first for the batch model (design/007, step p3)

You are a test agent; a builder implements from your signatures.
Read `spinext/steps/README.md` (binding), `design/003-spinext.md`
"Clarifications from S1" items 4 and 7,
`design/007-spinext-metal-performance.md` (all; you prepare step
p3: "Rasterize: deferred, batched, written into the pool", "The
model and the layouts"), `design/006-spinext-metal.md` "Stage 4"
and "Layouts: one source", `spinext/SPEC.md` R23 to R30, then in
`spinext/crates/`: `spinext-core/src/layout.rs`,
`spinext-metal/src/model.rs` and `src/model/{rasterize,pool}.rs`
(signatures and documentation; bodies are not your business),
`spinext-metal/tests/model_stages.rs` and `tests/stage_check/`.

## Write

1. **Signatures with documentation, bodies `unimplemented!("p3")`:**
   - in `spinext-core::layout`: the per-batch packed piece key
     (fields fill, row, column with widths as data, left-aligned
     above cover and area; pack and unpack; the sort's `lo` for
     given widths; widths from a batch's fill count and largest
     row and column extents), the per-fill batch table row (first
     row, first column, row count, row base), the pool state and
     the raster header as design/007 needs them (keep design/006's
     header fields; add what "written into the pool" needs);
   - in `spinext-metal::model`: stage functions for a batch:
     the batch tables and bounds from a slice of fills' segments;
     emit (all pieces, packed keys, in segment order); sort;
     reduce into a pool given its state (entries appended at the
     pool's end, each fill's row table and header written, the
     state advanced), with the outputs exposed through
     `model::testing` as the existing stages are.
   Decide what the design leaves open and list each decision in
   your reply in one line (for example how an empty fill, a fill
   with no rows, and a batch of one are represented; whether row
   and column are relative to the fill's bound or its actual
   extent).
2. **Tests, each `#[ignore = "p3"]`,** in a new file
   `spinext-metal/tests/model_batch.rs`, failing today at an
   `unimplemented!`: for batches drawn from the generated
   sequences, the multi-app scenes and hand-made fills (empty
   fills, cancelling fills, open rows, a fill of one piece, fills
   whose bounds differ widely, the same fill twice, batches of 1,
   2 and several hundred): every fill's entries, row table and
   header in the pool equal, value for value, what the existing
   single-fill model stage gives for that fill alone (same order,
   bases shifted by the pool position); raster values equal
   `cpu`'s; the packed keys sort into (fill, row, column) order
   and the number of sorted bits is the widths' sum; pack and
   unpack round-trip at every width boundary (widths 0, 1, and the
   largest that fit); a batch appended to a non-empty pool leaves
   the earlier rasters' bytes unchanged; two batches give the same
   pool as one batch of both.
3. Show each ignored test fails at an `unimplemented!("p3")` and
   nowhere earlier.

## Constraints

Change only: `spinext-core/src/layout.rs` (additions; nothing
existing changes), `spinext-metal/src/model.rs` and
`src/model/*.rs` (additions: the stubs), the new test file. No
existing test changes. Two other agents are editing
`spinext-metal/src/renderer.rs`, `kernels.rs`, `metal.rs`, new
test files and `examples/`: do not write there; if the crate does
not build at some moment, wait and retry. You commit nothing; never
`git stash`, `git checkout`, `git restore`, `git add -A`.
`--offline`. No GPU use.

## Must pass

`rustfmt --check --edition 2024` on files you changed;
`cargo clippy --offline -p spinext-core -p spinext-metal --all-targets -- -D warnings`;
`cargo test --offline -p spinext-core -p spinext-metal --release`
(Metal unset): pass, yours ignored; item 3.

Reply in at most 250 words: the signatures; the decisions, one line
each; the tests with counts; item 3's result.
