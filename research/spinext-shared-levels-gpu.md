# Spinext: why the GPU ran longer when straight-edged paths were shared

## Charter

`spinext/reports/shared-levels.md` (design/027, step s3) left one thing not shown: on Paris
1280 × 800 `in-cold` the CPU saves 15.4 ms, yet the GPU's early work rises from 10.48 to 11.92 ms
and its render from 1.63 to 1.97 ms with equal work counts. Why, and does it bear on design/032?
Reading only (a timing run held the machine): `target/timing-data/sl3-bench/{a,b}/` and
`compare.tsv` (16 runs a side, 31 samples a run), the code at `cab3b83` and `db264a9`, designs
018, 027, 032, and `spinext/reports/gpu-levels.md`. Nothing was run but sums over those tables.
Marks: **[M]** measured, in the file named; **[S]** summed here from those files; **[R]** read
in the code; **[G]** a guess. 2026-12-23.

## Findings

**The GPU did the same work at the same speed per clock level; sharing changed which clock
level it was at. [S, sure of this much.] The cause is the frame's timing, not where the shared
data lies. Why this timing gives a slower clock is not decided by the data.**

Background for a reader who does not know the code. A frame flattens its paths on the CPU and
appends them to one GPU buffer (the arena); the GPU then bins and sorts them in three "early"
command buffers committed while the CPU still works (`gpu_flush`, their summed GPU time), and
one render command buffer (`gpu_cb_plain`). `in-cold` times a zoomed-in view drawn right after
a zoomed-out one, frames back to back with no pacing. Sharing keeps the flattened copy of a
path without curves across zoom levels, so this frame flattens 5,836 paths, not 20,592 [M,
`runs.tsv` `paths_uploaded_T`]; what the GPU is asked to do is the same [M, `candidates`,
`chains`, `early`, `segments_placed_T` equal]. The two builds differ in one constant [R].

1. **The times fall on a few fixed levels, the same in both builds; only the shares move.**
   The render pass, all 496 samples a side [S, `samples.tsv`]:

   | Render level, ms (median of the samples at it), before / sharing | 1.26 / 1.25 | 1.62 / 1.62 | 1.97 / 1.97 | 2.34 / 2.32 |
   |---|---|---|---|---|
   | 0.17 + 1.08 × 1,296/f at f, MHz [S; f from `gpu-levels.md`] | 1.25 at 1,296 | 1.61 at 972 | 1.97 at 778 | 2.33 at 648 |
   | Share of samples, before | 18% | 46% | 19% | 1% |
   | Share, sharing | 2% | 11% | 75% | 5% |
   | Share, `bench-second` `crossing-in` (the same frame, sharing off in both builds) | 19%, 20% | 42%, 44% | 19%, 17% | 1%, 1% |

   The levels are four of the GPU's six clock frequencies found in `gpu-levels.md` [S for the
   fit, G that it is the clock]. The early work at the fastest level: 7.04 to 7.06 ms before
   (88 samples), 7.11 to 7.39 with sharing (11 samples) [S]. Its other modes are about 9.7 and
   10.5 before, 10.2, 10.9 and 12.1 with sharing; the 12.1 mode holds 44% of sharing's samples
   and 1 sample before [S].
2. **The rise is real wall time, not a way of counting.** `frame_wall` less `early_bubble` is
   14.40 and 16.17 ms, +1.77; the two GPU rows rise by 1.79 [S from `compare.tsv`].
3. **The level is a function of when the frame's first commit falls against a 120 Hz tick
   fixed in the host clock.** Samples binned by (frame start + `early_bubble`) mod 1/120 s,
   12 bins of 0.69 ms; median `gpu_flush`, ms [S]:

   | Bin | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 |
   |---|---|---|---|---|---|---|---|---|---|---|---|---|
   | `in-cold`, before | 10.8 | 10.7 | 10.6 | 10.5 | 10.5 | 9.7 | 10.0 | 11.5 | 10.2 | 7.2 | 7.1 | 9.8 |
   | `crossing-in`, build a | 10.8 | 10.7 | 10.6 | 10.5 | 10.5 | 10.5 | 9.8 | 11.5 | 10.6 | 7.1 | 7.1 | 9.6 |
   | `crossing-in`, build b | 10.8 | 10.7 | 10.6 | 10.5 | 10.5 | 9.7 | 10.0 | 11.5 | 10.5 | 7.2 | 7.1 | 9.7 |
   | `in-cold`, sharing | 10.1 | 10.3 | 11.9 | 12.0 | 12.1 | 12.2 | 10.8 | 10.4 | 10.4 | 10.3 | 10.2 | 10.1 |
   | samples, before / sharing | 39 / 16 | 39 / 13 | 47 / 33 | 32 / 67 | 47 / 111 | 40 / 94 | 47 / 82 | 41 / 19 | 47 / 18 | 32 / 8 | 49 / 15 | 36 / 20 |

   Three sets of the frame without sharing agree bin by bin to about 0.1 ms: with equal CPU
   timing the GPU's time is fixed by that phase alone. Sharing shortens `early_bubble` from
   27.76 to 16.42 ms and `early_window` from 9.16 to 5.12 [M], and the map is another one:
   its render is between 1.94 and 1.98 in 10 of 12 bins and it has no fast window.
