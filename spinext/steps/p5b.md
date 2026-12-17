# p5b: restate the tests that stated design/006's key capacity behaviour

You are a test agent. Read `spinext/steps/README.md` (binding),
`design/003-spinext.md` "Clarifications from S1" items 4 and 7,
`design/007-spinext-metal-performance.md` "Capacity without a
measuring pass" and "Keys packed into the bits a frame uses", then
in `spinext/crates/spinext-metal/`: `tests/gpu_render.rs` (the
`forced_capacity::` cases and what they call), `tests/gpu_packed.rs`
(`glyph_sort_passes`, `forced_capacity_banded_frames` and the
helpers), `src/frame_hooks.rs` (`KeyLog`, `KeyPass`, `key_log`,
`force_key_capacity`), and `src/model/packed.rs` (`candidates`,
`candidate_bands`, `frame_key`: the model the log must equal).

## State

Step p5 replaced design/006's key capacity (a pass that overflows is
rendered again after doubling; bands when the maximum is reached)
with design/007's: the capacity is the candidate count, known on the
CPU beforehand; no pass is rendered twice; a frame whose candidates
exceed the maximum is cut into bands from per-tile-row candidate
counts. Nine GPU tests now fail, all because they state the old
behaviour; pixels equal `cpu`'s in every one:

- the 8 `forced_capacity::` cases of `tests/gpu_render.rs`
  (`place_generated`, `place_multiapp`, `place_multiapp_rounded`,
  `place_banded`, `all_generated`, `all_multiapp`,
  `all_multiapp_rounded`, `all_banded`), which assert growth by
  doubling or design/006's pass log;
- `gpu_packed::glyph_sort_passes`, which expects 4 sort passes for
  the Glyph scene "at T16, whole" and 3 "at 640 × 400", but builds
  the scene at the harness's pinned 640 × 400 size, where the whole
  surface is 40 × 25 tiles and 3 passes is right.

## Do

1. Restate the 8 cases so each protects what it protected, in the
   new terms: at the same selections (place and all) and scenes
   (generated, multi-app plain and rounded, banded), with the
   maximum key capacity forced small through `force_key_capacity`:
   the pass log equals the model's bands (count, each band's tile
   rows or column halves, candidates and capacity), every band's
   candidates fit the capacity, no pass is repeated, and the pixels
   and, at the place selection, the stage outputs equal the model's
   and `cpu`'s; and with the capacity unforced: one pass, capacity
   equal to the candidates. Keep the cases' names. Say for each what
   it asserted before and asserts now.
2. Restate `glyph_sort_passes` so it tests what was meant: the Glyph
   multi-app scene at 1280 × 800, T16: 4 passes with whole-surface
   damage and 3 with the 640 × 400 damage rectangle the timing
   programs use (`examples/reference_timing.rs`, `window_damage`),
   each equal to ⌈sorted bits / 8⌉ from the model's key for that
   frame; keep the narrowest-key check.
3. Remove the stale mutation note about "pool uploaded whole" in
   `tests/gpu_frame_cost.rs`'s module documentation, or restate it
   for what that file's tests catch now.
4. For each restated test, one mutation of the renderer (in a copy
   you restore with `cmp` and `touch`; copies in
   `/private/tmp/claude-501/s/206079216828/scratchpad/p5b/`) that it
   catches and that no other restated test is needed for: for
   example a band one tile row too long, a band's capacity not
   checked, the last band dropped at the place selection, a sort
   pass too many (the pass count), the 640 × 400 key built from the
   whole surface's box.

## Constraints

Change only `tests/gpu_render.rs` (those 8 cases and helpers only
they use), `tests/gpu_packed.rs` (that one test), the one note in
`tests/gpu_frame_cost.rs`, and additions to `tests/stage_check/mod.rs`
if needed. No `src/` change stays in the tree. You commit nothing;
never `git stash`, `git checkout`, `git restore`, `git add -A`;
never `cargo fmt` without `--check`. `--offline`. GPU commands one
at a time under the lock
(`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure).

## Must pass

`rustfmt --check --edition 2024` on files you changed;
`cargo clippy --offline -p spinext-metal --all-targets -- -D warnings`;
under the lock, release:
`SPINEXT_REQUIRE_METAL=1 cargo test --offline -p spinext-metal --release --test gpu_render -- forced_capacity`
and `--test gpu_packed` and `--test gpu_frame_cost`: all pass; the
mutations.

Reply in at most 250 words: each restated test, before and now;
the mutations and what each failed; anything the old tests
protected that nothing protects now.
