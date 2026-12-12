# Specification check

A Python prototype of `SPEC.md` sections 3 to 7, written by the author
of the specification to validate it. It is not normative and not part
of any implementation; where it and `SPEC.md` disagree, `SPEC.md` wins
and the prototype is wrong.

- `proto.py`: preparation, rasterization, coverage, compositing, damage.
- `validate.py`: the checks behind the specification's properties
  (interior and exterior pixels, the accuracy bound against exact
  rational areas, shared edges, whole-pixel translation, segment order,
  division by 255). `result.txt` is its output from 2026-12-12.
- `examples.py`: prints the numbers used in `SPEC.md` section 9.

Run with `python3 validate.py 4000` from this directory to reproduce
`result.txt` (the argument is the number of random cases per check;
the default is 3000, which gives different counts). It needs only the
standard library.

Because it was written independently of the Rust implementations, its
output also serves as expected data for the conformance fixtures in
`spinext-testkit`.
