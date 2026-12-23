# Early flushes: design/019's predictions against its tables

[design/019](../../design/019-spinext-flush-overlap.md), steps f0 to f3,
merged under D-105. This is step f4's report. Design/007 and design/014
carry the amendments of its section 4.

**Result: on the whole-design comparison Paris zoom frames take 0.84 to
0.90 of their former time (3.5 to 10.6 ms less), and no `frame_wall`
row is established slower.** Of the four predictions of `frame_wall`:

- **One failed as written: `bench` at 2048 × 2048.** 0.858, interval
  0.850 to 0.874, all of it above the 0.84 that makes the prediction
  false. The frame is 10.6 ms shorter; 15 to 16.4 were predicted.
- **One held:** `bench-second` at 2048 × 2048 (0.838).
- **Two straddled their threshold and were run once more**, as the
  design asks ("The second run", below). `bench-second` at 1280 × 800
  failed there (0.884, all of the interval above 0.85); `bench` at
  1280 × 800 straddled again and stays undecided.
- **Three of the four rows carry the tool's verdict `drift`,** the
  failed and the held one among them: the machine's probes differed
  between the builds, so the tool does not judge those rows. Only
  `bench-second` at 1280 × 800 is `established` (faster).

**The CPU pays for it:** `frame_cpu` rises by 0.6 to 1.7 ms on Paris
zoom frames, and the design's bound on it (at most 1.03) is passed on
`bench-second` at 2048 × 2048 (1.060). The owner accepted the CPU cost
in D-105. On the paced zoom frame the gain is 8.1 and 7.6 ms, and
`frame_cpu` rises by 0.6 and 0.1 ms ("`bench-paced`").

## What was compared

| Table (`data/`) | A | B | What B adds |
|---|---|---|---|
| `019-bench` | `ab24a2c` | `cd5aab8` | the whole design, f0 to f3 |
| `f0-bench` | `990004b` | `ba1dbe9` | f0 |
| `f2-bench` | `33e1d7d` | `98c7dfa` | f2 (T1) |
| `f3-bench` | `98c7dfa` | `788b93f` | f3 (T2) |
| `f4-straddle` | `ab24a2c` | `cd5aab8` | the whole design, two blocks again |
| `f4-bench-paced` | `33e1d7d` | `788b93f` | f2 and f3, paced |

- Each is `spinext-timing compare A B --runs 16 --blocks
  bench,bench-second`: 16 runs a side, alternated. Every figure below is
  a median of the 16 run medians, "A → B", with the ratio B over A and
  its 95% bootstrap interval, `no markers` unless said otherwise.
- Machine: MacBookPro18,2 (M1 Max), macOS 26.6.2, Metal, back to back;
  every run on AC power, high power mode, thermal state nominal at
  start and end. The figures are this machine's, not general ones.
- **`019-bench` is the judged table.** The design names A as the commit
  before f2; here A is before f0, which leaves the design out entirely.
- The per-step tables were made on an older base: without step n2 (the
  32-bit walk, a cheaper flush) and with the raster-cache key's hash
  compiled out of line on every side but `990004b`. `ab24a2c` and
  `cd5aab8` both have n2 and the inlining fix. So the steps' ratios and
  the whole design's are not expected to agree.
- **f0 was to change no behaviour.** Its new rows are all 0, as
  predicted. Its table has 12 `frame_wall` rows established slower; that
  is the hash above, which stopped being inlined at `ba1dbe9`
  (`spinext/PROGRESS.md`, 2026-12-22), not f0's code. `f0-bench`
  therefore says nothing about this design.

### Other GPU use during `019-bench`

A browser pane was open on the machine from 09:17 to 09:24 and drew
with the GPU. By the runs' start times it overlapped A's fourth and
fifth runs and the first half minute of B's fifth. From the samples
(not committed), the ratio of medians of run medians on the four Paris
zoom rows, without those three runs, moves by at most 0.002 in both
`frame_wall` and `frame_cpu`; without the first six runs of both sides,
which also drops every run named below, by at most 0.008 in `frame_wall`
and 0.005 in `frame_cpu`. The Tiger level crossing at 2048 × 2048 does
move (1.10 to 1.57 in `frame_wall`): it flips between two states on both
sides and says nothing either way.

