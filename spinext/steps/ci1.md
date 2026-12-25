# ci1: `cpu1-C`, kept although two rows read slower twice (investigation, D-170)

Reading only, no build, no timing. The step: the curves of a shape are counted once
instead of twice (`reports/cpu-savings-1.md`). Data: `reports/data/cpu1-C`,
`cpu1-C-2`, and their raw folders under `target/timing-data/`. Never open a
`names.local.tsv`.

Answer, for Josh to decide on:

1. What do the two rows measure (`early_window` of Paris `crossing`, `gpu_gap` of
   `crossing-out`, 2048 x 2048), from the code that writes them?
2. Why did they grow? State the possible causes: work moved inside the frame, a real
   delay, noise, code layout. Say what the per-run data shows for each: is the growth
   in every run, does it follow the saved CPU time, does the frame's end move?
3. Could the growth hurt later: when frames are paced or two are in flight, on a
   slower machine, or once per-tile replaces this path? Does the step live on there?
4. What the step gains, row by row, both runs, all scenes, and its cost in code.
5. Is there a variant that keeps the gain without the growth?

Then the pros and cons in two short lists and a recommendation, or "no clear
winner". Report `spinext/reports/cpu1-c-investigated.md`, at most 500 words and one
table. Do not lean towards keeping it because it is already in.
