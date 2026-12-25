# Specification check

A Python prototype of `SPEC.md` sections 3 to 7, with images (R49) and
paints (R50), written by the author
of the specification to validate it; its rasterizer (section 4) was
written from the text alone, by a writer who had seen no other
implementation of that rule. It is part of the test kit: it is
the source of the conformance fixtures of `spinext-testkit`, so it is
kept and maintained, not thrown away. It is not normative and not part
of any implementation; where it and `SPEC.md` disagree, `SPEC.md` wins
and the prototype is wrong. What happens when an implementation
disagrees with a fixture is set out in `design/003-spinext.md`,
paragraph "Fixtures from the prototype".

- `proto.py`: preparation, rasterization, coverage, compositing
  (including group clips, the factor and pass-through of R48, and
  paints: R7's checks of them, R50's value, R38's source), damage.
- `validate.py`: the checks behind the specification's properties
  (interior and exterior pixels, the accuracy bound against exact
  rational areas, shared edges, whole-pixel translation, segment order,
  division by 255, R48's factor over all 65536 pairs), the checks of the
  rasterization rule (every end, K, T, q and pair of a band piece against
  rationals, at ties, at the threshold of q, at R7's limits and at
  negative coordinates; P1 to P4, R31, R35 and step 4 of R36's
  derivation on closed polygons; and equality with the rule replaced
  where R26 claims it), and the checks of
  design/024's Appendix B on images: R50 against rationals, against a
  rule with 12 fraction bits and against tent weights, every pair of
  weights, coverage paints, the clamp, P7 to P9 (P8 also on whole
  frames) and the pixels that read a texel. `result.txt` is its output.
- `examples.py`: prints the numbers used in `SPEC.md` section 9, and
  asserts those of examples 9.1 to 9.3, 9.7 to 9.9 and 9.11 and R48's
  factor claim.
  Run it with `python3 examples.py`; it stops with an assertion error on
  any number that differs from the SPEC.
- `gen_fixtures.py`: writes the conformance fixtures (all five files, or
  those named on the command line; with `--compare` it writes nothing
  and lists the cases that would change),
  `spinext/crates/spinext-testkit/fixtures/{prepare,raster,frame}.json`,
  the frames with group clips,
  `spinext/crates/spinext-testkit/fixtures-clip/frame-clip.json`, and
  the frames with images,
  `spinext/crates/spinext-testkit/fixtures-image/frame-image.json`. The
  clip and image files are each in their own directory, and
  `check-fixtures.sh` checks all three directories. The generator
  asserts R15 (contiguity) for every frame case, since the prototype
  renders without checking it. In the clip file each case has, besides
  the fields of `frame.json`, `group_clips`: one entry per group, in the order of
  `groups`, either `null` or `{"raster": k, "dx": dx, "dy": dy}` with k
  an index into the case's `rasters`. The generator asserts that the P5
  and P6 pairs in it have equal expected targets and that the example
  cases give the SPEC's numbers.

  In the image file each case has, besides the fields of
  `frame-clip.json`:
  - `images`: each `{"width", "height", "kind", "opaque", "texels"}`.
    `kind` is `"color"` or `"coverage"`; `opaque` is R49's mark, always
    `false` for a coverage image; `texels` is a hex string, rows from the
    top with no padding, 4 bytes (r, g, b, a) a colour texel and 1 a
    coverage texel. Colour texels may break R5.
  - `paints`: each `{"instance": k, "image": n, "source": [u0, v0, u1,
    v1], "origin": [ax, ay], "m": m}`, with k an index into `instances`
    and n into `images`, in increasing order of k.

  Every case is valid under R7. Both lists may be empty, as in the P7
  frames without a paint. The cases whose names begin with
  `r46-`, `p7-`, `p8-` and `p9-` come in pairs, one after the other, with
  equal `previous`, `damage` and `expected` (asserted by the generator).

Run with `python3 validate.py 4000` from this directory to reproduce
`result.txt` (the argument is the number of random cases per check of
sections 3 to 5; the default is 3000, which gives different counts; the
checks of the rasterization rule and of images do not depend on it). It needs only the standard library.

The image part is not independent of the design's own checks: `proto.py`'s
author had read the program behind design/024's Appendix B before writing
it, and `validate.py` takes that program's seed and order of draws for the
pixel and weight checks, so those two counts equal Appendix B's by
construction. The same two checks also run from a second seed, whose
counts are printed beside the first.

Because it was written independently of the Rust implementations, its
output serves as expected data for the conformance fixtures in
`spinext-testkit`. `spinext/scripts/check-fixtures.sh` regenerates the
fixtures in place and fails, naming the files that differ, unless the
result is byte-identical to what is committed; run it after any change
to `proto.py` or `gen_fixtures.py`. It does not touch
`fixtures/flatten.json`, which `spinext-testkit`'s
`tests/flat_reference.rs` writes and checks.
