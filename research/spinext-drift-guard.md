# Spinext: the drift guard when a build moves the GPU's clock

## Charter

Brief: `spinext/steps/drift.md`. design/009 (D-45) does not judge a block's rows when a
calibration probe beside the block differs between two builds; it reads that as the machine
having changed. Twice the build itself seems to have moved the GPU probe. Five questions: how
often that happens, what the probe measures, what rule would tell the two apart, what each rule
costs and gets wrong on the data we have, and what must stay. Reading only (a timing run held the
machine): the 76 committed `compare.tsv` under `spinext/reports/data/`, the per-sample files on
this machine under `target/timing-data/` (their sizes equal the ones the committed tables record,
all 148), the harness's code, `spinext/reports/gpu-levels.md`, and the two studies the brief
names. Left out: `ahead0` (spoiled) and the sets being written. Nothing was run but sums.
Marks: **[M]** measured, in the file named; **[S]** summed here; **[R]** read in the code;
**[G]** a guess. design/009 is approved; nothing here changes it. 2026-12-23.

## For a reader who does not know the code

A comparison times the same blocks (a scene and a kind of frame, 31 frames back to back) with
two builds, 16 runs each, alternated A B B A. Before and after every block the harness runs two
fixed jobs, the probes: a CPU loop (about 94 µs) and one GPU kernel (256 µs at the GPU's top
clock). The GPU has six clock frequencies and picks one from how busy it has been; the probe
reads 256, 342, 427, 512, 682 or 850 µs accordingly [M, `gpu-levels.md`]. Each probe gives three
rows: the CPU loop, the GPU kernel's GPU time, and the wall time of both. If any of the six rows
differs between the builds by the rule used for results (95% interval excludes 1, ratio outside
0.98 to 1.02), every row of the block gets the verdict `drift` and is not judged.

**Findings in five lines.**
1. 297 of 1,796 back-to-back blocks are `drift` [S]. In 108 a GPU probe moved with the CPU
   loop still; that never happens between identical builds (0 of 90 blocks) and repeats the same
   way in 22 of 32 repeats. The other 189 are wall-probe-only (140) and CPU-loop (49) cases, which
   occur between identical builds as often as between different ones.
2. The GPU probe reads the clock level left by what ran just before it. Runs as a whole (the
   machine) explain 2 to 3% of its variation; within a level it holds to about 1%.
3. Splitting the runs in halves, or repeating, does not tell a build's move from chance. A
   settling load would quiet the probe but is unmeasured. Only an equal-clock run answers
   whether GPU work changed.
4. **Pick: judge by parts.** When only GPU-side probes move, keep the GPU rows withheld, judge
   CPU-time rows as they are, and judge a whole-frame row only if its interval, widened by
   everything the frame's GPU time changed by, still clears 0.98 to 1.02. No run time.
5. On our data the pick establishes 89 `frame_cpu` and 41 `frame_wall` rows in 243 blocks, 51 of
   them "slower" and hidden today; none is reversed in a repeat; 202 `frame_wall` rows stay
   withheld. Its safety against a machine-made GPU move is untested: we have no such block.

## How things were counted (fixed before counting)

- **Unit:** one block of one committed `compare.tsv` with 16 or more runs a side (65 of 76
  files; below 16 the guard cannot act). Paced blocks (8) are left out: never judged.
- **A probe row trips** when it meets the rule above, recomputed from `ratio`, `ci_lo`, `ci_hi`.
  It agrees with the files' `drift` verdicts in every back-to-back block [S].
- **Class of a drift block**, the first that applies: *CPU* (a CPU-loop row trips), *GPU* (a
  GPU-time row trips), *wall only*.
- **Identical builds (A/A):** both sides the same binary, parameters and flags, 16 runs: 7 sets,
  90 blocks, 3 of the sets committed (29 blocks), 4 only on this machine.
- **Repeat:** two committed files of the same two commits and parameters sharing a block: 12
  groups, 131 shared blocks. Each drift block is looked up in the other file, both ways. For a
  tripped row: *same* (trips again, same direction), *leans* (ratio outside the band on the
  same side, not established), *no*.
