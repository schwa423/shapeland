# Per-tile's three open points

Study of 2026-12-23 (`spinext/steps/day-1223.md`, part A). Reading and
arithmetic only: nothing was built, run on the GPU or timed for it.
Sources: `spinext/reports/per-tile-zoom-trimmed.md` and
`per-tile-zoom.md` with their tables (`spinext/reports/data/pt0t-*`,
`pt0b-*`); `research/spinext-per-tile-slots.md`; design/023; branch
`spinext-pt0` at `98828de`; the scratch notes of steps pt0b and pt0p
(smoke tables, a log of the pool's requests, a replay script), which are
not committed. Marks: [M] measured in a judged comparison (16 runs a
side); [S] measured in a smoke run (one run a side, 10 to 31 samples, not
judged); [C] counted, or computed from counts; [I] inferred here.
**Every timing is from one Apple GPU (M1 Max).**

Terms. *Per-tile path*: the renderer of design/023, which keeps a shape's
coverage as bytes in 16 × 16 pixel tiles (*slots*; 256 bytes are a
*block*). *Rule I*: its new coverage rule; *today's rule*: the present
one. *Chain*: the dispatches that turn one batch of shapes into slots.
*Pool*: the two buffers that hold slot words and blocks. *Guard
rectangle G*: the surface grown by half its size each way; shapes are
kept for all of G so that a pan needs no new raster until the view
reaches G's edge. *Trimming*: cutting a shape's slots to G. *Closing
buffer*: the frame's last command buffer, which lists and blends; the
frame ends when it does.

## Summary

**1. The 4% is not in rule I. It looks like the GPU's clock, and nothing
in the rule can fix it.**
- All of it is in the closing buffer: +1.74 ms of the frame's +2.20 ms,
  the CPU's share not established [M]. That buffer holds the same
  dispatches over the same counts on both sides [C], and takes the same
  5.2 ms under either rule when the GPU is kept busy [S].
- Under rule I it takes 1.33 times as long, and the harness's own GPU
  probe, run right after, takes 1.32 times as long [M]. The probe is a
  fixed piece of GPU work: its time is the harness's stand-in for the
  GPU's clock, which it cannot read.
- Reading [I]: rule I gives the GPU a fifth less to do in this frame, the
  GPU steps its clock down by a quarter, and the one part of the frame
  that is not hidden behind the CPU then runs slower. A faster rule would
  make this row worse, not better.
- Not fixable in the renderer by any means found here. It is a question
  of what is judged. **Pick:** the owner reads the GPU's frequency as
  root beside a short run of each side (no code, two minutes). If it is
  lower under rule I, the line "a row above 1.02 ends the rule" has been
  met by the machine, not by the rule; rule I's work to pixels on this
  frame is 0.79 of today's rule's at an equal clock [S].
- Repeating the comparison will not clear it: the two Paris `bench` rows
  read 1.021 and 1.022 at 03:17 and 1.038 and 1.023 at 10:22, with the
  same figures behind them each time.

**2. Memory: one constant brings eleven rows under 1.25. The twelfth
cannot be reached by the growth factor at all.**
- Growing the pool by 1.25 in place of 2 gives 0.51 to 1.14 on eleven
  rows; Paris 1280 `bench` goes from 1.39 to 1.02 [C, replay]. It costs
  one to three more replacements of the pool in a block's first frames
  and up to twice the bytes copied then; none later [C].
- Tiger 2048 `crossing-back-in` stays at 1.71, and with no spare room at
  all it would be 1.52 [C]: its shapes reserve 7.1 blocks for each one
  they use. Its bound must fall by 28.5% (growth 1.25) or 18.5% (no
  spare) [C]. One bound that is easy to prove gives at most 25%. Whether
  it gives that much on this row is **not known**: the tables hold sums,
  not each shape's bound. **This row may not be fixable cheaply.**
- Giving back the unused end of a chain's blocks, the repair proposed
  before, does not work in the replay: the pool is then replaced in
  steady frames, again and again [C, with one assumption].
- **Pick:** growth 1.25 now; count each placed shape's bound against its
  use before choosing more.

**3. Pans: fixable in the harness, no kernel change. How much of
trimming's gain survives is not known.**
- When G is made again every shape that crosses G's edge is made again:
  438 of 50,620 on Paris 1280, holding 27% of the frame's slots; the
  untrimmed path makes 0 or 1 [C].
- Timed only in a smoke run [S]: where the CPU prepares those shapes the
  frame's CPU time rises by 5.3 ms (1280) and 2.2 ms (2048); where the
  GPU places them, by nothing, for 0.6 and 1.7 ms of GPU time. Making G
  again costs both paths about 12 ms of CPU in this harness already.
- **Pick:** trim only a shape whose box holds more tiles than G does. At
  most 14 of the 438 can be that large (21 of 412 at 2048) [C], and no
  shape then holds more slots than trimming allows today. What it keeps
  of the gain on the `crossing-back-in` rows needs one count.

**One step** (section 4): about 65 lines, none in a kernel, and about 65
minutes of GPU time, most of it three judged comparisons.

## Outcome of the clock recordings (2026-12-23, 12:50 to 12:53): not confirmed

Three pairs of recordings of Paris 2048 `bench` under the two rules, with
Apple's recorder, which reports three coarse states. The rule, written
before: the reading "the GPU lowers its clock under rule I" stands if rule
I's closing buffers spend clearly more time below "Maximum" in all three
pairs. Share of time below "Maximum":

| Pair | Buffers of 5.8 to 8 ms: today's rule | rule I | All recorded time: today's rule | rule I | GPU rows of other programs, today's / rule I |
|---|---|---|---|---|---|
| 1 | 30% | 48% | 24% | 52% | 606 / 654 |
| 2 | 32% | 47% | 26% | 54% | 608 / 621 |
| 3 | 15% | 0% | 21% | 20% | 1,695 / 2,462 |

Two pairs fit and the third does not, so **by the rule it is not
confirmed**. In the third pair other programs used the GPU about three to
four times as much, and work from others would hold the clock up [I]; that
is a reason to repeat, not to discard. The size classes are also a rough
stand-in for "closing buffer".

**The repeat, fixed now, before it is run:** three more pairs, sides
alternated. A recording with more than 1,000 rows of other programs is
void and made again, at most twice. The reading stands if in all three
valid pairs rule I spends at least 10 points more of its buffers' time (5.8
to 8 ms) below "Maximum" than today's rule. If it fails, the 4% counts
against rule I as measured, and the owner is told so.

