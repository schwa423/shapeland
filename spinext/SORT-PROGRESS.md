# Sort side track: progress

The GPU radix sort of `design/004-spinext-sort.md` (approved, D-10), on
branch `spinext-sort`, worktree
`/Users/josh/code/shapeland/.claude/worktrees/spinext-sort`. Rules for
its builders: `spinext/steps/sort-rules.md`. Briefs:
`spinext/steps/sort-N.md`. The main run (`spinext/PROGRESS.md` on
branch `spinext`) has priority for usage: a sort step starts only when
no main-run step is waiting to start.

Steps: sort-1 (crate, reference, suite, faulty sorts), sort-2 (Metal
setup, sort with a CPU-side count), sort-3 (`sort_indirect`), sort-4
(bound kernels, measurement table in `spinext/reports/sort.md`), review
(LS, TE, PF, API, control), compare (a reader with Fuchsia's source
writes `research/radix-sort-comparison.md`). The branch merges into
`spinext` after its review, at a milestone boundary of the main run,
and is pushed only as part of `spinext`.

Standing items:

- Builders read no sort implementation (Josh, 2026-12-13: keep the bar
  for the first version). **When sort-4's table exists, ask Josh
  whether the look-back builder may read Gridwise's sort (a download to
  approve), and show him the table before any second-version step.**
- A GPU test that times out twice on the same kernel stops the work.
- Commit this branch before a new kernel first runs.

## Log

- 2026-12-13 01:25 PST: branch and worktree created from `spinext` at
  `7d2d85d` (design/004 said the tag `spinext-s0`; amended in that
  commit, since the tag predates the approved doc and the Rust 1.100
  lint fixes). Rules and the sort-1 brief written. sort-1 has no Metal
  code, so it builds on Linux too.
- 2026-12-13 07:27 PST: **sort-1 done (`d886e31`).** Crate `spinext-sort`, no dependencies: `SortedBits`/`Digit` arithmetic, `SortError`, `sort_reference`, `model` (count, scan, scatter per block), `suite::run(&mut dyn SorterUnderTest) -> Report` with 12 named checks, 14 faulty sorters each caught by its named check. My rerun: fmt, clippy, release and debug tests (32 passed; debug takes 1 min 42 s). My own mutations, all caught: scatter reading a block in reverse, scan summing block by block, digit width always 8, guard check comparing a buffer with itself, stability check disabled. Notes from the builder: the suite needs a newly created sorter (reuse cases run on first use); argument checks run in the order lo, count, A, B, count offset. Brief `sort-2.md` written: Metal sorter with a CPU-side count, kernels in MSL, GPU tests in child processes with timeouts and validation on, `SPINEXT_REQUIRE_METAL`; the builder may make `wip sort-2:` commits before a kernel's first run (the one exception to rule 3). **When sort-2 reports: check that the branch has only `wip sort-2:` commits on top of the brief commit, rerun Must pass, read every `unsafe` block and the kernels' loop bounds, then commit the final state.** Whether GitHub's macOS runners can run Metal compute stays unknown until the branch is merged into `spinext` and pushed.