- **Halves:** from the per-sample files, the ratio of medians over runs 1 to 8 and 9 to 16.
- Verdicts under a candidate rule are checked only on `frame_wall` and `frame_cpu`, the rows
  designs set limits on; "confirmed" means the repeat establishes the same direction.

## 1. How often drift comes with a GPU probe that repeats

| Class [S] | Different builds, 1,767 blocks | Identical builds, 90 blocks |
|---|---|---|
| no probe trips | 1,474 | 80 |
| wall only | 136 (7.7%) | 6 (6.7%) |
| GPU, CPU loop still | 108 (6.1%) | 0 |
| CPU loop | 49 (2.8%) | 4 (4.4%; one with a GPU row too) |

Rows tripping, all 297 blocks: before-wall 173, after-wall 93, before-GPU 83, after-GPU 68,
after-CPU 36, before-CPU 16 [S].

| In a repeat, the tripped probe [S] | same | leans | no | events |
|---|---|---|---|---|
| GPU class | 16 | 6 | 10 | 32 |
| wall only | 6 | 2 | 11 | 19 |
| CPU class | 2 | 5 | 3 | 10 |

- **The GPU probe's move is the build's, most of the time.** It does not occur alone between
  identical builds, it repeats in 22 of 32 events, and it follows the frame: where the after-GPU
  probe trips and `frame_cpu` also changed, the probe is faster beside the build with the
  shorter CPU time in 20 of 23 blocks [S], as `gpu-levels.md` explains (less CPU between GPU
  jobs, a busier GPU, a higher clock). In 24 more the probe is slower with `frame_cpu`
  unchanged: the per-tile kind (less GPU work, lower clock), or chance; not separated.
- **Wall-only and CPU-loop trips look like chance**: the same rate with identical builds, and
  they repeat in 8 of 19 and 7 of 10, mostly as a lean.
- **Against a clean reading:** 26 of the 32 GPU events come from one pair of files
  (`019-bench`, `f4-straddle`). Two GPU moves reversed in the repeat (`q5-bench` deep-zoom
  1.99 then 0.88; `sl3-bench` `out-cold` 0.75 then 1.32). 0 of 90 against 6.1% is about 1
  chance in 300 [S], not proof.
- **The case in the brief.** `out-seen`, first run: before-GPU 434 to 259 µs trips (0.596), with
  before-wall 0.860. Repeat: before-GPU 513 to 428 (0.833, interval 0.47 to 1.19) only leans;
  the rows that trip are before-wall (0.860 again) and after-GPU (0.836) [M, both tables].
  `spinext/reports/shared-levels.md` names the before-GPU row for both runs.

## 2. What the probe measures

- **Where it sits [R, `workloads/host.rs`]:** "before" runs after the block's set-up and check
  frames and before its warm-up; "after" runs right after the last timed frame. One reading each
  a run. So "before" follows the set-up the build under test just did, and "after" the block.
- **The machine's part is small.** Variation of the GPU probe's logarithm over block and run,
  all files pooled [S]: the block 59% (before) and 54% (after); the run as a whole, which is
  what a slow machine would move, 1.8% and 3.0%; the rest, 39% and 43%, is one block in one
  run landing on another level. For the CPU loop the run explains 6.0% and 4.1%.
- **Levels [S, 115,584 readings]:** after a block 85% are at the top clock, 3% at the lowest;
  before a block 51% at the top, 12%, 15%, 5%, 2% at the next four, 11% at the lowest, 4%
  between levels. Within a level a reading is 0.993 to 1.013 of the level (10th to 90th
  percentile).
- **Nothing in a week of data moved the levels themselves [S]:** over 176 data sets, mains and
  battery, the top-level reading is 254.8 to 258.9 µs and the CPU loop's median 93.2 to 98.9 µs.
- So **[G]** the GPU probe reads the clock's history, and the "slow state" of design/009 (rows
  at 1.3 to 3.3 times) spans what the six levels span (1.33 to 3.33). A truly slow machine's
  mark on the probe is not in our data.