### The repeat (2026-12-23, 15:06 to 15:10): confirmed by the rule above

Nine recordings, three void (all in pair 1: 2,422, 2,649 and 2,629 rows
of other programs); the valid ones had 586 to 632. Share of time below
"Maximum":

| Pair | Buffers of 5.8 to 8 ms: today's rule | rule I | Points | All recorded time: today's rule | rule I |
|---|---|---|---|---|---|
| 1 | 36% | 51% | 15 | 27% | 55% |
| 2 | 34% | 53% | 19 | 27% | 56% |
| 3 | 34% | 51% | 17 | 28% | 56% |

**The reading stands: the GPU runs at a lower clock under rule I** on this
block. The three void recordings fit it too: with other programs keeping
the GPU busy, both rules spent 98 to 100% of those buffers' time at
"Maximum" [M].

What this does not show. The recorder gives three coarse states, not a
frequency, and the size class is a stand-in for the closing buffer: under
today's rule that buffer takes about 5.2 ms and lies outside the class. So
the recordings say that the clock is lower, and the probe says by how much
(section 1); that the lower clock makes up all of the 4% stays an
inference [I]. The row itself is unchanged: 1.038 as measured, over the
line of 1.02.

## 1. Rule I on Paris 2048 `bench`: where the 4% is

The frame: the CPU prepares for 49 ms; chains are committed early, in
command buffers of their own, and run on the GPU meanwhile; then the
closing buffer is committed and waited for.

Rule I over today's rule, both per-tile, boxes trimmed
(`data/pt0t-today-trim`, medians of 16 run medians, ms) [M]:

