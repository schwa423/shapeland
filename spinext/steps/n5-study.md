# n5 study: do not list what an opaque tile hides (present pipeline; counts and a plan, no kernel)

Today `place` writes a key for every (instance, surface tile), the keys
are sorted, and `composite` walks each tile from the top and stops at the
topmost instance that is opaque and covers the whole tile (R41). Keys
below it are made, sorted and never read. Counted before for the
per-tile path (`research/spinext-gpu-scaling-followup.md`, section 10):
31 and 48% of Tiger's list entries, 4 and 12% of Paris's. Opaque layers
are what application windows are made of, so UI scenes should show more.

A change here would touch no pixel, so D-83 item 1 would cover building
it, but **not yet**: the cause of n4's GPU hang (a change to `place`) is
not settled. This study says whether it is worth it, and how.

1. **Count**, on the CPU, exactly, for the scenes at hand: Tiger and
   Paris at both sizes, the `multiapp` scene (all its window counts and
   sizes that exist), the harness's text and typing scenes, the workload
   sessions, and design/020's scenes if they can be counted from
   `../spinext-020` without building into its tree: keys written; keys
   below the tile's topmost opaque full tile; of these, how many belong to
   instances with every tile hidden; keys by kind (solid, edge). Write it
   as a throwaway program outside the tree or as an ignored test, whichever
   is smaller; say which. The rule for "opaque and full" is the
   renderer's own (find it in `place` and `composite`; group opacity and
   clips count).
2. **Where the time is**: from the committed tables, `place`, `sort`,
   `segment` and `composite` on move, zoom and typing frames, and so an
   upper bound of the gain a frame, as a range, by scene. Say what scales
   with keys and what does not (dispatch counts are fixed).
3. **How**: at least (a) a pass over solid keys only that writes a
   per-tile maximum by atomics before keys are written; (b) the same from
   the previous frame's result where the frame allows it; (c) dropping
   keys between the count and write halves of `place`; (d) on the CPU,
   whole instances under a large opaque rectangle. Costs of each: passes,
   atomics, memory, what a frame with nothing opaque pays (it must be
   close to nothing), the limits on contended atomics on tile-based
   Vulkan GPUs, whether damage rectangles interact.
4. **Recommendation**, with a prediction by scene and the figure at which
   it would be reverted.

Rules: `spinext/steps/night-rules.md` phase 2 for compiling (three jobs;
no GPU at all); `steps/o1.md` "Rules". Worktree: read
`/Users/josh/code/shapeland/.claude/worktrees/spinext`; build only outside
it, with a target directory of your own in the scratch folder. Write
`research/spinext-hidden-keys.md` (under 200 lines) in the main worktree.
Report under 300 words.

## Result (2026-12-23)

`research/spinext-hidden-keys.md`: **not worth building now**. Hidden
keys are many but cost 2 to 7 ns each (inferred). This brief was wrong on
one point: `segment`, not `composite`, skips them, so the largest stage
gains nothing. Next, inside design/020's committed runs: stage times for
eight windows at 4K and the side-scroller; go on only if hidden keys are
over 5% of GPU time there.
