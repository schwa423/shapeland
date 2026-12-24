# sl4: build design/032, steps a0 to a2 (builder; D-138)

Read design/032 whole, then the parts of design/027 it keeps. Rules: `o1.md`
("Rules (also for steps o2 and o3)"), `night-rules.md`.

**Phase 1, while a timing run holds the machine: write only.** No cargo,
rustc, GPU or app; `rustfmt --check` on single files is fine. The worktree of
`spinext-sl` holds an uncommitted, staged merge: read it, do not change it.
Work in a copy of its `spinext/crates` in the scratch directory `sl4/`, with
the test patches of `sl4-t/` applied there for reading. Write a0 (core), a1
(retain) and a2 (demo) in order, and hand them over as three patches against
the staged tree, code only, each passing `git apply --check` after the one
before it. Do not edit the tests; say where one seems wrong against the
design.

**Phase 2, when the main session says so:** in the worktree, compile and test
the base alone first (the main session commits it), then a patch and its tests
at a time: `fast` tier for the crates touched, the mutations listed in the
tests, the GPU cases under the lock.

**Settled here:** the demo's cache stays off by default (section 5), and
nothing in the demo turns sharing on yet: whether it should is OQ-78, after
the merge. The merge needs no window code.

## From the review (2026-12-23), for phase 2

- `Flats::request_path`'s doc: turning sharing off and on frees shared flats
  only. A changed path under an old id needs a new id or `take_all_flats`.
- Add a unit test of `SharedBits::of` beside it: for 35,876 dense ids, and ids
  that are multiples of 3, the share of bits set stays under 6% (the reviewer
  reckoned 3.4%), so a table that always says "maybe" is caught.
- Every `git diff` is `git --no-pager diff --no-ext-diff`: the plain form opens
  a window here.