The committed `runs.tsv` files show other GPU use besides. GPU
utilization, read by the harness before and after its own work, is not
0 for A's second (end, 23%) and third runs (start, 6 to 18%) and B's
second (start, up to 7%), fourth (start, up to 26%) and fifth (start, up
to 10%), all within the first third of the comparison; it is 0 for A's
fifth. In `f2-bench` it is 0 throughout, in `f3-bench` but for one 1%
reading. What these runs did to the ratios is not known. They may be
part of why the probes drifted (inference).

## Frame time: the four judged rows

Paris zoom, `frame_wall`, ms.

| Block | A → B | Ratio (interval) | Predicted | False above | Reading | Tool's verdict |
|---|---|---|---|---|---|---|
| `bench` 1280 × 800 | 61.94 → 55.81 | 0.901 (0.877 to 0.911) | 0.85 to 0.88 | 0.90 | **straddles**: undecided | `drift` |
| `bench` 2048 × 2048 | 74.48 → 63.92 | 0.858 (0.850 to 0.874) | 0.80 to 0.82 | 0.84 | **failed** | `drift` |
| `bench-second` 1280 × 800 | 29.49 → 25.95 | 0.880 (0.835 to 0.890) | 0.78 to 0.82 | 0.85 | **straddles**: undecided | `established` |
| `bench-second` 2048 × 2048 | 37.78 → 31.66 | 0.838 (0.834 to 0.841) | 0.83 to 0.87 | 0.89 | **held** | `drift` |

- No interval reaches below the design's floors (0.84, 0.73, 0.73,
  0.62), so nothing but this mechanism is needed to explain the gains.
- The medians of three rows lie above their predicted range; only
  `bench-second` at 2048 × 2048 lies inside it.
- `established` on `bench-second` at 1280 × 800 means faster than A. It
  does not say that the prediction held.
- The drift: on `bench` at 1280 × 800 the GPU probe ran 1.34 (before
  the block) and 1.50 (after) times slower in B, on `bench` at
  2048 × 2048 1.01 and 1.32 times, and the CPU loop after the block 1.06
  times slower in B at 2048 × 2048 in both groups. The probes are slower
  in B, so a machine that differed this way would hide gain rather than
  make it, on the failed row too (inference). Only more runs can tell.

### The steps apart

| Block | f2 (T1): ratio (interval) | Verdict | f3 (T2): ratio (interval) | Verdict | Product |
|---|---|---|---|---|---|
| `bench` 1280 × 800 | 0.919 (0.916 to 0.921) | `drift` | 0.945 (0.939 to 0.951) | `established` | 0.869 |
| `bench` 2048 × 2048 | 0.850 (0.844 to 0.854) | `established` | 0.922 (0.914 to 0.924) | `established` | 0.784 |
| `bench-second` 1280 × 800 | 0.866 (0.855 to 0.880) | `drift` | 0.939 (0.920 to 0.947) | `drift` | 0.813 |
| `bench-second` 2048 × 2048 | 0.845 (0.843 to 0.849) | `drift` | 1.002 (1.000 to 1.004) | not established | 0.847 |

The products lie under all four thresholds. They are not a test: a
product has no interval, and the base is the older one. They do not
undo the failure above.

- **f2 alone** was to give the lower ends of the fall less 2.5 ms or
  better: 5.0, 12.5, 3.5 and 3.5 ms. It gave 5.4, 12.5 (12.47, interval
  12.1 to 12.9, so this one straddles), 4.6 and 6.9 ms.
- **f3** was to add 0 to 2.5 ms, and that on `bench` at 1280 × 800. It
  added 3.3, 5.4, 1.8 and −0.1 ms: more than predicted on both `bench`
  rows. The size of f3's share was predicted wrongly.

## Why the gain at 2048 × 2048 (`bench`) was smaller

