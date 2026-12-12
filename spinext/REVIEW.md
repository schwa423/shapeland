# Review settings for Spinext milestones

The counterpart of the work machine's `HARNESS.md` for the
`review-panel` skill, which is used unmodified from
`/Users/josh/fuchsia/local/Flatland2-planning/skills/review-panel/`.

- **Situation:** `own-local`. The change is the milestone's commit
  range on branch `spinext`; the base is the previous milestone's tag
  (for S0, the commit that approved design/003).
- **Repo:** `/Users/josh/code/shapeland` (branch worktree at
  `.claude/worktrees/spinext`).
- **Review directory:** `/Users/josh/code/shapeland/private/reviews/spinext-sN/`,
  revision subdirectory `round1`, `round2`, ...
- **Models:** every agent on Opus 5.5.
- **Roles:** LS, TE, ST, PF, API, RM and CT; BF does not apply. The plan
  checker runs with `design/003-spinext.md` and `spinext/SPEC.md` as the
  plan. Fix rounds run LS, TE and CT on the fix range.
- **Style sources** (where a role file names Fuchsia's style guides):
  `CLAUDE.md` "Engineering conventions", rustfmt, and clippy with
  warnings denied, as `scripts/presubmit.sh` runs them.
- **Decisions:** no decision turn. The standing authorization in
  design/003 ("Milestone review") decides each item; the ledger's
  `Decision:` line cites it. Items that wait for Josh are listed in
  `spinext/reports/sN.md`.
- **Links:** code citations link to the revision worktree
  (`link_sites.py --worktree`).
- **Git diffs:** this machine's git configuration sets `diff.external`
  to a GUI tool. Every `git diff` in the packet build carries
  `--no-ext-diff`; `change.md` tells reviewers to do the same, and the
  control reviewer is told so in a follow-up message, since the stock
  review runs its own `git diff`.
- **Stages run:** packet, panel, synthesis. The readability rewrite and
  the fidelity check (the skill's stages 4 and 5) are not run: with no
  decision turn nobody reads a recommendations file, fix builders work
  from the ledger, and the milestone report presents the items that
  wait for Josh (Josh, 2026-12-12).
- **Files no fix may touch without Josh:** `exact_area.rs` (the oracle)
  and `compare.rs` (the comparison tool), comments included. Ledger
  items that need such an edit wait for him. (For S0, Josh approved
  three `compare.rs` edits on 2026-12-12; they are step s0-f4.)
- **Usage limits:** extra-usage credits are off (Josh, 2026-12-12). An
  agent that fails because the 5-hour limit was reached is not a failed
  step; the run waits for the window to reset and spawns it again.
