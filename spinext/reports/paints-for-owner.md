# Gradients and placed images, for the owner (design/029)

**What is new.** Spinext can draw linear and radial gradients, and images at any
position, size and angle. All four implementations (reference, SIMD, Metal and
its CPU model) agree byte for byte in every test. Not merged.

**R51, the map.** A paint may carry six integers: an affine map from pixel
centres to places in its image, in steps of 1/4096 texel. The four texels around
the place are blended with 12-bit weights and rounded once. Past the image's edge,
the edge texel repeats. Only the shape and its clip bound such a paint.

**R52, the radial kind.** The same map gives two numbers u and v. The distance
√(u² + v²), rounded down exactly, is the place along a strip of colours.

**A linear gradient is not a rule.** It is R51 on an image one texel high. The
layer above bakes the colour stops into that strip and caches it.

**What stays.** Paints without a map keep their bytes, and every recorded picture,
fixture and kernel hash is unchanged. Ten existing passages of `SPEC.md` gain
limits, errors or wording for maps.

**What can look wrong.**

- Stops closer than a pixel can be tens of levels off, on the pixel or two they
  fall in.
- Long soft gradients show even bands (no dither, D-143).
- Images drawn much smaller than they are shimmer: always four texels.
- Otherwise two-stop gradients are within 0.6 of a level.

**Speed.** Only the early probe was timed. A full-screen gradient cost what a flat
colour does. In a stack of see-through layers, a gradient cost 2.5 to 3 times a
flat one; you saw this and went on (D-149). The kernel as built is not timed,
nor whether ordinary frames kept their speed. Both are owed before merging.

**What I ask.**

1. **Is the text of R51 and R52 right?** (`spinext/SPEC.md` on
   `spinext-paint-core`.) No merge before your yes.
2. **Two departures from design/029: keep them?** My pick: both.
   - The function that makes a map adds half a unit before the rule rounds down.
     Places are then within 0.75 of a step. The design promised 0.65, but its plain
     rounding gives 1.22.
   - A gradient scrolled very far away keeps its correct edge colour, where the
     design would show one middle colour.
3. **Four small edits outside the list you approved: accept them?** My pick: yes;
   no check gets looser.
   - One test finds the image check by number, since a new check follows it.
   - Two tests in `crates/render` adapt to the new kind of item.
   - One more test frame gets an empty map list.

**Not there yet.** Shapeland's own interface has gradients but no image at an
angle. Its window still draws with Vello until design/038.

**Next.** The new coverage rule merges first. Then six conflicting files are
joined, one with care (moving a frame for blurs), and everything checked again.

Figures and every file: `spinext/reports/paints.md`.
