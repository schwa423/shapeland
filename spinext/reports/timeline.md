# The timeline: the churn A/B (design/014, tl0 against tl5)

**Result: with `release` never waiting (tl4) and a second staging
set (tl5), a back-to-back churn frame takes 0.70 of its former time
on Line (established, twice) and 0.61 on Glyph (interval 0.606 to
0.612 in both runs, verdict `drift`, see below). The CPU time of a
Line frame rises by 5%, about 2 µs (established, twice).**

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

## Not measured

- The demo's bench blocks at B, and with them the deep-zoom
  diagnosis owed by D-75.
- What tl4 and tl5 each contribute alone (one A/B of tl0 against
  tl5 only).
- The second staging set's size.
- A caller that prepares the next frame's fills while a flush runs
  (the retention layer's rl5 moves the demo's releases; not built).
