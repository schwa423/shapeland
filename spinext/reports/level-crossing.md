# The level crossing under the second preparation: what design/018's steps gave

Branch `spinext-018` (off `spinext`; design/018 is a Draft). Steps
h0 (crossing blocks per frame kind), h1 (the level left is kept), h2
(each path and placement validated once). h3 (lent threads) is not
built: it needs the owner's answer to the design's Q2.

Runs (judged A/B, 16 runs a side, `metal` in place, back to back,
1280 × 800; tables under `spinext/reports/data/`): `h0-bench`
(`daa8c4d` against `d14770f`, 2026-12-20 18:07 to 18:48 PST),
`h1-bench` (`d14770f` against `203ce56`, 21:23 to 22:12),
`h2-bench` (`203ce56` against `f86083a`, 23:45 to 00:32),
`h2-bench-repeat` (the same pair, `bench:paris-1280x800` only,
00:33 to 00:54).

## Terms

A crossing is a zoom frame whose detail level differs from the
frame before it. Cold: the level is not held (every path in view is
flattened and uploaded). Returning: the level is the one the frame
before last used. `crossing-in` and `crossing-out` are the cold
frames in the two directions; `crossing-back-in` and
`crossing-back-out` the returning ones.

## Results (`frame_wall`, ms; each step against the step before, in its own run)

| Block | h0 | h1 | h2 |
|---|---|---|---|
| Paris zoom | 33.6 | 33.4 (not established) | 33.24 → 32.74 (0.985 [0.975, 0.994], not established) |
| Paris `crossing-out` | 85.1 | 85.0 (not established) | 88.99 → 83.16 (0.935 [0.932, 0.941]) |
| Paris `crossing-in` | 59.0 | 59.1 (not established) | 56.98 → 54.65 (0.959 [0.952, 0.965]) |
| Paris `crossing-back-out` | 84.2 | 31.8 (0.378) | 31.24 → 30.56 (0.978 [0.973, 0.985]) |
| Paris `crossing-back-in` | 58.2 | 27.4 (0.470 [0.466, 0.472]) | 26.99 → 26.61 (not established) |
| Tiger zoom | 1.90 | 1.91 (not established) | 1.83 → 1.82 (not established) |
| Tiger `crossing-out` | 3.38 | 3.39 (not established) | 3.33 → 3.18 (0.954 [0.951, 0.961]) |
| Tiger `crossing-in` | 5.96 | 5.94 (not established) | 5.93 → 5.22 (0.880 [0.874, 0.890]) |
| Tiger `crossing-back-out` | 3.39 | 1.95 (0.576 [0.572, 0.579]) | 1.84 → 1.85 (not established) |
| Tiger `crossing-back-in` | 5.95 | 3.75 (0.630 [0.620, 0.639]) | 3.52 → 3.51 (not established) |

The h0 column is build `d14770f` as measured in `h1-bench`. A
block's figure differs between runs by up to 5% (Paris
`crossing-out` reads 85.0 in `h1-bench` and 89.0 in `h2-bench` for
the same build `203ce56`), so each step is read only against its
own run's other side.

`frame_cpu` under h2: Paris zoom 20.71 → 20.13 ms (0.972 [0.957,
0.992], established); Paris `crossing-out` 69.67 → 65.88;
`crossing-in` 40.87 → 38.49.

## Against the design's expectations

| Step | Block | Expected | Measured | |
|---|---|---|---|---|
| h1 | Paris `crossing-back-out` | about 40 ms; false above 50 | 31.8 | held, better |
| h1 | Paris `crossing-back-in` | 30 to 38 ms; false above 45 | 27.4 | held, better |
| h1 | Tiger back blocks | 1.9 to 2.7 ms; false above 3.5 | 1.95 and 3.75 | **false for back-in** |
| h1 | everything at levels kept 1 | unchanged | no verdict on `frame_wall` but `bench:paris` deep-zoom 0.968 | see below |
| h2 | Paris zoom, rotate, fracpan | −1.0 to −1.8 ms; false if not established or under 0.5 | −0.50 ms, not established | **false** |
| h2 | Paris `crossing-out`, `-in` | −3.0 to −4.9, −1.3 to −2.0 ms | −5.8, −2.3 ms | held (out: 1.6 ms of it is `gpu_cb_plain`, which is two-valued in this block) |
| h2 | Tiger, `bench:` | no measurable change | Tiger cold crossings 0.88 and 0.95; `bench:paris` deep-zoom 1.021 | see below |

- **Tiger `crossing-back-in`.** Its `frame_cpu` is 0.11 ms, a zoom
  frame's; the frame's 3.4 ms of GPU work is that of the zoomed-in
  view itself (the cold `crossing-in` has 3.2 ms). The kept level
  does what the design says; the estimate took the zoom block's
  views for the crossing's.
- **h2 on the zoom frame.** The renderer's second pass was
  estimated at 1.76 ms from profile shares; removing it gave 0.6 ms
  of CPU. The witness comparison that replaces it (eleven words per
  fill) is part of the difference; the rest is not explained.
- **`bench:paris` deep-zoom** (first preparation, code neither step
  touches): 0.968 [0.957, 0.986] in `h1-bench`, 1.021 [1.003,
  1.036] in `h2-bench`, 1.006 [0.995, 1.035] not established in
  `h2-bench-repeat`. The slower verdict did not repeat (D-66).
- **The `crossing` block** (frames alternating between the two
  cold kinds) reads 1.350 "established" on Paris under h2: its
  median falls on one frame kind or the other from run to run. The
  per-kind blocks replace it; both kinds are faster.
- **Tiger's cold crossings** gained more than "no measurable
  change": 0.71 and 0.15 ms.

## State

Paris 1280 × 800, `frame_wall`: zoom 32.7 ms; returning crossing
26.6 (in) and 30.6 (out); cold crossing 54.7 (in) and 83.2 (out).
The cold crossing out remains above the first preparation's zoom
frame (66.6 ms in the same run).

## Not looked into

Paris `crossing-out`'s two-valued `gpu_cb_plain` (18.2 and 16.5 ms
as medians of the two sides of `h2-bench`; 13.1 in `h1-bench`).
Why h2's CPU saving is a third of the profile's estimate.
