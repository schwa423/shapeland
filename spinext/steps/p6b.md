# p6b: a test for the solid mark at the surface's edge

You are a test agent. Read `spinext/steps/README.md` (binding),
`spinext/crates/spinext-metal/src/model/solid.rs` (the rule: only
the rows and columns of a tile that lie on the surface count),
`tests/stage_check/mod.rs` (`solid_cases`), `tests/model_solid.rs`
and `tests/gpu_solid.rs`.

The builder's mutation "the mark tested on all T rows of a tile
instead of only those on the surface" passes every test: no case
has an opaque raster that covers a partial tile at the surface's
bottom or right edge exactly up to the edge. Add hand-made cases to
`solid_cases` (and adjust the asserted counts) on a surface whose
height and width are not multiples of the tile size: an opaque
root-level fill covering the surface exactly, so its bottom-row and
right-column tiles are partial and must be solid; and the same
inside a clipped group whose clip covers the surface exactly. Show
with the mutation in a copy of `src/place.metal` (restored with
`cmp` and `touch`, under the GPU lock for the whole sequence; and
the matching mutation of the model in `solid.rs`, restored the same
way) that the new cases fail under it and pass without it, on the
model tests and on `gpu_solid`.

Change only `tests/stage_check/mod.rs` and, if counts are asserted
there, `tests/model_solid.rs` and `tests/gpu_solid.rs`. You commit
nothing; never `git stash`, `git checkout`, `git restore`,
`git add -A`; never `cargo fmt` without `--check`. `--offline`.
GPU lock:
`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure.

Must pass: `rustfmt --check --edition 2024` on files you changed;
`cargo clippy --offline -p spinext-metal --all-targets -- -D warnings`;
`cargo test --offline -p spinext-metal --release --test model_solid`;
under the lock `SPINEXT_REQUIRE_METAL=1 cargo test --offline -p spinext-metal --release --test gpu_solid`.

Reply in at most 120 words: the cases, the counts before and after,
and what each mutation failed.

## Second gap (step p7): reads after a frame that carried a batch

`render` and `render_in_place` now encode a queued rasterize batch
into the frame's own command buffer, and `src/renderer.rs` pushes
that buffer to `flush_cbs` ("A raster read or release waits for the
flush in it") so that `raster_value`, `release` and the next flush
wait for it. With that push removed
(`self.flush_cbs.push(issued.command_buffer.clone());` after
`self.issue(...)`, replaced by a no-op), every test in
`gpu_frame_cost`, `gpu_batch`, `gpu_solid` and `gpu_packed` still
passes. Add cases to `tests/gpu_batch.rs` (additions only), on the
Glyph multi-app scene at 1280 × 800 and on a generated sequence:
`rasterize_all`, then `render_in_place` with its token NOT waited
for, then at once (a) `raster_value` of each new fill equals
`cpu`'s; (b) `release` of some of the new fills, `rasterize_all` of
more, another `render_in_place`, then its wait: pixels equal
`cpu`'s and every live raster's value equals `cpu`'s; (c) the
`flush` hook straight after such a frame, then the pool read back
equals the model's. Show that the mutation above fails at least one
of them, repeatedly (run it 5 times: the fault is a race); if it
never fails, find out why (something else may already wait) and
report that instead of forcing a failure. This part also may change
only test files; the mutation is restored with `cmp` and `touch`
under the GPU lock.

Reply (in place of the limit above) in at most 200 words covering
both gaps.
