# `cpu1-C` investigated (D-170)

[M] measured (`cpu1-C`, `cpu1-C-2`: the same two binaries, 16 runs a side);
[C] computed from their samples; [I] inferred. Paris; A is the base, B the step.

**The two rows give no reason to drop the step. Another finding might: frames that
flatten nothing read about 0.1 ms slower, both times.**

## The two rows, 2048 x 2048

- **`early_window`** runs from the first early GPU commit to the render call's
  return. `crossing` alternates 16 fast and 15 slow frames, so its median is the
  slowest fast frame [C].
  - A real cost, cause unknown: over all fast frames +0.27 ms in both runs, in 12
    and 14 of 16 run pairs. It is CPU time in the build, before the render call [C].
  - Not moved work: flattening ends before the first commit, and pairs that saved
    more did not grow more. Heap layout is a weak candidate: only 320 of 50,620
    paths allocate for their counts [C].
  - The CPU then waits 5 ms for the GPU; the frame ends 0.46 and 0.58 ms sooner [C].
- **`gpu_gap`** is GPU idle time between the last early flush and the render.
  - Mostly noise: it opens when flushes finish sooner (correlation -0.90 to -0.98).
    They were 0.4 and 1.7 ms shorter in B for the same GPU work. The base's own gap
    went from 1.3 to 0.05 ms between runs. The render starts 2.4 and 2.6 ms
    sooner [C].

## B less A, ms, run 1 / run 2 [M]

| Frames | `frame_wall` | `frame_cpu` |
|---|---|---|
| zoom out, new level, 1280 | **-2.13 / -1.96** | **-2.33 / -2.06** |
| the same, 2048 | **-2.38 / -2.51** | **-2.61 / -2.01** |
| zoom in, new level, 1280 (drift) | -1.10 / -1.28 | -1.04 / -0.82 |
| the same, 2048 | -0.43 / -0.56 | -0.37 / -0.52 |
| Tiger, new level (one run, some drift) | -0.07 to -0.12 | -0.07 to -0.11 |
| 10 rows that flatten nothing, median [C] | +0.09 / +0.09 | +0.07 / +0.11 |

Bold: established. None of the last ten is, but `frame_cpu` rises in 9 and 10 of
them. They never call the changed code, so code layout is likely [I]; repeating the
same binaries cannot tell.

## Later [I]

Paced or with two frames in flight, the window's growth could count, but these
frames' total CPU time still falls. A slower machine probably scales both. Per-tile
keeps CPU flattening and early commits (design/034), so the step lives on.

A variant: one counts buffer reused by all calls. Little hope, given the 320 paths.

## Pros

- 2.0 to 2.5 ms off the longest frames, twice; no whole frame established slower.

## Cons

- 0.27 ms of unexplained CPU time, hidden by the GPU wait.
- Perhaps 0.1 ms on every steady frame: 25 cancel one zoom-out's gain.
- 54 lines, and about 250 of tests.

## Recommendation

**No clear winner until one run settles the steady frames; it stays in meanwhile.**
Time today's `spinext` against itself without this step: new binaries, another
layout. Rule, fixed now: drop it if at least 8 of the 10 steady rows again read
higher in `frame_cpu`, with a median above 0.05 ms.

## Third run (`data/cpu1-C-3`, 2026-12-25, 00:12 to 00:58 PST)

Spinext at `fdeaa681` (B) against `85279cca`, the same with only this step taken
out (A); 16 runs a side, power mode high, thermal state nominal. By the rule fixed
before the run the step stays: 0 of the 10 steady rows read higher in `frame_cpu`
(all 10 lower, by 4 to 219 us), so the 0.1 ms of the first two runs came with
those builds, not with this step.

| Paris, `frame_cpu` | without | with | ratio |
|---|---|---|---|
| 1280 x 800, crossing out | 68.7 ms | 66.0 ms | 0.961 |
| 2048 x 2048, crossing out | 69.4 ms | 66.8 ms | 0.962 |
| 1280 x 800, crossing in | 38.1 ms | 36.8 ms | 0.966 |
| 2048 x 2048, crossing in | 29.7 ms | 29.0 ms | 0.974 |

`gpu_gap` is again longer in one crossing row at each size (about 0.05 to 1.4 and
1.6 ms); it is a gap inside the frame.
