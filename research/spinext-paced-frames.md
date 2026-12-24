# Why a paced frame takes about twice as long

## Findings (2026-12-23)

Reading only; nothing was run. **[M]** measured (committed tables, or
raw ones under `target/timing-data/`), **[R]** read in this repository,
**[C]** cited, **[I]** inferred, **[U]** from memory, unchecked.

### Summary

- **Two separate causes, both the system's power management.** The GPU
  runs at a lower clock (55 to 60% of the extra time), and the frame's
  thread runs on an efficiency core (about 40%). Wake-up after the GPU
  finishes is 2% [M for the shares, I for the clock].
- **The GPU half** follows the GPU probe at the cadence: the lighter the
  frame, the lower the clock. Interval and idle time do not matter [M].
- **The CPU half**: 92 to 96% of paced frames start on an efficiency
  core, against none back to back; CPU time is 5.8 to 7.1 times [M].
  D-35 asks that this never happen; the paced rows do not meet it.
  **The cause is the sleep before the frame** [M, second test]: when the
  thread spins up to the slot, no frame starts on an efficiency core and
  CPU time is as back to back (1.02 to 1.05).
- macOS documents no way to ask for a GPU clock and none that fixes the
  core type; Android documents both kinds of hint [C].
- No decision is shown wrong. Trades of CPU time against GPU time on
  light frames are the class that could turn [I].

### 1. Where the time goes

All 22 paced blocks of `data/app-game` against their back-to-back
blocks, side A, 8 runs, thread profile v1 (user-interactive quality of
service only, command line) [M]:

| Row | Paced over back to back |
|---|---|
| `frame_wall` | 1.60 to 2.89 |
| `gpu_frame` | 1.35 to 2.69 |
| `frame_cpu` | 5.76 to 7.05 |
| `prepare_wall` | 5.9 to 7.3 |
| CPU probe at the cadence | 3.1 (289 to 290 µs against 93 to 96), every block |

Meadow, per frame, from the samples (1,928 paced frames a block) [M]:

| ms, median | 1920 x 1080 b2b | at 8.33 ms | 3840 x 2160 b2b | at 16.7 ms |
|---|---|---|---|---|
| frame start to GPU start | 0.34 | 1.89 | 0.45 | 2.65 |
| GPU | 2.10 | 4.37 | 6.20 | 9.40 |
| GPU end to return | 0.13 | 0.23 | 0.16 | 0.27 |

- **Core.** Paced frames that started on a performance core (91 to 134
  of 1,928) took 0.47 to 0.53 ms of CPU at 1920 x 1080 against 1.31 to
  1.40 on an efficiency core and 0.21 back to back; their GPU time was no
  shorter (4.16 to 4.98 ms) [M]. So the core type is 2.5 to 3 times,
  and 2.3 to 2.5 times remains on a performance core (its clock or cold
  caches, not separable here) [I].
- **Size.** GPU ratio 1.85 to 2.69 at 1920 x 1080, 1.35 to 1.68 at
  3840 x 2160 [M]. The cadence probe's median level, by gpu-levels.md's
  table of six clocks: 389 MHz on the lightest scene at 120 Hz (86 of 106
  probes; ratio 2.66 to 2.69), 486 or 648 on most 1920 x 1080 blocks
  (ratio about 2), 648 or 778 at 3840 x 2160 [M]. The probes' mix of
  levels predicts 2.49 and 1.70 for the meadow's two sizes; the frames
  show 2.05 and 1.59 [I].
- **Interval.** No steady difference between 8.33 and 16.7 ms (meadow
  2.05 and 2.06 on the GPU). At 3840 x 2160 the "8.33 ms" block ran at
  a median period of 17.0 ms: it is a 60 Hz row [M].
- **Idle before the frame.** Within a block, GPU time does not rise with
  the GPU's idle before it (meadow at 16.7 ms: 4.76 ms after 9.3 ms
  idle, 4.09 after 15.7) [M]. The level is a state of the block.
- **The only other paced tables.** `data/rs1` (1280 x 800, 120 Hz):
  wall 2.55 to 3.02, GPU 2.32 to 2.78 with the probe at 389 MHz, CPU
  2.63 to 3.96 with 32 to 53% of starts on an efficiency core.
  `data/f4-bench-paced` (Paris, 53 ms of CPU a frame): no such start,
  probe at 972 MHz [M]. Heavy CPU frames keep their core [I].

### 2. Causes

