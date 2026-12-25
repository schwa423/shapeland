# sx1-r: review of design/038 step s1, by reading

Tree `../spinext-sx1` (tip efa17866), read only: `git --no-pager diff --no-ext-diff
spinext-paint-core...spinext-sx1`. Design: `design/038-spinext-behind-shapeland.md` (approved;
only s1 counts). Briefs: `sx1-t.md`, `sx1.md`. All its tests pass on cpu, simd and Metal.

Look for, in this order:

1. **Wrong pixels**: colour order, premultiplied alpha, row stride, sRGB or linear, size changes,
   damage that is too small (a frame that differs from a full redraw), y direction, half-pixel
   offsets, shapes past Spinext's limits (the cut of design/038 Q6).
2. **Boundary**: nothing outside the renderer crates names a Vello, wgpu or Spinext type; the new
   interface names no graphics library; Forma could implement it unmodified (CLAUDE.md).
3. **Vello's path**: unchanged in behaviour and cost when Spinext is not chosen.
4. **Failure**: a lost GPU, a refused scene, a zero-sized window: an error or the last picture,
   never a panic or a stale frame shown as new.
5. **Tests**: for each claim of the design's s1, which test would fail if it were false? Name the
   claims without one. Would the named mutations be caught?
6. Reasons beside questionable choices (D-164); lines more than the step needs.

Terms: `r025.md`. Reading only: no cargo, no GPU, a timing run is under way. Report: verdict,
findings with file:line, a concrete input that shows each, severity (must fix, should fix, note).
