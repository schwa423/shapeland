# paced2: does anything keep a paced frame off the efficiency cores?

A probe, never merged. Follows `research/spinext-paced-frames.md`, whose
first test failed: under the time-constraint policy 78 to 100% of paced
frames still start on an efficiency core and `frame_cpu` stays 5 to 7 times
its back-to-back time.

Branch `probe-paced` off `378bfc0`, worktree `../probe-paced`. In the timing
harness, behind two command-line options that leave everything else alone:

1. `--slot-wait sleep|spin`: *spin* replaces the sleep before a slot by a
   loop on the clock. It costs a whole core and is no proposal: it tells
   whether the sleep is the cause.
2. `--thread-policy default|rr`: a fixed priority for the measuring thread
   (`pthread_setschedparam`, `SCHED_RR`), recorded in `runs.tsv` with what
   the system answered, and with what was in force at the end.

**Run** (main session, at a quiet time): the meadow at 1920 x 1080, its two
paced blocks, 4 runs a side: spin against sleep, then rr against default.

**Rule, fixed before the run:** a side answers the CPU half if at most 5% of
its frames start on an efficiency core and `frame_cpu` is at most 3 times
back to back. If *spin* does and *rr* does not, the harness's sleep and any
program's own waiting are the cause, and the study's advice for a product
becomes "do less CPU work on the frame's thread". If neither does, the cause
is not placement at the start, and the study says so. No default changes by
this probe.