**Probable, not shown: the flush had become smaller, the passes after
it run slower than the design allowed for, and the CPU time rose.**

The design's rule is: fall = min(F, W) − p. F is A's flush on the GPU (a
zoom frame's `gpu_cb_plain` less a move frame's), W the overlap window
(`early_window`), p what the passes cost more after a gap, 0 to 1.7 ms.
From `019-bench`, ms:

| Block | F predicted | F in this A | W predicted | W measured | Fall | Passes over a move frame's, in B | `gpu_flush` over F | `gpu_gap` |
|---|---|---|---|---|---|---|---|---|
| `bench` 1280 × 800 | 10.2 | 9.0 | 9.2 | 8.9 | 6.1 | 2.5 | 0.86 | 0.84 |
| `bench` 2048 × 2048 | 22.2 | 15.3 | 16.4 | 17.9 | 10.6 | 2.8 | 0.82 | 1.47 |
| `bench-second` 1280 × 800 | 8.9 | 5.8 | 6 to 7.5 | 6.9 | 3.5 | 1.0 | 1.27 | 0.05 |
| `bench-second` 2048 × 2048 | 17.6 | 10.5 | 6 to 8 | 7.7 | 6.1 | 1.0 | 0.92 | 0.05 |

For `bench` at 2048 × 2048:

1. **F fell from 22.2 to 15.3 ms** between the measurement the design
   used and this base; the kernel steps n1 and n2 landed in between and
   made the flush cheaper. The window held (17.9 ms), so F became the
   limit. That alone does not fail the prediction: 0.84 is a fall of
   11.9 ms, still within 15.3.
2. **The passes cost 2.8 ms more than a move frame's,** above the
   1.7 ms allowed for p. In the `sampled` block the composite stage goes
   from 4.50 to 6.52 ms, and A's 4.50 is the move frame's. The early
   chains end 1.5 ms before the frame's command buffer starts. That the
   GPU slows in that gap is an inference, from the design's Context.
3. **`frame_cpu` rose by 1.7 ms** (next section), which the rule does
   not contain.

Points 1 to 3 give 15.3 − 2.8 − 1.7 = 10.8 ms; 10.6 were measured. The
arithmetic agrees; it does not prove the causes.

The design's own reading rule asks that the fall be within 2 ms of
min(F, W) − p and `gpu_flush` at most 1.1 F. `bench` at 2048 × 2048
misses the first by 1.1 ms at p = 1.7; `bench-second` at 1280 × 800
misses both (2.3 ms short at p = 0; 1.27 F): there the overlapped
chains run slower than A's flush. The other two rows meet it, `bench` at
1280 × 800 only for p above 0.7 ms.

## CPU time

Predicted: `frame_cpu` at 0.97 to 1.03 on the four rows. ms:

| Paris zoom | A → B | Ratio (interval) | Reading | Tool's verdict |
|---|---|---|---|---|
| `bench` 1280 × 800 | 49.15 → 49.85 | 1.014 (0.986 to 1.027) | held | `drift` |
| `bench` 2048 × 2048 | 52.05 → 53.75 | 1.033 (0.989 to 1.049) | straddles | `drift` |
| `bench-second` 1280 × 800 | 20.02 → 20.66 | 1.032 (1.018 to 1.043) | straddles | `established` slower |
| `bench-second` 2048 × 2048 | 20.08 → 21.29 | 1.060 (1.057 to 1.076) | **failed** | `drift` |

Thirteen `frame_cpu` rows are established slower in `019-bench` (one is
established faster, Tiger 2048 × 2048 `crossing-out`). "Repeats" says
whether an earlier table has the same row established slower, which is
what D-66 asks before a step is reverted.

