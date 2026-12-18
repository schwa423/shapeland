# t5g: back-to-back rows are the metric (D-44): paced rows not judged; back-to-back whole-frame rows; t5's checks on them

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. Then decision D-44 in
`plan/decisions.md`, `design/009-spinext-timing-harness.md` as
amended (Summary; Goals 2 and 7; "Measurement method": What is
judged; the step table's row t5), PROGRESS.md's entries on t5 and
t5f, and the crate `spinext/crates/spinext-timing` (`compare`,
`workloads`, `run`). You commit nothing. No `.metal` change,
nothing in `spinext-metal`, no window.

## Build

1. **Paced rows are not judged.** In `compare_rows` a row of a
   paced block (sleep-paced or display-paced) keeps its figures,
   ratio and interval and gets the verdict `paced`; it is counted
   neither as established nor as not. The printed table's counts
   gain `paced N`; established rows are back-to-back rows only; a
   short section after them lists, per paced block, the ratio and
   interval of its wall and GPU rows, headed as reported and not
   judged. Whether a block is paced comes from data the files
   already hold (say which item); it is not guessed from a name if
   an item exists. Docs of `compare_rows`, the header of
   `compare.tsv` and the `Verdict` type say so.
2. **Back-to-back whole-frame blocks** for `metal`: the same frame
   as the paced full redraw (in place, full redraw, paths retained;
   Glyph, Line, Paragraph), rendered with no pause between frames,
   after warm-up, with rows `frame_wall`, `frame_cpu` and `gpu_cb`
   per frame, pixels checked against `cpu` before timing as every
   block is, probes before and after the block (no cadence probes:
   there is no cadence). In the default block set, named so that
   its paced counterpart is evident; the number of timed frames a
   constant near the paced blocks' (choose; say what a block
   costs in seconds). They are back-to-back rows: judged.
3. **The gap** in `summary.tsv`'s printed lines after a run (not a
   new file): per scene, paced over back-to-back for `frame_wall`
   and `gpu_cb`, from that run's own medians, marked as one run's
   value when it is.
4. **The busy loop** applies to the back-to-back whole-frame
   blocks' CPU-side span as it does to the paced blocks'.
5. Unit tests of your own for 1 on hand-made data (a paced row
   whose interval excludes 1 is `paced`, not established; counts),
   each with a mutation (D-19).

## Checks to run (do not tune; report what comes out)

Under the GPU lock, nothing else running, the working tree's
release binary copied to
`/private/tmp/claude-501/s/206079216828/scratchpad/t5g/bin/`, run
directories under that `t5g/`, each in the background with a log:

- **A against A**, 16 runs each, default blocks, profile v1: the
  count of back-to-back rows established, each named with ratio
  and interval, and for each whether its block's probes are listed
  as drift.
- **A against A with the busy loop at 5% on B**, the same: the
  back-to-back whole-frame rows it touches (`frame_wall`,
  `frame_cpu` of the three scenes) with ratio, interval and
  verdict; untouched back-to-back rows established, each with
  whether its block's probes drift.

Also report, from the A/A runs: per scene the gap (paced over
back-to-back, wall and GPU), and the interval width
(`interval_hi_over_lo`) of the new whole-frame rows.

## May change

Files under `spinext/crates/spinext-timing/src/`. Existing tests of
the crate where a documented form changes (the verdict set, the
counts line, the default block list), each named in your reply.
Nothing else.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-timing`;
- `cargo test --offline --release -p spinext-timing`: 0 failed, 0 ignored;
- under the lock, `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p spinext-timing --test gpu_run`: 0 failed, 0 ignored;
- both checks complete (all 64 runs exit 0); `--summarize`
  reproduces each `compare.tsv` byte for byte; no name from a
  `names.local.tsv` in any other file (assert without printing);
- `git --no-pager diff --no-ext-diff --stat` shows only files under
  "May change".

## Reply

At most 300 words: what changed and the item that marks a block
paced; the new blocks' cost; the two checks as above; the gaps;
existing tests edited; Must pass results; `Friction:` lines.
