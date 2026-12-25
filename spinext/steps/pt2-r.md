# pt2-r: review of per-tile's raster part on the GPU, before it first runs

Reading only, in `../spinext-pt2` (ed22ca0d); builder's brief `pt2.md`, tests' brief
`pt2-t.md`, designs 034 and 037. The code has never been compiled. What it does on a
GPU for the first time must not hang the machine, so look for that first:

1. **Safety**: every loop bounded by a CPU count; every index tested; the indirect
   dispatch (arguments written by a kernel, also 0 groups, and rubbish if the kernel
   before it failed); barriers between dispatches that share a buffer; the counter and
   the ring when a chain is short; threads and shared memory against the limits.
2. **Equality with the model**, stage by stage, the listed departures above all: one
   cut kept for the next row, the two early tests in `pt_cover`, crowded slots.
   Work out hard cases by hand or in a Python model of your own (64-bit wrap, negative
   coordinates, cuts at column edges, chunk and ring ends).
3. **The renderer's side**: page growth and copies (`follow`), lifetimes of buffers
   while the GPU works, what a failed chain leaves in the books, `recover()`.
4. **Will it compile**: Metal address spaces, atomics, `switch` over page pointers,
   real calls left by `static inline`; the Rust by eye.
5. Existing behaviour: nothing of the sort-based path changes, `new()` included.
6. Reasons beside questionable choices (D-164). The tests: any that cannot fail?

Report `spinext/reports/per-tile/review-pt2.md` in that worktree, at most 700 words:
must fix before the first GPU run; must fix; should fix; right.
