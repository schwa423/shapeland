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
frame tables, placing items, validation, settling, clearing, planning. It
comes from one traced run; the span from 16 runs.

The GPU idles for some 18 ms before the timer in this frame, and its clock may
fall. So the staged frame is timed twice: as above, and with the GPU kept busy
until just before the timer by work that touches nothing of the frame's (the
harness's own GPU probe job, repeated). Both are reported; the rule reads the
busy one, since a running zoom does not leave the GPU idle that long.

**B. The short pass.** The arithmetic a run leaves on the CPU, per shape, in
64-bit floats: offset and phase, the placement's constants, the cull, the
three routing decisions, the sums and maxima. A loop over Paris's 50,620
instances, one thread, results kept from being optimized away and compared
with what the demo's own placing computes. Milliseconds a frame, on `zoom` and
`deep-zoom`; the memory it reads laid out as a retained list would hold it.

**Rule, fixed before the run** (Paris, 1280 x 800, `zoom`), on one figure,
the frame a run could reach: *T* = *G* + *B* + 0.5 ms, against the plain
frame of the same run set (24.1 ms with cpu1).

- A design is written if T is at most 16.0 ms **and** the same sum of the 95th
  percentiles (span and pass, the slices at their medians) is at most 16.7 ms.
  The idea ends if T is at least 19.0. Between: Josh decides.
- `deep-zoom` and 2048 x 2048 are reported beside it and decide nothing.
- *G* reads the arm that keeps the GPU busy, which is nearer to a running zoom
  (a GPU left idle is likely slower), *B* the arm whose caches were written
  over before each frame. The other arms are reported.
- *G* is computed by a script from slices of the same block, arm and level, and
  a second time frame by frame inside the traced run; the two must agree within
  0.2 ms.
- The gap between the busy work and the frame's commit is reported beside the
  pass: if the pass is over 1.5 ms longer, the CPU spins the difference before
  the timer and the run is repeated.
- One paced block at 60 Hz of the staged frame and of the pass is reported; it
  decides nothing, and the design has to answer it.
- Known to lean: *G* keeps two small copies and some work per fill that a run
  would not do (too high by at most 0.5 ms);
  `deep-zoom` leaves out clipping its 28 or 29 large shapes (too low). Clips of
  single items, group rows, release and presenting are in neither.

**Phase 1, while a timing run holds the machine: write only.** No cargo,
rustc, GPU, app or window. Commit as `wip`, marked uncompiled. **Phase 2, when
the main session says so:** compile, unit tests, one smoke run, the timing
binary with `build-rev.sh` under the build lock.

Rules: `o1.md` ("Rules (also for steps o2 and o3)"), `night-rules.md`.
