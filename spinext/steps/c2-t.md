# c2-t: second reader and tests for c2 (design/035)

Tree: worktree `spinext-cost2`, from `ac3e77bb` (written, never compiled).
While a timing run is on: reading and writing only.

1. From design/035 alone, write down what an owner of a display and an app are
   told, when, and for which frame; then compare with `costs.rs`, the passes,
   and `ImageRender::gpu_seconds`. Weigh: a time given to the wrong frame,
   effect or session; a time shown to anyone but the owner (question 3 (a)); a
   shared time told as one effect's; a wait or a pass nobody asked for; a
   command buffer kept for ever by a frame that is never ended.
2. `reaches_at_the_limit` (`tests/edge_cases/mod.rs`, 344-345): `Transform`
   becomes `Size` (in `plan/walkthrough.md`). No other existing test is edited
   without its name in Appendix A or D-159.
3. Tests of your own from the design: many frames in flight finishing in order
   and late; a frame dropped; two sessions, one asking; shadows of two sessions
   in one pass; a failed command buffer; costs taken never, once, and late.
4. Missing reasons in comments are should fix (D-164).

The builder's files are not edited. Rules: "Rules" of `spinext/steps/o1.md`.
