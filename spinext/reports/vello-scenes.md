# Vello's renderers on Tiger and Paris, beside Spinext (D-90)

Run `vello-scenes`, 2026-12-20, 20:59:14 to 21:23:17 PST, commit
`cf5ead2` built with `--features baselines`. Tables:
`spinext/reports/data/vello-scenes/` (`a/summary.tsv`,
`b/summary.tsv`, `compare.tsv`). The harness ran the same binary
as both sides of a comparison, 8 runs a side, so each figure
below exists twice, measured in alternation; the two sides agree
within 1.5% on every row quoted, and the first is given.

## What is measured

- Scenes: Tiger (182 fills, 8,180 path commands, no translucent
  group) and Paris (50,620 fills, 1,060,964 path commands, 2,437
  translucent groups), 1280 × 800, the bench group's two `zoom`
  views in alternation, frames back to back, offscreen.
- `frame_wall`: from the start of the frame's CPU work to the
  GPU's completion (to the last pixel for `vello_cpu`).
  `frame_cpu`: the measuring thread's wall time before it waits
  for the GPU (for `vello_cpu` the whole frame; its worker
  threads' time is not in it).
- Vello `full`: the renderer's scene is built anew from a plain
  list of fills and layers and rendered. Compute Vello
  `retransform`: the scene is encoded once; each frame appends it
  under the view's transform and renders. `vello_cpu` and
  `vello_hybrid` record strips in device space, so they have no
  such frame.
- Spinext full redraw: the `bench` group's `zoom` block (first
  preparation, `metal` in place: every path flattened and
  prepared each frame). Spinext retained: the `bench-second`
  group's `zoom` block (second preparation, design/017: flattened
  paths kept in GPU memory, placed again each frame).
- Before timing, each Vello renderer's frame is compared with
  Spinext's `cpu` frame of the same view: at most 0.05% of pixels
  differ by more than 32 of 255 on Paris and 0.43% on Tiger (the
  bound is 5%).

## Results (`frame_wall` and `frame_cpu`, ms)

| Renderer and frame | Tiger wall | Tiger CPU | Paris wall | Paris CPU |
|---|---|---|---|---|
| `vello_cpu`, 1 thread, full | 2.39 | 2.39 | 68.2 | 68.2 |
| `vello_cpu`, 8 threads, full | 0.70 | 0.53 | 31.1 | 27.9 |
| `vello_hybrid`, full | 3.79 | 2.29 | 58.7 | 54.7 |
| Compute Vello, full | 3.64 (see below) | 0.63 | 29.1 | 18.9 |
| Compute Vello, retransform | 3.51 (see below) | 0.52 | 10.4 | 2.9 |
| Spinext `metal`, full redraw | 2.70 | 0.99 | 63.3 | 49.5 |
| Spinext `metal`, retained zoom | 1.93 | 0.11 | 33.4 | 21.0 |

## Results at 2048 × 2048 (`frame_wall` and `frame_cpu`, ms)

Run `vello-scenes-2048`, 2026-12-21, 00:56:05 to 01:35:00 PST, the
same binary and method; tables
`spinext/reports/data/vello-scenes-2048/`. The two sides agree
within 1% on every row.

| Renderer and frame | Tiger wall | Tiger CPU | Paris wall | Paris CPU |
|---|---|---|---|---|
| `vello_cpu`, 1 thread, full | 5.56 | 5.56 | 127.8 | 127.8 |
| `vello_cpu`, 8 threads, full | 1.36 | 0.99 | 33.4 | 26.2 |
| `vello_hybrid`, full | 5.78 | 4.26 | 93.6 | 85.6 |
| Compute Vello, full | 3.58 | 0.59 | 29.0 | 18.8 |
| Compute Vello, retransform | 3.43 | 0.45 | 11.9 | 2.9 |
| Spinext `metal`, full redraw | 5.15 | 1.53 | 82.6 | 52.6 |
| Spinext `metal`, retained zoom | 3.83 | 0.16 | 45.9 | 21.1 |

At this size Spinext's GPU share grows (Paris: 28.7 ms of the full
redraw's 82.6, 24.1 of the retained frame's 45.9; 13.1 and 11.8 at
1280 × 800), while the compute Vello's Paris frame does not grow
(29.0 against 29.1). Spinext's full redraw of Paris is 2.8 times
the compute Vello's and 2.5 times `vello_cpu`'s at 8 threads; the
retained zoom frame is 1.6 and 1.4 times them. It is faster than
`vello_hybrid` and than `vello_cpu` at one thread.

## Reading (1280 × 800)

- **Paris, full redraw.** Spinext takes 2.2 times the compute
  Vello's frame and 2.0 times `vello_cpu`'s at 8 threads; it is
  about level with `vello_hybrid` (1.08) and with `vello_cpu` at
  one thread (0.93). Spinext's frame is 49.5 ms of one thread's
  CPU work (flattening and preparation) and about 13 ms of GPU;
  the compute Vello spends 18.9 ms on the CPU (encoding) and
  `vello_cpu` spreads its 68 ms over threads.
- **Paris, zoom with retention.** Spinext's retained zoom frame
  (33.4 ms) is 1.15 times the compute Vello's full redraw and
  3.2 times its retransform frame.
- **Tiger.** `vello_cpu` at 8 threads (0.70 ms) is the fastest by
  far: Spinext's full redraw is 3.9 times it, the retained zoom
  2.8 times. Spinext's full redraw is level with `vello_cpu` at
  one thread and faster than `vello_hybrid`.
- **The compute Vello on Tiger is two-valued.** In this run it
  sat at 3.5 to 3.7 ms; in the two-run pilot before it
  (`vello-scenes-pilot`) one run of each side gave 1.9 ms, and
  two unjudged single runs earlier the same evening gave 1.5 to
  1.6 ms. The cause has not been looked into; its CPU share moves
  with it (0.34 to 0.69 ms). Read "1.6 to 3.7 ms".

## Limits

- One machine, one evening, 8 runs a side; load average 1.8 to
  3.0 during the run. The harness's own A/A comparison of this
  run judged no row (its verdicts need 16 runs).
- The compute Vello's layers are clipped to the box of their own
  fills. With each layer clipped to the whole surface (as the
  small-scene program `reference_timing.rs` clips), its Paris
  frame was wrong on every pixel; the cause is inferred to be its
  fixed buffer sizes, which its public API at the pinned revision
  does not report.
- The baselines are given the whole scene, uncut; Spinext's
  `bench` blocks do the same.
- Vello at the revision in `Cargo.lock` (D-18); default settings;
  `vello_cpu` thread counts 1 and 8 only.
