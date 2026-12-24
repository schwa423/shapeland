# Charter: damaged tiles whose pixels do not change

Status: Charter (2026-12-23) · Raised by Josh · OQ-69 · Findings go in
`spinext-same-pixels-damage-findings.md`

A large circle of one colour pans. Nearly all its interior tiles show the
same pixels in both frames, yet they lie in the old and new footprints
and count as damage. Whether that can be avoided depends on the fill as
well as the shape: a gradient or image that moves with the shape changes
those tiles; one fixed to the screen does not.

**Idea to test.** A tile is unchanged if the ordered list of what is drawn
into it is the same in both frames, where an instance that covers the
whole tile contributes only its paint (colour and opacity, or image and
its origin on the surface and the version of its content: an image can be
drawn into again in place), not its position; and everything below the
front-most opaque instance that covers the tile is left out.

**Questions**

1. Of the tiles damaged today, how many have pixels equal to the previous
   frame's (the most any rule could save)? Per session of the nine
   recorded ones, on pans of Tiger and Paris, and on a one-circle scene.
2. How many of those does the idea find, with each part of it alone?
3. How many does a rule find that knows only, per raster and tile row, the
   longest run of wholly covered tiles, at offsets that are not whole
   tiles?
4. What must be known to use it: which frame the target last held (a
   swapchain has two or three), groups, clips, per-frame cost and memory?
   Where would it live: above the renderer on the CPU, or in the GPU's
   stage that already marks solid tiles for the opaque skip?
5. What is saved: compositing time from figures already committed, and
   less for a compositor or a display to redraw or read.

CPU only, on existing recordings; no timing, no change to any crate's
library code. Not in scope: designing it.