## 3 and 4. The rules, on our data

| Rule | What the data says | Cost |
|---|---|---|
| **a. Probe after a fixed settling load** | Not testable here. Where the block is itself such a load (both builds' after-probe at the top: 1,478 blocks), the after-GPU row never trips [S]: a settled probe would not react to builds. It would also stop showing the clock the frames met, the evidence both named studies used, and whether it would show a real slow machine is unknown (section 2, last line). A 35 ms burst reaches the top from the bottom in 22% of trials [M, `gpu-levels.md`], so the load must be longer | Run time: at a guessed 0.25 s a probe, 13 minutes on a comparison of 48 blocks [G]. A new measurement on a quiet machine first |
| **b. Builds alternated; a move must hold in both halves** | Builds already alternate [design/009]. Of tripped rows, both halves agree in 135 of 150 (GPU), 235 of 263 (wall), 35 of 50 (CPU loop), and in all 4 wall trips between identical builds [S]: chance passes the test as well as a build does | None; no use |
| **c. Judge by parts** (the pick, below) | Tables below | No run time; code in `compare` and a list of which rows are CPU time, wall time or GPU time [G: under 100 lines with tests] |
| **d. Equal clock** | The only rule that answers "did the GPU's work change", and the only one that sees a frame whose clock changed while the probes stood still (`in-cold`, `research/spinext-shared-levels-gpu.md`). By arithmetic it worked twice by hand (levels equal to 1% in `in-cold`; 0.79 for the cheaper rule in the per-tile study); the early work's modes do not separate cleanly, so not as a general rule [S there]. By a filler load on both sides: untried | Filler: about 25 lines and 21 minutes a judged comparison [the per-tile study's estimate]; it changes what a row means, so the owner's call |

**The pick, stated.** Unchanged when a CPU-loop row trips: the whole block is withheld. When
only GPU-time or wall probe rows trip: (1) GPU-time rows stay `drift`; (2) rows of thread CPU
time are judged by the ordinary rule; (3) a wall row is judged with its interval widened on
both sides by D over the row's median, D being the absolute change of the block's GPU time per
frame (`gpu_frame`, else `gpu_cb_plain`, else `gpu_cb`), and is established only if the widened
interval lies wholly outside 0.98 to 1.02; otherwise it stays `drift`. A slower GPU can delay a
frame by no more than the GPU's own added time, so (3) charges the whole GPU change to the
clock [G for the bound; medians do not add exactly]. No constant is new.

| The pick on the 243 GPU-class and wall-only blocks with frame rows [S] | `frame_cpu` | `frame_wall` |
|---|---|---|
| established faster | 47 | 32 |
| established slower | 42 | 9 |
| not established / stays `drift` | 154 | 202 (90 of them established by the plain rule) |

Corrected 2026-12-24 [S]: in `019-bench`, `f4-straddle` and `f0-bench` only one build had
`gpu_frame`, so the `frame_wall` counts above used a GPU row that leaves out the flushes. Under
the corrected rule those blocks' wall rows are withheld, which gives `frame_wall` 32 faster, 4
slower and 207 withheld (95 of them established by the plain rule). The five rows that change
are all `f0-bench`'s, slower; finding 5's 41 and 51 become 36 and 46, and no verdict called
confirmed below changes.

What the 243 leaves out [S]: a count over every committed table gives 250 such blocks, all 7 more
of them withheld on `frame_wall` and not established on `frame_cpu`. Four are `p35-frame`'s, two
sides of one build, counted in the table below instead; three are `j7-direct-2`'s, a table
committed together with this study and not among its 76.

