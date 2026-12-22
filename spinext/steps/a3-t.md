# a3-t: tests and skeletons for design/020 step a3 (`Params::rotation`, `app-counts ratios`)

You are the test agent (D-19): tests and skeletons only; a different
agent builds. Branch `spinext-020` (a2 is `7d05736`, its tables after
it). Design: `design/020-spinext-application-blocks.md` (Approved,
D-98): section 1's list of what is added (`Params` gains `rotation`),
section 7's protocol where it speaks of `rotation`, of the units'
order and of `app-counts ratios --data DIR --out DIR` and
`ratios.tsv` (lines 395 to 420 or so: read the whole section),
section 8, the Steps table's row a3 (its tests: "the per-run ratios
and quartiles of a hand-made samples file; both checksums in the
header; `rotation` absent from the `params` item"), and what the
design says is committed and what is not (D-46, D-47 in
`plan/decisions.md`: `samples.tsv` stays local; committed tables
carry its SHA-256 and size).

How a1 and a2 were done in the same files is the pattern: briefs
`spinext/steps/a1-t.md` (with its rulings), `a1.md`, `a2-t.md` (with
its rulings); `spinext-timing/src/workloads/app_counts.rs` and
`mod.rs`. What is gated: the `ratios` subcommand's code sits behind
the cargo feature `app-blocks`; `Params::rotation` is always compiled
(section 8).

Write:
- Skeletons for what the design names, with `todo!` bodies or values
  that leave today's behaviour: `Params::rotation` (default 0, read
  by the new groups only, absent from the `params` item, the existing
  groups' order unchanged whatever its value: say how the tests pin
  that today), the `ratios` arguments and run, the row type and the
  columns of `ratios.tsv`, the header lines carrying each side's
  samples checksum and size.
- Tests, `#[ignore = "a3"]` where they fail today: the Steps row's
  three, on hand-made `samples.tsv` files in a temporary directory
  (never a real run's file: do not read anything under
  `target/timing-data`); the pairing of runs across the two sides and
  what happens when a side lacks a run or a row (status and message);
  the median, quartiles and range by a stated rule on small odd and
  even counts, with ties; bad arguments (status 2) and a missing or
  unreadable side (status 1); that no process name can reach
  `ratios.tsv` (D-41: the tool reads `samples.tsv` only, never a
  `names.local.tsv`: assert it by a directory that holds a
  `names.local.tsv` with a marker string and a `ratios.tsv` without
  it; your own test's file, written by the test).
- For each test, the wrong implementation it catches. Validate
  against a reference of your own under your scratch directory, with
  mutations, then restore the skeletons (`cmp`).

No GPU in this step: use `TESTS="--lib"`; do not take the GPU lock
except through `check.sh`. No existing test is edited. Where the
design leaves a name, a column, a quartile rule or a status open that
a test needs, **stop and report it with your proposal** (the main
session rules, as in a1-t and a2-t); pin nothing the design does not
fix without saying so as a `READING`.

## Must pass

`TIMING_DEFAULT=1 FEATURES=baselines,app-blocks TESTS="--lib"
IGNORED="--lib" spinext/scripts/check.sh fast OUT spinext-timing` with
the prompt's environment: every stage 0 with the new tests ignored,
`ignored` 101; and, run directly (the script's ignored stage does not
reach feature-gated tests), `cargo test --offline -p spinext-timing
--features baselines,app-blocks --lib -- --ignored`: the new tests
fail at a skeleton or their assertion, none from a compile error.

## Report

Files; skeletons with lines; each test, what it asserts and what it
catches; the check's status lines and totals; seconds added; every
`READING`; where you stopped; what the builder needs to know.

## Rulings on what the design leaves open (main session)

1. **Pooling.** A ratio is taken within one run of one side; both
   sides' runs are pooled (the binary against itself: 16 runs a row);
   a run of A is never taken with a run of B. As the tests have it.
2. **Missing data.** As the tests have it: a side with fewer runs is
   counted as it is; a run with one of a pair's rows and not the other
   is status 1 naming side, run and block; a pair one side holds and
   the other does not is status 1; a pair neither holds gives no row;
   no pair present writes the table with no rows.
3. **Names.** Columns `pair row runs median q1 q3 min max`; `pair`
   reads `{num} over {den}`; medians and quartiles by the crate's
   upper convention (`stats::median`, `stats::quartiles`), as
   `compare.tsv`; header keys as `compare.tsv`'s.
4. **The pair list** is empty in a3; each of a4 to a9 adds the pairs
   of its own blocks (its test agent pins them against section 7's
   list).
5. **`tile-copy` does not reverse on odd rotations**: it has no pair,
   and a1's unit stays as built. "These groups" in section 7 are the
   groups whose blocks are paired: `text`, `text-baselines`,
   `first-heavy`, `game`.
6. **Existing groups' order** is pinned by construction (only
   `ordered_blocks` reads the field; only the new groups call it); a4's
   test agent adds the GPU-side check when the first group calls it.
