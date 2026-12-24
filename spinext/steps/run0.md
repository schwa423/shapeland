# run0: does the GPU keep its pace when the CPU is out of its way?

A probe on `probe-run` (worktree `../probe-run`, off `spinext`), never merged.
`research/spinext-gpu-placing-findings.md` expects a steady Paris zoom to fall
from about 25 ms to 12.5 to 13.5 if a whole moving scene is handed to the
renderer as one retained list (a *run*). That rests on two guesses.

**A. The staged frame** (section 7 of the findings). Today's kernels and
today's renderer. With the hooks `set_early(false)` and `set_tail_floor(max)`,
placing and commit run before the timer starts; the timed span is the render
call that carries the whole flush, to the GPU's completion. The pixels are
those of the plain frame, checked before timing. An opt-in timing group,
Paris at 1280 x 800 (`zoom`, `crossing-back-in`, `deep-zoom`) and 2048 x 2048
(`zoom`), next to the plain frame of the same view.

*G* is the span less the traced slices a run would not need: writing tables,
frame tables, placing items, validation. It comes from one traced run; the
span from 16 runs.

**B. The short pass.** The arithmetic a run leaves on the CPU, per shape, in
64-bit floats: offset and phase, the placement's constants, the cull, the
three routing decisions, the sums and maxima. A loop over Paris's 50,620
instances, one thread, results kept from being optimized away and compared
with what the demo's own placing computes. Milliseconds a frame, on `zoom` and
`deep-zoom`; the memory it reads laid out as a retained list would hold it.

**Rules, fixed before the run** (Paris, 1280 x 800, `zoom`):

- G at most 13.0 ms: a design is written. At least 16.0: the idea ends.
  Between: Josh decides.
- B over 4 ms: the design has to say how the pass is made cheaper, or the
  expected saving is lowered by the excess.

**Phase 1, while a timing run holds the machine: write only.** No cargo,
rustc, GPU, app or window. Commit as `wip`, marked uncompiled. **Phase 2, when
the main session says so:** compile, unit tests, one smoke run, the timing
binary with `build-rev.sh` under the build lock.

Rules: `o1.md` ("Rules (also for steps o2 and o3)"), `night-rules.md`.
