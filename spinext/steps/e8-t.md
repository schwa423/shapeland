# e8-t: tests for the backdrop blur (test agent; design/022 section 6)

Design/022 is approved with step e8: the measurement, then the kind. The
judged measurement is running; it settles only the limit on how many or how
large, so **the limit is a value handed in, in one place, and no test fixes
its number.** `research/spinext-backdrop-limit.md` says which two forms it may
take (a count, or a budget by area).

**Scope:** what step e6 gave `Blur`, for `BackdropBlur { sigma }`: the crate
`spinext-effects`, the CPU reference and Metal, and the demo's cards with one
glass panel over them. Not: the scene graph, sessions, grants between them,
planes, the gate. Where section 6 needs one of those, the caller hands the
answer in (which items are beneath), and the tests say so.

Tests, from sections 1, 4, 5 and 6 and not from any code:

1. what is beneath: order, the root that stops it, the node's own content left
   out, no clip is an error;
2. pixels: equal to the CPU reference rule used for `Blur`; equal to a scene
   drawn by hand as two lists; the frame's own items drawn once;
3. kept or remade: nothing beneath changed, a change beneath inside and
   outside the grown region, a reorder, a move of the panel by whole pixels
   (a miss), a sigma change;
4. damage grown by the reach, within the region;
5. over the limit: the content over the sharp backdrop, decided from the scene
   alone, and the same whatever is kept;
6. scratch and kept bytes count toward the allowance as `Blur`'s do.

**Write only:** a timing run holds the machine. No cargo, rustc, GPU, app or
window. Work in a copy of `spinext/crates` in the scratch directory `e8-t/`;
hand over patches: the interface as empty outlines, then tests marked
`#[ignore = "e8"]`. Kernel tests follow `pt0k.md`'s last section.