| Cause | For | Against | Test under ten minutes, rule fixed first |
|---|---|---|---|
| GPU clock after idling | probe levels match six clocks and order the ratios [M] | frames slow less than the probe predicts | scratch: fill the gaps with probe dispatches; confirmed if the cadence probe reads under 270 µs in 80% and `gpu_frame` is within 1.15 of b2b |
| Efficiency core | start shares and the P-core subset above [M] | none | `--profile v2` against v1, below |
| Low CPU clock | P-core starts still 2.3 to 2.5 times [M] | mixed with caches | `--busy-loop` at a high fraction: clock if `frame_cpu` on P-core starts falls under 1.3 of b2b |
| Cold caches | same residue | CPU probe (no memory) is already 3.1 times [M] | scratch: b2b with an 8 MB walk between frames; not caches if `frame_cpu` rises under 1.3 times |
| Wake-up latency | start to GPU start exceeds CPU time by 0.6 ms against 0.13 [M] | return after the GPU is 2% [M] | a trace: latency if GPU start trails the commit by over 0.3 ms |
| Harness pacing | sleeps end 2.3 ms late (gpu-levels.md) [R] | the timed span starts after the sleep; a display-paced window read the same GPU level (one run) [R] | spin to the slot: harness if E-core starts fall under 5% |

