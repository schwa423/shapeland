# Charter: the CPU's share of a changing frame

Status: Charter (2026-12-23)

## Why

On Paris the CPU, not the GPU, is most of a frame that changes. Judged
medians of 2026-12-23 at 1280 x 800, back to back: a steady deep zoom 8.4 to
8.8 ms of CPU in a frame of 11.4 to 12.0 ms; a crossing back to a level still
held 18.6 of 21.7 ms; a full redraw with nothing kept 50 of 56 ms. At a
steady display rate the CPU part costs several times more
(`spinext-paced-frames.md`), whose conclusion is to do less work on the
frame's thread. The GPU has had most of the attention so far.

## Questions

1. **Where does it go?** For four frames (steady zoom, crossing back, cold
   crossing, full redraw with nothing kept): each part of the CPU time, from
   the code and the timings and traces already recorded, named by function.
   Say what is measured, what is inferred, and what no row covers.
2. **What is work that need not be done?** Per-raster or per-instance work
   repeated though its inputs did not change; checks done twice; copies;
   allocation; data in a poor layout.
3. **What could run elsewhere or earlier?** Ahead of the frame that needs it
   (the next detail level while a zoom approaches it), across threads (D-125
   dropped threaded flattening: start from why), or on the GPU
   (`spinext-gpu-flattening-findings.md`: not to be repeated).
4. **What would each save on a whole frame**, with an upper bound by
   arithmetic, its size in lines, its risk, and whether it changes behaviour
   (D-83 item 1 allows those that change none to be built and timed without
   asking).
5. **The cheapest measurement** that would confirm or kill the first three.

## Limits

Reading and arithmetic. Nothing is built, run or timed. Pixels stay as they
are. Findings go to `spinext-cpu-frame-cost-findings.md`, summary first.
