# `simd` in `cpu`'s place in the GPU tests

Brief: [tst](../steps/tst.md), part B, 2026-12-25. Earlier work on the check's
time: [test-cycle](test-cycle.md).

## Recommendation

**Leave the GPU tests on `cpu`.** `cpu` is 0 to 8% of the five longest suites.
With `simd` in its place the full check, 36 minutes, would be about 30 to 40 s
shorter (under 2%). Results of `cpu` kept by hash could save little more, and
would need a rule for when they are stale.

The time is elsewhere. In order:

1. **Run the sort's GPU suite only when `spinext-sort` has changed**, as
   `check.sh` already does for `gpu-checked`, and after a macOS update. It takes
   427 s, uses no renderer, and the crate last changed on 17 December. It
   entered the check on 24 December.
2. **Run `spinext-timing`'s tests once in the full check.** They run in the
   default build (263 s) and again with the features (273 s). Only 7 of the 637
   default tests are missing from the second run: run those 7 alone. Lost: the
   default build is compiled, but its tests are not run.
3. If the sort's suite must run every time, let its cases run four at once, as
   `spinext-metal`'s do: nine cases took 42 s in the place of 61 s.

The first two save about 11 of the 36 minutes and leave every comparison with
`cpu`.

If `simd` is wanted later for larger scenes, first add the scenes under "To
leave on `cpu`" to the tests that compare `simd` with `cpu`.

## Where the time goes

Seconds from the full check of 24 December. Shares are of the test processes'
time, from timers in a throwaway build and, for the sort, samples of 9 of its
134 cases; the machine was shared.

| Suite | s | `cpu` | Waiting for the GPU | Hash, compare | Loading | Rest |
|---|---|---|---|---|---|---|
| `spinext-sort` `metal` | 427 | 0 | 81% | | | making and sorting keys |
| `gpu_render` | 123 | 3% | 57% | 0.6% | 0.3% | `metal`'s own work, a third |
| `gpu_compare` | 117 | 0.2% | 5% | 0 | 0 | a pause of 90 s, starting runs |
| `gpu_sp1` | 31 | 4% | 66% | 0.4% | 0.3% | `metal`'s own work, sorting |
| `gpu_flush_overlap_rows` | 27 | 8% | 32% | 0 | 0.7% | the harness, mostly idle |

- `simd` on one thread takes a fifth of `cpu`'s time (`equals_cpu.rs`).
- Cases run four at once and the longest often uses no `cpu`: in `gpu_sp1` it is
  one of 33 s, so `simd` would save nothing there.
- The pause of `gpu_compare` stays: without it the test failed under load
  (test-cycle, "Outcome"). Point 2 drops one of its two runs.

## What would be lost

**No code is shared by `metal` and `simd` alone.** `spinext-metal` uses
`spinext-simd` in an example and in one test of its model. Both take from `spinext-core`: `prepare`,
`transform_flat`, `validate_placed`, `FlatStore`, `grow_damage` and the checks of
fills, frames and images. `cpu` takes the same ones, so a fault there is hidden
from `cpu` too; the goldens, `resvg` and the test kit's own checks tell of it.

What would be lost is the proof on scenes where `simd` was never compared with
`cpu`. A fault of `simd` there would show as one of `metal`, or hide one.

Compared already: the generated sequences, the multi-app scenes, the corpus, the
mixed frames, nested clips and images.

**To leave on `cpu`**, as no `simd` = `cpu` test has their scenes:

- `gpu_narrow_walk`, `gpu_narrow_coverage`: the limits of 32-bit arithmetic;
- `gpu_sp1`: the banded and tied-clip frames, and the stages' scenes;
- `gpu_packed_widths`; `gpu_image_pool`'s seeded worlds; the seeded fills of
  `gpu_flat_renderer`;
- `gpu_failure`, `gpu_early`, `gpu_release`, `gpu_staging`, `gpu_timeline`: frames
  of their own, and too short to matter.
