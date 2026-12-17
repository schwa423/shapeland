# p9b: copy-back cases the span copy leaves untested

You are a test agent. Read `spinext/steps/README.md` (binding),
`spinext/crates/spinext-metal/src/renderer.rs` (`copy_damaged`: one
copy per pixel row for each run of adjacent damaged tiles; pixel
rows of consecutive full-width tile rows joined into one range,
`full`, copied when a row that does not continue it arrives and
after the loop) and `tests/gpu_frame_cost.rs` (`copy_back`: a
`Target` pre-filled with a sentinel; damaged tiles must equal
`cpu`'s, all other pixels keep the sentinel).

This mutation passes every test: in the branch that starts a new
full-width range when the pending one does not end where the new
row begins (`_ => { if let Some((a, b)) = full { copy(...) } ...`),
the copy of the pending range removed. No case has two groups of
full-width tile rows separated by a tile row with no damaged tile.

Add damage sets to `copy_back` (additions only) that reach every
way a pending full-width range ends: followed by a full-width row
that is not adjacent (an undamaged tile row between); followed by a
partly damaged row, adjacent and not adjacent; ending the damage
(the copy after the loop), with the last row the partial bottom
row and not; three separated groups; a full-width group that does
not start at row 0. Show the mutation above fails, and these two:
the copy after the loop removed; joining made unconditional
(`Some((a, b)) if b == y0` to `Some((a, _))`). Restore with `cmp`
and `touch`, the GPU lock held for each mutate, run, restore
sequence.

Change only `tests/gpu_frame_cost.rs`. You commit nothing; never
`git stash`, `git checkout`, `git restore`, `git add -A`; never
`cargo fmt` without `--check`; every `git diff` with
`--no-ext-diff`. `--offline`. The tree holds another agent's
uncommitted work in `src/renderer.rs`, `src/batch_hooks.rs` and
this test file: build on it, do not revert it. GPU lock:
`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure.

Must pass: `rustfmt --check --edition 2024` on the file;
`cargo clippy --offline -p spinext-metal --all-targets -- -D warnings`;
under the lock
`SPINEXT_REQUIRE_METAL=1 cargo test --offline -p spinext-metal --release --test gpu_frame_cost`.

Reply in at most 100 words: the cases; what each mutation failed.
