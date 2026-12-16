# p1b: the timing program controls the clock state (fix to p1)

Read `spinext/steps/README.md` (binding, with the exceptions below),
`design/007-spinext-metal-performance.md` "Measuring: cadence and
the reference", and
`spinext/crates/spinext-metal/examples/reference_timing.rs`.

## The fault

The program runs its blocks in a fixed order, and a back-to-back
block that follows blocks paced at 16.7 ms is measured on a GPU and
CPU whose clocks are still low. Measured on the Glyph scene: the
640 × 400 frame of `metal` takes 1,110 µs wall (590 GPU) right
after the full-redraw block and about 3,900 (1,575) after 12 paced
frames, with identical work per frame (same buffers, uploads,
passes, waits). So back-to-back figures depend on what ran before
them, and differ between renderers only because of block order.

## Fix

1. **Back-to-back blocks measure the warm state:** before each
   back-to-back block, run that same frame back to back, untimed,
   until its time has stopped falling (for example until the median
   of the last 8 frames is within 3% of the median of the 8 before,
   with a floor of 30 frames and a ceiling of 2 seconds; record how
   many frames the warm-up took and whether it hit the ceiling).
2. **Paced blocks measure the paced state:** before each paced
   block, run that frame at the pace, untimed, for at least 30
   frames (0.5 s), so every timed paced frame is in the steady
   paced state, not on the way down from a warm one.
3. **Order:** all of a configuration's blocks are run in an order
   that is recorded in the output (a column or a `#` line per
   configuration), and the whole set of blocks is run twice in
   opposite orders, the reported runs being the union; a `#` line
   or column gives the medians of the two halves separately, so a
   remaining dependence on order is visible in the data.
4. The same for every renderer (`metal`, `metal_in_place`,
   `vello_hybrid`, compute Vello), so the comparison is like for
   like.
5. Keep everything else: the checks before timing, child processes,
   the TSV's columns (add columns at the end only), `--runs`,
   `--only`, `--pause`, `--gap`.

## Rules

Change only `spinext/crates/spinext-metal/examples/reference_timing.rs`.
Another agent is editing `src/` and using the GPU: if the crate does
not build at some moment, wait and retry (or build the example in a
copy of the tree at `HEAD` under
`/private/tmp/claude-501/s/206079216828/scratchpad/p1b/` made with
`git worktree add --detach`, removed with `git worktree remove
--force` when you finish; your edit still lands in the main
worktree's file). GPU commands one at a time under the lock
(`until mkdir /private/tmp/claude-501/s/206079216828/scratchpad/gpu.lock 2>/dev/null; do sleep 20; done`,
`rmdir` after, also on failure). You commit nothing; never
`git stash`, `git checkout`, `git restore`, `git add -A`; never
`cargo fmt` without `--check` (use `rustfmt --edition 2024` on your
file). `--offline`. **Do not make the full run.**

## Must pass

`rustfmt --check --edition 2024` on the file;
`cargo clippy --offline -p spinext-metal --examples -- -D warnings`;
a short run (`--runs 5 --only glyph/metal,glyph/vello_hybrid`)
showing: `metal`'s window frame back to back is cheaper than its
whole frame, and the two halves (opposite orders) agree within 15%
on every back-to-back row; state the numbers. One mutation: with
the warm-up removed, the two halves disagree (or the window frame
is dearer than the whole one) on that short run.

Reply in at most 200 words: what changed; the short run's Glyph
numbers by half; warm-up lengths seen; the mutation; the full run's
expected duration.