4. **With sharing the frames lock onto the tick, at the slow bins.** 71% of sharing's first
   commits are in bins 3 to 6 (33% if even); before, they are even. Per run, the mean
   resultant of the frame start's phase is 0.03 to 0.41 before and over 0.5 in 12 of 16 runs
   with sharing, at the same phase in every run (2.8 to 4.9 ms). The three runs that locked
   least (0.15, 0.25, 0.35) have the three lowest `gpu_flush` medians (10.27, 10.50, 10.36);
   the five that locked most have 12.06 to 12.09 [S]. Mean of flush plus render over all samples:
   11.68 and 13.19; with every bin weighted alike, 11.69 and 12.72: about 1.0 ms of the 1.5
   is the changed map, 0.5 the locking [S].

### Every GPU row of the group `shared-levels`

`compare.tsv`, medians of run medians, ms, before → sharing, and the verdict [M]. `gpu_frame`
is the first two summed. Tiger shares no path (`flats_shared` 0).

| Block | `gpu_flush` | `gpu_cb_plain` | `gpu_gap` | `early_bubble` |
|---|---|---|---|---|
| Tiger `in-cold` | 1.166 → 1.167, not established | 0.840 → 0.840, not established | 0.032 → 0.032, not established | 1.71 → 1.71 |
| Tiger `out-cold`, `out-seen`, `zoom` | 0, near zero | 1.211 → 1.205; 1.207 → 1.205; 1.165 → 1.161; none established | 0 | 0 |
| Paris `in-cold` | 10.48 → 11.92, established | 1.63 → 1.97, established | 0.052 → 0.046, established | 27.76 → 16.42 |
| Paris `out-cold` | 10.36 → 7.85, drift | 3.86 → 4.23, drift | 5.43 → 5.11, drift | 51.98 → 41.04 |
| Paris `out-seen` | 9.17 → 7.75, drift | 3.78 → 4.21, drift | 6.42 → 1.04, drift | 52.53 → 29.32 |
| Paris `zoom` | 7.36 → 7.11, not established | 3.48 → 3.48, not established | 0.048 → 0.048 | 13.55 → 13.14 |

- **The rise is not in proportion to anything in the work.** The render gains 0.34, 0.37 and
  0.44 ms on passes of 1.6 and 3.8 ms; the three frames draw 14,756, 14,756 and 35,876 shared
  paths and 725,289 or 1,277,120 segments [M]. The early work rises in one block and falls
  by 2.5 and 1.4 ms in the two others.
- **It appears exactly where the CPU's timing changed**: the three Paris crossings. Paris
  `zoom` shares 35,876 paths too but uploads nothing in its timed frames, and Tiger shares
  nothing: their timing and their GPU rows hold.
- **The outward blocks show the same thing.** Their render levels sit at the same places on
  both sides (2.78, 3.5, 3.85, 4.2 ms) with other shares; `out-cold` before, `out-seen` before
  and `crossing-out` have one map, a sawtooth from 11.9 down to 7.7 ms across the tick period
  (0.55 ms of GPU a ms of phase); sharing gives another [S]. The guard called these drift
  rightly; it cannot see `in-cold`, whose probes around the block do not move.

### The explanations weighed

