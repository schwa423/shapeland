# The timeline: the churn A/B (design/014, tl0 against tl5)

**Result: with `release` never waiting (tl4) and a second staging
set (tl5), a back-to-back churn frame takes 0.70 of its former time
on Line (established, twice) and 0.61 on Glyph (interval 0.606 to
0.612 in both runs, verdict `drift`, see below). The CPU time of a
Line frame rises by 5%, about 2 µs (established, twice).**

**The demo's frame blocks (Tiger and Paris) show no frame time
established slower between rl3 and tl5 (the guard, below).**

## What was compared

- A: `b3cac91` (tl0, the commit that added the `churn` units).
- B: `f2b51cc` (tl5; holds tl1 to tl5 and tl3a).
- `workloads/churn.rs` is the same file in both commits.
- The block (design/014 "What to measure, and when"): back to back,
  1280 × 800, damage 640 × 400, scenes `glyph` and `line`; each
  frame rasterizes one fill of the scene again under a new id,
  renders in place, releases the id the previous frame named, then
  waits for the previous frame's token.
- Command, run twice (names `tl5-churn`, `tl5-churn-rerun`):
  `spinext-timing compare A B --name NAME --runs 16 --blocks churn`.
- Machine: MacBookPro18,2 (M1 Max), macOS 26.6.2. 2026-12-18,
  19:49:05 to 19:53:58 PST (one 90 s pause at the start, load
  average 3.44) and 19:54:30 to 19:57:53 PST (no pause). No agent or
  build was running.
- Tables: `data/tl5-churn/`, `data/tl5-churn-rerun/` (`compare.tsv`,
  and `runs.tsv`, `summary.tsv` per side). Samples stay under
  `target/timing-data/` (D-46).

## Medians of run medians, µs (A → B, ratio B over A)

| Row | First run | Second run | Verdict (both runs) |
|---|---|---|---|
| line `frame_wall` | 909.0 → 637.0 (0.701) | 909.3 → 637.5 (0.701) | established |
| line `release_wall` | 870.7 → 0.458 | 871.1 → 0.458 | near zero |
| line `render_wall` | 34.75 → 36.88 (1.061) | 34.75 → 36.67 (1.055) | established |
| line `frame_cpu` | 40.13 → 42.29 (1.054) | 40.33 → 42.46 (1.053) | established |
| glyph `frame_wall` | 840.5 → 511.0 (0.608) | 840.8 → 511.8 (0.609) | drift |
| glyph `release_wall` | 762.3 → 0.542 | 762.3 → 0.542 | near zero |
| glyph `render_wall` | 76.42 → 105.7 (1.383) | 76.29 → 105.2 (1.380) | drift |
| glyph `frame_cpu` | 80.88 → 112.1 (1.386) | 80.83 → 111.8 (1.383) | drift |

