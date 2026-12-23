# Effects probes e1 and e2: what soft shadows and blurs cost (design/022)

Run 2026-12-23, 02:43:59 to 02:46:31 PST, Apple M1 Max, AC power, high
power mode, thermal state nominal. GPU microseconds, medians, on a GPU
kept warm; each figure in alternation with the others of its table (73,
34 and 524 samples). Probe on branch `spinext-e1` (`f44f133`, never
merged). After an idle pause the same work takes about 2 to 3 times as
long, because the GPU's clock has dropped. Times under about 10 us are
near what one command buffer costs at all: read them as "small".

## Shadow of a known shape (rounded rectangle, 400 x 300)

| Sigma | Way | Make once | Draw each frame |
|---|---|---|---|
| 8 | kept image, fitted curve | 6.0 | 9.9 |
| 8 | kept nine-patch (1.5 KB) | 8.3 | 10.0 |
| 8 | computed in place each frame, fitted curve | none | 11.5 |
| 8 | through the path, drawn and blurred | 373 | as kept |
| 8 | a flat rectangle of that size, for scale | none | 9.8 |
| 20 | computed in place, fitted curve | none | 12.5 |
| 20 | flat rectangle | none | 12.0 |

- **A soft shadow of a known shape costs about what a flat rectangle of
  its size costs**, kept or computed each frame. At 1200 x 800 and sigma 8
  computing it in place costs 39.5 against 28.3 for the flat one and 28.6
  for the nine-patch.
- Going through the path renderer costs 30 to 80 times as much to make,
  nearly all of it Spinext's own render of the caster (359 of 373 us).

## Blur of a drawn subtree (512 x 384, text)

(A) draws the input at full size and shrinks it, the approved form; (B)
draws it already small, which fails the accuracy limit (OQ-59).

| Sigma | Work | (A) | (B) |
|---|---|---|---|
| 10 | first frame, all | 682 | 596 |
| 10 | sigma changes, input kept | 29.6 | 17.2 |
| 10 | whole input drawn again | 346 | 252 |
| 10 | part of it drawn again | 164 | 215 |
| 80 | whole input drawn again | 347 | 2,030 |

- **The blur's own passes cost 30 to 45 us; drawing the input is the rest.**
- **OQ-59's saving is smaller than assumed**: (B) is 13% faster on a first
  frame and 27% on a full redraw at sigma 10, slower when a part changes,
  and nearly 6 times slower at sigma 80. Its gain in memory stands.
- Precision between passes, 8 against 16 bits a channel: the passes differ
  by at most 1 us at any sigma. D-114's higher precision is free here.
- Halving the texel size (D-114 keeps more texels a sigma) costs the passes
  of a 400 x 300 path shadow 5 to 10 us from sigma 8 up and 43 us at sigma
  4, and its input's render 5 to 20% (34% at sigma 4).

One Apple GPU; a phone's tiler will differ, above all in the passes.
