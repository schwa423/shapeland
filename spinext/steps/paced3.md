# paced3: how long must a thread stay awake to be on a fast core?

A probe on `probe-paced` (worktree `../probe-paced`), never merged. paced2
found that a frame starts on a slow core because its thread slept; spinning
all the way to the slot cures it and burns a core
(`research/spinext-paced-frames.md`, second test).

**One more value of `--slot-wait`: `tail:US`**: sleep until US microseconds
before the slot, then loop on the clock. Nothing else changes; `sleep` and
`spin` stay as they are. The wake-up itself may come late (about 2.3 ms seen):
record in `samples.tsv`'s existing columns nothing new, but print for each
block the median and 95th percentile of how long the tail really spun, and on
which kind of core the tail began, if the harness can read that cheaply.

**Run** (main session, at a quiet time): the meadow at 1920 x 1080, its two
paced blocks, 4 runs a side, each against `sleep`: tail 500, 1000, 2000, 4000.

**Rule, fixed before the run:** a tail answers if at most 5% of starts are on
an efficiency core and `frame_cpu` is at most 1.5 times back to back. The
shortest that answers is reported with its cost, the tail over the interval,
as a share of a core. If only 4000 or none answers, the study says that waking
early is no way out. No default changes by this probe.

Phase now: write only, no cargo, rustc, GPU, app or window. Hand over the
change uncommitted in the worktree, with a small unit test of the option's
parsing and of the wait's arithmetic.
