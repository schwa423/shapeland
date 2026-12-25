# How much memory chunks of each size waste (step cw1)

2026-12-24. A CPU count for design/037; nothing timed. Predictions, written first:
`chunk-sizes-notes.md`. Program: `spinext-timing/examples/chunk_sizes/`. All rows:
`data/cw1/`.

**64 KB is a fair choice: in 18 of 26 rows it wastes under 0.2 MB. The size matters in
typing with a raster a line and in pans that remake part of a picture; there 16 KB
saves 0.6 to 5 MB, on Paris 14 to 24. When a chunk is let go matters more: by item 6 of
design/037 as written, the pans waste 13 to 29 MB on the Tiger and 72 to 140 on Paris,
at every size.**

Terms. *Block*: 256 bytes, the coverage of a 16 x 16 pixel tile. *Chain*: the
dispatches that make a batch of shapes. *Dead*: blocks of shapes no longer needed, in
a chunk still held. *Open end*: the unwritten part of the chunk the counter is in.
*Waste*: those two. *Stock*: free chunks, counted apart. MB are 10^6 bytes.

**Check.** The 24 counts of blocks used by the Tiger and Paris equal
`per-tile-pieces-count.md`, as do the chains and the 16 bounds of shapes placed by the
GPU.

## At the peak

Chunks are let go when every *shape* in them is dead; "item 6" waits for every
*chain* with blocks in them.

| MB | In use | 4 KB | 16 KB | 32 KB | 64 KB | 128 KB | 256 KB | 1024 KB | Share at 64 | 64 KB, item 6 | Stock |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Tiger 1280, zoom across levels | 9.41 | 0.00 | 0.01 | 0.03 | 0.10 | 0.16 | 0.29 | 1.38 | 1% | 0.10 | 27.9 |
| Tiger 1280, pan | 6.69 | 0.00 | 0.00 | 0.41 | 1.24 | 1.82 | 3.27 | 9.29 | 16% | 12.9 | 22.3 |
| Tiger 2048, zoom across levels | 20.0 | 0.00 | 0.02 | 0.02 | 0.09 | 0.15 | 0.39 | 1.17 | 0% | 0.09 | 79.9 |
| Tiger 2048, pan | 17.6 | 0.06 | 0.27 | 0.57 | 1.06 | 1.78 | 3.35 | 10.7 | 6% | 28.7 | 68.7 |
| Paris 1280, zoom across levels | 127 | 0.00 | 0.03 | 0.04 | 0.04 | 0.11 | 0.24 | 1.29 | 0% | 0.04 | 102 |
| Paris 1280, pan | 48.6 | 10.9 | 25.3 | 32.5 | 38.9 | 45.4 | 52.6 | 66.8 | 44% | 71.6 | 95.8 |
| Paris 2048, zoom across levels | 219 | 0.01 | 0.02 | 0.04 | 0.07 | 0.13 | 0.26 | 0.79 | 0% | 0.07 | 309 |
| Paris 2048, pan | 104 | 9.21 | 24.7 | 35.7 | 48.9 | 64.3 | 81.5 | 123 | 32% | 140 | 177 |
| Scroller 1280, 600 frames | 4.75 | 0.01 | 0.03 | 0.07 | 0.16 | 0.29 | 0.56 | 2.66 | 3% | 0.56 | 9.31 |
| Scroller 2048, 600 frames | 12.4 | 0.00 | 0.03 | 0.07 | 0.18 | 0.31 | 0.53 | 1.31 | 1% | 0.97 | 28.4 |
| Text 1280, at rest | 1.47 | 0.00 | 0.01 | 0.01 | 0.04 | 0.11 | 0.11 | 0.63 | 3% | 0.04 | 0.07 |
| Text 1280, 600 lines scrolled | 1.50 | 0.01 | 0.04 | 0.07 | 0.14 | 0.33 | 0.59 | 2.70 | 8% | 1.58 | 0.33 |
| Text 1280, 2,000 letters typed | 1.44 | 0.05 | 0.25 | 0.41 | 1.05 | 1.70 | 3.79 | 14.3 | 42% | 1.05 | 0.00 |
| Text 1280, two pages typed | 1.49 | 0.15 | 0.63 | 1.32 | 2.90 | 5.89 | 10.9 | 44.6 | 66% | 2.90 | 0.72 |
| Text 2048, at rest | 6.14 | 0.00 | 0.00 | 0.02 | 0.02 | 0.02 | 0.15 | 0.15 | 0% | 0.02 | 0.39 |
| Text 2048, 600 lines scrolled | 6.20 | 0.00 | 0.03 | 0.06 | 0.09 | 0.22 | 0.61 | 2.19 | 1% | 6.20 | 0.26 |
| Text 2048, 2,000 letters typed | 6.09 | 0.03 | 0.16 | 0.34 | 0.72 | 1.37 | 2.81 | 10.7 | 11% | 0.72 | 0.59 |
| Text 2048, two pages typed | 6.15 | 0.42 | 1.73 | 3.56 | 6.96 | 14.2 | 28.8 | 112 | 53% | 6.96 | 2.29 |

