# c1-t: tests for design/035's step c1, before the code

Tree: worktree `spinext-cost`, branch of the same name, made from `spinext`.
Read design/035 whole (approved, D-155), then design/022 sections 1, 4 and 6
as amended, `crates/effects/src/allowance.rs`, `limits.rs`, `regions.rs` and
their tests.

**Part 1, now: write only.** A timing run is going on: no cargo, no rustc, no
build, no GPU until the main session says so.

1. `crates/effects/src/cost.rs` and the changed types of `allowance.rs` as
   signatures with `todo!()` bodies, following section 2, 3 and Appendix A:
   the records, `CostLimits`, `Reason`, `Decisions`, who is told what. Each
   figure names its node and its session. The builder may change a name only
   by asking.
2. The tests of the testing plan that belong to this crate, in new files, and
   the existing tests of `crates/effects/tests/allowance.rs` rewritten exactly
   as Appendix A lists them, none loosened: say for each what it asserted
   before and asserts now.
3. By hand, in comments: the bytes of the table in section 4 (scratch once a
   session), a limited client that embeds a session of its own, a session
   whose one effect needs a large scratch beside others.
4. The list of mutations each test must catch.

**Part 2, when told:** compile (tests may fail on `todo!()` only), hand over.

Rules: "Rules" of `spinext/steps/o1.md`; `wip` commits on the branch, by
path; no graphics crate may become a dependency of `shapeland-effects`; a
contradiction in the design is reported, not settled.
