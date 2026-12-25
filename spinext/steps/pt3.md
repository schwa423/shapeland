# pt3: per-tile's frame part on the GPU (design/034 step t3, design/037) - builder

Tree `../spinext-pt3`, branch `spinext-pt3`. Tests by another agent, brief `pt3-t.md`:
you mend the names in its table, remove its stub and the `#[ignore = "t3"]` lines, and
change no assertion; a test you think wrong is reported, with evidence.

**Build**: `src/per_tile_frame.metal` and the Rust that runs it: the stages of
`src/model/per_tile/frame.rs` and `blend.rs`, one kernel each, with the model's names;
the page chosen once a slot in the blend, and the hook that forces 1 or 8 pages. The
model is the witness: where a kernel must differ in method, the reason stands beside it.
The probe's kernels (`spinext-pt0`) may be taken from.

**Fixed before you start:**

1. Run in order and waited for: no early commits, no second frame in flight (t4, t8).
2. The number of dispatches is constant for a frame, whatever is in it (D-84).
3. A list longer than t3 handles, images and paints: an `Error`, the target untouched.
4. Work a tile is bounded by what the tile holds; an opaque covered slot ends the walk
   from the front if the model does so.
5. No real calls, no reciprocal by `mulhi`, no 64-bit integer, no subgroup operation, at
   most 128 threads a group and 16 KB of shared memory.
6. The default path stays sort-based and its kernels keep their hashes.

**Must pass**: the tests; the existing suites with the feature `per-tile-default`, but
for the named list of what waits; the existing suites without it, unchanged; the timing
command ready, not run.

**Now: writing only** while a timing run is under way: no cargo, rustc, xcrun or GPU.
Commit `wip` when the code is written and read through once against the model, stage by
stage, and hand back; I say when to compile (at most 3 jobs). GPU work then only under
the lock, small cases first; a case that times out twice stops the work.

Rules: `o1.md` "Rules"; "Kernel safety" of `g3.md`; `pt0k.md`'s last section.