At rest and zooming at one level: at most 0.04 MB at 64 KB, 1.5 at 1,024. Text with a
raster a glyph uses 0.12 MB and wastes at most 0.12.

## Why

- **Zoom, rest:** all is made and dies together. Only open ends are lost, whatever the
  scene.
- **Side-scroller:** what stands still is made once; the rest dies each frame.
- **Scrolled text:** lines leave in the order they came. By item 6 the first page
  stays until its last line has left.
- **Typing, a raster a line:** each letter makes the line again. The finished line
  stays among its dead drafts and holds about one chunk: waste is lines on the page
  times the chunk size. It stops growing when the page is full.
- **Pan:** when the guard rectangle (the surface and half of it on each side) is made
  again, shapes that cross its edge are remade and others leave. Survivors lie
  scattered through the old chains; a smaller chunk more often holds none. A doubling
  adds 20 to 40% on Paris near 64 KB.
- **Stock** follows the bound, not the size: up to 309 MB in a zoom. Paris's
  largest pool comes from zooming (528 MB), not from pans (330 to 413).

**Item 6.** Today's ranges, given back chain by chain, waste the same. Letting go by
shape needs 4 bytes a shape read back, its block count, which would also name a client
that asks too much. Cheaper: chains of their own for shapes cut to the guard rectangle. By item 6 the pans then waste 3.3 and 5.3 MB on
the Tiger, 50 and 89 on Paris.

## After the last frame; causes; chunks taken

|  | In use, MB | Waste, 16 KB | 64 KB | 1,024 KB | 64 KB, item 6 | Peak at 64 KB: open end + dead | Chunks of 64 KB taken: all; worst frame |
|---|---|---|---|---|---|---|---|
| Tiger 1280, zoom across levels | 4.78 | 0.02 | 0.07 | 0.46 | 0.07 | 0.04 + 0.06 | 622; 73 |
| Tiger 1280, pan | 3.15 | 0.09 | 0.32 | 2.09 | 2.87 | 0.07 + 1.17 | 457; 73 |
| Tiger 2048, zoom across levels | 9.76 | 0.00 | 0.07 | 0.72 | 0.07 | 0.05 + 0.04 | 1,577; 154 |
| Tiger 2048, pan | 7.30 | 0.06 | 0.24 | 3.19 | 6.92 | 0.07 + 0.99 | 1,124; 149 |
| Paris 1280, zoom across levels | 36.7 | 0.03 | 0.06 | 1.05 | 0.06 | 0.01 + 0.03 | 10,835; 983 |
| Paris 1280, pan | 29.1 | 27.9 | 43.1 | 70.5 | 74.2 | 0.05 + 38.8 | 2,339; 561 |
| Paris 2048, zoom across levels | 60.5 | 0.02 | 0.09 | 1.33 | 0.09 | 0.02 + 0.05 | 17,128; 1,739 |
| Paris 2048, pan | 62.6 | 31.3 | 58.6 | 122 | 151 | 0.04 + 48.9 | 4,997; 924 |
| Scroller 1280, 600 frames | 4.29 | 0.02 | 0.10 | 2.00 | 0.49 | 0.07 + 0.10 | 3,917; 72 |
| Scroller 2048, 600 frames | 11.5 | 0.02 | 0.12 | 1.10 | 0.91 | 0.06 + 0.12 | 8,401; 188 |
| Text 1280, at rest | 1.47 | 0.01 | 0.04 | 0.63 | 0.04 | 0.04 + 0.00 | 23; 23 |
| Text 1280, 600 lines scrolled | 1.46 | 0.03 | 0.11 | 1.69 | 1.55 | 0.06 + 0.07 | 360; 23 |
| Text 1280, 2,000 letters typed | 1.44 | 0.23 | 0.98 | 13.2 | 0.98 | 0.07 + 0.98 | 569; 15 |
| Text 1280, two pages typed | 1.46 | 0.60 | 2.80 | 42.6 | 2.80 | 0.06 + 2.83 | 3,328; 1 |
| Text 2048, at rest | 6.14 | 0.00 | 0.02 | 0.15 | 0.02 | 0.02 + 0.00 | 94; 94 |
| Text 2048, 600 lines scrolled | 6.13 | 0.03 | 0.09 | 2.26 | 6.19 | 0.03 + 0.06 | 644; 94 |
| Text 2048, 2,000 letters typed | 6.09 | 0.17 | 0.66 | 9.63 | 0.66 | 0.06 + 0.66 | 986; 86 |
| Text 2048, two pages typed | 6.13 | 1.65 | 6.78 | 107 | 6.78 | 0.06 + 6.90 | 22,832; 1 |

