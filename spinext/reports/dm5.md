# The demo's frame builder after dm5: A/B on the bench blocks

Design: [design/013](../../design/013-spinext-demo.md); the blocks are
dm4's `bench` set ([paris-profile.md](paris-profile.md) says what each
frame kind is); method as
[design/009](../../design/009-spinext-timing-harness.md), "Measurement
method". Figures are **[M]** (measured here) or **[I]** (inferred).
Nothing was tuned after the runs.

## What was compared

- **A** `4a81d9f` (the commit before dm5), **B** `b3e9558` (dm5:
  `spinext-timing/src/demo/frame.rs` only; the renderer crates are the
  same code in both). Binaries by `spinext/scripts/build-rev.sh`.
- **Main run**: `compare A B --name dm5 --runs 16 --blocks bench`, 16
  runs a build, alternated A B B A, 01:41 to 02:43 PST on 2026-12-18;
  one 90 s pause at the start for load (1-minute load average 5.92
  [M], left by the test suites just before). Tables:
  [data/dm5/](data/dm5/).
- **Rerun** of the zoom blocks alone: `compare A B --name
  dm5-zoom-rerun --runs 16 --blocks bench --bench-only zoom` (the four
  zoom blocks, without markers), 02:44 to 02:57 PST. Tables:
  [data/dm5-zoom-rerun/](data/dm5-zoom-rerun/).
- The samples files stay out of git (D-46); each `compare.tsv` records
  their SHA-256 and size (D-47). No process name but the harness's is
  in the tables (checked against the local names files: 68 names, 10
  files, 0 hits).

## Result

**The whole frame is faster on every Paris block and no `frame_wall`
row is slower. The rows of whole-pixel pans, where the gain is about
ten times, are withheld by the harness's drift guard, because the
change itself alters the state the GPU is left in (below).** Main
run's counts [M]: 540 rows compared; 75 established faster, 13
established slower, 109 not established, 10 near zero, 93 withheld
for drift, 240 probe rows.

Medians of run medians, blocks without markers, microseconds [M]:

| Block | `frame_wall` A | B | ratio | verdict | `frame_cpu` A | B | `gpu_cb_plain` A | B |
|---|---|---|---|---|---|---|---|---|
| Paris 1280x800 move | 46,925 | 4,442 | 0.095 | drift | 40,170 | 1,273 | 5,701 | 2,862 |
| Paris 1280x800 zoom | 127,509 | 89,809 | 0.704 | established | 111,462 | 72,372 | 14,532 | 16,500 |
| Paris 1280x800 rotate | 127,450 | 90,305 | 0.709 | established | 111,670 | 72,697 | 14,718 | 16,575 |
| Paris 1280x800 fracpan | 123,101 | 88,877 | 0.722 | established | 104,891 | 71,264 | 15,792 | 15,081 |
| Paris 1280x800 deep-move | 10,230 | 987 | 0.097 | drift | 7,902 | 50 | 1,771 | 690 |
| Paris 1280x800 deep-zoom | 27,600 | 16,980 | 0.615 | established | 22,836 | 12,892 | 4,004 | 3,447 |
| Paris 2048x2048 move | 51,084 | 8,206 | 0.161 | drift | 39,945 | 1,334 | 10,177 | 6,529 |
| Paris 2048x2048 zoom | 142,514 | 102,723 | 0.721 | established | 115,301 | 76,207 | 26,140 | 26,333 |
| Paris 2048x2048 rotate | 142,753 | 105,488 | 0.739 | established | 115,793 | 76,217 | 26,429 | 28,235 |
| Paris 2048x2048 fracpan | 136,515 | 101,970 | 0.747 | established | 108,621 | 75,342 | 26,483 | 25,841 |
| Paris 2048x2048 deep-move | 11,427 | 2,554 | 0.223 | drift | 8,214 | 102 | 2,395 | 2,203 |
| Paris 2048x2048 deep-zoom | 30,409 | 18,138 | 0.596 | drift | 23,390 | 13,156 | 6,113 | 4,132 |
| Tiger 1280x800 move | 909 | 815 | 0.897 | established | 128 | 41 | 533 | 534 |
| Tiger 1280x800 zoom | 3,019 | 2,945 | 0.975 | established | 1,329 | 1,249 | 1,403 | 1,430 |
| Tiger 1280x800 rotate | 3,028 | 2,948 | 0.974 | established | 1,327 | 1,231 | 1,399 | 1,441 |
| Tiger 1280x800 fracpan | 2,952 | 2,915 | 0.987 | not established | 1,300 | 1,213 | 1,400 | 1,443 |
| Tiger 2048x2048 move | 2,080 | 1,989 | 0.956 | established | 182 | 95 | 1,644 | 1,645 |
| Tiger 2048x2048 zoom | 5,466 | 5,390 | 0.986 | not established | 1,839 | 1,753 | 3,332 | 3,342 |
| Tiger 2048x2048 rotate | 5,462 | 5,366 | 0.982 | not established | 1,840 | 1,754 | 3,329 | 3,319 |
| Tiger 2048x2048 fracpan | 5,422 | 5,326 | 0.982 | not established | 1,799 | 1,732 | 3,316 | 3,308 |

