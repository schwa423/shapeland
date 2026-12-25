# sx1: Shapeland draws with Spinext, step s1 (design/038) - builder

Starts once `spinext-paint-core` has merged (D-176). Tests: `spinext-sx1`, 13cb7243, by
another agent; their table of assumed names is in `crates/render/tests/seam/mod.rs`.
You may edit that table and its adapters, no assertion.

Rulings on what the design leaves open:

- **A shape past the coordinate limits** is refused in s1 with a reason that names it;
  s2 cuts it and removes the refusal. Never a panic, never skipped.
- **A colour outside 0 to 1** is held to 0 to 1 before it is multiplied by its alpha:
  8 bits cannot show more, and a frame should not fail for it.
- **`run_frame` and `run_scene` at a lost GPU** panic with a text that points to `draw`,
  as Vello does today. The harness calls `draw`.
- **More items than Spinext takes** is a refusal; the limit is a number in `Support`.
- **`put_path` and `drop_path`** come with s2, with default bodies that do nothing.
- **Rows** of the renderer's bytes are tightly packed.
- `cpu` is not a choice of `SHAPELAND_RENDERER`: it is the witness, for tests.
- `metal`'s recovery (design/030) is on `spinext` and arrives with the merge.

Written ahead (2026-12-25): the design starts s1 after the coverage rule and the
gradients have merged. The code is written now on the side branch `spinext-sx1`, which
stands on the gradients' branch, and is joined with both before anything of it merges.
Until the timing run ends, writing only: no cargo, rustc, xcrun, GPU or window.
`Cargo.lock` is edited by hand for the two workspace members, or left for the first build.
