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