| Row | A → B, ms | More | Repeats |
|---|---|---|---|
| Paris 1280 × 800 `bench-second` zoom | 20.02 → 20.66 | 0.65 ms | no (f2: same direction, `drift`) |
| the same, rotate | 20.10 → 20.77 | 0.67 ms | no (f2: same direction, `drift`) |
| the same, fracpan | 19.98 → 20.73 | 0.75 ms | no (f2: same direction, `drift`) |
| the same, deep-zoom | 4.566 → 4.664 | 0.10 ms | no |
| the same, crossing-back-out | 18.14 → 18.85 | 0.71 ms | f2 |
| Paris 2048 × 2048 `bench-second` crossing-back-in | 10.44 → 11.08 | 0.64 ms | f2 |
| the same, crossing-back-out | 18.81 → 19.76 | 0.95 ms | f2 |
| Paris 1280 × 800 `bench` deep-zoom | 8.567 → 8.792 | 0.23 ms | f3 |
| Tiger 1280 × 800 `bench-second` crossing-back-in | 0.101 → 0.108 | 7 µs | f3 |
| Tiger 2048 × 2048 `bench-second` rotate | 0.157 → 0.167 | 10 µs | f3 |
| the same, fracpan | 0.156 → 0.166 | 10 µs | f3 |
| the same, crossing-back-in | 0.151 → 0.161 | 9 µs | no |
| the same, crossing-back-out | 0.157 → 0.166 | 9 µs | f3 |

- Rows under `drift` rise too: Paris `bench-second` zoom, rotate and
  fracpan at 2048 × 2048 by 1.2 to 1.3 ms, `bench` zoom, rotate and
  fracpan there by 1.6 to 1.7 ms (its zoom is established slower in
  `f2-bench`, by 1.2 ms), `bench` deep-zoom there by 0.2 ms (established
  slower in `f3-bench`).
- Paris's deep-zoom frames at 1280 × 800 make no early flush, and
  their CPU time is established slower all the same.
- **D-66 would have allowed a revert,** since several rows repeat. The
  owner accepted the cost for the frame time (D-105). D-105 names the
  rises on `bench-second`'s zooms, the deep zooms and Tiger; it does not
  name the 1.6 to 1.7 ms on `bench` at 2048 × 2048, nor the rows that
  repeat f2's table.
- Most of the rise on zoom frames is outside the early flushes' own CPU
  work: `prepare_wall` less `early_cpu` is 0.7, 1.4, 0.7 and 1.1 ms
  above A's `prepare_wall` on the four rows. The cause was not looked
  for; the tracker's work per fill, and memory shared with a GPU now
  busy during the queueing, are candidates (inference).

## The other predictions

| Prediction | Result |
|---|---|
| `chains` as before | **Held.** Equal on every block between `f2-bench`'s A and `019-bench`'s B (`ab24a2c` does not report the item): 2, 3, 3, 5 on the four rows |
| `early` 2, 3, 3, 4; `early_deferred` 0, 0, 0, 1 | **Held**, the same in all 16 runs |
| Tiger at 2048 × 2048, `bench-second`: one early flush, window under 0.1 ms, `frame_wall` 0.98 to 1.03, false if established slower above 1.03 | **Not false.** `early` 1, window 0.096 ms; zoom 0.967 (0.874 to 1.002), rotate 0.981 (0.944 to 1.038), both not established. Zoom's median is under the range |
| No early flush and no slower verdict: Tiger elsewhere, move frames | **Held** for the frames named: `gpu_flush` 0 and no `frame_wall` or `frame_cpu` row established slower on Tiger's zoom, rotate and fracpan in `bench` and at 1280 × 800 in `bench-second`, or on any move frame |
| The same: `damage`, `churn`, multi-app | **Not tested**: these blocks were not in the comparison |
| Level crossings fall as their view's zoom frame (stated, not judged) | Medians, some under `drift`. Paris 2048 × 2048: 0.82 to 0.90. Paris 1280 × 800: 0.81 to 0.97, and `crossing` 1.114 (0.709 to 1.169, `drift`), an interval that says nothing |

Two things the design does not state: Tiger's level crossings at
1280 × 800 in `bench-second` do flush early at one of their two views
(D-101), and so do Paris's deep-zoom frames at 2048 × 2048, whose
`frame_wall` is unchanged (1.005 in `bench`, `drift`; 0.990 in
`bench-second`, not established).

## f3's slower rows did not repeat

