# i5-t: tests and skeleton for images on `metal` (test agent; design/024 row i5, D-19)

Design: `design/024-image-item.md` (approved, D-116): row i5 and its
Appendix C rows, sections 2, 3, 5 and 6, "Testing plan", predictions 4 to
7 and 9. Specification: `SPEC.md` on the branch. i1 and i2 are committed
(core types, check 15, the `RendersIntoImages` trait of the test kit);
`cpu` and `simd` are being built in another worktree (`../spinext-img`),
so here check 15 cannot yet compare with `cpu`: write for it, run what
can run, and list what waits.

Worktree `../spinext-img5` (branch `spinext-img5`), crates
`spinext-metal`, `spinext-testkit` and, for the comparison of frames
without images, nothing new: the existing groups do.

1. **Skeleton** in `spinext-metal`: the pool, image and paint rows, the
   image form of `composite`, the upload kernel, `render_to_image`,
   `image_pass`, and the same in the staged model (`src/model/`), with
   `todo!("i5")` bodies and no new kernel text beyond empty entry points
   if one is needed to compile. **Every existing test passes unedited, and
   a frame without paints encodes what it encodes today** (a test that
   says so: pipelines, bindings, dispatches; the source hash of section 5).
2. **Model first**: check 15 on the model; each clamp of a texel index,
   upload rectangle and row index as a model test. Clamp mutations are
   made in the model only.
3. **GPU cases**, smallest first, through the harness (child process,
   shader validation, timeout): check 15 whole; renders into images;
   uploads staged behind a held frame slot, two of them overlapping, equal
   to `cpu`'s bytes; growth of the pool with a frame in flight; release
   with a frame in flight; an id never used again; limits; m = 0 to 8.
4. **The kernel rule** (`steps/pt0k.md`, last section): no real call, no
   reciprocal by `mulhi`; each new kernel gets a case that dispatches it
   twice on realistic input, negative coordinates included, and compares
   the bytes with each other and with the CPU's.
5. **Goldens of image scenes**: the list and its entry point as Appendix C
   says; **no golden is recorded in this step**, and `goldens.txt` and
   `goldens-flat.txt` are not touched.
6. Check 15 joining `Check::ALL` is i5's own edit, not this step's.

Tests of i5 are ignored for `i5`. Protected files only as Appendix C
names. Rulings on i2-t's open points: all eight proposals stand; the
error order of a render into an image is the one proposed (frame, damage,
image held, size, kind, paint naming it): test it as such, marked as a
ruling the owner has not seen.

Binding: `steps/night-rules.md` phase 2; `steps/o1.md` "Rules"; "Kernel
safety" in `steps/g3.md`. A reference implementation stays outside the
tree, and its kernels run only after a loop and index audit of your own.
Report under 400 words: what waits for i3 and i4, a mutation list, every
open point with a proposal.
