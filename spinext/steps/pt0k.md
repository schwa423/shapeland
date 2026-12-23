# pt0k: find why a build of the per-tile kernels gave varying pixels (reader, nothing run)

Worktree `../spinext-pt0` (branch `spinext-pt0`, read only). The
per-tile probe of design/023: `spinext/crates/spinext-metal/src/`,
`*.metal` files of the per-tile path and `renderer/per_tile/`.

**Observed (pt0b's builder).** With the one function `pt_div_wide`
marked noinline (an attribute, same arithmetic), in a separate binary,
the block check on Tiger 2048 × 2048, `bench-zoom`, staged, found that
the same view drawn twice differs: at 202 and 204 pixels with the
`mulhi` form and at 7 and 15 with the floor form, in 4 runs of 4. No GPU
error, no timeout. The committed build, where the compiler inlines it,
repeated exactly in every check (Tiger and Paris, both sizes, three
kinds, items shuffled) and equals the CPU reference.

**Question.** Is there a fault in our kernels, or in how the renderer
encodes them, that the inlined build happens to hide? A frame that
differs from itself means a race, a read of memory nothing wrote, a
result that depends on order or on SIMD-group composition, stack or
register pressure cutting a limit, or a compiler or driver fault. Look
for the first four in particular:

- every buffer a per-tile kernel reads: who wrote each word before, in
  this frame, with which barrier or hazard tracking between; words
  reserved and not written; slots reused between chains and frames;
- atomics: memory order against the plain reads that follow them;
- threadgroup memory: initialised by all threads before it is read,
  barriers with the right flags, sizes against the pipeline's limits;
- `simd_*` operations and code that assumes a SIMD width or that all
  threads of a group reach a point (a noinline call may change which
  threads run together, and `maxTotalThreadsPerThreadgroup` of the
  pipeline: does the encoder read it, or assume a number?);
- arithmetic whose result is undefined (shifts by 32 or more, division
  by zero, overflow of signed values, out-of-range float to int) in the
  function or its callers;
- the difference between `mulhi`'s and the floor form's counts of
  varying pixels: what does it say about where the fault sits?

For each candidate: file and line, the sequence of events that gives a
wrong word, why inlining would hide it, how likely, and **the cheapest
experiment that would confirm or refute it** (the main session runs
those, smallest input first, under the kernel safety rules of
`steps/g3.md`). Say plainly if you find none. Known facts are only those
above; `scratchpad/pt0b/REPORT.md` lines 35 to 40 hold the builder's own
words.

Rules: reading only (section "Rules" of `steps/d025.md`); no cargo, no
GPU, no edit; a timing run may be in progress. Report under 600 words,
most likely first.