`f3-bench` has two `frame_wall` results established slower that D-66
sends to a second look. `019-bench` contains f3 and shows neither:

| Row | `f3-bench` | `019-bench` |
|---|---|---|
| Tiger 2048 × 2048 `bench-second` crossing | 5.17 → 8.32 ms, 1.610 (1.011 to 1.632), `established` | 7.01 → 7.62 ms, 1.086 (0.651 to 1.592), not established |
| Paris 1280 × 800 `bench` deep-zoom | 11.73 → 12.14 ms, 1.035 (1.021 to 1.062), `established` | 11.74 → 11.85 ms, 1.009 (0.982 to 1.025), not established |

The crossing block has two values, about 5 and 8 ms, on either side: in
`019-bench` the quartiles are 4.8 and 7.8 ms in A, 5.0 and 7.7 in B. The
median lands on one or the other. The deep-zoom row's `sampled` twin was
established slower as well (1.038; now 0.998, not established), and so
was the `sampled` deep-zoom at 2048 × 2048 (1.021; now 1.004, `drift`).

## What is left of the slow start, and the bubble

The design's Q4 and Q5 put these to this report.

- **Slow start (OQ-45).** The passes still cost 2.5 and 2.8 ms more
  than a move frame's on `bench`, and 1.0 ms on `bench-second`. The
  tables do not separate the first chain's slow start from the flush.
- **Bubble (OQ-44).** From the frame's start to the first early commit
  (`early_bubble`): 40.4 and 35.2 ms on `bench`, 13.3 and 13.1 ms on
  `bench-second`. This is the CPU time an overlap with preparation
  could use.

## The second run of the two straddling blocks

`f4-straddle`: the same two builds, rebuilt with one codegen unit a
crate (D-106), `bench` and `bench-second` on Paris 1280 × 800 only, 16
runs a side, 2026-12-22 23:50 to 2026-12-23 00:32 PST. `frame_wall`, ms,
`no markers`.

| Block | A → B | Ratio (interval) | False above | Reading | Tool's verdict |
|---|---|---|---|---|---|
| `bench` zoom | 63.79 → 57.02 | 0.894 (0.878 to 0.906) | 0.90 | straddles again: undecided | `drift` |
| `bench-second` zoom | 29.74 → 26.29 | 0.884 (0.873 to 0.902) | 0.85 | **failed** | `drift` |

- The gain itself repeats: 6.8 and 3.4 ms, against 6.1 and 3.5 ms in
  the first run. What fails is the predicted size.
- `frame_cpu` rises on `bench-second`'s Paris frames that make rasters
  again: by 1.036 on zoom (`drift`) and 1.039 on rotate (`established`,
  0.8 ms).
- Of these rows only `bench-second` rotate is `established` (0.882,
  faster); the probes differed between the builds on the others.

## `bench-paced`

`f4-bench-paced`: `33e1d7d` (f0 and f1, before f2) against `788b93f`
(f3), one codegen unit a crate, 16 runs a side, 2026-12-22 23:05 to
23:49 PST. Paced blocks are reported and not judged (D-44).

| Block, Paris 1280 × 800, paced at 100 ms | `frame_wall` A → B, ms | Ratio (interval) | `frame_cpu` A → B, ms | `gpu_flush`, ms | `early_window`, ms |
|---|---|---|---|---|---|
| zoom (`bench`'s builder) | 70.55 → 62.50 | 0.886 (0.881 to 0.888) | 53.00 → 53.65 | 0 → 12.19 | 0 → 8.90 |
| zoom, second (`bench-second`'s) | 47.06 → 39.47 | 0.839 (0.835 to 0.846) | 28.16 → 28.31 | 0 → 14.27 | 0 → 7.80 |

- The gain holds when the machine idles between frames, about as large
  as back to back.
- Every time is longer than back to back: the machine clocks down
  between paced frames (inference).

## Not measured

- `flush-apart` (Tiger at 2048 × 2048, the flush joined against apart).
- Any other machine or GPU, and any caller with frames in flight, for
  whom the number of early flushes depends on GPU timing.
