# pt2: per-tile's raster part on the GPU (design/034 step t2, design/037) - builder

Tree `../spinext-pt2`, branch `spinext-pt2` (chunks model joined with the new rule; its
CPU model tests pass). Tests: 41970c5d, by another agent, brief `pt2-t.md`. You mend
the names in `spinext-metal/tests/per_tile_gpu/names.rs`, remove its stub and the
`#[ignore = "t2"]` lines, and change no assertion; a test you think wrong is reported.

**Build**: `src/per_tile*.metal` and the Rust that runs them: the model's stages, one
kernel each, `src/model/`'s names; `Path` at creation; the refusals; the hooks of the
tests' table; the timing's `Direct` form behind the hooks only. The model is the
witness: where a kernel must differ in method, the reason stands beside it. The
probe's kernels (`spinext-pt0`) may be taken from, with the three known lessons: no
real calls, no reciprocal by `mulhi`, both dispatches the same.

**Rulings on what the tests' author found open:**

1. `Release::ByShape` is the default, in the model too (D-173).
2. Exact wide products by `mulhi` with the low word beside it are allowed; reciprocals not.
3. The per-tile scan is its own kernel, at most 128 threads.
4. **How the old suites run on per-tile.** 66 calls use `MetalRenderer::new()`, so a
   variable read by the hooks misses them, and design/034 forbids that a stray variable
   changes a user's renderer. So: a cargo feature of `spinext-metal`,
   `per-tile-default`, off by default, makes `new()` choose `PerTile`. No library turns
   it on; the full check gets a stage with it at t3. The hooks' variable stays.
5. The pool's books are the model's `SlotPool`, used by the renderer as they are.
6. A slot past 4,096 records: an `Error` until t6. A split shape: through the chain hook
   now, whole in t6.
7. A plain frame: `Error::Unsupported` until t3, the target untouched.
8. `SPEC.md` R47 item 2: write the patch as `spinext/reports/per-tile/r47-item2.patch`,
   not applied; it goes to Josh with the merge.

**Must pass**: the tests; the kernel rules; each stage equal to the model; the timing
command ready, not run.

**Now: writing only** while a timing run is under way: no cargo, rustc, xcrun or GPU.
Commit `wip` when the code is written and read through once against the model, stage by
stage, and hand back; I say when to compile (at most 3 jobs), then you go on. GPU work
then only under the lock, small cases first; a case that times out twice stops the work.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section.