| Explanation | What it predicts in the rows we have | Seen | What would settle it |
|---|---|---|---|
| Shared flats lie scattered in the arena. Before, the frame reads one fresh run of 6.01 MB at the arena's end; with sharing, 2.95 MB of shared flats spread through the earlier frame's 10.63 MB and 3.06 MB new at the end [R `flat.rs` 9-23, 299-338; S from the report's bytes and design/027's 5.92 MB] | every level slower, the fastest too; more in `out-seen` (35,876 scattered); one tight value, as the layout is the same each sample | No. Fastest render 1.25 against 1.26; fastest early work 7.11 against 7.04 (11 samples against 88); outward, sharing's fastest early work is 5.37 and 5.40, `crossing-back-out`'s median, with every flat in one run, 5.40 [S, M]. At most 0.1 to 0.2 ms | the padded run below |
| Larger uploads race the GPU for memory | before slower: it uploads 20,592 against 5,836 | No, and every upload ends before the first commit [R `layer.rs` `commit_flat`] | none needed |
| Work moved between passes; other chain or batch sizes | counts differ, or one pass gains what the other loses at each level | No: counts equal, both passes' fastest levels equal | none needed |
| A compaction or a new arena buffer in the timed frame | `early_cpu` differs; a one-off cost | No: 0.80 and 0.83 ms [M]; replaying the arena's book gives the compaction in the set-up frame on both sides [R, S] | `arena_log` of the timed frame, as design/027 asks |
| The GPU's clock when the work arrives | fixed levels, shares differ; depends on timing; equal work at the top level | Yes, all three | |
| ... set by the idle time before the burst alone | a shorter idle gives a faster GPU: sharing (16.4 ms) between `crossing-in` (27.7 ms: 10.49, 1.61) and `crossing-back-in` (7.4 ms: 8.94, 1.60) | No: 11.92 and 1.97, outside both | |
| ... set at a 120 Hz tick from how busy the GPU was, so by the phase and spacing of the frame's commits | a map by phase, equal for equal CPU timing; frames can lock to the tick | Yes (3, 4) | the padded run |

**Not decided.** What the tick is (the display's refresh, or the governor's own period) [G];
the governor's rule, so why sharing's spacing never reaches the top clock; whether the 0.07 to
0.2 ms on the fastest early work is layout or the small sample. The same effect in another
build pair is in `gpu-levels.md` (Part B: a shorter build, slower frames).

**The one measurement.** The sharing build's `in-cold` with the CPU spinning 11.35 ms before
the frame's first early commit (and, if the map then differs, 4.04 ms more inside the window),
as `gpu-levels.md` Part B padded a build. The clock explanation says its 12-bin map becomes
`crossing-in`'s to about 0.1 ms; a layout cost would show as a shift at every bin. One block,
one build, 16 runs.

## What it means for design/032

- **032 keeps it: neither cures nor worsens.** It makes the same uploads in the same order,
  the same arena and the same GPU work, and moves the CPU by under 0.3 ms a frame [design/032
  section 6, reckoned there]. The GPU's part of `in-cold` stays near 13.9 ms.
- **It does bear on how 032 is judged.** 032 ends if a row is slower, established and
  repeated, from 2%. `in-cold`'s frame lasts as long as the GPU after its first commit, so
  `frame_wall` carries the clock: here 1.8 ms, 5% of 32.6, with no change in work. The lock
  repeats (the 16 runs' mean phases lie within 2.1 ms), so a repeat does not guard against it, and a CPU
  change of a few tenths of a ms moves the phase [S; that it would flip a verdict is G].
  Suggested: judge 032's crossings on `frame_cpu`, `prepare_wall` and `early_bubble`, and
  read `frame_wall` beside the share of samples at each GPU level, or by phase bin.
- **For design/027's own row**: at equal GPU time `in-cold` would have gained the 11.35 ms
  saved before the first commit, inside the predicted 11 to 17, not 9.6 [S].
- **For the app** [G]: frames paced at 120 Hz with light work sit at the lowest clock
  (`gpu-levels.md`), so a crossing's GPU part there starts lower than in either back-to-back
  figure; neither 10.5 nor 11.9 ms predicts it. The CPU saving is the part that carries over.

## The repeat (`sl3-bench-2`, 2026-12-23)

The pattern this note explains did not come back at its first size [M, same
analysis on both runs; 496 samples a build]:

| `in-cold`, before to with sharing | First run | Repeat |
|---|---|---|
| `gpu_frame`, ms | 12.09 to 13.88, 1.148, established | 13.84 to 14.54, 1.050, not established |
| Render pass at 1296 or 972 MHz, share of frames | 62.5% to 12.7% | 33.9% to 32.6% |
| at 778 or 648 MHz | 21.4% to 80.8% | 38.5% to 47.2% |
| `frame_wall`, ms | 42.16 to 32.59 | 44.40 to 33.71 |

- **What holds:** the pass costs the same at an equal level (within 3% at the
  four common levels), so the levels account for its time. With sharing the
  frame's first commit falls 11.5 ms earlier in both runs.
- **What does not:** that earlier commit went with the lower levels in the
  first run and hardly in the repeat, where the build without sharing ran low
  as well. So the time of the commit is not enough by itself to set the level,
  and the first run's 1.8 ms is not a fixed cost of sharing.
- **The probe** (`spinext/steps/clk.md`, about seven minutes) reads its
  predictions only if its own control runs show the first run's pattern. It is
  worth running only if a third timing shows it. It does not
  (`sl3-bench-3`: 1.019, 12.1 to 12.4 ms), so the probe is not run.
