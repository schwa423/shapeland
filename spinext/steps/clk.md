# clk: does the time of the first commit set the GPU's clock? (probe)

`research/spinext-shared-levels-gpu.md`: with straight-edged shapes shared,
Paris's cold zoom in does the same GPU work 1.8 ms slower, at lower clock
levels, and the levels follow when the frame's first early commit falls. The
note names the measurement that would settle it. This step writes it.

A probe on a branch that is never merged: the sharing build, with an option
of the harness that makes the CPU spin for a given time just before the first
early commit of each timed frame. Two builds are not needed: one binary, the
option at 0 and at the note's figure, taken in turn within a run. The spin is
recorded, so `frame_wall` can be read with it taken off. No renderer code
changes when the option is absent.

Predictions, fixed now: if the time of the first commit sets the clock, the
shares by clock level with the spin move at least halfway back to the
unshared build's, and the pass at equal level costs the same within 2%. If
the shares move less than a quarter of the way, it is not the cause.

**Now: written, not compiled**, with the exact command to run and the
analysis script. A timing run holds the machine: no cargo, no rustc, no GPU,
no app, nothing that opens a window.
