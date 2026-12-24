# cov0: what does a covered tile have to cost?

A probe on `probe-cover` (worktree `../probe-cover`, off `spinext`), never
merged. `research/spinext-app-frames-findings.md` finds that `composite` pays
about 0.1 us for a 16 x 16 tile whose visible content is one opaque plain
shape, some 16 to 19 times the per-pixel rate of a flat fill. The side-scroller
at 3840 x 2160, the windows and the text pages are mostly such tiles.

**1. Count.** On the CPU, from the model, no GPU: for `meadow` (both sizes),
the windows and text pages of design/020, Tiger and Paris: tiles by visible
content: nothing; one opaque plain colour covering the tile; one image or
gradient covering it; anything else. Whole frames.

**2. Stage times of the meadow.** Its back-to-back block passes no stage times
today. Make it pass them as the `bench` blocks do, with markers, at both sizes.

**3. Forms of the drawing kernel**, each behind a setting of the probe, pixels
checked against `cpu` before timing:

- *today*;
- *early*: the kernel sees that the tile's one visible key is solid, opaque
  and plain, and writes the colour without the per-pixel loop over keys;
- *split*: covered tiles are listed apart (counted and listed in a kernel that
  exists or one more, never one dispatch a tile) and drawn by a kernel of their
  own that writes several tiles a threadgroup;
- *bound*: a flat kernel writing one colour over the whole surface, for the
  floor.

**What it decides, fixed before the run.** At 3840 x 2160, `meadow`, on the
sum of the GPU stages: a form is worth a design if it takes at least 0.8 ms
off, and no `bench` view of Tiger or Paris gets more than 2% slower. Under
0.4 ms the idea ends. Between: Josh decides.

**Phase 1, while a timing run holds the machine: write only**; part 1's count
may be run once if it is a small single-threaded program and the main session
says so. **Phase 2 on word.** Kernel rules: "Kernel safety" of `g3.md` and the
last section of `pt0k.md`. Others: `o1.md` ("Rules (also for steps o2 and
o3)"), `night-rules.md`.