| Row | Today's rule | Rule I | Change |
|---|---|---|---|
| `frame_wall` | 57.36 | 59.56 | +2.20, 1.038 [1.033, 1.042] |
| `frame_cpu` | 51.66 | 51.86 | +0.21, not established (1.004 [0.995, 1.006]) |
| Raster GPU time, early buffers, all inside the window | 14.22 | 13.26 | −0.96 |
| Closing buffer (`gpu_cb_plain`) | 5.26 | 7.01 | +1.74, ×1.331 |
| Idle GPU before the closing buffer (`gpu_gap`) | 0.81 | 1.21 | +0.40 |
| GPU probe after the block | 0.259 | 0.343 | ×1.323 |

- Wall less CPU is 5.70 and 7.70 ms: +2.00, of which the closing buffer
  is 1.74 [C]. The rest, 0.25 ms, is not in any row.
- Paris 1280 `bench`, same table: wall +1.21; closing buffer 2.24 to
  3.29; raster 9.42 to 9.16; probe after 0.259 to 0.343 [M].
- The run of 03:17, untrimmed (`data/pt0b-today`): closing buffer 5.25
  to 6.16 and 2.23 to 3.10; probe after ×1.31 and ×1.32; wall +1.24 and
  +1.16 [M]. Same sign, same place, seven hours apart, sides alternated.
- Counts are equal on both sides (`runs.tsv` items): 3 chains, 3 early,
  none deferred; 999,000 slots, 283,948 with bytes; no pool replacement
  in timed frames [C]. So the closing buffer holds the frame's passes
  and no chain on either side.
- With the GPU kept busy (the staged block: every chain and the frame
  back to back, none early) the frame's own buffer takes 5.25 ms under
  today's rule, 5.23 to 5.24 under rule I, 5.24 under the `mulhi` form,
  two runs of 15 samples each [S, pt0b's scratch tables]. Raster to
  slots: 3.84 + 10.86 under today's rule, 3.86 + 6.64 under rule I (the
  faster of two runs; the other read 1.5 times as much on both sides).
- So at an equal clock rule I's GPU work to pixels is 15.73 ms against
  19.95: 0.79 [S]. In the frame it is 20.27 against 19.49 [M]: rule I's
  work runs 1.29 times as long as staged, today's rule's 0.98 [C].
- The `mulhi` form, which gives nearly rule I's bytes with a slower
  kernel, has a closing buffer of 5.25 ms in the frame, as today's rule
  [S, two runs].
- The probe takes five values in these tables: 0.255 to 0.261, 0.339 to
  0.345, 0.424 to 0.431, 0.509 to 0.512 and 0.837 to 0.851 ms, in the
  ratio 3 : 4 : 5 : 6 : 10 [C]. 5.26 × 4/3 = 7.02, the closing buffer
  under rule I.

| | Candidate, cheapest test first | Stands? | Test and its cost |
|---|---|---|---|
| a | The GPU's clock is a step lower under rule I, because the frame gives it less work | Fits every figure above [I] | (i) The owner reads the GPU's frequency states as root beside 30 s of each side: no lines, 2 minutes. (ii) A fixed filler load on both sides while the CPU prepares: about 25 lines in the harness, one judged comparison (21 minutes). Predicted: closing buffer 5.2 to 5.3 ms on both sides, the row at or under 1.00. A closing buffer still above 6 ms under rule I refutes it |
| b | The closing buffer holds a chain under rule I | No: counts equal [C] | done |
| c | The blend is slower on rule I's bytes | No: staged equal; `mulhi` equal [S] | a judged staged comparison would make it [M]: no lines, 21 minutes |
| d | The CPU | At most 0.21 of 2.20 ms, not established [M] | done |
| e | Raster work running past the window | No: none outside it on either side, windows equal [M] | done |
| f | Heat, or the machine drifting | No: thermal state nominal; repeats with sides alternated [M] | done |
| g | The closing buffer starts later for a reason of its own (0.25 to 0.40 ms) | Not separated from (a) | test (a)(ii) |

What it means:

- **Nothing was found to fix in rule I.** The effect follows from doing
  less GPU work in a frame that the CPU bounds, so it would meet any
  saving in raster time on this frame, under either path. The present
  renderer shows it too: its closing buffer is 9.0 and 9.1 ms on this
  frame with the probe at 0.343 and 0.425 after it (`data/pt0t-present`,
  `data/pt0b-present`) [M].
