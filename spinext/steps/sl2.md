# sl2: the timing group `shared-levels` (builder; design/027 s2)

Design: `design/027-spinext-shared-levels.md` (**In review, not
approved**; side branch under D-83 item 3), row s2, section 5. Worktree
`../spinext-sl`, crate `spinext-timing`. Tests and skeleton are
committed: `src/workloads/shared_levels.rs`, `shared_levels/{blocks,
tests}.rs`, `tests/shared_levels.rs`, `tests/shared_levels_units.rs`,
`tests/gpu_shared_levels.rs` (18 ignored for `sl2`). Remove the ignores
and nothing else in a test. Rulings: the end of `steps/sl2-t.md`.

- The two `expect(dead_code)` in `blocks.rs` go; `second_items` in
  `bench_second.rs` may become `pub(super)`.
- `SHARED_LEVELS_CAP` stays `None`: s3 sets it on a revision of its own.
- **Two things no test sees; show both:** the check's pixel comparison
  (a fault of your own: one stage's frame altered; the check must fail),
  and that the `simd` reference uses the group's one setting.
- Nothing of set-up, clear or bookkeeping inside the timed frame.

Must pass: row s2's; every existing test unedited; the fast tier for
`spinext-timing` with `FEATURES=baselines`; a smoke run of the group with
the constant `None` and, uncommitted and restored after, at
`Some(16_000_000)` (rows that exist, items, no figures claimed); the
mutations: a clear or set-up in the timed frame; no clear; a clear
between the views; `out-seen` without A; the timed view drawn in the
set-up; levels kept 2; the cap ignored; blocks with a setting of their
own; `cap_retired` 0 or every release; render times left over; the wrong
frame hashed; `zoom` on the crossing's views; and three of your own.

Binding: `spinext/steps/night-rules.md` phase 2, `steps/o1.md` "Rules".
No commit. Report under 350 words, with the group's default duration.
