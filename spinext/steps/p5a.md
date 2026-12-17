# p5a: tests first for capacity from candidates and packed keys (design/007, step p5)

You are a test agent; a builder implements from your signatures.
Read `spinext/steps/README.md` (binding), `design/003-spinext.md`
"Clarifications from S1" items 4 and 7,
`design/007-spinext-metal-performance.md` (all; you prepare step
p5: "Capacity without a measuring pass", "Keys packed into the bits
a frame uses", "Rules every stage obeys"), `design/006-spinext-metal.md`
"Stage 1" to "Stage 3" and "Layouts: one source", then in
`spinext/crates/`: `spinext-core/src/layout.rs` (the key and record
layouts, `BatchPieceKey` as the pattern for widths as data),
`spinext-metal/src/model.rs` and `src/model/{place,segment,composite}.rs`
(signatures and documentation), `spinext-metal/tests/model_stages.rs`,
`tests/stage_checks.rs`, `tests/stage_check/`, `tests/gpu_render.rs`
(the `stage::`, `forced_capacity::` and `all::` cases),
`tests/gpu_frame_cost.rs`, and the `testing` module at the end of
`src/renderer.rs` with `src/batch_hooks.rs`.

## State you start from

Step p4 made rasterize deferred and batched, with the raster pool on
the GPU. Two things it left for this step, which your tests must pin:

- **A render after a flush still waits and reads the new rasters'
  headers back**, because the place items are built on the CPU from
  headers. After p5 the CPU builds place items and counts candidates
  from what it knows without a read-back (the bound it recorded for
  each fill when the fill was queued, exact extents only where it
  already has them), and the place kernel reads headers from the
  pool. `render_in_place` straight after `rasterize_all` must make
  no wait at all.
- `tests/gpu_frame_cost.rs::added_raster` states the old behaviour
  (a render after one added raster uploads that raster's bytes) and
  fails. Restate it: such a frame uploads the frame tables and the
  new fill's segments and batch tables, and no raster bytes.

## Write

1. **Signatures with documentation, bodies `unimplemented!("p5")`,**
   additions that leave the existing layouts and model functions in
   place (the builder switches the pipeline over and then removes
   what is unused):
   - in `spinext-core::layout`: the packed frame key (fields tile
     row, tile column, instance, slot, with widths as data,
     left-aligned above the 21-bit record index; pack, unpack, the
     sort's `lo`, widths from a frame's damage box in tiles, its
     instance count and whether it has a clip group);
   - in `spinext-metal::model`: candidates per place item and per
     tile row from CPU-known bounds; the capacity for a frame and
     the bands for a frame whose candidates exceed the maximum; the
     place, segment and composite stages on packed keys, exposed
     through `model::testing` as the existing stages are;
   - in `renderer::testing` (a new file `src/frame_hooks.rs`, one
     `pub use` line and one `mod` line, as `batch_hooks.rs` was
     added): per render, the candidate count, the key capacity
     used, the bands, the sorted bits and the sort passes, and
     whether any pass was rendered more than once.
   Decide what the design leaves open and list each decision in one
   line in your reply.
2. **Tests, each `#[ignore = "p5"]`:**
   - **Model** (new file `tests/model_packed.rs`): on the generated
     sequences and multi-app scenes at each tile size, with whole
     and partial damage and with clip groups: packed keys unpack to
     the fields of the existing keys and sort into the same order;
     the sorted bits are the widths' sum and the widths are the
     smallest that fit; pack and unpack at width boundaries; the
     keys written never exceed the candidate count, and the
     candidate count from bounds is at least the count from exact
     extents; the stages on packed keys give `cpu`'s pixels; bands
     chosen from per-tile-row candidates each fit the capacity and
     together give the same pixels.
   - **GPU** (new file `tests/gpu_packed.rs` on the harness): every
     stage equals the model's packed stages byte for byte; pixels
     equal `cpu`'s; sort passes equal ⌈sorted bits / 8⌉ and are 4
     on the Glyph scene at T16 with whole damage and 3 with the
     640 × 400 damage; no pass is rendered more than once on any
     case, including with the capacity forced small (bands instead)
     and for a frame straight after rasters were added;
     `render_in_place` straight after `rasterize_all` makes no wait
     and its pixels, after its own wait, equal `cpu`'s; a steady
     frame still creates no buffer.
   - **Restated:** `gpu_frame_cost::added_raster` as above (edit
     that one test; say what you changed). The `forced_capacity::`
     cases of `tests/gpu_render.rs` that state growth by doubling
     after an overflowed pass: do not edit them; list them, and say
     for each whether your new tests cover what it protected (the
     main session decides what happens to them).
3. Show each ignored test fails at an `unimplemented!("p5")` and
   nowhere earlier (GPU ones under the gate and the lock).

## Constraints

Change only: `spinext-core/src/layout.rs` (additions),
`spinext-metal/src/model.rs` and `src/model/*.rs` (additions),
the new `src/frame_hooks.rs` and its two lines, the two new test
files, additions to `tests/stage_check/mod.rs`, and the one
restated test. You commit nothing; never `git stash`,
`git checkout`, `git restore`, `git add -A`; never `cargo fmt`
without `--check` (use `rustfmt --edition 2024` on your files).
`--offline`. GPU commands one at a time under the lock
(`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure).

## Must pass

`rustfmt --check --edition 2024` on files you changed;
`cargo clippy --offline -p spinext-core -p spinext-metal --all-targets -- -D warnings`;
`cargo test --offline -p spinext-core -p spinext-metal --release`
(Metal unset): pass, yours ignored; under the lock
`SPINEXT_REQUIRE_METAL=1 cargo test --offline -p spinext-metal --release --test gpu_frame_cost`:
`added_raster` passes as restated; item 3.

Reply in at most 300 words: the signatures; the decisions, one line
each; the tests with counts; the `forced_capacity` cases and what
covers them; item 3's result.
