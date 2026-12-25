# tst: the cards check pixel by pixel, and what `cpu` costs our GPU tests

Tree `../spinext-tst`, branch `spinext-tst`, cut from `spinext`. Two agents, one after the
other in this tree, so that the second does not measure while the first builds.

**A. The cards check** (Josh, 2026-12-25). `spinext-timing/src/workloads/cards.rs`: `allowed`
gives one bound for a whole picture, the largest of any pixel in any frame. Give each pixel
its own, for the frame compared: `shadows_over` already counts by pixel; plus 2 within the
panel's region where the kind has one; 0 where nothing of an effect is. `near` takes the
bounds of the frame. A pixel under no effect must then be equal. If the GPU's real frames
fail it anywhere, that is a finding: say where and by how much, loosen nothing. The unit
tests beside it follow (`the_bound_is_the_scenes` keeps its three numbers as the largest);
add one that a pixel three levels off outside every shadow is refused, and one that the same
is refused beneath a single shadow. Say in the module's comment that OQ-117 replaces this by
comparing the effects' images and then asking for equality. Nothing else changes, no timing
row either. Keep it to some 40 lines beside the tests.

**B. What `cpu` costs our GPU tests** (Josh's idea: compare `metal` with `simd` in the place
of the slow `cpu`, once `simd` is shown equal to `cpu`). Measure only; change no test.
1. The full check's logs in `scratchpad/rulefull/out` give each suite's time; `metal.rs` in
   the GPU stage is 427 s of it. For the five longest GPU suites say how much of the time is
   `cpu` rendering, `metal`'s own work, waiting, loading, hashing (a CPU sample of the running
   process with `sample PID`, or timers in a throwaway edit).
2. From that, what `simd` in `cpu`'s place would save, in seconds of the full check, and what
   other savings show (results of `cpu` kept by hash of code and scene, more threads).
3. What is lost: which code `metal` and `simd` share (`spinext-metal` depends on
   `spinext-simd`; name the functions used), so that a fault in it would be in both and only
   `cpu` or the goldens would tell; which GPU tests compare something that no `simd` = `cpu`
   test covers (random scenes, edge cases); and the smallest set to leave on `cpu`.
4. A recommendation of under 300 words, `spinext/reports/test-reference.md`.

Rules: `o1.md` "Rules"; GPU under the lock, short turns; no window; `CARGO_BUILD_JOBS=2`.
Commit `wip tst: ...` by path.