- **The "d" marks are mostly this.** A row is marked for drift when a
  probe differs between the sides. On these blocks the probe differs
  because the sides load the GPU differently, by like amounts in both
  runs [M]. More runs, the stated remedy, cannot clear such a mark.
- Options. (1) Judge the rule's own line on GPU time to pixels at an
  equal clock, and report `frame_wall` beside it (pick, if (a)(i)
  confirms). (2) Hold the clock up with a filler in every comparison:
  judges all sides alike, but times a frame no product draws. (3) Take
  the row as it reads: the rule ends at a second reading wholly above
  1.02 (D-66).
- Whether a product would see it is not known: a 57 ms frame drawn back
  to back is the harness's, and a paced frame loads the GPU differently.

## 2. Memory

How the pool sizes itself (`chains.rs`, `make_room`) [C]. A chain asks
for its slot words and for a bound of its blocks before it runs. If no
free range holds them, both buffers are replaced and the live chains
copied over by the GPU: to the same size if more is free than live, else
to the larger of what is needed and twice the present size. The bound is
a walk of the outline for a shape the CPU prepared (about 1.2 times use,
`spinext-per-tile-slots.md`); for
a shape the GPU places, whose segments the CPU does not have, it is
4 blocks a subpath plus 4 for each 16 pixels of an upper bound of the
outline's length, or the box if that is less (`flat_blocks`).

**The replay.** Step pt0p logged every request of a run of the twelve
rows (words and blocks asked, live, capacity). A script replays them
through the same rules; with the present rules it gives the logged
capacity at each of the 1,878 requests and the tables' final capacity on
all twelve rows [C]. Then other rules:

| Row | Present pool, MB | Now, ×2 | ×1.5 | ×1.25 | No spare | ×1.25, placed bound × 0.7 | ×1.125, placed bound × 0.75 |
|---|---|---|---|---|---|---|---|
| Tiger 1280 `bench` | 8.8 | 0.51 | 0.51 | 0.51 | 0.51 | 0.51 | 0.51 |
| Tiger 1280 `bench-second` | 17.2 | 0.66 | 0.66 | 0.66 | 0.66 | 0.46 | 0.50 |
| Tiger 1280 crossing | 34.2 | 1.07 | 1.07 | 1.07 | 1.07 | 0.76 | 0.81 |
| Tiger 2048 `bench` | 18.0 | 0.70 | 0.70 | 0.70 | 0.70 | 0.70 | 0.70 |
| Tiger 2048 `bench-second` | 34.7 | 1.14 | 1.14 | 1.14 | 1.14 | 0.81 | 0.86 |
| **Tiger 2048 crossing** | 68.3 | **2.74** | **2.06** | **1.71** | **1.52** | 1.23 | 1.18 |
| **Paris 1280 `bench`** | 146.8 | **1.39** | 1.23 | 1.02 | 0.95 | 1.02 | 0.95 |
| Paris 1280 `bench-second` | 281.0 | 0.78 | 0.71 | 0.64 | 0.63 | 0.45 | 0.47 |
| Paris 1280 crossing | 281.0 | 0.79 | 1.06 | 0.74 | 0.74 | 0.52 | 0.56 |
| Paris 2048 `bench` | 289.4 | 0.99 | 0.82 | 0.74 | 0.70 | 0.74 | 0.70 |
| Paris 2048 `bench-second` | 557.8 | 0.87 | 0.71 | 0.80 | 0.65 | 0.57 | 0.54 |
| Paris 2048 crossing | 555.7 | 0.89 | 1.07 | 0.97 | 0.82 | 0.69 | 0.62 |

Capacity over the present pool's, [C]. "No spare" is the least any
growth rule can reach with today's bounds: the most that is live and
asked for at once. The last two columns assume every placed shape's
bound falls by that factor, which is not known (below). A smaller factor
is not always better on a row (Paris 2048 `bench-second`: 0.71 at 1.5,
0.80 at 1.25): where the steps land decides.

**What the growth factor costs** [C, the whole logged run of 37 to 266
frames a row; every replacement falls in a row's first 8 frames under
each rule of the table]:

