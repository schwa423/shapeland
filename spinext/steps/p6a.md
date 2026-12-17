# p6a: tests first for the opaque skip (design/007, step p6)

You are a test agent; a builder implements from your signatures.
Read `spinext/steps/README.md` (binding), `design/003-spinext.md`
"Clarifications from S1" items 4 and 7,
`design/007-spinext-metal-performance.md` (all; you prepare step
p6: "The opaque skip (R41)"), `spinext/SPEC.md` R41 and the rules it
cites (what may be skipped and why the bytes are unchanged), R31 to
R40 as needed for levels, groups, clips and opacity,
`research/spinext-metal-cost-audit.md` on the trial count of keys
beneath an opaque key, then in `spinext/crates/`:
`spinext-core/src/layout.rs` (the record layout, `FrameKey`),
`spinext-metal/src/model/packed.rs` and `src/model/{place,segment,composite}.rs`
(signatures and documentation), `src/model.rs`
(`testing::keys_beneath_opaque`, the trial's count),
`tests/model_packed.rs`, `tests/gpu_packed.rs`, `tests/stage_check/`,
`src/frame_hooks.rs`.

## Write

1. **Signatures with documentation, bodies `unimplemented!("p6")`,**
   additions only:
   - in `spinext-core::layout`: how a record is marked *solid* (a
     bit or field in the existing record if one is free; say which);
   - in `spinext-metal::model` (a new file `src/model/solid.rs`,
     re-exported through `model::testing`): whether a key is solid
     (its raster covers the whole tile: every row's carry is full
     cover under the fill rule and no entry lies in the tile; its
     colour and opacity are opaque; no clip rectangle cuts the
     tile; it is at the root level, in no group and not a clip);
     place with the mark; segment moving each tile's range start to
     its last solid key; the count of keys skipped per frame;
   - in `src/frame_hooks.rs`: per render, the keys skipped and the
     solid keys, and the place and segment stage outputs with the
     mark, as the existing `run_*_packed` hooks give them.
   Decide what the design and R41 leave open (for example whether a
   solid key under a later solid key keeps its mark; what "opaque"
   is for each paint the spec has; a tile partly outside the damage
   or the surface; a tile whose solid key is also its last key) and
   list each decision in one line in your reply.
2. **Tests, each `#[ignore = "p6"]`:**
   - **Model** (new file `tests/model_solid.rs`): pixels with the
     skip equal `cpu`'s on the generated sequences and multi-app
     scenes at each tile size, with whole and partial damage and
     with rounded windows (clip groups); hand-made frames where the
     skip must NOT happen, each differing from one where it does by
     one property: opacity below 1; a translucent colour; a clip
     rectangle cutting the tile; the opaque fill inside a group;
     the opaque fill as a clip; a raster covering all of the tile
     but one pixel; even-odd with winding 2; non-zero with winding
     0; and frames where it must: opaque over opaque (the range
     starts at the last one), a solid key as the tile's last key,
     a full tile from a carry alone (no entry in the tile); the
     skipped count equals an independent count you compute in the
     test from the frame (not by calling the function under test);
     the skip never changes the stage outputs of tiles with no
     solid key.
   - **GPU** (new file `tests/gpu_solid.rs` on the harness): place
     and segment stage outputs equal the model's byte for byte;
     pixels equal `cpu`'s on the same scenes through `render` and
     `render_in_place`; the keys skipped per frame equal the
     model's count, and on the Glyph multi-app scene at 1280 × 800,
     T16, are more than a third of the keys; a steady frame still
     creates no buffer and `render_in_place` still makes no wait.
3. Show each ignored test fails at an `unimplemented!("p6")` and
   nowhere earlier (GPU ones under the gate and the lock).

## Constraints

Change only: `spinext-core/src/layout.rs` (additions), the new
`src/model/solid.rs` and its lines in `src/model.rs`, additions to
`src/frame_hooks.rs`, the two new test files, additions to
`tests/stage_check/mod.rs`. No existing test changes. Another test
agent is editing `tests/gpu_render.rs`, `tests/gpu_packed.rs`,
`tests/gpu_frame_cost.rs` and may add to `tests/stage_check/mod.rs`
(additions only, as yours are; re-read the file before each edit
and keep its lines): if the crate does not build at some moment,
wait and retry. You commit nothing; never `git stash`,
`git checkout`, `git restore`, `git add -A`; never `cargo fmt`
without `--check` (use `rustfmt --edition 2024` on your files).
`--offline`. GPU commands one at a time under the lock
(`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure).

## Must pass

`rustfmt --check --edition 2024` on files you changed;
`cargo clippy --offline -p spinext-core -p spinext-metal --all-targets -- -D warnings`;
`cargo test --offline -p spinext-core -p spinext-metal --release`
(Metal unset): pass, yours ignored; item 3.

Reply in at most 300 words: the signatures; the decisions, one line
each; the tests with counts; item 3's result.
