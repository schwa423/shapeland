# ahead0: how short a level change is when the next level is ready

The deciding block of `research/spinext-cpu-frame-cost-findings.md`, section
5, item 2. Throwaway, branch `probe-ahead` (worktree `../probe-ahead`, off
`spinext`), never merged. Rules: "Rules (also for steps o2 and o3)" of
`o1.md`.

## Builds

In `bench-second` (or a group beside it, so that no existing block changes
its name, order or work), for Paris and Tiger at both sizes, both directions
of a cold crossing, two new kinds of the timed frame:

- **flattened ahead:** every path that will miss is flattened and checked
  before the timed frame; in it the miss closures hand over the finished
  `Send` data. The upload and the layer's inserts stay in the frame. The
  time of the work done before is recorded, on one thread, as its own row.
- **uploaded ahead:** the data is in the arena and the layer before the
  timed frame: this should cost what the returning crossing costs, and says
  whether anything else is left.

The existing cold and returning crossings are in the same group, so that all
four are compared within one run.

## Rules, fixed beforehand

On Paris at 1280 x 800, outward: if *flattened ahead* is less than 15 ms
shorter than the cold crossing, flattening ahead alone ends. If the
returning crossing stays more than 15 ms below *flattened ahead*, uploading
ahead in slices is worth designing.

## Must pass

Every new kind's pixels are checked against `simd` before timing, and equal
the cold crossing's. The paths handed over are counted and are exactly those
the cold crossing flattens. Nothing is read back or waited for that the
returning crossing does not.

## Now: written, not compiled

A timing run holds the machine: **no cargo, no rustc, no GPU, no app.**

## Fixed before the judged run (2026-12-23)

- The rule is read on `frame_wall`, Paris 1280 × 800, outward; `frame_cpu`
  is shown beside it. Medians over all 16 runs (both sides are one binary).
- The second rule compares *flattened ahead* with *uploaded ahead* as well as
  with *returning*: a returning frame never lets go of the old level, which a
  level made ahead must.
- Rough values from two smoke runs under load lie on both sides of the 15 ms
  limit (21.8 and 14.5), so the first rule is open.
