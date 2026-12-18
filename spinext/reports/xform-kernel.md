# The integer transform kernel against a float one (experiment x12b)

Design: [design/012](../../design/012-spinext-retention.md), "The
experiment before the build", part (b); decisions D-56 and D-57
(the integer form stands if its kernel takes at most 1.5 times the
float kernel's GPU time and at most 20 microseconds more at the Line
scene's point count). Method as
[design/009](../../design/009-spinext-timing-harness.md). Figures are
**[M]** (measured here) or **[I]** (inferred). Nothing was tuned after
the runs.

## Result

**The integer kernel is inside D-57's threshold: at 73,709 points it
takes 1.16 times the float kernel's GPU time and 1.3 microseconds
more.**

Medians of 32 run medians, microseconds of GPU time per command
buffer; intervals are 95% bootstrap intervals over runs [M]:

| Points | `int_gpu` | `float_gpu` | ratio of medians | per-run difference | per-run ratio, min to max |
|---|---|---|---|---|---|
| 73,709 | 9.96 | 8.60 | 1.157 [1.147, 1.162] | 1.29 [1.27, 1.33] | 1.110 to 1.176 |
| 737,090 | 31.50 | 28.46 | 1.107 [1.104, 1.107] | 3.00 [2.96, 3.02] | 1.099 to 1.112 |

- D-57's bounds at 73,709 points: ratio at most 1.5 (measured 1.157),
  difference at most 20 µs (measured 1.29). Every one of the 32 runs
  is inside both [M].
- Ten times the points take about 3.2 times the GPU time for both
  kernels: at these sizes a fixed cost of the dispatch is a large part
  of each figure [I]. Per added point the integer kernel costs about
  32.5 ps and the float kernel 29.9 ps ((31.50 - 9.96) / 663,381 and
  (28.46 - 8.60) / 663,381) [I].
- The wall time of one command buffer, committed and waited for, is
  about 230 to 280 µs in both [M]: the GPU's own time is a small part
  of it, so in a frame the kernel's cost is set by whether it joins a
  command buffer that exists anyway, not by the multiplies [I].

## What was run

- Commit `7bf1156` (the experiment's files; the binary was built at
  `1ffd29b`, which differs by the run log only). Kernels in
  `spinext-metal/src/xform.metal`, compiled only by the experiment:
  - integer: stored point as two signed 32-bit integers; per fill
    A00, A01, A10, A11, C_x, C_y and the shift k as 64-bit integers;
    `S_x = (A00*q_x + A01*q_y) + C_x`, `X = (S_x + 2^(k-1)) >> k`
    (arithmetic shift), likewise Y; Metal's `long` throughout;
  - float: stored point as two 32-bit floats, per fill a 2 x 2 matrix
    and offset, two `fma` per coordinate, `rint` (ties to even). A
    speed reference only: its rounding is not the rule's.
  Both read a per-point fill index and the per-fill table; one thread
  per point; every index clamped against a count the CPU wrote.
- Data: seeded points over the full stored range (|q| up to 2^29) on
  Line's 122 fills, with transforms whose shift covers k = 35 to 39
  (20, 20, 20, 20 and 42 fills), each passing the design's per-fill
  check computed in 128-bit integers.
- Check before timing: the integer kernel's output equals the CPU
  function `transform_point` on every point at both sizes, byte for
  byte; the float kernel's is within 226 subpixels of it (largest
  seen 25) [M, the builder's run].
- Blocks `--blocks xform`: within a block the two kernels alternate,
  command buffer by command buffer, back to back, so both see the same
  GPU state. `compare BIN BIN --name x12b --runs 16 --blocks xform`
  (one binary as both sides: 32 runs), 05:43 to 05:48 PST on
  2026-12-18; one 90 s pause at the start for load (1-minute load
  average 2.83 [M]). The harness's own table compares the two sides,
  which are the same binary: no row established either way, as it
  should be [M]. The ratio and difference above are computed from the
  32 runs' medians in the samples files (not in git, D-46; their
  SHA-256 and sizes are in [data/x12b/compare.tsv](data/x12b/)).
- No process name but the harness's is in the tables (34 names
  checked, 5 files, 0 hits).

## Notes

- The GPU probe before each block read 255 to 853 µs across runs
  (quartiles 257 and 848 at the first block) and 255 after [M]: the
  three levels of [dm5.md](dm5.md) again, at the start of a run.
  Alternating the kernels is what keeps this out of the ratio.
- The builder's derivation, not checked here: for a fill meeting R17
  the error bound in the per-fill check keeps k at 37 or more, so the
  data's k = 35 and 36 fills use origins far outside R17 (about 2^21
  to 2^22.5 px). The kernel's arithmetic does not depend on which k a
  fill has.

## Not known

- Whether Metal's 64-bit multiply is one instruction on this GPU or
  is lowered to 32-bit ones; the measurement bounds its cost either
  way.
- The cost on another GPU or backend (OQ-38: a backend without 64-bit
  integers carries two 32-bit halves).
- Part (a) of the experiment (the kernel against the CPU function on
  about 10^7 points from the corpus and the multi-app scenes) is a
  separate test.
