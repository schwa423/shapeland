# gi1: count how far pixels differ, and what storing it costs (D-158; probe)

Tree: worktree `probe-levels`, branch of the same name, never merged. Study:
`research/spinext-graded-identity.md`; decisions D-157, D-158.

An example or script of its own, on the CPU only, that answers with numbers:

1. **Histograms.** For pairs of results that already exist or can be made
   without new renderer code, pixels differing by 1, 2, 3, ... levels, per
   scene, at coverage and in the finished picture. Pairs: the goldens' scenes
   under the old and the new coverage rule (`spinext-rule` holds the new one);
   a float version of coverage, if one is on an existing probe branch and runs
   on the CPU. Say for each pair what it stands for and what it does not: no
   pair here is a second GPU, and a change of rule is not a device's noise.
2. **Size of a record** (fingerprint, histogram, exact deltas): bytes a scene
   and for all goldens, with a plain encoding of our own (positions as gaps,
   levels packed) and after a general compressor already among our
   dependencies; none is added. Beside it the size of storing the pictures.
3. **How it grows** from coverage to the finished picture, with stacked layers.
4. **Seeded faults**: an edge moved by 1/32 px, one tile shifted, a clamp left
   out. Does the histogram show them where a largest difference would not?

State beforehand which figure would change which point of the study. Results go
to `research/spinext-graded-identity.md` later, by the main session.

While a timing run is on: reading and writing only. Rules: "Rules" of
`spinext/steps/o1.md`.
