# Tracing the frame loop: what it shows, what it costs

[design/021](../../design/021-spinext-frame-tracing.md) held against its
figures. Written 2026-12-24 from what was already measured; no run was made
for it, and the runs still missing are listed with their commands.

**Compiled in and off, tracing costs nothing we can measure:** over 80 blocks
no whole frame became slower. **On, its cost has not been judged:** the
comparison the design asks for was never run. The runs at hand, not made for
the question, show no cost on Paris zooms. **A trace shows** where a frame's
CPU time goes, stage by stage, and the GPU's work on the same timeline, placed
to 42 ns. It found a known slowdown of 2.3 ms and led to the function in about
6 minutes. **Application-shaped blocks** get only the renderer's CPU slices.

## Terms

- **Slice**: a named interval of a trace, with up to four numbers attached. A
  **site** is a place in the code that can record one; sites are always
  compiled in. A slice's **own time** leaves out the slices inside it.
- **Off**: a site is passed and nothing records. **On**: a run with `--trace`
  (writes a file) or `--trace-discard` (records, writes nothing).
- **Block**: one timed scene and motion. `bench` and `bench-second` draw the
  scenes Tiger and Paris with the first and the second way of preparing shapes.
- **`frame_wall`, `frame_cpu`**: a frame's elapsed time, and the measuring
  thread's CPU time in it.
- **Established**: 16 runs a side, the 95% interval of the ratio excludes 1,
  and the ratio lies outside 0.98 to 1.02. **Drift**: the machine itself
  changed during the block, so the block is not judged.
- **Flush**: a batch of shapes sent to the GPU, often before the frame's render.

Where a figure comes from decides what it is worth:

| Mark | Source | Worth |
|---|---|---|
| **T** | a committed table under `data/` | judges |
| **Q** | a local trace of a quiet run, read for this report; mains power, high power mode, thermal state nominal, nothing dropped | judges counts, places and sizes; not a cost, since its two or three runs a side were not made as a comparison |
| **L** | a log line, a progress note or a smoke run | judges nothing |

All on one machine, an Apple M1 Max, on Metal.

## What a trace shows today

| Blocks | CPU | GPU |
|---|---|---|
| `bench`, `bench-second` and those that share their frame | the frame, its build (resolving, placing, committing, assembling), the render call, the wait, the release; inside them the renderer's batch calls, flushes and passes, with counts | every command buffer: the render's and each flush's; the render's four stages (place, sort, segment, composite) in blocks with stage markers; an arrow from each submit to its command buffer |
| the fast CPU renderer's | batch calls, tables, binning, compositing, and one slice for each run of tile rows a worker thread took | nothing to show |
| application-shaped (text, side scroller, windows, cards) and the other Metal blocks | the whole frame and the renderer's slices directly under it | **none** |

- **For example,** Paris zooming at 1280 × 800, `bench-second`: of 25.5 ms,
  placing shapes takes 10.2, the commit 7.8, waiting for the GPU 4.8
  ([cpu-trace-paris.md](cpu-trace-paris.md)). Both items of design/033 were
  tested against those figures.
- **CPU and GPU share a clock.** The harness reads both clocks together before
  the first block and after each block and draws a line through the readings.
  The stated error is 42 ns (Q), one tick of the host's clock. The design had
  placed stages by counting back from the end of the command buffer; the
  paired reading came later (D-129). On this machine it moved 800 stages by
  42 ns at most (L).
- **Tools:** `trace-summary` (time by slice), `trace-diff` (two builds side by
  side), `symbol-diff` (functions one binary has and the other lacks), and the
  Perfetto UI for the file.

## What it cannot show

- **What an application block does itself.** Its own steps have no slices, so
  layout or building the frame is one undivided rest under `frame`; and its
  GPU work is not handed to the tracer, so there are no GPU tracks. Seen in a
  text trace (L), read from the code for the others.
