# t5f: probe rows are not judged; the busy loop sized from the frame itself; check 2 repeated (findings of t5)

Read `spinext/steps/README.md` first; it is binding, and where it
differs from this brief the brief wins. Then `spinext/steps/t5.md`,
PROGRESS.md's entry "t5 built, checked and committed", and
`design/009-spinext-timing-harness.md` ("Terms": calibration probes;
"Measurement method"). A step that only fixes: you may add unit
tests of your own, each with a mutation listed (D-19). You commit
nothing. No `.metal` change, nothing in `spinext-metal`, no window.

## Findings being fixed

1. `compare.tsv` judges the calibration probes' rows (192 of 322)
   by the established rule. Probes measure the machine, not the
   build; three of the five rows established in A against A were
   probe rows.
2. The busy loop is sized from warm-up medians, which were far
   below the timed frames' values on some spans (tile copy 850 µs
   against 4 ms), so "5%" was about 1% there.
3. A row that is not established does not say what difference the
   comparison could have seen.

## Build

1. Probe rows (`probe_*`) keep their figures in `compare.tsv` but
   get the verdict `probe` and are never counted as established or
   not; the printed table lists, apart from the results, the probe
   rows whose interval excludes 1 as "machine drift between the
   builds' runs", with the blocks they belong to. The docs of
   `compare_rows` say so.
2. The busy loop's length for a span is the fraction times that
   same span's elapsed time at the moment the loop starts (the
   span has its start time; the loop begins at the span's end), so
   the fraction holds frame by frame. Bounds as now (clock, 20M
   iterations, 50 ms). The plan item in `runs.tsv` says how it is
   sized. Warm-up sizing goes away if nothing else needs it.
3. A column `interval_hi_over_lo` in `compare.tsv` (the interval's
   upper end over its lower end; `-` where there is no interval),
   and in the printed table one line per block kind (b2b stage
   rows, paced rows): the median of that column and the share of
   rows under 1.05. Documented as the smallest ratio the comparison
   could have told from 1, roughly.
4. Unit tests of your own for 1 and 3 on hand-made data (each with
   a mutation); a doc example or unit test for the sizing if it has
   a pure part.

## Checks to run (do not tune; report what comes out)

Under the GPU lock, nothing else running, the working tree's
release binary copied to
`/private/tmp/claude-501/s/206079216828/scratchpad/t5f/bin/`, run
directories under that `t5f/`, each in the background with a log:

- A against A with the busy loop at **5%** on B, 16 runs each,
  default blocks, profile v1.
- A against A with the busy loop at **25%** on B, the same.

For each: the touched rows (list them with ratio, interval and
verdict), how many are established, the range of their ratios
against the expected 1.05 or 1.25; untouched non-probe rows
established; probe rows flagged as drift. Also re-summarize
t5's stored A/A directory
(`/private/tmp/claude-501/s/206079216828/scratchpad/t5/aa`, copy it
first, do not write into it) with the new code and give its
counts by verdict.

## May change

Files under `spinext/crates/spinext-timing/src/`. Existing tests
only where an item's documented form changes, each named. Nothing
else.

## Must pass

From the worktree root, each read to its end:

- `cargo fmt --check -p spinext-timing`;
- `cargo clippy --offline --workspace --all-targets -- -D warnings`;
- `cargo clippy --offline --target aarch64-linux-android -p spinext-timing --all-targets -- -D warnings`;
- `RUSTDOCFLAGS="-D warnings" cargo doc --offline --no-deps -p spinext-timing`;
- `cargo test --offline --release -p spinext-timing`: 0 failed, 0 ignored;
- under the lock, `SPINEXT_REQUIRE_METAL=1 cargo test --offline --release -p spinext-timing --test gpu_run`: 0 failed;
- both checks complete (all 64 runs exit 0); `--summarize`
  reproduces each `compare.tsv` byte for byte; no name from a
  `names.local.tsv` in any other file (assert without printing);
- `git --no-pager diff --no-ext-diff --stat` shows only files under
  "May change".

## Reply

At most 300 words: what changed; the 5% and 25% results as above;
the re-summarized A/A counts; the interval widths by block kind;
Must pass results; lines starting `Friction:`.