| Checked against [S] | Result |
|---|---|
| Identical builds, 6 wall-only blocks | 0 of 4 `frame_cpu` rows established; their 4 `frame_wall` rows have no GPU row and stay withheld. No GPU-class block exists to test |
| Identical builds, what the guard is worth | rows the plain rule would establish: 1 of 340 in untripped blocks, 0 of 36 in wall-only, 3 of 22 in CPU-loop blocks. The CPU-loop guard earns its keep; the wall probe is not shown to |
| Repeats, `frame_wall` (GPU class) | established 3 times, confirmed 3 (2 of them by a repeat itself read under the pick); 7 stay withheld that the repeat establishes |
| Repeats, `frame_cpu` (GPU class) | established 9 times with a judged repeat: confirmed 6, not established 3, reversed 0. Untripped blocks: 22 of 36 confirmed, 36 of 43 for `frame_wall` |
| Repeats, wall only, plain rule | 8 of 11 confirmed, 2 unjudged, 1 "slower" not repeated (`rl5b-bench` tiger rotate, 1.024 then 0.997) |
| `out-seen` | 0.593 widened by 0.009, and 0.578 by 0.033: both clear. `out-cold`'s first run, 0.816 by 0.031, agrees with its judged repeat, 0.817 |

**False alarms and misses, in the guard's own terms** (a false alarm: rows withheld though the
machine did not change; a miss: a row judged although it did).

| Rule | False alarms on our data | Misses on our data |
|---|---|---|
| today | up to 244 blocks (GPU class and wall only): 1,852 rows withheld, 832 of them established by the plain rule; 51 slower frame rows the pick would establish are hidden [S] | none known |
| a | not known | not known |
| b | 43 of 413 GPU and wall rows fail the halves test; the rest pass as "the build's" | chance passes too: all 4 A/A trips |
| c | 202 `frame_wall` rows and every GPU row of those blocks still withheld | none found: 0 wrong of 4 A/A rows, 0 reversed of 12 repeats. Untested where it matters (below) |
| d | none in principle | none in principle; changes the metric |

**Cases that speak against the pick.**
- No comparison of identical builds has a GPU probe moving alone, so the pick has never met the
  thing it must not let through. D-45's founding case (GPU rows at 0.35 to 0.61, probes at 0.62,
  identical builds) keeps its GPU rows withheld under the pick; its CPU rows were not looked up.
- CPU time can move with the clock state. `sp1`, typing step 29: `frame_cpu` 3.09 beside a GPU
  probe at 3.30, the CPU loop leaning (1.32, 1.73) without tripping. The pick gives "not
  established" (the interval includes 1), and the 32-run repeat trips the CPU loop and
  withholds it; a tighter interval at 16 runs would have been a miss.
- `frame_cpu` verdicts from drift blocks repeat no better than ordinary ones (6 of 9 against 22
  of 36): D-66's "a slower verdict must repeat" stays necessary.
- It gives little on the row designs usually limit: 202 of 243 `frame_wall` rows stay withheld.
  `out-seen` clears only because nine tenths of that frame is CPU time.
- It does nothing for `in-cold`: probes still, frames at another clock, a row "established".
- The rule was written after seeing `out-seen`: no tuned constant, but not fixed beforehand.

## 5. What must stay

- No recorded verdict changes. `out-seen` is `drift` in `sl3-bench` and `sl3-bench-2`, and the
  third timing the design asks for is run and read under today's rule.
- A new rule counts only for comparisons started after the owner approves it, and its constants
  are in the table's header, as today's are.
- Suggested: for a stated number of comparisons the new verdict is printed beside `drift` and
  decides nothing; the owner reads how often the two would have differed, then decides.
- A CPU-loop trip withholds everything; D-66 stands; an equal-clock row is a second figure (D-44).

## Question for the owner

When only the GPU's probe moves between two builds, may a comparison still judge what the GPU's
clock cannot have caused: CPU time as it is, and whole-frame time only when the change is larger
than everything the GPU's time changed by? It would apply from the next comparison on, shown
beside `drift` for a while first, with `out-seen` left as recorded. Or do such blocks stay
unjudged until a run that holds the GPU's clock equal on both sides (rule d), which costs about
21 minutes each and a decision on what that figure means?

## Not known

- What a truly slow machine does to either probe; no data set shows one.
- How long a settling load must be, and whether a settled probe sees heat or a shared GPU.
- Whether thread CPU time is free of the GPU's clock in every block (`sp1` says not always).
