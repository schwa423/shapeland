# Why a paced frame takes about twice as long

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