## Who claims

| Worst frame of | Claims: one a chain | A group of 64, chunk of 16 KB or more | at 4 KB | One a tile | Waste of the groups' chunks, MB: 4 KB | 16 KB | 64 KB | 1,024 KB |
|---|---|---|---|---|---|---|---|---|
| Tiger 1280 | 1 | 2,661 | 2,865 | 18,674 | 6.95 | 38.8 | 170 | 2,785 |
| Tiger 2048 | 1 | 6,856 | 7,141 | 39,335 | 19.2 | 102 | 439 | 7,179 |
| Paris 1280 | 4 | 7,264 | 18,568 | 251,764 | 11.6 | 54.6 | 412 | 7,552 |
| Paris 2048 | 8 | 24,142 | 41,725 | 445,101 | 57.0 | 282 | 1,468 | 25,201 |
| Scroller 1280 | 1 | 1,874 | 2,453 | 18,319 | 5.36 | 26.0 | 118 | 1,960 |
| Scroller 2048 | 1 | 7,304 | 8,624 | 48,092 | 23.0 | 107 | 466 | 7,646 |
| Text 1280 | 1 | 145 | 424 | 5,727 | 0.27 | 0.91 | 8.04 | 151 |
| Text 2048 | 1 | 524 | 1,703 | 23,983 | 0.84 | 2.45 | 28.2 | 543 |

- **One a chain:** nothing contends, at any size.
- **A group of 64 tiles taking chunks for itself** needs at most 64 blocks, 16 KB. So
  from 16 KB up the claims stay the same and only waste grows; at 4 KB there are up to
  3.3 times as many. A group that adds its count of *blocks* to the one counter
  makes as many claims as at 16 KB and wastes nothing.
- **One a tile:** 6 to 46 times a group's claims.

## Predictions that failed

- 16 to 64 KB within 1 MB but for typing: not in Paris's pans.
- Two chunks at most: the side-scroller 2.8, scrolled lines 2.1. By glyph, one: 1.7.
- Stock alike at every size: growth by a quarter moves it by up to 20 MB in zooms.
- Groups' waste on Paris over 100 MB at 16 KB, 1 GB at 64: 55 and 412 MB at 1280.
- Twice the claims or more at 4 KB: 1.1 times on the Tiger. A tile: 445,101 at most,
  not 283,000.

## Not known

- The cost of a claim, of contention, of a longer list.
- Other pans: one path was counted, at four times the home view.
- Two frames in flight: frames here are waited for.
- The scroller cut to the guard rectangle.
