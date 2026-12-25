# cw1: how much memory do chunks of each size waste? (count, throwaway)

Asked by Josh, 2026-12-24, about design/037: numbers for Paris, the Tiger, the
side-scroller (`meadow`) and a page of body text, at several chunk sizes, with the
reasons for the trends. CPU only, on branch `probe-chunk-size` from
`spinext-pt-model`; examples, no change to the model. No picture is timed.

**From the per-tile model:** for every chain its blocks used and its bound, for every
shape its blocks, and the frames in which it is made and released. Then a small
simulation of design/037's claims and releases for chunks of 4, 16, 32, 64, 128, 256
and 1,024 KB. Frames, at 1280 x 800 and 2048 x 2048:

- Paris and the Tiger: at rest after the first frame; a zoom at one level; a zoom
  that crosses a level; a pan that leaves the guard rectangle several times.
- The side-scroller, 600 frames as the demo plays it.
- Body text (the dense text page of the text blocks): at rest; scrolling by lines
  for 600 frames; typing 2,000 letters with older lines staying.

**Table, for each scene and size:** MB in use; MB held in chunks; waste as a
percentage and in MB, at the peak and after the last frame; chunks taken in all and
in the worst frame. Split the waste into its causes: the open end of a chunk; chunks
kept by a few old shapes; free chunks kept as stock.

**Who claims** (OQ-83, atomics). For the worst frame of each scene count the atomic
claims if (1) a batch claims once, as the design does; (2) each group of 64 threads
claims chunks for itself; (3) each tile claims one block; and the waste of (2) at each
chunk size. This is where a small chunk costs contention. Counts, not times.

Predict the trends in writing before the first run. Report
`spinext/reports/chunk-sizes.md`, at most 700 words and the tables: the answer first
(which size, and whether it matters), why each trend is as it is, what is not known.
