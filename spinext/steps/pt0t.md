# pt0t: boxes trimmed to the guard, per-tile's zoom (D-127)

Worktree `../spinext-pt0` (branch `spinext-pt0`, never merged). Form (d)
of `research/spinext-per-tile-slots.md` (sections 1, 2, 4 and 6,
experiment 3). Why now: on Paris 2048 `crossing-back-in` 11.7 M slots are
kept, 2.07 M of them inside the guard G, and a slot costs about 1 ns
(`spinext/reports/data/pt0m-3`).

1. **The form.** A raster's tile box becomes its fill's vertex box cut to
   the frame's G (the surface grown by half each way, as the harness has
   it). What lies right of, above or below the cut box is dropped; **what
   lies left of it is not**: its cover enters at the cut box's column 0,
   or every pixel to its right is wrong. A fill wholly outside G makes no
   slots. Behind a switch of the per-tile path, off by default; with it
   off every byte and count is what it is now.
2. **When a trimmed raster ends.** It serves only views whose visible
   part stays inside the G it was made for. Give the harness that rule;
   say in the report how it does it, and count the rasters made again
   because of it.
3. **Tests first**, then the kernel lines. Against the CPU, switch on
   and off: a fill crossing each edge and each corner of G; one that
   contains G whole; one wholly left of G at rows G holds; one wholly
   outside; fill rules both ways; negative coordinates; the 12 zoom rows'
   hashes. A planted fault (left cover dropped) must fail by name. Each
   kernel touched gets the twice-dispatched test of `steps/pt0k.md`,
   **run without shader validation**, which hides such faults.
4. **Figures.** The 12 staged rows of pt0m with the switch on and off in
   one run, 15 samples: slots, by-slot and by-segment time, `frame_wall`.
   Smoke only. Then say which two builds or switches the judged
   comparison should run (pt0b's two blocks), and that the binary is
   ready; the main session runs it on a quiet machine.

Judged later: under rule I no zoom row above 1.03 of the present path and
Paris 2048 `bench-second` below 1.00, as pt0b. If the crossing is not at
least level, per-tile stays for pans and one-shot shapes.

A GPU case that macOS stops or that times out twice on one kernel ends
the step: save the patch, stop, report. Rules: `steps/o1.md` "Rules",
`steps/night-rules.md` phase 2, "Kernel safety" of `steps/g3.md`, the
last section of `steps/pt0k.md`. Commit nothing but `wip` before a
kernel's first run. Report under 350 words.
