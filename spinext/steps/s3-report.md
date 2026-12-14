# s3-report: the S3 milestone report

Write `spinext/reports/s3.md`, the report of milestone S3 (`simd`), for
Josh, who follows summaries and does not read the artifacts: define
each term, lead with results, and state what is unverified.

## Read

- `spinext/reports/clips.md`: the model for sections, tone and level
  of detail. Use the same section set where it applies (Terms, Summary,
  Delivered, Headline measurements, Review, Decisions Josh made,
  Changes to protected tests and check inputs, Departures and things
  the main session did itself, Unverified or known to be weak, Waiting
  for Josh, What comes next).
- `design/003-spinext.md`: the S3 row of "Milestones", "Layout",
  clarification 9 and the 2026-12-13 amendments.
- `plan/decisions.md`: D-15 to D-20.
- `spinext/PROGRESS.md`: the log entries from "2026-12-13 17:35" to
  the end. They are the record of what was built, checked, found and
  decided; phrases in bold starting "List these in the S3 report",
  "the S3 report must", "put in `spinext/reports/s3.md`" name things
  this report has to contain.
- `spinext/reports/s3-timing.md` and its data files: every figure you
  quote comes from the note or the data, checked with `python3 -I`.
- `/Users/josh/code/shapeland/private/reviews/spinext-s3/ledger.md`
  and `round1/synthesis.md`, `round2/synthesis.md` there: the review's
  items and decisions. This is private material: summarize it in your
  own words, as `clips.md`'s "Review" section does; quote nothing from
  it verbatim, and cite it only by path.
- `spinext/crates/spinext-simd/` for what was delivered.

## Must contain

- What S3's row required and how each requirement was met: identical
  bytes to `cpu` (which tests show it, at which thread counts and tile
  sizes), and the timing report against `cpu`, resvg, `vello_cpu` and
  Forma.
- Headline figures: 1 thread and 8 threads, scalar and vector kernels,
  plain and rounded windows (the final rounded figures, from run 4),
  whole frames against `vello_cpu` and Forma (run 6), and that
  rasterize does not scale and why (one fill per `rasterize` call).
- New dependencies: `rayon`; dev-dependencies `vello_cpu` (pinned
  revision, its features and what it brings), `resvg`, and `forma`
  with `surpass` from `third_party/fuchsia/` (what was copied, from
  which Fuchsia revision, the manifest differences, D-20, the
  presubmit format line).
- Why `Kernels` is public (ledger C22).
- The review: both rounds, counts by category, what was fixed by which
  step, what was refuted, and what the main session found by its own
  mutations (PROGRESS.md records them per step).
- Follow-ups not done in S3: `close_row` skipping blocks whose factors
  are all 0 or all 255 (ledger D2, with the reviewer's measurement and
  its caveat), stored tiles keeping their raster value (D3),
  per-worker scratch reuse (D4), rasterize taking one fill per call
  (an interface matter for S4's design), the Forma translation's
  range assumption (C27).
- Process facts: s3-5's equality tests were written by the
  implementing agent (D-19 now allows it); the round 1 packet wrongly
  said a test used a renderer from another thread (B2); the s3-3
  builder's first timing figures given to Josh were wrong for the
  scene and were corrected; the SSE2 kernels cannot be compiled on
  this machine and were first compiled, linted and tested by Linux CI
  on the push of `500521b` (run 49220424431, green); Forma's x86-64
  fallback is first built by the next push; resvg is timed only on the
  five corpus scenes (E5); the main session did not look at Forma's
  PNGs itself.
- Decisions Josh made during S3, each in one line with its date.
- Changes to protected tests and check inputs: check 14's new cases
  (what was approved, what was added, the small sideways offsets the
  builder added beyond "vertical"), the one word in `goldens.rs`.

Leave two places for the main session to fill, marked `TODO(main)`:
the outcome of round 2's fix step (s3-f5, running as you write) and
the closing facts (final commit, CI run, tag). In "Waiting for Josh"
list what PROGRESS.md and the ledger show as open at the end (E6; the
round rule question for B7 and B9; the 119 corpus files to raise
after S3; the optional `check-cfg` line).

## Rules

- May change: `spinext/reports/s3.md` only (new file). Do not commit.
- No builds, tests or timing runs: another agent is building in this
  worktree.
- No em-dashes or Unicode ellipsis. Wrap prose at 72 columns as
  `clips.md` does. Do not aim at a length.
- `--no-ext-diff` on every `git diff`; `python3 -I`; nothing under
  `/Users/josh/fuchsia` is read.

Reply in at most 200 words: the sections written, any required item
you could not establish from the sources (say which), and `Friction:`
lines.
