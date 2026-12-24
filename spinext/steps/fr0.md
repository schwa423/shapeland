# fr0: time the frames nobody has timed: windows at 4K, and the cards

`research/spinext-app-frames-findings.md` found no timing block for windows
over windows at 3840 x 2160, nor for cards with shadows and a blur. Two opt-in
groups in `spinext-timing`, on a branch `spinext-fr0` off `spinext`; no
renderer code. Merged like any harness step, after review and a full check.

- **`windows`**: the existing `multiapp` scene with eight windows, glyph by
  glyph, at 1280 x 800 and 3840 x 2160: one window moved by whole pixels; all
  still but one page scrolled.
- **`cards`**: the demo's cards scene at 1920 x 1080 and 3840 x 2160: still
  with one card moving (its shadow moves along); the blurred image kept; the
  blur made again each frame. The frosted panel joins when `spinext-e8` is
  merged; leave the place for it, no code.

Each back to back and paced at 60 Hz, with stage times in a block of its own
where markers are asked for, pixels checked before timing as the other groups
do. Rows and items follow the `meadow` blocks. Neither group is part of the
default run.

**Phase 1, while a timing run holds the machine: write only.** **Phase 2 on
word:** compile, tests, one smoke run. Rules: `o1.md` ("Rules (also for steps
o2 and o3)"), `night-rules.md`.
