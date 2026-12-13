# Specification check

A Python prototype of `SPEC.md` sections 3 to 7, written by the author
of the specification to validate it. It is part of the test kit: it is
the source of the conformance fixtures of `spinext-testkit`, so it is
kept and maintained, not thrown away. It is not normative and not part
of any implementation; where it and `SPEC.md` disagree, `SPEC.md` wins
and the prototype is wrong. What happens when an implementation
disagrees with a fixture is set out in `design/003-spinext.md`,
paragraph "Fixtures from the prototype".

- `proto.py`: preparation, rasterization, coverage, compositing
  (including group clips, the factor and pass-through of R48), damage.
- `validate.py`: the checks behind the specification's properties
  (interior and exterior pixels, the accuracy bound against exact
  rational areas, shared edges, whole-pixel translation, segment order,
  division by 255, R48's factor over all 65536 pairs). `result.txt` is
  its output from 2026-12-13.
- `examples.py`: prints the numbers used in `SPEC.md` section 9, and
  asserts those of examples 9.7 to 9.9 and R48's factor claim. Run it
  with `python3 examples.py`; it stops with an assertion error on any
  number that differs from the SPEC.
- `gen_fixtures.py`: writes the conformance fixtures,
  `spinext/crates/spinext-testkit/fixtures/{prepare,raster,frame}.json`,
  and the frames with group clips,
  `spinext/crates/spinext-testkit/fixtures-clip/frame-clip.json`. The
  clip file is in its own directory: the testkit loader reads only the
  three files above by name, and `check-fixtures.sh` checks only the
  `fixtures/` directory, so it regenerates the clip file without
  checking it. In the clip file each case has, besides the fields of
  `frame.json`, `group_clips`: one entry per group, in the order of
  `groups`, either `null` or `{"raster": k, "dx": dx, "dy": dy}` with k
  an index into the case's `rasters`. The generator asserts that the P5
  and P6 pairs in it have equal expected targets and that the example
  cases give the SPEC's numbers.

Run with `python3 validate.py 4000` from this directory to reproduce
`result.txt` (the argument is the number of random cases per check;
the default is 3000, which gives different counts). It needs only the
standard library.

Because it was written independently of the Rust implementations, its
output serves as expected data for the conformance fixtures in
`spinext-testkit`. `spinext/scripts/check-fixtures.sh` regenerates the
fixtures in place and fails, naming the files that differ, unless the
result is byte-identical to what is committed; run it after any change
to `proto.py` or `gen_fixtures.py`.
