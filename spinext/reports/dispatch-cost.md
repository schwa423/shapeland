# What a GPU step costs, and what running steps side by side saves

2026-12-23, 12:41 to 12:43, M1 Max, mains power, high power mode, no build
or test running. Three runs of one test (`gpu_independent_dispatches`,
branch `spinext-vk`), 24 rounds an order each. Raw output:
`data/dispatch-cost/`. The rules for judging were written before the runs
(`spinext/steps/day-1223.md`).

A *dispatch* is one launch of a GPU kernel. A *direct* one has its size
given by the CPU; an *indirect* one reads it from a GPU buffer.

## The cost of one more dispatch

Median of the three runs' medians, GPU time, microseconds:

| Work a dispatch | Direct | With a barrier | Indirect |
|---|---|---|---|
| 1 word | 2.16 | 2.20 | 5.86 |
| 256 words | 2.17 | 2.38 | 5.82 |
| 16,384 words | 2.89 | 2.94 | 6.56 |

- An encoder boundary costs nothing measurable (0.00).
- **An indirect dispatch costs 3.7 us more than a direct one**, about 2.7
  times as much.
- These repeat one kernel on the same buffers. What a dispatch costs in a
  real frame is the padding measurement's question.

## Independent dispatches side by side

A prefix sum over 8 million elements, several at once: one after the other
as today, against overlapping within one encoder. Wall time saved a
repeat, microseconds:

| Chains at once | Run 1 | Run 2 | Run 3 | Of the serial time |
|---|---|---|---|---|
| 2 | 30.6 | 30.8 | 30.3 | 5% |
| **4** | **99.5** | **98.2** | **99.7** | 8% |
| 8 | 238.2 | 237.7 | 242.3 | 9% |

**Judged at 4 chains: 99.5, under the line of 100, so the idea is dropped**
(`research/spinext-overlap.md`, section 5). It misses by half a
microsecond and the runs agree within 1.6, so this is a small real saving
and not noise. The line was a judgement, not a law: the owner may still
want the next step, a test with the renderer's own chains.