| Row | Replacements, ×2 to ×1.25 | MB copied | Old and new buffers at once, MB |
|---|---|---|---|
| Six Tiger rows | 2 or 3, unchanged | 2 to 113, unchanged | 281 to 211 on 2048's crossing |
| Paris 1280 `bench` | 3 to 4 | 120 to 241 | 305 to 271 |
| Paris 1280 `bench-second` | 5 to 6 | 270 to 413 | 331 to 322 |
| Paris 1280 crossing | 5 to 6 | 324 to 445 | 442 to 369 |
| Paris 2048 `bench` | 6, unchanged | 496, unchanged | 567 to 386 |
| Paris 2048 `bench-second` | 5 to 8 | 400 to 1,185 | 729 to 804 |
| Paris 2048 crossing | 6 to 9 | 719 to 1,449 | 983 to 973 |

- A copy's time was never measured. At the memory rate
  `spinext-per-tile-slots.md` inferred (about 240 GB/s of traffic),
  1,449 MB is some 12 ms over nine frames [I, unmeasured rate].
- Content that grows a little each frame (typing, scrolling: step pt0c,
  never run) pays more: over a doubling of content the copies sum to
  about 1 time the content at ×2, 4 times at ×1.25, 8 times at ×1.125
  [C, a geometric sum]. That is the reason not to go below 1.25 without
  a measurement.

**Tiger 2048 `crossing-back-in`** [C, items and the log]:

- View A is one chain: 140,456 slot words, 74,517 blocks reserved,
  16,122 used. View B is two: 1,136,544 words, 310,232 blocks reserved,
  38,130 used. Reserved over used: 4.6 and 8.1; together 7.1.
- At the frame that holds both: 5.1 MB of words and 98.5 MB of blocks
  reserved, 103.6 MB, against a present pool of 68.3 MB whose 1.25 is
  85.4 MB. What is in use is 19.0 MB.
- So the blocks reserved must fall to 313,640 with no spare (a factor of
  0.815) or to 0.715 of today's when growth is 1.25, because the pool
  then lands at 1.25 times the first two chains [C].
- Its shapes are placed by the GPU, so the bound is `flat_blocks`: the
  outline's whole length, before trimming, at 4 blocks for each 16
  pixels.

**A tighter bound for placed shapes.** The present text argues that a
piece of outline shorter than 16 pixels touches at most 4 tiles, so 4 a
piece. Consecutive pieces share the tile where they join, so each piece
after the first adds at most 3: 3·⌊L/16 px⌋ + 4 a subpath [I, the same
argument one step further; to be proved and tested as the present bound
is, by `the_flat_bound_holds_the_tiles_passed` and by the kernels' own
test of the bound, which names a shape that passes it]. That is a factor
of 0.75 on the length term only; the term of 4 a subpath and a box that
is already the smaller stay. A factor near 0.5 (2 for each 16 pixels)
looks true for long outlines and is **not proved here**.

- If the Tiger row's bounds are all length terms: 1.31 at growth 1.25,
  1.18 at growth 1.125, 1.16 with no spare [C]. If they are mostly
  boxes or subpath terms: no change. Which, is not known.
- The count that says: for each placed shape, its box's slots, its
  length term, its subpath term and the blocks it used. No GPU kernel
  changes; the items come from a one-sample run.

**Giving back a chain's unused blocks** once its totals are read
(`spinext-per-tile-slots.md`, section 5, "cheapest repair"). Replayed,
with each chain's use taken as its view's use in proportion to its
reservation (the log has no use a chain) [C, with that assumption]:

- The least the Tiger row can reach is 1.30: view A's use plus view B's
  bound, 88.7 MB. Still over.
