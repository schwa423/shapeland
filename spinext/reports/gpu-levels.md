# diag1: the GPU's levels, and whether dm5 changed the frames

Brief: [steps/diag1.md](../steps/diag1.md). Follows
[dm5.md](dm5.md) ("The rows established slower", "The GPU probe has
three levels") and [sort-passes.md](sort-passes.md) (the marked typing
blocks' two levels); blocks, probes and the drift guard (D-45) as
[design/009](../../design/009-spinext-timing-harness.md). Figures are
**[M]** (measured here) or **[I]** (inferred). Diagnosis only: nothing
was tuned, no rule of the harness changed, the renderer was not
touched. 2026-12-18, 06:00 to 06:40 PST.

## What was run

- **Part B.** Two detached scratch worktrees at `4a81d9f` (A, before
  dm5) and `b3e9558` (B, dm5), each built with its own target
  directory, each given the same scratch test (removed with the
  worktrees; a copy is under `target/timing-data/diag1/`). The test
  builds `bench/paris-1280x800/zoom`'s frames as `bench_block_run`
  does (`bench_scene`, `scripted_views`, `build_frame_guarded` on a
  `RasterCache`, a metal renderer with the probe on without stages,
  `render_in_place`, `wait`, the stale rasters released in the order
  given): views A, B, A, then 8 more of the alternation, 11 frames.
  Per frame it prints hashes (SipHash with fixed keys) of the `Frame`
  (instances in order with raster ids, offsets, clips, groups), of
  the fills given to `rasterize_all` and of their ids, the order and
  set of releases, `FrameLog`, `FlushLog`, `PoolLog`, `KeyLog`, and
  the pool read back (`pool()`: state, entries, row words, headers)
  before and after the release. Run twice per build (a1 b1 a2 b2).
- **Environment.** At both commits the bench scene is found through
  `SPINEXT_BENCH_SCENES` when set, else under the workspace root
  compiled into the binary (the removed worktree): it was set to the
  main tree's `target/bench-scenes`, and the test reports the source
  `environment` [M]. `SPINEXT_CORPUS` is read only by testkit's
  `corpus_root`, which on these paths only `run.rs` calls, to record
  the source; it was set to the main tree's corpus anyway.
- **Part B, the same frames in one process.** A second scratch test
  (B's worktree only) runs the zoom block's timed loop in one process
  under four conditions alternated in blocks of 6 frames (the first 2
  of each block not counted), 10 blocks each: release order as the
  builder gives it, or shuffled (as A's map gives a random order); and
  the CPU time before each render as the build makes it (about 66 ms),
  or lengthened by 39 ms of spinning (to about 105 ms, near A's build
  time). Run again with the 39 ms slept instead (8 blocks each).
- **Part A.** A scratch program (not a harness option; nothing of it
  is in the tree) running the harness's probe (`GpuProbe::run`, work
  factor one, on the renderer's device; the measuring thread at
  user-interactive QoS as the harness sets it; the probe's CPU loop
  not run). Gaps g of 0, 0.25, 0.5, 1, 2, 4, 8, 16, 33, 66, 133, 266
  ms, waited by sleeping or by spinning; 200 repetitions of each (gap,
  way), the 4,800 trials of a phase shuffled by a fixed seed. Phase
  *plain*: wait g, run one probe. Phase *burst*: 50 probes back to
  back (about 35 ms), wait g, one probe. Also *paced*: 40 sequences of
  240 probes started every 8.333 ms (the paced cadence), sleeping or
  spinning to each start, from the top level (a burst just before) or
  from idle (300 ms asleep), 10 of each. Each trial records GPU time,
  wall time and the GPU's actual idle before the probe (this probe's
  `GPUStartTime` minus the previous job's `GPUEndTime`).
- One GPU job at a time under the lock; no other work of this session
  ran during Part A. 1-minute load average 2.25 at the start, 1.62
  between phases, 1.42 at the end [M] (other sessions on the machine
  are not under this session's control). Raw readings:
  `target/timing-data/diag1/` (not in git).

## Part B: the frames are the same work, released in a different order

**The two builds hand the renderer the same frames, the same fills in
the same order with the same ids, and the same counts; they release
the previous frame's rasters in a different order, which gives the
next frame's rasters other header slots and, after a compaction,
another layout of the previous frame's rasters in the pool. Both
orders are scrambled alike, and in one process the order does not
change the GPU time; the CPU time between renders does.**

Identical in A and B, every frame [M]:

- The `Frame`: 50,620 instances, 2,606 groups; its hash with raster
  ids, the instances' hash without ids, offsets, groups.
- `rasterize_all`: one call a frame, 50,620 fills (1,096,346 segments
  at view A, 1,096,914 at view B), the fills' hash in order, ids
  contiguous (0 to 50,619 at frame 0, then 50,620 on), instance k
  naming the raster of fill k. Built counts: every fill prepared, none
  culled or clipped, G made again every frame.
- `FrameLog`, `FlushLog` (2 chains, 40 dispatches, 2 sorts of 5 passes
  each, 1,095,083 or 1,096,465 items), `PoolLog` (3 growths, then a
  compaction on every second frame from frame 3), `KeyLog` (183,806 or
  185,739 candidates, one pass), the pool's ends (`entry_end` 3,486,710
  and 5,220,869 alternately after the release).
- The set of rasters released after each frame.

Different [M]:

- **First difference: frame 1's release order**, the 50,620 ids of
  frame 0 (the same set in both). A's order comes from a standard
  `HashMap` with a per-process random seed: it differs between A's two
  runs. B's comes from its `WordMap` and is the same in both of B's
  runs, byte for byte in every line.
- Then: the header slots. The pool hands a new raster the slot
  released last (`Pool::assign` pops the free list), so frame 2's
  rasters take their slots in reverse release order: the headers
  differ from frame 2 on, the entries and rows do not. From frame 3
  (the first compaction), which copies the held rasters to the front
  in slot order, the entries' and rows' layout differs too.

What the kernels see differently [M for the layout, I for the
kernels]: place reads each instance's header from another slot; the
compaction copies the previous frame's rasters from another
scrambled order; the frame's own rasters are appended in queue order
(instance order) in both builds, so their entries and rows lie the
same way. The two scrambles have the same statistics: consecutive
instances' header slots are never adjacent, mean distance 15,035 to
16,884 slots in A and B alike; after a compaction the previous frame's
rasters in pool order are at mean distance 16,834 to 16,912 instances
in both. Before dm5 the layout also changed from run to run; after it,
it is the same in every run.

The same frames in one process, GPU time per frame, ms [M]:

| Condition | CPU before render | median | range | frames over 16 ms |
|---|---|---|---|---|
| builder's order | 65.6 ms | 15.65 | 12.7 to 18.2 | 20 of 40 |
| shuffled | 65.7 ms | 14.32 | 12.9 to 18.1 | 19 of 40 |
| builder's order, +39 ms spinning | 104.6 ms | 13.85 | 13.3 to 14.3 | 0 of 40 |
| shuffled, +39 ms spinning | 104.7 ms | 13.67 | 13.3 to 14.0 | 0 of 40 |
| builder's order (second run) | 66.5 ms | 15.69 | 12.8 to 18.0 | 14 of 32 |
| shuffled (second run) | 66.5 ms | 14.93 | 13.0 to 17.8 | 16 of 32 |
| builder's order, +39 ms asleep | 117.6 ms | 15.29 | 12.9 to 17.5 | 9 of 32 |
| shuffled, +39 ms asleep | 119.6 ms | 14.83 | 13.1 to 18.1 | 10 of 32 |

- At B's CPU time the frames are two-valued: about 13.5 to 14 ms, and
  17 to 18 ms on about half of them, alternate frames (those whose
  flush carries a compaction, in the first run's sequence). The
  medians of a two-valued set at a share near one half move with one
  frame; the shares of slow frames are the same with either order (20
  and 19 of 40; 14 and 16 of 32).
- With the CPU spinning for A's length before each render, no frame
  is slow; sleeping instead removes only part of them.
- So [I]: the 12% more `gpu_cb_plain` on Paris zoom at dm5 (14.5 to
  16.5 ms) is the shorter build's effect on the machine's state, not
  on the work; the spinning condition's 13.85 against 15.65 is about
  the same ratio (1.13). Which state (the GPU's clock as the frame
  starts, a memory or fabric clock, something else) is not shown.

## Part A: the probe's levels

**The probe has six levels, not three, and they are the GPU's six
frequencies [M for the levels, I for the cause]. A lone probe runs at
the lowest whatever the gap before it; after a burst that reached the
top, the top lasts about 13 to 25 ms of idle while the thread sleeps
and 33 to 66 ms while it spins; at a 120 Hz pace a light job settles at
the lowest within about 10 frames, from either start.**

Clustering: the readings' histogram (log bins of 2%) has six narrow
peaks. Each reading is assigned to the nearest of six levels t = t_top
x 1,296 / f, with t_top = 256.0 µs (the median of the readings under
270 µs) and f the six non-zero frequencies of the GPU's table in the
device tree (`voltage-states9`, readable without privilege: 388.8,
486, 648, 777.6, 972, 1,296 MHz); a reading more than 3% from every
level is "between" (0% to 12% of a gap's readings, 4% overall).

| Level (MHz) | 1,296 | 972 | 778 | 648 | 486 | 389 |
|---|---|---|---|---|---|---|
| predicted, µs | 256.0 | 341.3 | 426.6 | 512.0 | 682.6 | 853.3 |
| measured median, µs [M] | 256.0 | 342.8 | 426.2 | 510.2 | 681.2 | 849.3 |
| readings [M] | 1,504 | 512 | 571 | 311 | 254 | 6,031 |

The dm5 report's 255, 424 and 843 are the 1,296, 778 and 389 MHz
levels; sort-passes' 1.7 and 2 times are 1,296/778 = 1.67 and
1,296/648 = 2.0 [I].

**Plain** (one probe after the gap) [M]: at every gap, sleeping or
spinning, the probe is at 389 MHz in 73% to 93% of readings (median
844 to 850 µs); never at 1,296; at 778 in 3% to 14% up to 33 ms, under
2% from 66 ms on. No gap at which the level changes: the minority of
faster readings ends between 33 and 66 ms.

**After a burst** of 50 probes: the burst's last probe is at 1,296 in
46% of trials, at 389 in 24% to 26%; which depends on where the burst
started: it ends at the top in 95% of trials that started there, 22%
of those starting at 389, 3% to 6% of those starting at 648 or 486
[M]. The state is sticky. Of the trials whose burst ended at the top,
the share of the probe after the gap still at 1,296 [M]:

| Gap (ms) | 0 to 2 | 4 | 8 | 16 | 33 | 66 | 133, 266 |
|---|---|---|---|---|---|---|---|
| sleeping: actual idle, ms | 0.3 to 3.7 | 6.8 | 12.8 | 24.8 | 43.8 | 76.8 | 145, 278 |
| sleeping: at 1,296 | 0.92 to 0.98 | 0.91 | 0.80 | 0.40 (0.54 at 972) | 0.05 (0.50 at 389) | 0 | 0 |
| spinning: actual idle, ms | 0.3 to 2.6 | 4.7 | 8.7 | 16.7 | 33.7 | 66.7 | 135, 268 |
| spinning: at 1,296 | 0.91 to 1.00 | 0.96 | 0.97 | 1.00 | 0.71 | 0 | 0 |

At 66 ms and beyond, 85% to 94% are at 389 either way. A sleep of g
ms lasts longer than g (2.3 ms late at the median in the paced runs; idle
12.8 ms for g = 8), so the sleeping rows' gaps are read in actual
idle. Trials whose burst stayed at 389 stay there at every gap (77% to
100%).

**Paced at 120 Hz** (40 sequences of 240) [M]: probes 10 to 240 at 389
MHz in 95% to 100%, every sequence's modal level 389, from the top or
from idle, sleeping or spinning. From the top, the first probe is at
1,296 in 60% (sleeping) or 30% (spinning) of sequences, probes 1 to 9
in 19% to 21%, none after.

No drift: the plain phase's two halves read 389 MHz in 81.2% and
82.9%, the burst phase's 1,296 in 31.6% and 31.0% [M].

The GPU's performance state itself is not readable without privilege
here: the IORegistry's GPU node gives utilization and memory figures,
the device tree the frequency table; nothing gives the current state.
The match of six levels to six frequencies is the evidence that the
levels are the clock [I].

## What this implies

- **The marked typing blocks** [I]: their two levels are two clocks.
  The level a light block settles at depends on where it starts
  (above: a burst from the top stays there 95% of the time, from the
  bottom 22%), so runs of the same build split between levels by the
  history before the block (its predecessor in the rotated order), as
  sort-passes saw (scattered, not grouped). A build can move the share
  only through what it changes in the block's duty cycle.
- **A paced block at 120 Hz with a light frame** [M for the probe, I
  for frames]: it runs at the GPU's lowest clock, about 3.3 times
  slower than the top, whatever ran before; the cadence probes read
  about 850 µs. Paced GPU rows measure the governor at 389 MHz, which
  supports D-44 not judging them.
- **A block whose build changes its duty cycle** [I]: dm5's move
  blocks went from 40 ms of CPU between 6 ms GPU jobs (past the 33 to
  66 ms the top lasts with the CPU busy) to 1.3 ms: B's GPU rows are
  timed at a higher clock, and the probe after the block (424 or 843
  against 255) moves with it, so D-45 withholds the block. On zoom the
  effect runs the other way and the guard does not see it: each 15 ms
  frame leaves the GPU at the top, so the probes around the block read
  258 to 262 in both builds, while the frames themselves are slower at
  B's shorter CPU time (Part B's table). A probe after a block shows the
  state a block's last frame leaves, not the state its frames start in.

## Not known

- Why the same frame takes about 4 ms more of GPU time on alternate
  frames after 66 ms of CPU work than after 105 ms of spinning, and
  less reliably after sleeping: a clock ramp at the frame's start, a
  memory or fabric clock, or something else.
- Why a 35 ms burst raises the clock from 389 MHz in only 22% of
  trials, and the levels a sustained duty cycle between about 10%
  (paced) and continuous settles at.
- Whether the header-slot order costs anything at another CPU time or
  scene; it did not here (equal shares of slow frames).
- How the drift guard should treat a build that changes the duty
  cycle (as in dm5): design/009's rule stands as written.