- **Anything inside a loop over shapes.** `place_instances` is one slice for
  50,620 shapes, with its time a shape. A sampling profile and `symbol-diff`
  take over there. A finer level is designed and not approved.
- **Inside a flush on the GPU.** A flush is one GPU slice without stages. A
  render of several passes has no stages either, nor has a block without
  markers.
- **How full the GPU is.** A slice says that a command buffer runs, not how
  much of the GPU it uses; `spinext/scripts/gpu-occupancy.sh` answers that
  separately.
- **Why a CPU slice is long.** Slices are elapsed time: a thread that was
  switched out looks like one that worked.
- **The demo window, other processes, and the crates outside Spinext.** The
  demo has no trace option.
- **Whether a difference is real.** `trace-diff` places a difference and
  establishes nothing (OQ-49).

## What it costs compiled in, but off

| Comparison (16 runs a side) | Blocks | Whole frame or CPU established slower | Largest ratio | Not judged (drift) |
|---|---|---|---|---|
| before the tracer against harness and Metal renderer with sites (`data/tr2-bench`, T) | 80 | **none** | `frame_wall` 1.023 (0.994 to 1.055), `frame_cpu` 1.019 (0.828 to 1.189) | 6 |
| the fast CPU renderer without and with sites (`data/tr5-bench`, T) | 6 | **none** | `frame_wall` 1.004, `frame_cpu` 1.003 | 1 |

- **The comparison could not have seen the expected cost.** 43 sites at
  0.33 ns (L) are 14 ns a frame. What it guards against is the compiler
  arranging the code around a site worse. It could establish that from a
  slowdown of about 2 to 5% on most rows; on Tiger's two `crossing` blocks,
  whose intervals are very wide, only from tens of percent.
- **Two single parts read slower, once each.** `gpu_frame` of one Paris
  crossing, 1.067, 12.9 to 13.7 ms: the sites run on the CPU, and later runs
  of the same tracer binary (12.1 ms, `data/replay-bench`, T) lie below both,
  so it did not come back. `prepare_wall` of the character drawing on the fast
  CPU renderer, 1.039, 52 to 54 µs, in a stage the change does not touch: not
  repeated.