- The returned ends are holes too small for the next chain's bound, so
  the pool is replaced in steady frames: on five of the six Tiger rows
  at any factor (29 to 258 times over the logged frames), and on all
  twelve with no spare (4.2 to 12.7 GB copied on the Paris rows, where
  today's rule copies nothing after the first frames). With growth 2 it
  also raises Paris 1280's crossing from 0.79 to 1.56.
- It would need a pool that places chains so the holes join, which is a
  design, not a repair.

Other ways, each larger than a constant: reserve exactly, by reading a
chain's block total between its records and its coverage dispatches (a
wait in a frame that has no window to hide it); or read prediction 6
against bytes in use, where every row is far under (Tiger 2048's
crossing: 14.3 MB in use against the pool's 68.3 MB of capacity).

## 3. Pans that make the guard rectangle again

What the harness does (`demo/frame.rs`, `demo/view.rs`) [C]. G holds
while every edge of the surface is more than one pixel inside it. A
shape that crosses G's edge gets a trimmed raster whose key holds its
offset from G's centre, so when G is made again every such key misses
and the shape is made again, although its old raster still covers the
surface at that moment. An untrimmed raster's key does not name G.

The `remake` blocks pan by half a surface in both axes between two
views; every timed frame makes G again (step pt0p's smoke tables, one
run a side of 31 samples) [C for counts, S for times]:

| | Paris 1280 | Paris 2048 | Tiger 1280 | Tiger 2048 |
|---|---|---|---|---|
| Shapes made again, trimmed path | 438 and 437 of 50,620 | 412 and 411 | 3 of 182 | 3 |
| Their segments | 93,373 | 97,887 | 4,014 | 6,241 |
| Slots made again, of the frame's | 96,223 of 351,349 (27%) | 419,234 of 988,023 (42%) | 3,562 of 23,419 | not read |
| Shapes made again, present path | 1 and 0 (49 segments) | 1 and 0 | 0 | 0 |
| `frame_cpu`, shapes prepared by the CPU, present to trimmed, ms | 13.25 to 18.55 | 13.76 to 15.93 | 0.07 to 0.13 | 0.11 to 0.23 |
| `frame_cpu`, shapes placed by the GPU | 12.66 to 12.42 | 13.21 to 13.47 | | |
| GPU time of the early buffers, placed | 0 to 0.59 | 0 to 1.66 | | |

- Making G again costs the present path 11.7 and 12.3 ms of
  `prepare_wall` on Paris, against 0.2 and 0.4 on a pan inside G [S]:
  the harness walks every shape. So such a frame is slow on both paths;
  trimming adds to it where the CPU prepares the shapes.
- **One figure is not explained:** on Paris 1280 `remake` (prepared) the
  trimmed side's GPU time for the frame reads 36 ms, quartiles 13 and
  87, where the placed form of the same frame reads 2.8 [S]. It may be
  the smoke run's machine; it must be read again before it is believed
  or dismissed.
- `frame_wall` in these smoke tables moves in steps of 8 ms on several
  rows and is not used here.
- No judged comparison of these blocks exists.

Ways to trim without it:

| | Way | Lines | Made again when G is | Slots kept beyond today's trimming | Risk |
|---|---|---|---|---|---|
| a | **Trim only a shape whose box holds more tiles than G** (16,000 at 1280 × 800, 65,536 at 2048 × 2048) (pick) | about 10, harness | at most 14 of 438 on Paris 1280 and 21 of 412 at 2048, since the shapes that cross hold 232,274 and 1,405,160 slots in all [C] | not known: up to all 136,051 and 985,926 outside G at the home views, and an unknown share of the 9.6 million on Paris 2048's crossing | the crossing rows' gain may shrink |
| b | Keep a trimmed raster while the surface is inside the rectangle it was cut to, and make the shapes near that edge again a few a frame before the surface reaches it | 60 to 100, harness, with its tests | the shapes on the leading edge only, spread over frames | none | more state; a quick reversal still meets a burst |
| c | G longer ahead of the pan, shorter behind | about 30 | all that cross, at most half as often for the same area | none | needs the pan's direction; a reversal makes G at once |
| d | Trim to a rectangle half a surface larger than G each way | about 5 | all that cross, at every second G along one direction | up to 2.25 times the trimmed slots for large shapes | pays slots on every zoom frame |

- (a) keeps the property trimming gives: no shape holds more slots than
  G has tiles. What it gives up is the sum over many shapes of middling
  size that lie mostly outside G.
- The count that decides (a): for the 12 zoom rows and the pan rows,
  the slots of shapes whose box is larger than G, inside G and outside
  it, and how many they are. From the boxes, on the CPU, as the items
  `slots_of_frame` and `slots_in_guard` are made now.
- If the count says the crossing rows' slots sit in shapes smaller than
  G, (a) gives the losses of 03:17 back, and (b) is the way.
- Form F1 of `spinext-per-tile-slots.md` (a slot costing a third or
  less) would make trimming matter less on every row; it rewrites
  kernels and is a larger step than any of these.

## 4. One step's worth of work

No kernel changes, so no kernel-safety procedure.

| Part | Lines [I] | GPU time [I] |
|---|---|---|
| The owner reads the GPU's frequency beside 30 s of each side of Paris 2048 `bench` (as root; from memory, unchecked: `powermetrics` with its GPU sampler prints the share of time at each frequency) | 0 | 2 min, any time the machine is quiet |
| Pool growth 2 to 1.25 (`make_room`) and its comment | 2 | |
| Placed bound 4 to 3 for each 16 pixels, with its proof in the comment and its unit test | about 10 | |
| Items: a placed shape's box, length term, subpath term and blocks used, summed by which is least; slots and number of shapes larger than G | about 40 | |
| A switch: trim only shapes larger than G | about 10 | |
| The checks the trimmed build passed (12 zoom scenes, 5 pan frames, the fast tier) | | about 5 min |
| One-sample runs of the zoom and pan blocks for the counts | | 2 min |
| Judged: the two comparisons of 10:22 again with the switch on (present against rule I; today's rule against rule I) | | 42 min |
| Judged: the pan blocks, present against rule I trimmed with the switch (a trial of 4 runs took 76 s) | | about 15 min |

About 65 lines and 65 minutes. If the owner wants the rule's line
judged on `frame_wall` at an equal clock: the filler of 1(a)(ii), about
25 lines and 21 minutes more.

What each result would change in the decision:

- **The frequency is lower under rule I.** The one line that ends the
  rule was met by the machine. The rule then stands on the three rows it
  was asked to gain on (0.868, 0.974, 0.886 [M]) and on memory. **It is
  the same.** The 4% is unexplained, and by design/023's own text the
  rule ends at its second reading above 1.02; per-tile's lines are then
  read under today's rule, where it loses Paris `bench-second`.
- **Memory, all twelve under 1.25.** Prediction 6 holds; with the first
  result the rule can be requested. **Tiger 2048's crossing still
  over** (likely at growth 1.25 even with the new bound: 1.31 at best):
  the owner chooses between a smaller growth factor with its copies,
  the prediction read on that row as an exception (4 to 32 MB over its
  line of 85.4 MB), and a designed exact reservation.
- **Pans, the switch keeps the crossing rows at or under 1.03 and the
  remake rows level with the present path.** Trimming costs pans
  nothing, and per-tile's pan case is what it was. **The crossing rows
  go back above 1.03.** Trimming and long pans are then a real trade,
  and (b) of section 3 is the next step, or form F1.

## What assumes Metal or an Apple GPU (D-103)

- Section 1 is about this machine's GPU clock. Another GPU's governor
  may step sooner, later or not at all; phone GPUs are generally thought
  to scale their clock more readily (from memory, unchecked), so the
  same trap may be wider on Android.
- Section 2 assumes one buffer of any size and a cheap copy on the GPU
  in unified memory. Under a 128 MiB limit on a binding (design/023,
  Q6) the pool is pages, and growth by replacement changes form.
- Section 3 assumes nothing of the GPU.

## Not known

- The GPU's frequency on either side: the tables say it cannot be read
  without root. Everything in section 1 beyond the rows is inference.
- Why the probe before the Paris 2048 `bench` block reads 0.850 ms under
  rule I and 0.261 under today's rule in both nights' runs.
- Whether a paced frame, or a product's, shows the effect of section 1.
- Each placed shape's bound and use; so whether any bound reaches the
  Tiger row. Whether 2 blocks for each 16 pixels is a true bound.
- A pool copy's time. Replacements under content that grows slowly.
- Each chain's own use: the replay of returned blocks splits a view's
  use in proportion.
- The sizes of the shapes that hold the crossing rows' slots; so what
  section 3's pick keeps.
- Any judged time of a frame that makes G again; the 36 ms above.
- Everything on another GPU.
