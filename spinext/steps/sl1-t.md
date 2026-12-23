# sl1-t: tests for step s1 of design/027, the demo's use of shared flats (test agent, D-19)

Design: `design/027-spinext-shared-levels.md` (**In review, not
approved**; built ahead on `spinext-sl` under D-83 item 3, never merged
before the owner approves it): row s1, sections 1 and 5, "Testing plan"
(New, s1). s0 is built and committed there
(`Layer::set_shared_levels`, `shared_levels`, `flats_shared`,
`Flats::request_flat_shared`, `SHARED_LEVEL`).

Worktree `../spinext-sl`. Write in `spinext-timing` only: a new test
file or files, every item of the row's must-pass, ignored for `sl1`, and
the skeleton that lets them compile (`Stage::set_shared_levels(cap)`,
the per-fill "has no curve" mark found once at load, the closure's
helper with section 1's refusal), `todo!()` bodies behind the setting,
so that everything existing still passes with the setting off. Above
all:
- setting on against off: frames byte for byte, raster hashes, and
  `SecondBuilt` less its flat counts, on `cpu`, `simd` and `metal`, on
  the snippet always and on Tiger and Paris where their files are
  present; over sequences with level crossings in both directions, a
  return to a level seen before, fractional pans, clips if the demo's
  scenes have them, and a change of the setting between two frames;
- the refusal, as a unit test of the helper (the demo itself never takes
  the branch);
- the flat counts, by a model on the snippet: which paths are uploaded,
  held, shared, per frame;
- the mark: a fill counts as curve-free exactly when its path has no
  `QuadTo` or `CubicTo`; paths that are empty, only moves, or closed
  without a line are included;
- a renderer switched to by the stage gets the setting, as with
  `set_levels_kept`; a cleared layer keeps it.

No existing test is edited; no change to `bench-second` or any other
timing group (the group is s2). Binding: `spinext/steps/night-rules.md`,
phase 2 (you may compile now; three build jobs; GPU runs only under the
lock). Check your tests on a reference of your own outside the tree.
Where the design is open, list it with a proposal. Mutations for the
builder as a list. Report under 350 words.
