# p7a: the gradients' package for Josh, and the report's frame (design/029, step p7)

Branch `spinext-paint-core` (fba924ca), worktree `../spinext-paint-core`. Writing only.

1. `spinext/reports/paints.md`: design/029's report. A row for every prediction and
   every must-pass, with its figure and source, or "not measured: command X, on a quiet
   machine". What the steps found that the design did not foresee, briefly.
2. The final list for the merge after the new coverage rule (step r5): every file that
   differs from `spinext`, grouped as design/029's "What approval covers" names them;
   every existing test line changed, by name; which goldens must be made again after r5
   (`goldens-maps.txt`, `map/windows`) and with which command; which files conflict with
   `spinext-rule` (`git merge-tree`, no checkout).
3. The page for Josh, at most 500 words, plain, for a graphics expert who has not
   followed the steps: what the two new rules (R51, R52) say, what stays, what he is
   asked. From `p1-for-owner.md`, brought up to what was built.

Verify counts from the tree, not from reports. Commit `wip` by path on that branch.
