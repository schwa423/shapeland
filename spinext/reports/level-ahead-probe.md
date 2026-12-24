# Preparing the next detail level ahead (probe ahead0)

One M1 Max, mains power, power mode high, one binary (`65ad129`, branch
`probe-ahead`, never merged), 16 runs, 2026-12-24, 03:38 to 04:00 PST
(`data/ahead0-2`). A first set on 2026-12-23 was spoiled by a window that
opened during it and is not used. Medians of run medians, Paris at
1280 × 800, a frame that zooms into a new detail level:

| `frame_wall`, ms | zooming out | zooming in |
|---|---|---|
| cold: everything made in the frame (today) | 74.1 | 42.3 |
| flattened ahead, uploaded in the frame | 50.0 | 29.1 |
| flattened and uploaded ahead | 24.0 | 19.9 |
| returning: the level is still held | 21.9 | 19.3 |

**By the rules fixed before the run** (`steps/ahead0.md`), zooming out:

- Flattening ahead is 24.2 ms shorter than cold; the limit was 15. It goes on.
- Returning stays 28.0 ms below it, and *uploaded ahead* 26.0 ms; the limit
  was 15. **Uploading ahead is worth designing** (design/031).

What the probe leaves out: the work done ahead is not timed here, only the
frame that profits. It has to go somewhere, on another thread or in slices of
the frames before, and a guess in the wrong direction wastes it. Shared levels
(design/027) already take 30 ms off a return to a level seen before and 11 to
13 ms off a new one; the two gains overlap and are not to be added.