`waits` (the render's blocking waits) is 0 and
`in_flight_at_release` is 1 in both builds, both scenes, both runs:
the frame just issued was not complete at the release, so in A the
release blocked on it (`release_wall` is nearly all of A's frame),
and in B it does not.

## The Glyph rows' `drift`

The harness does not judge a row when its calibration probes differ
between the builds. After B's Glyph block, the fixed CPU loop the
harness times ran 1.41 (first run) and 1.44 (second run) times
slower than after A's, and the GPU probe 1.45 and 1.42 times
slower; after the Line blocks the probes are equal (0.987, 0.999;
1.008, 1.006). The slowdown of the probes repeats, so the new
build's behaviour in that block provokes it; the cause is not
known. B's Glyph `frame_cpu` and `render_wall` rise by nearly the
same factor (1.38 to 1.39) as the CPU probe, which fits the
processor running slower during those blocks (clock speed or core
choice; an inference, not measured) and does not fit the build
doing 38% more work, since the same code on Line costs 5% more.
`frame_wall` falls to 0.61 all the same.

## Line's CPU time (D-66)

`frame_cpu` and `render_wall` on Line are established slower by 5
to 6% (about 2 µs a frame) and repeat in the second run. The frame
is 272 µs shorter.

## The demo's bench blocks: the regression guard (rl3 against tl5)

Tables: `spinext/reports/data/tl5-bench/`. A is `be753d1` (rl3,
before tl3a, tl4 and tl5), B is `f2b51cc` (tl5); `compare --runs 16
--blocks bench`, 2026-12-18 20:21:41 to 21:11:28 PST with one 90 s
pause at the start (load average 7.50); no agent and no other
command of ours ran. The 20 frame blocks (Tiger and Paris at 1280 ×
800 and 2048 × 2048) each run with and without stage markers: 540
rows compared, 240 of them probes; of the 300 others 255 are not
established, 11 established faster, 1 established slower, 23
withheld for drift (4 blocks) and 10 near zero.

`frame_wall` without markers, µs (medians of run medians):

| block | A | B | B over A | verdict |
|---|---|---|---|---|
| tiger 1280 × 800 move | 822.0 | 823.2 | 1.002 | not established |
| tiger 1280 × 800 zoom | 2,732 | 2,729 | 0.999 | not established |
| tiger 1280 × 800 rotate | 2,735 | 2,733 | 0.999 | not established |
| tiger 1280 × 800 fracpan | 2,705 | 2,709 | 1.001 | not established |
| tiger 2048² move | 2,106 | 2,136 | 1.014 | not established |
| tiger 2048² zoom | 5,550 | 5,593 | 1.008 | not established |
| tiger 2048² rotate | 5,498 | 5,547 | 1.009 | not established |
| tiger 2048² fracpan | 5,576 | 5,550 | 0.995 | drift |
| paris 1280 × 800 move | 4,427 | 4,398 | 0.994 | not established |
| paris 1280 × 800 zoom | 74,336 | 74,179 | 0.998 | not established |
| paris 1280 × 800 rotate | 74,543 | 74,577 | 1.000 | not established |
| paris 1280 × 800 fracpan | 74,303 | 74,283 | 1.000 | drift |
| paris 1280 × 800 deep-move | 1,015 | 1,013 | 0.998 | not established |
| paris 1280 × 800 deep-zoom | 17,436 | 16,952 | 0.972 | established |
| paris 2048² move | 8,171 | 8,179 | 1.001 | not established |
| paris 2048² zoom | 85,655 | 85,288 | 0.996 | not established |
| paris 2048² rotate | 85,482 | 85,975 | 1.006 | not established |
| paris 2048² fracpan | 85,781 | 85,840 | 1.001 | not established |
| paris 2048² deep-move | 2,648 | 2,670 | 1.008 | drift |
| paris 2048² deep-zoom | 18,431 | 18,146 | 0.985 | not established |

No frame time is established slower. The widest interval among the
judged rows is tiger 2048² move's, 0.959 to 1.081, so a slowdown
under about 8% there would not show; every other judged interval
ends at or below 1.04.

The established rows:

- Paris deep-zoom, both sizes: `prepare_wall` and `frame_cpu` 2.3
  to 3.6% lower in B (and `frame_wall` at 1280 × 800, 2.8 to 3.9%).
  Between A and B the core crate gained `flat.rs` and two functions
  of `prepare.rs` became `pub(crate)`; no line of the prepare path
  changed. The cause is not known (code placement is a guess, not
  measured).
- Paris 2048² deep-move, with markers: `composite` 0.972 (1,597 to
  1,552 µs) and `sort` 1.022 (174.0 to 177.8 µs, interval 1.0007
  to 1.032). That block's `gpu_cb` (0.984) and `frame_wall` (0.984)
  are not established. The one slower row is 3.8 µs of a 2.8 ms
  frame beside a 45 µs gain; one row at the edge of its interval
  among 290 judged rows is what chance alone gives, and it was not
  run a second time since nothing would be reverted on it (D-66).

Process names: 105 names in the run's local files, 5 exported
files, 0 occurrences; no samples file exported.

## Not measured

- The deep-zoom diagnosis owed by D-75 (the clipper alone).
- What tl4 and tl5 each contribute alone (one A/B of tl0 against
  tl5 only).
- The second staging set's size.
- A caller that prepares the next frame's fills while a flush runs
  (the retention layer's rl5 moves the demo's releases; not built).
