# ra1: the GPU decides where a shape's coverage goes (study, reading only)

Josh's idea (2026-12-24): the CPU does not know how much a shape needs when it
reserves pool memory, so it reserves a guess, up to 8 times too much. Instead it
could hand out an index at once, and the GPU stores under that index where the
bytes really went.

Much of the indirection exists in the per-tile design: a tile's slot word holds an
offset the GPU's own prefix sum chose. What the CPU still fixes is each chain's
range in the pool, by a bound made before the outline is placed.

Answer, for design/023 and 034 as approved:

1. **What needs the size on the CPU today?** Growth of the pool, the next chain's
   start, release and compaction, the timeline's values, errors, the counters.
   Each: could it take an index, an estimate, or a size read back later?
2. **The forms**, with what each does to memory at the peak, to CPU waits and to
   the number of dispatches: (a) reserve the bound, give the unused tail back when
   the chain's true size is read after it finishes; (b) one GPU counter, each chain
   starting at the true end of the one before; (c) (b) with free ranges the GPU
   itself takes from; (d) pages with a table (OQ-56). A zoom makes everything anew
   in one frame: say for each what the peak is then, from the logged requests
   (`scratchpad/keep/bounds.log`, D-140's log) on the eight rows.
3. **When it does not fit.** The GPU finds out in the middle of a frame. What does
   the frame show, who retries, can a frame be lost, and does the answer stay the
   same bytes in every run? What must the pool hold in spare so that it never
   happens in practice, and from what is that known (last frame's true size)?
   design/030's recovery, R21's errors and the overflow words are at hand.
4. **Order and equality.** Places may differ from run to run; pixels may not. Which
   tests compare pool contents, and what would they compare instead?
5. **Vulkan and phones** (design/026, D-103): robust access, atomics, indirect sizes.
6. **Recommendation**, and when: nothing in t2 to t10 should make it harder later;
   name the lines of 034 that would.

Prior art from the local Vello checkout (read-only) for how it sizes and retries its
buffers: cite the files. Findings at most 1,200 words, summary first, each statement
marked measured, read, cited or inferred: `research/spinext-gpu-allocation.md`.
