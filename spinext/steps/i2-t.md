# i2-t: check 15 (images), its loader and generator, and the core's tests (test agent; design/024 row i2, D-19)

Design: `design/024-image-item.md` (approved, D-116): row i2 and its
Appendix C rows, the interface section, "Testing plan". Specification:
`spinext/SPEC.md` on branch `spinext-img` (i1 is committed there). The
fixture's format: `spinext/spec-check/README.md`; do not read
`proto.py`, `gen_fixtures.py` or `validate.py`: your check is written
from the specification.

Worktree `../spinext-img`. Yours in this step:
1. **`spinext-testkit`:** check 15 `Check::Images` with its own entry
   point, outside `Check::ALL` and `run_all`, as check 13 is; the loader
   of `fixtures-image/frame-image.json` as a type and list of its own
   (not in `fixtures::frame_cases()`); a generator of frames with paints
   (both kinds, m = 0 to 8, texels that break R5, atlas rectangles,
   footprints off every edge, opacity, marks, clips, nested groups);
   scenes with images as a type of their own in a new module. Edits in
   protected files (`conformance.rs`, `fixtures.rs`, `generate.rs`,
   `scene.rs`) are exactly those Appendix C names for i2, additions only
   but for the one-line `Frame` literals.
2. **Check 15 must cover R47 item 12 in full:** the fixture; generated
   frames byte-equal to `cpu` when the renderer is not `cpu`; P7 to P9; a
   new image reads zero; every error of R7's image rows and text, in the
   order R7 gives, each "changes nothing" shown by a render after it;
   rectangles written in several uploads against one; an image kept over
   frames against made again; render into an image against the same frame
   drawn and uploaded (R46); damage (items 9 and 10) on such frames. Prove
   it with faulty renderers in the style of the existing checks' tests.
3. **`spinext-core`:** unit tests and the skeleton: ids, `ImageDesc`,
   `ImageKind`, paints, `Frame::paints`, both validators, the errors, the
   three trait methods with refusing defaults, as the design writes them;
   `todo!("i2")` bodies in the validators only, such that every existing
   test passes with no paints.
4. The six `Frame` literals gain `paints`.

"Check 15 fails on every renderer at `NoImages` only": a test says so for
`cpu`, `simd` and `metal`, to be turned round in i3 to i5.

Rulings: the two unclear sentences in `steps/i1.md` wait for the owner;
write `ImageDesc` as the design does, and test neither meaning. "Paints
at most instances" needs no error of its own.

Binding: `spinext/steps/night-rules.md` phase 2 (compile, three jobs, GPU
under the lock), `steps/o1.md` "Rules". Goldens and existing fixtures are
not touched. A reference implementation for your own check stays outside
the tree. Every open point with a proposal. Report under 350 words with a
mutation list for the builder and what i3's builder may read.
