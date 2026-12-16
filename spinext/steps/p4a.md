# p4a: tests first for batched, deferred rasterize on the GPU (design/007, step p4)

You are a test agent; a builder implements from your signatures.
Read `spinext/steps/README.md` (binding), `design/003-spinext.md`
"Clarifications from S1" items 4 and 7,
`design/007-spinext-metal-performance.md` (all; you prepare step
p4: "Rasterize: deferred, batched, written into the pool", "Rules
every stage obeys"), then in `spinext/crates/spinext-metal/`:
`src/model/batch.rs` and `src/model/pool.rs` (the model the GPU
must equal: `rasterize_batch`, `BatchRun`, `PoolBuffers`),
`tests/model_batch.rs` (how batches are made), `tests/gpu_render.rs`
and `tests/stage_check/` (the harness: child processes, the gate
`SPINEXT_REQUIRE_METAL`, how a GPU stage is compared with the
model), `tests/gpu_rasterize_all.rs`, and the `testing` module at
the end of `src/renderer.rs` (signatures only).

## Write

1. **Test hooks, bodies `unimplemented!("p4")`,** in a new file
   `src/batch_hooks.rs`, re-exported from `renderer::testing` by one
   `pub use` line (the only line you add to `renderer.rs`; another
   agent is editing that file, so add nothing else there) and one
   `mod` line in `lib.rs`:
   - the queue: how many fills are queued; a flush that rasterizes
     the queue now and waits;
   - a run of one batch on the GPU that returns every stage's
     output as the model's `BatchRun` does (tables, emitted keys,
     sorted keys, the pool's entries, row words, headers and state),
     read back for the test;
   - the pool's contents and state read back;
   - counts for the last flush: batches (chains), command buffers,
     dispatches, sorts and their passes, buffers created, bytes
     read back by the CPU;
   - forcing the piece capacity for a batch (as
     `force_piece_capacity` does today) and forcing a compaction.
   Decide what the design leaves open and list each decision in one
   line in your reply.
2. **Tests, each `#[ignore = "p4"]`,** in a new file
   `tests/gpu_batch.rs` on the existing harness (child process per
   case, timeouts, skipped without `SPINEXT_REQUIRE_METAL=1`):
   - **Stage equality:** for batches from the generated sequences,
     the multi-app scenes and the hand-made fills of
     `model_batch.rs`, every GPU stage output equals the model's,
     byte for byte; a batch appended to a non-empty pool; two
     batches against one.
   - **Deferred behaviour through the public trait:** ids are valid
     at once; `render` right after `rasterize_all` with no flush
     gives `cpu`'s pixels; `raster_value` of a queued fill equals
     `cpu`'s; a fill released while queued never appears and its id
     is rejected as `cpu` rejects it; invalid fills are refused at
     the call with `cpu`'s errors and queue nothing; rasterize,
     render, rasterize more, render again.
   - **Counts:** the Glyph scene's fills flush as one chain: one
     command buffer, a dispatch count that does not change when the
     batch has 1, 40 or 385 fills, sort passes equal to
     ⌈sorted bits / 8⌉, no byte read back by the CPU; a second
     flush of the same size creates no buffer.
   - **Cuts and chunks:** with the piece capacity forced small, a
     batch is cut into several chains in one command buffer and the
     pool equals the uncut one; a single fill over the capacity
     takes the chunked path and its raster values equal `cpu`'s.
   - **Pool growth and compaction:** a pool grown past its first
     capacity keeps earlier rasters' values; after releases and a
     forced compaction every live raster's value equals `cpu`'s and
     a render equals `cpu`'s; the compaction threshold (holes exceed
     the live size) triggers one without forcing.
3. Show each ignored test, run with `--ignored` under the gate and
   the GPU lock, fails at `unimplemented!("p4")` and nowhere
   earlier.

## Constraints

Change only: the new `src/batch_hooks.rs`, the two lines named, the
new test file, and additions to `tests/stage_check/mod.rs` if the
comparison helpers need them (nothing existing changes). No
existing test changes. You commit nothing; never `git stash`,
`git checkout`, `git restore`, `git add -A`. `--offline`. Another
agent is editing `src/renderer.rs`, `kernels.rs`, `metal.rs` and
`tests/gpu_frame_cost.rs` and uses the GPU: if the crate does not
build at some moment, wait and retry; GPU commands one at a time
under the lock
(`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure). Keep CPU use low: build only
`-p spinext-metal`, and not while holding the lock longer than
needed.

## Must pass

`rustfmt --check --edition 2024` on files you changed;
`cargo clippy --offline -p spinext-metal --all-targets -- -D warnings`;
`cargo test --offline -p spinext-metal --release` (Metal unset):
pass, yours ignored or skipped; item 3.

Reply in at most 250 words: the hooks; the decisions, one line
each; the tests with counts; item 3's result.