- `prepare_wall` (the frame builder's own time) on a Paris move:
  38,542 to 80 at 1280x800, 38,246 to 85 at 2048x2048 [M]: the fast
  path. On the frames that prepare fills again (zoom, rotate,
  fracpan) it falls by about a third (106,038 to 67,366 on Paris
  1280x800 zoom [M]); what is left is flattening and queueing the
  fills in view, which dm5 does not touch.
- A Paris pan at 1280x800 is 4.4 ms a frame [M], inside a 120 Hz
  frame (8.33 ms); at 2048x2048 it is 8.2 ms [M], of which 6.5 ms is
  the GPU's.

## The rows established slower

13 rows of the main run [M], all GPU-side, in a build whose renderer
is unchanged:

- Paris 1280x800 zoom and rotate: `gpu_cb_plain` 14,532 to 16,500
  (1.135, interval 1.057 to 1.166) and 14,718 to 16,575 (1.126); in
  the blocks with markers `gpu_cb` and `span` 1.10 to 1.12, `place`
  1.12 to 1.14, `sort` 1.023, `segment` 1.023 (rotate).
- Tiger 1280x800 rotate `gpu_cb_plain` 1,399 to 1,441 (1.030); Tiger
  1280x800 fracpan `segment` 40.5 to 41.9 (1.035).
- Not at 2048x2048 (zoom 1.007, rotate 1.068, neither established),
  not on fracpan at 1280x800 (0.955, not established).

**The Paris zoom row repeats** in the rerun [M]: `gpu_cb_plain`
14,703 to 16,402 (1.116, interval 1.015 to 1.148), with `frame_wall`
127,682 to 89,748 (0.703). The rerun's Tiger and 2048x2048 rows are
not established either way.

**What the samples show** [M] (rerun, Paris 1280x800 zoom, per-run
medians of `gpu_cb_plain`, ms): A 14.1 14.1 13.9 14.8 16.6 16.0 16.2
14.4 14.7 14.5 14.1 16.2 16.1 14.7 14.4 17.0; B 16.6 16.1 15.7 16.5
16.0 16.6 16.6 17.1 16.1 16.4 16.8 16.2 16.3 16.3 16.4 16.5. Within
one run the frames of both builds range over the same values, about
13 to 18 ms; B's frames are more often near the top. The same range
in both builds is what the same GPU work in two machine states would
give, and not what different work would give [I]. It is not shown
that the frames handed to the renderer are identical between the
builds (dm5's own test compares its fast path with its full pass,
not B with A).

## The GPU probe has three levels, and the build under test moves it

The calibration probe (a fixed GPU job, timed before and after each
block) read [M]:

| Where | A | B |
|---|---|---|
| after Paris 1280x800 move | 427 and 424 | 255 and 255 |
| after Paris 1280x800 deep-move | 843 and 843 | 255 and 255 |
| before and after Paris zoom, rotate, fracpan | 258 to 262 | 258 to 262 |
| rerun, before the run's first block (Tiger 1280x800 zoom) | 844 (quartiles 423, 845) | 844 (424, 844) |

- The same job takes about 255, 424 or 843 microseconds: ratios 1,
  1.66, 3.3. Three discrete levels fit a GPU that changes its
  performance state with how busy it has been [I]; no power state was
  read, so the mechanism is not shown.
- After A's move blocks (the CPU busy for 40 ms between GPU jobs of 6
  ms) the probe is at a slower level; after B's (4.4 ms frames) at the
  fastest. That is why `gpu_cb_plain` on a Paris move halves in B
  though the GPU's work is the same [I], and why the drift guard
  (D-45: a block whose probes differ between the builds is not judged)
  withholds exactly the blocks with the largest gain: it reads an
  effect of the build as drift of the machine.
- The marked typing blocks of [sort-passes.md](sort-passes.md) had
  two levels, about 1.7 to 2 times apart, unexplained there; the
  probe's 1.66 is in that range [I].

## Not known

- Whether the 2 ms more of GPU time on Paris zoom and rotate at
  1280x800 is machine state or a difference in what the builder hands
  over (order of rasters, layout). A check: compare the frames and the
  raster order of A and B byte for byte on the block's views.
- The mechanism of the probe's three levels, and whether a caller can
  hold the GPU at the fast one.
- How the drift guard should treat a build that changes the duty
  cycle: design/009's rule is applied here as written.
