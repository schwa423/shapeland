# e8m: what a backdrop blur's second render costs (measurement M4)

design/022, section 6 and step e8's first half; M4 of
`research/effects-taxonomy-findings.md`. Only the measurement: the kind
`BackdropBlur` is not built here. A probe on branch `probe-backdrop`
(worktree `../probe-backdrop`, off `spinext`), never merged. Rules: "Rules
(also for steps o2 and o3)" of `o1.md`.

## The question

A backdrop needs the items beneath it rendered a second time, into a target
over its region grown by the reach, before the frame. What does that cost
beside the same frame rendered once? The design's rule: if a region of a
quarter of the display costs over 1 ms, at most one backdrop a frame is
allowed in place of four.

## Builds

A timing group `backdrop` in `spinext-timing`, `metal`, back to back, as the
existing groups are written. No blur pass: the second render alone, then the
frame with the target drawn over the region as an image, so that the split
is timed by itself. (The blur's own time is e6's report.)

- **Contents:** the meadow at 1920 x 1080 and 3840 x 2160, and the page of
  text of `render:glyph` scrolled by whole pixels.
- **Regions:** a quarter of the display, a sixteenth, and a strip across the
  top of an eighth of the height, each grown by the reach of sigma 20 (60
  pixels) and cut by the surface.
- **Three forms, chosen by an option on side A and B:** `once` (the frame
  alone), `split` (second render into an image, the image drawn), `image`
  (an image kept from the first frame, drawn: takes out the drawing of the
  image).
- **Two cases:** the content beneath moves every frame, and it stands still
  while something outside the region changes. In the second the split is
  only asked for in the first frame; it must then cost what `image` costs.
- Rows: those of the other groups, and the second render's own CPU and GPU
  time apart where the harness can tell them apart. `FrameLog::waits` in the
  parameters, since design/025 predicts a wait with one image a frame.

## Must pass

- Before timing, each form's frame is checked against `simd`; the target's
  pixels equal the same region of the frame rendered once.
- The option's default changes no existing block's name, order or work.
- The counts of rasters and items in the second render are recorded: it
  should be given only what touches the region.

## Now: written, not compiled

A timing run holds the machine: **no cargo, no rustc, no GPU, no app.**

## Fixed before the judged run (2026-12-23)

- The design's rule names no display. It is read on the largest one timed,
  the meadow at 3840 × 2160, moving, a quarter: `frame_wall` of `split` less
  `image`. Over 1 ms there: one backdrop a frame. The other displays are
  reported beside it.
- Small regions are reported too: a rough run shows that a strip costs about
  half of a quarter, so a count alone bounds little. A bound by covered area
  plus a fixed cost for each is put to Josh with the figures.
- A row of the page counts only if the GPU probes beside it read near 255 µs;
  in the rough runs they stood near 845 at times.

**Corrected 2026-12-23, before the judged run; the rule is unchanged.** The
strip is an eighth of the display, half of a quarter's area, so "about half
of a quarter" is what cost in proportion to area gives. The rough run shows
no fixed cost for each region. `research/spinext-backdrop-limit.md` says how
the judged rows would show one.
