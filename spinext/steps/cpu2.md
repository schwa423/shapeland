# cpu2: more small CPU savings that change no behaviour

D-83 item 1; `research/spinext-cpu-frame-cost-findings.md`, sections 2 and 4.
Branch `spinext-cpu2` (worktree `../spinext-cpu2`, off `spinext`). Rules:
"Rules (also for steps o2 and o3)" of `o1.md`. What `cpu1.md` builds is not
touched here; its first saving (A) was timed and is kept.

## Builds, each a separate patch that stands alone

- **D. The exact culling box only where the cheap one cannot decide** (item
  12; `demo/frame.rs`). The box from the four corners contains the exact one.
  Wholly outside the guard rectangle, or wholly inside it and under the
  oversize limit: it decides alone. Otherwise the exact box, as today. Every
  decision and every count is the same as today, infinite and huge
  coordinates included. The proof of containment, **in floating point as
  computed, not only in exact numbers**, is written beside the code; where
  rounding could break it, the cheap box is widened or the exact one used.
- **E. Items 3 to 7 of section 2, those that hold up on reading:** the
  placed list not copied to change its type; record lookups a shape done
  once; the frame not copied when no move can follow; releases handed over
  together. One patch each, smallest first. Leave out any that needs a
  public interface changed, a documented order changed, or more than about
  60 lines, and say why.

## Must pass

D: a test against today's decision as a plain model, on random paths and
matrices (rotated, skewed, mirrored, near the guard's edge by single
floating-point steps, huge, infinite, not a number), with a count that shows
each of the three outcomes was reached. E: a test for each where a mistake
could show. Every existing test.

## Judged later, each alone against its base

16 runs a side. D: `bench` and `bench-second`, kept if the deep zoom or a
full redraw of Paris is at least 1 ms faster; each of E: `bench-second`, kept
if a `frame_cpu` row is established faster. Any is dropped if a row is
established slower twice (D-66).

## Now: written, not compiled

A timing run holds the machine: **no cargo, no rustc, no GPU, no app**, and
nothing that opens a window.
