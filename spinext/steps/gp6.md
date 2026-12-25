# gp6: gradients from stops, above the renderer (design/029, step p6)

Branch `spinext-paint-core` (p3 to p5 are done there). Read design/029 whole; the
step is its section on the ramp writer and cache, "Colour" where it speaks of bytes,
section 5 on damage and moving origins, and the row p6. Then `crates/render/src/`
(the item kinds, capabilities, how an image item reaches Vello and Spinext, damage)
and design/024's step i6, whose form this step follows.

Build:

1. **The ramp writer:** a pure function from stops and the drawn length to K and the
   texels. No clock, no renderer, no state.
2. **The cache:** keyed by stops and K, rows of an atlas image, a row never
   rewritten while an item of the last frame names it, unused rows reused, a second
   image when full.
3. **The map from a gradient's own coordinates** (two points; a centre and radii) and
   the item's transform to R51's six integers, origins kept on the surface.
4. **Items of `crates/render`:** fill a shape with a linear or a radial gradient,
   behind a capability; Spinext through maps, Vello with its own gradients. Sweep is
   refused by name. A renderer that lacks the capability refuses, as for images.

Where the design leaves a choice open, take the smaller, write the reason at the
code, and list it in the hand-back. The boundary stays narrow: no renderer type in
the item, nothing Forma could not refuse (CLAUDE.md).

Must pass: a damaged frame equals a full one; the ramp's errors within section 3's
figures; equal rows mean equal pixels (section 5); refusals change nothing.

Tests: the builder's own in the modules; a second set by another agent from the
design alone, in `scratchpad/gp6-t/`, taken in by the builder at the end without
loosening a check.

Rules: `spinext/steps/evening-1224.md`. A long timing run starts tonight: when the
main session says so, no compiling and no running, writing only.
