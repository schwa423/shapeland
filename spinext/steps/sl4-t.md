# sl4-t: prepare design/032 (test agent; D-138)

Tree: the worktree of branch `spinext-sl`. Read design/032 whole, the parts of
design/027 it keeps, `sl2-t.md`, and the rules in `o1.md` ("Rules (also for
steps o2 and o3)") and `d025.md` ("Rules"). **A timing run holds the machine:
no cargo, rustc, GPU or app until the main session says so.** `rustfmt
--check` on single files is fine.

1. **Base.** A merge of `spinext` is in progress there, uncommitted, with
   conflicts in `run.rs`, `workloads/host.rs` and `workloads/mod.rs` of
   `spinext-timing`: both sides added a group. Keep both groups in every place
   (lists, docs, matches, imports), in `spinext`'s order with `shared-levels`
   last. `git add` the three files; do not commit. List anything outside the
   conflicts that the merge may have broken without a marker (a changed
   signature, a new match arm needed).
2. **Tests of a0, a1 and a2**, from the design's "Testing plan" and "Steps",
   not from any implementation. They cannot be in the tree yet, since the base
   must compile and pass first: write them as patch files against the merged
   tree in the scratch directory `sl4-t/`, one a step, each checked with `git
   apply --check`. Name the public items they need exactly as the design does.
3. The mutations each test should catch, a line each.

Report picks you had to make where the design is open.