**First test:** the meadow's two paced blocks under `--profile v1` and
`--profile v2` (time-constraint policy and workgroup interval, built for
design/009's experiment, whose 20-run form has no committed result [R]),
4 runs each, alternated. Rule: v2 answers the CPU half if starts on an
efficiency core are at most 5% and `frame_cpu` at most 3 times b2b. The
one earlier look had Glyph at 97% under v2 and Paragraph at 0 [R], so
the outcome is open.

**Outcome (2026-12-23, 15:10 to 15:16; `data/paced-profile`): v2 does not
answer it.** The policy was set and the workgroup joined, without interval
errors, in every run. Side by side, 4 runs each:

| Meadow, paced | Starts on an efficiency core: v1 | v2 | `frame_cpu` over back to back: v1 | v2 |
|---|---|---|---|---|
| 1080p, 16.7 ms | 88% | 100% | 6.4 | 6.7 |
| 1080p, 8.33 ms | 90% | 78% | 5.9 | 6.2 |
| 4K, 16.7 ms | 97% | 94% | 6.2 | 5.9 |
| 4K, 8.33 ms | 91% | 96% | 5.9 | 5.0 |

The rule asked for at most 5% and 3. Frame times did not differ steadily
either (0.96 to 1.03). So paced rows stay under v1, and nothing found
there keeps a paced frame's thread on a performance core.

**Second test (2026-12-24, 02:36 to 02:40; `data/paced2-spin`,
`data/paced2-rr`, branch `probe-paced`): sleeping is the cause.** The meadow
at 1080p, 4 runs a side; *spin* loops on the clock up to the slot instead of
sleeping, *rr* gives the thread a fixed priority (`runs.tsv` holds what the system
answered). The rule, fixed before:
at most 5% of starts on an efficiency core and `frame_cpu` at most 3 times
back to back.

| Meadow 1080p | Starts on an efficiency core | `frame_cpu` over back to back | `gpu_frame` over back to back | `frame_wall` |
|---|---|---|---|---|
| sleep, 16.7 ms | 90% | 5.8 | 2.0 | 6.2 ms |
| **spin, 16.7 ms** | **0%** | **1.05** | 1.6 | 4.3 ms |
| sleep, 8.33 ms | 90% | 5.7 | 2.3 | 6.8 ms |
| **spin, 8.33 ms** | **0%** | **1.02** | 1.05 | 3.1 ms |
| fixed priority, 16.7 ms | 93% | 5.8 | 2.2 | 6.5 ms |
| fixed priority, 8.33 ms | 97% | 5.6 | 2.8 | 7.5 ms |

*Spin* meets the rule and *rr* does not. A thread that sleeps until its slot
wakes on a slow core; a fixed priority does not change that. The GPU runs
near its full speed too at 120 Hz while a CPU core is kept busy [M]; why, is
not known here. At 120 Hz the sleeping runs missed 34 to 72 slots a run and
the spinning ones none. Spinning burns a whole core, so it is no proposal.
Not tried: sleeping most of the way and spinning only the last part.

### 3. What a program could do

- **Quality of service** is already set. It "influences" placement and
  nothing more [C1]; higher classes "typically" cost more energy [C2].
- **A fixed priority for the render thread** (`SCHED_RR`): Apple's talk
  recommends it only for "consistent, periodic, and high-priority work",
  says priority "hints" at the core type, and that a raw priority opts a
  thread out of quality of service for good [C3]. Tried: no help, 93 and
  97% of starts still on an efficiency core [M].
- **Not sleeping before the frame** works and costs a whole core [M]. What
  a program could afford, sleeping most of the way and staying awake for
  the last part, is the next test (`spinext/steps/paced3.md`).
- **Time-constraint policy and workgroup interval**: the interval is
  documented for audio only (design/009) [R].
- **Game Mode** gives a full-screen game "more CPU time"; nothing is
  said of the GPU [C4]. It does not fit a compositor [I].
- **The GPU clock** has no documented request on macOS (design/009) [R].
  Keeping the CPU or GPU busy in the gaps would raise it, at the price
  Apple names for spinning: "wasting energy and producing unnecessary
  heat" [C3], [C1].
- **Starting GPU work early** keeps its gain when paced (0.886 and 0.839
  on Paris, flush-overlap.md) [R]; the time before the GPU starts is 40%
  of the gap, so it is worth more there [I].
- **Less CPU work on the frame's thread**: paced, CPU work grows about
  6 times and GPU work about 2 [M].

### 4. What it means for our judgments

- **D-44 stands**: paced intervals in `data/app-game` span 1.13 (wall)
  and 1.20 (GPU) against 1.03 back to back [M]. Its "about three times
  on both" is now 1.4 to 2.7 on the GPU and about 6 on the CPU.
- **At risk, none shown wrong** [I]: (a) D-35, unmet by every paced row;
  (b) choices that spent CPU to save GPU time on light frames, or kept
  CPU work because it was cheap back to back; (c) comparisons with
  renderers whose CPU load keeps a performance core (D-90; S4 saw this);
  (d) "fits 120 Hz" read from back-to-back times. GPU-only choices keep
  their order (layers remade over whole: 1.39 back to back, 1.40 paced)
  [M], though a lighter frame is clocked lower, so savings shrink.
- **A paced row beside every row**: 361 slots, 3 to 6 s a block against
  under 1 s, and roughly ten times the runs to resolve 5% [I]. Better:
  one reported paced row a scene family, under v2 if the test passes.

### 5. Android

- A hint session names threads and a target duration; the app reports
  each cycle's actual time and the framework tries to keep it under the
  target [C5]. It lets the system "ramp up more aggressively" and "lower
  the clocks quickly"; affinity is not needed [C6]. Java in Android 12,
  NDK in 13 [C6].
- Later additions cover the GPU: a GPU duration in the report, hints of
  a coming rise for CPU, GPU or both, a mode timing a whole graphics
  pipeline through its surfaces, and a preference for power efficiency
  [C5]; their API levels [U]. What a device does with a hint is the
  vendor's [C6].
- The Frame Pacing library paces by presentation times and fences [C7].
- The gap is to be measured there with a session on, not assumed [I].

### Sources

- C1: developer.apple.com/documentation/apple-silicon/tuning-your-code-s-performance-for-apple-silicon
- C2: developer.apple.com/library/archive/documentation/Performance/Conceptual/power_efficiency_guidelines_osx/PrioritizeWorkAtTheTaskLevel.html
- C3: developer.apple.com/videos/play/tech-talks/110147 (transcript)
- C4: developer.apple.com/videos/play/wwdc2025/209 (transcript)
- C5: developer.android.com/ndk/reference/group/a-performance-hint
- C6: source.android.com/docs/core/perf/performance-hint-api
- C7: developer.android.com/games/sdk/frame-pacing

Read 2026-12-23; each site's robots.txt checked first.

## Charter (2026-12-23)

The same frame takes 2.6 ms back to back and 6.7 ms when one is shown every
8.33 ms (meadow, 1920 x 1080); at 3840 x 2160, 6.8 and 12.9
(`spinext/reports/side-scrollers.md`). A real program runs paced. Reading
only: committed data and code, no run.

1. **Where the time goes.** From every committed paced and back-to-back
   pair (`spinext/reports/data`, the reports on starting GPU work early,
   the application blocks, the side scrollers): GPU time, CPU time, waits
   and gaps, each as a ratio. Does the ratio depend on the frame's size, on
   the interval, on the idle time before the frame? Do the GPU probe rows
   move with it?
2. **Causes that fit**: lower clocks after idling, a slower core for the
   thread, cold caches, wake-up latency, the harness's own pacing. For
   each: what in the data speaks for it, what against, and a test of under
   ten minutes that would tell, with its rule fixed beforehand.
3. **What a program could do**, from public documentation, cited: thread
   priority and quality-of-service classes, workgroup and frame-interval
   interfaces, starting GPU work early, spreading the work. What each
   costs in energy, as far as documented. Nothing that needs root.
4. **What it means for our judgments.** Which past decisions rest on
   back-to-back times and could turn at a steady rate? Should a paced row
   be judged beside every back-to-back one, and what would that cost?
5. The same question on Android: what is documented (D-103).

Findings at most 1,500 words above the charter, summary first, each
statement marked measured, read, cited or inferred.
