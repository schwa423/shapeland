# ovl: how much of a frame could overlap on the GPU (a study on paper)

Reading and writing only: no build, no test, no GPU, no edit but the one
file you write, `research/spinext-overlap.md`.

`spinext/reports/independent-dispatches.md`: dispatches that do not depend
on each other gain a lot when Metal may overlap them. Today every encoder
of `spinext-metal` is serial. Say what a real frame could gain.

1. **The dependencies.** For one frame of the present path and one of the
   per-tile path (branch `spinext-pt0`, worktree `../spinext-pt0`, read
   only), list the dispatches in order with what each reads and writes,
   and draw which must wait for which. Name every place where the order
   comes only from shared scratch, not from data.
2. **The candidates**: chains of one flush; dispatches inside one chain;
   place against rasterize; images rendered or uploaded before the frame;
   clears and small bookkeeping dispatches. For each: what stands in the
   way, the memory it costs, and what bounds the gain.
3. **The bound.** From committed stage times (`spinext/reports/data`) and
   chain counts, the most each candidate can save on Tiger and Paris, both
   sizes, zoom, crossing and pan, and on frames with several images. State
   the rule used, and where m1's ratios are applied to work that is not a
   scan. Say plainly if the whole gain is small.
4. **Cost and risk**: hazards Metal tracks today that would become ours,
   how a missing barrier is caught by a test, what carries to Vulkan.
5. **One pick**, the smallest experiment that would settle it, with the
   figure that would drop it.

Answer first, under 200 lines, marks [M] measured, [R] read in code,
[I] inferred. Rules: section "Rules" of `spinext/steps/d025.md`. Report
under 250 words.