- Some rows read about 2.5% faster (Paris's far zoom). No site explains that,
  and it is not credited to the tracer.
- **Not compared:** the GPU tracks and the paired clock reading, added after
  the first table. By the code they work only while recording.

## What it costs when on: indications only

Three binaries were run traced and, at other times, untraced, on the same
blocks. `frame_cpu` in ms, medians of runs, `bench-second`, Paris 1280 × 800:

| Binary | Zoom, untraced | Zoom, traced | Move, untraced | Move, traced |
|---|---|---|---|---|
| `a488645` | 20.48, 20.56 (16 runs each) | 20.22 (3 runs, 20.16 to 20.61) | 1.174, 1.177 | 1.174 (1.165 to 1.406) |
| `a501b1f` | 22.79 (16) | 22.59 (3 runs, 22.50 to 22.72) | 1.184 | 1.220 (1.179 to 1.276) |
| `fe03a13` | 20.20 to 20.56 (four times 16) | 20.45, 20.55 (2 runs) | 1.165 to 1.189 | 1.166, 1.167 |

- On the zoom the traced runs lie within the untraced ones or below them. By
  arithmetic 43 slices at 78 to 89 ns (L) are under 4 µs, 0.02% of the frame.
- On the far move, 50 µs of CPU, traced runs read 1 to 3 µs higher on all
  three binaries. Twelve slices should cost about 1.
- **One pairing would miss the limit for short frames:** `a501b1f`'s move is
  36 µs higher, and 30 is allowed. The other two show nothing there and the
  runs spread by 97 µs, so this is noise as far as three runs can say. It is
  why the comparison has to be made.
- Memory: 248 bytes an event, 16 MB a thread. The design expected 64 bytes;
  the default count was cut to a quarter to keep the 16 MB (D-106).

## Budgets

| Budget | Limit | Figure | Verdict |
|---|---|---|---|
| a site, off | 3 ns | 0.33 ns, three times (L) | **not judged**; far inside |
| a recorded slice | 100 ns | 78, 79, 89 ns, in a smoke run (L) | **not judged**; inside |
| slices a frame | 300, for every `bench` and `bench-second` block | Paris 1280: at most 43, 47 with the GPU's (Q); Tiger 1280: 29 (L) | **met at 1280 × 800**; 2048 × 2048 not traced |
| the same, fast CPU renderer | 300 | 55 (L); by construction at most one a tile row, 128 at 2048, and a handful | not judged; inside |
| the judged binary, off | no `frame_wall` or `frame_cpu` row established slower | none in 86 blocks (T) | **met**; 7 blocks are drift and withheld |
| a traced frame, 2 ms and over | `frame_cpu` at most 1.02 | see above | **not measured** |
| a traced frame, under 2 ms | at most 30 µs more | see above | **not measured** |

The design asks for two comparisons of the judged binary, one for the
harness's sites and one for the renderer's. One was run, over both together:
it answers whether they cost anything, not which would have.

## Predictions

| Prediction | Figure | Verdict |
|---|---|---|
| a recorded slice 40 to 100 ns; a site off about 1 ns | 78 to 89; 0.33 (L) | not judged |
| 30 to 100 slices a frame; false over 300 or if they follow the number of shapes | 12 (moves) to 43 (zooms) (Q); equal counts for one and four times the shapes, by test | **holds** by its own rule; the estimate was too high for moves and far zooms |
| the sites leave the compiled functions as they were (`symbol-diff` empty) | 11 differing lines for the harness (80 before each crate was built as one unit), 5 for the renderer (D-106, D-115), 20 for the GPU tracks and 75 for the fast CPU renderer (L) | **failed, every time.** The rule was changed on the way (D-106): each line is explained and the judged comparison decides |
| judged rows: none established slower | none (T) | **holds** |
| the known slowdown: found in the two predicted stages, at least half of it; other stages at most a tenth each | on the zoom 2,300 of 2,367 µs, 97% (L; judged difference 2,306, T) | **holds** |
| ... with none of it in the renderer's slices | 200 µs of 2,367, 8% (L) | **failed as written**; read as noise and accepted, see below |
| ... and the tool says `reproduced` | it does, on all eight blocks with a rise (L) | **holds**; it also says so once where it should not, see below |
| below the loop: `symbol-diff` names the one function, and a sample shows it in one binary only | both (L) | **holds** |
| under 20 minutes from two binaries to the name | about 6 (L) | **holds**; the judged table, 22 minutes more, is not in the count |
| a traced Paris zoom within 1.01; Tiger's zoom up by under 15 µs | Paris: indications only; Tiger: nothing | **not measured** |
| every GPU slice lies inside its frame | all 5,146 of two Paris traces (Q) | **holds** |
| one binary traced twice, three runs a side: no slice's own time differs by over 0.5 ms on Paris's zoom | never run so | **not measured**; doubtful for `wait`, see below |
| at most 1 MB a block of 31 frames | at most 0.20 MB (Q) | **holds** |
| the full check at most 10 s longer | the two largest new test files alone take 24 to 26 s (L) | **failed**, as far as logs can say; one test was accepted at 10 s when it was written, the sum was not looked at again |

"L" for the known slowdown: the traced runs were made on a quiet machine, but
only a progress note records them. Their files and the `trace-diff` table lie
in a temporary folder and are not committed. The figures were checked against
those files for this report and agree.

### The known slowdown

Two binaries differ in one line that stops a hash function from being compiled
into its callers, which makes Paris frames that rebuild their shapes slower.
Three traced runs a side; the zoom, µs a frame:

| Where | Difference | Share |
|---|---|---|
| `frame_cpu`, traced | +2,367 | |
| placing the shapes | +1,624 | 69% |
| the layer's own work at the commit | +676 | 29% |
| the renderer's slices under the commit | +200 | 8% |
| the render call | +1 | 0% |
| the release | −2 | 0% |
| waiting for the GPU (allowed to fall) | −640 | |

The parts are medians of their own and need not add up to 100%.

- **The 8% in the renderer** is 182 µs in one slice, `encode`. That slice has
  two levels, about 0.24 and 0.43 ms, and changes between them from run to run
  within one binary, with and without the change. That supports reading it as
  noise. Why it has two levels is not known.
- **On another block the wait rose by 310 µs**, 29% of the difference where a
  tenth is allowed. The prediction names the zoom, so this is outside it; the
  wait there differs by 0.5 to 0.8 ms between runs of one binary.
- **`reproduced` is too generous.** On the move the tool says it for +46 µs
  traced against +11 judged, although the judged difference is not established.
  It looks at the size of the judged difference, never at its verdict.
- **`wait` is the weak spot of a trace.** Over three runs of one binary its
  median on the zoom spread by 1.65 ms, while every CPU slice stayed within
  0.2. So three runs a side can place 0.5 ms of CPU work, and probably not
  0.5 ms of waiting.

## Runs still needed

From the worktree's root, on a quiet machine with mains power. The binary
exists, holds the GPU tracks and the paired clocks, and needs no build:

```sh
B=target/timing-bin/fe03a13-c1
export SPINEXT_BENCH_SCENES="$PWD/target/bench-scenes" SPINEXT_CORPUS="$PWD/spinext/corpus"
```

1. **The cost when on** (about 45 minutes). Read by hand, since every row's
   verdict is `traced`: missed when a `frame_cpu` row's `ci_lo` is over 1.02,
   or, under 2 ms, when `median_b` is over 30 µs above `median_a`. A run counts
   only with `dropped 0`.

   ```sh
   $B compare $B $B --name trace-on --runs 16 --b-arg --trace-discard \
     --blocks bench:paris-1280x800,bench-second:paris-1280x800,bench-second:tiger-1280x800
   ```

2. **A slice and a site** (seconds): `$B trace-cost`, three times.
3. **One binary twice** (about 4 minutes):

   ```sh
   for i in 1 2 3; do for s in a b; do
     $B run --out target/timing-data/trace-same/$s --blocks bench-second:paris-1280x800 --trace
   done; done
   $B trace-diff --a target/timing-data/trace-same/a --b target/timing-data/trace-same/b
   ```

4. **Slices a frame at both sizes** (about 4 minutes; counts, so the machine
   need not be quiet):

   ```sh
   $B run --out target/timing-data/trace-slices --blocks bench,bench-second --trace
   $B trace-summary target/timing-data/trace-slices --out target/timing-data/trace-slices/slices.tsv
   ```

5. **The fast CPU renderer's withheld block and its one slower row** (about
   14 minutes):

   ```sh
   $B compare $B target/timing-bin/39df078-c1 --name tr5-bench-2 --runs 16 \
     --blocks frame-flat:glyph,frame-flat:paragraph
   ```

The first three settle every open budget and prediction but the count at
2048 × 2048, which is the fourth's, and the length of the check, which the next
full check's log gives without a run of its own.

## Not known

- What tracing costs when on. Nothing above replaces the first run.
- Whether the arrows still all load in Perfetto. Its query tool bound 604 of
  604 in smoke traces of Tiger; that was before the paired clocks. In the two
  Paris traces every arrow ends after it starts and no GPU slice starts before
  its submit (Q).
- Whether the six blocks withheld for drift in the first table hide a cost.
  Their `frame_cpu` ratios are 0.973 to 1.005.
- Whether the 75 differing lines of the fast CPU renderer were each explained,
  as D-106 asks. Most name the loop over tile rows, which moved into a function
  of its own; no committed text goes through them.
- Anything on another machine, or on Vulkan, where the GPU's times and clocks
  would need other calls.
