# cute: a side scroller with drawn art

Worktree `../spinext-cute` (branch `spinext-cute`). Josh, 2026-12-23: make
the side scroller "cute", fluffy clouds, early, so that what is measured
does not change later. The look is at our discretion.

- **Add, do not replace.** The `game` units made of Tigers and hills
  (design/020 section 6) test a cost model with fixed predictions; they,
  their tests and their numbers stay as they are. Add a scene `meadow`: a
  drawn game world, whose counts come from the art, which is what
  design/020 lists as open ("a real game's counts").
- **The scene.** Paths, solid colours, opacity and groups as Spinext has
  them (no gradients, no images). For example: a banded sky, a sun with a
  soft halo of a few translucent rings, two or three layers of fluffy
  clouds (rounded lobes, a shaded underside), far hills, near hills with
  trees and flowers, ground with grass tufts and platforms, coins or
  berries that spin, and a round friendly hero with eyes that blink, feet
  that step and a small squash and stretch, plus a few companions. One
  harmonious palette, no outline clutter. All drawn by code in a module of
  its own, a pure function of the frame number; original art only.
- **Honest load.** Layers scroll at their own rates; static things keep
  their rasters, animated ones are made again each frame, as a real game
  would. Report counts: paths, instances, rasters made a frame, pieces,
  groups, tiles covered.
- **Where it runs.** (1) a unit of the timing block `game` beside the
  others, 1080p and 4K, checked against `simd` byte for byte like them;
  (2) the demo, as a scene Josh can open and watch (say the command).
- **Look at it.** Render stills on the CPU to PNG in your scratch folder,
  view them, and improve the art until it is charming at 1080p. Several
  rounds are expected. Also check two consecutive moments for popping at
  the wrap.
- Existing tests unedited; if a test lists all units and must grow a line,
  that is allowed and named in the report. No GPU timing; GPU equality
  checks under the lock. **Never open a window.** Rules: `steps/o1.md`
  "Rules", `steps/night-rules.md` phase 2. No commit.

Report under 300 words: the scene, the counts, the tests, the demo's
command, and the paths of three stills.
