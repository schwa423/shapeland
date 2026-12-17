# S4 timing: `metal` by stage, beside `cpu` and `simd`

This report answers, in order, the ten items of design/006's "What S4's
report must show" from the timing run of `metal-timing`
(`spinext/crates/spinext-metal/examples/timing.rs`). It times the Metal
renderer `metal` stage by stage on the GPU and puts the two CPU renderers
beside it. `metal`'s performance against the GPU renderers it is meant to
compete with (`vello_hybrid` and the compute Vello, designs 007 and 008)
is the subject of the companion report,
[s4-metal-performance.md](s4-metal-performance.md), and is not repeated
here.

## Data and conditions

Data: `spinext/reports/s4-data/`, eight TSV files, each beginning with
comment lines that name the commit, date, machine, load and columns:
`item1-render.tsv` (all render times), `items2-3-shares.tsv` and
`item5-clips.tsv` (derived from item 1's and item 7's rows by the
program), `item4-sort.tsv`, `item6-rasterize.tsv`, `item7-keys.tsv`,
`item8-opaque.tsv` and `item9-levels.tsv`. Every figure below was
computed from these files; ratios and shares are ratios of medians
unless marked otherwise.

- Commit `a290a11`; run at 2026-12-17 07:47 UTC.
- Apple M1 Max, 64 GiB, macOS 26.6.2 (25G83); release build.
- Each of the 84 configurations (78 render configurations and 6
  rasterize configurations) ran in its own child process with every
  `MTL_*` variable removed, so Metal's API and shader validation were
  off. The run paused 90 s before the first child and 2 s before each
  child. It took 248 s after the first pause. The 1-, 5- and 15-minute
  load averages were 1.37, 1.77 and 1.96 at its start and 1.18, 1.39
  and 1.71 at its end.
- Every time is the median of 31 timed runs after 3 untimed ones; the
  files also keep the minimum and maximum. In a render child each timed
  run renders the frame once on each *row kind* in a fixed order:
  `metal`, the sampled `metal`, the two timing-only level types of item
  9, `cpu`, then `simd`. The GPU therefore runs between CPU renders, not
  back to back; the companion report's "b2b" and "16.7 ms" cadences are
  different conditions.
- Before anything was timed, each render child checked that the bytes
  of `simd`, `metal`, the sampled `metal` and the staged model equal
  `cpu`'s on the frame, and each rasterize child checked every fill's
  raster value from `metal` (per fill and batched) and `simd` against
  `cpu`'s. The two timing-only level types of item 9 are not checked
  against `cpu` (by design, D-27).
- The recordings' text is Noto Sans (the files' header notes it); the
  multi-app scenes use synthetic glyphs.

**Spread.** The `metal` rows vary more from run to run than the CPU
rows. Over the 78 render configurations, the median over the
configurations of (median / fastest run) is 1.22 for `metal`'s wall
time, 1.59 for its command-buffer time and 1.34 for composite's time,
and reaches 1.89, 2.49 and 2.38. For `cpu` it is 1.00 (largest 1.21) and
for `simd` 1.12 (largest 2.01). Some `metal` comparisons between rows
are therefore not monotonic where one would expect them to be: for
example the Glyph scene at 640 × 400 takes 679 µs of sampled
command-buffer time at T = 8 and 1,165 µs at T = 16, with fewer keys at
T = 16. Single-row comparisons of `metal` figures below carry that
spread; statements are made on ranges over many rows where possible.

## Terms

- **Renderers.** `cpu`: the scalar, single-threaded reference
  renderer. `simd`: the multithreaded renderer with vector (NEON)
  kernels, here with 8 worker threads, its best setting in
  [s3-timing.md](s3-timing.md). `metal`: the Metal renderer as built
  through design/007 and design/008. All three produce the same bytes.
- **Fill**, **raster**, **instance.** A fill is a path with a fill rule
  and transform; rasterizing it makes a retained raster (its coverage).
  An instance places a raster at a whole-pixel offset with a colour,
  opacity, clip rectangle and group. A **group** may carry a path clip.
- **Multi-app scenes.** The test kit's desktop of 1280 × 800 with three
  windows, synthetic glyphs, text as one fill per glyph (**Glyph**, 2223
  instances), per line (**Line**, 209) or per paragraph (**Paragraph**,
  194). **Rounded** variants clip each window's group to a rounded
  rectangle of radius 12 pixels.
- **Recordings.** S2's interactions on the document window, 30 frames
  each: **typing** (one character per step), **scroll** (5 pixels per
  step), **drag** (the window moved by 3, 2 pixels per step), each at the
  three text granularities. Steps 1, 15 and 29 are timed, each with its
  own damage (the rectangles the step changed; 1 to 28 rectangles).
- **Damage** and **D_T.** Damage is the set of rectangles a render must
  update: **whole** (the surface), **640 × 400** (a rectangle at
  (427, 267), a quarter of the surface) or a recording step's own.
  **T** is the tile size in pixels (8 or 16); **D_T** is the set of
  tiles of size T that meet the damage. A render writes exactly D_T.
- **Kind of frame**: whole surface, 640 × 400, or the steps of one
  recording. A **damage-sized frame** is any frame whose damage is less
  than the surface: the 640 × 400 frames and the recording steps (66 of
  the 78 render configurations).
- **Key.** One unit of work of a frame: one per (instance, tile of D_T)
  where the instance's raster contributes to the tile. An **edge key**'s
  raster has an edge in the tile; a **span key**'s raster only carries
  coverage in from the left. A **clip key** is the same for a group's
  path clip.
- **Stages** of a `metal` render, each one or more GPU compute
  dispatches in one command buffer: **place** writes the frame's keys
  and the records they point to; **sort** orders the keys by tile and
  depth (`spinext-sort`'s radix sort); **segment** finds each tile's run
  of keys, and moves the run's start past keys hidden under opaque
  content (the opaque skip, item 8); **composite** blends each damaged
  tile's keys into its pixels. **Rasterize** runs before a frame, once
  per new fill: `metal`'s `rasterize()` queues a fill and its `flush()`
  rasterizes the queue on the GPU and waits.
- **Command-buffer time**: the GPU's end time minus its start time,
  summed over the render's command buffers (every render here ran as one
  pass: the `passes` rows are 1 throughout). **Sampled**: a second `metal` renderer
  whose renders carry one-thread marker dispatches at the stage
  boundaries, whose GPU timestamps give each stage's time (1 tick = 1
  ns; the ratio of the markers' span to the command buffer's time was
  1.0 in every row). The markers serialize the stages, so the sampled
  command buffer is not the unsampled one: over the 78 configurations
  sampled over unsampled is 0.85 to 1.56, median 1.11.
- **Wall time**: `render()`'s elapsed time on the calling thread. For
  `metal` it holds validation, building the frame tables, encoding, the
  GPU's work, the wait and the copy of the damaged tiles into the
  caller's target.
- **Level**: one entry of a pixel's compositing stack (the background
  or an open group's buffer). The **exact mode** keeps levels as 8-bit
  values, rounded after each blend as the SPEC requires.

## 1. Per-stage GPU time, command-buffer time and wall time

All figures in µs, medians of 31 runs. Stage columns and "command
buffer, sampled" are from the sampled renderer; "command buffer" and
`metal` wall from the unsampled one; "keys" is the number of keys
`metal` placed.

### Multi-app scenes

**Glyph** (2223 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 53,691 | 350 | 445 | 66 | 668 | 1,609 | 1,661 | 2,893 | 762 | 19,493 |
| whole | 16 | 16,971 | 329 | 462 | 49 | 791 | 1,651 | 1,603 | 2,665 | 723 | 20,093 |
| 640 × 400 | 8 | 17,596 | 149 | 281 | 41 | 190 | 679 | 596 | 1,626 | 451 | 6,603 |
| 640 × 400 | 16 | 5,986 | 284 | 377 | 56 | 407 | 1,165 | 1,022 | 1,876 | 442 | 6,896 |

**Line** (209 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 51,848 | 446 | 376 | 63 | 701 | 1,626 | 1,529 | 2,584 | 507 | 20,319 |
| whole | 16 | 14,794 | 270 | 290 | 45 | 503 | 1,134 | 1,228 | 2,070 | 499 | 20,596 |
| 640 × 400 | 8 | 16,967 | 162 | 223 | 33 | 189 | 625 | 534 | 1,365 | 260 | 6,645 |
| 640 × 400 | 16 | 5,217 | 197 | 187 | 36 | 182 | 598 | 511 | 1,295 | 265 | 6,927 |

**Paragraph** (194 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 51,848 | 451 | 415 | 76 | 742 | 1,662 | 1,686 | 2,774 | 535 | 20,077 |
| whole | 16 | 14,621 | 264 | 299 | 48 | 502 | 1,134 | 1,244 | 2,107 | 515 | 19,995 |
| 640 × 400 | 8 | 16,967 | 147 | 221 | 40 | 178 | 597 | 560 | 1,425 | 295 | 6,446 |
| 640 × 400 | 16 | 5,183 | 217 | 225 | 37 | 187 | 703 | 574 | 1,362 | 282 | 6,714 |

**Glyph rounded** (2223 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 69,529 | 420 | 458 | 58 | 618 | 1,588 | 1,878 | 3,149 | 1,134 | 24,558 |
| whole | 16 | 21,039 | 472 | 604 | 80 | 1,079 | 2,282 | 1,898 | 3,059 | 1,059 | 24,554 |
| 640 × 400 | 8 | 23,885 | 154 | 290 | 44 | 206 | 700 | 621 | 1,718 | 596 | 8,102 |
| 640 × 400 | 16 | 7,647 | 159 | 232 | 42 | 218 | 671 | 575 | 1,562 | 578 | 8,419 |

**Line rounded** (209 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 67,686 | 638 | 489 | 90 | 987 | 2,254 | 2,124 | 3,135 | 885 | 25,040 |
| whole | 16 | 18,862 | 438 | 402 | 58 | 852 | 1,789 | 1,703 | 2,596 | 840 | 25,059 |
| 640 × 400 | 8 | 23,256 | 204 | 260 | 41 | 202 | 735 | 579 | 1,487 | 418 | 8,136 |
| 640 × 400 | 16 | 6,878 | 236 | 225 | 41 | 216 | 739 | 616 | 1,489 | 416 | 8,455 |

**Paragraph rounded** (194 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 67,686 | 536 | 432 | 80 | 803 | 1,885 | 1,765 | 2,944 | 887 | 25,042 |
| whole | 16 | 18,689 | 430 | 388 | 55 | 650 | 1,569 | 1,487 | 2,362 | 838 | 25,033 |
| 640 × 400 | 8 | 23,256 | 178 | 221 | 41 | 189 | 642 | 547 | 1,503 | 417 | 8,124 |
| 640 × 400 | 16 | 6,844 | 199 | 202 | 40 | 196 | 648 | 529 | 1,395 | 404 | 8,447 |

### Recording steps

"damage rects" is the number of damage rectangles of the step.

**Typing**

| text as | step | T | damage rects | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| glyph | 1 | 8 | 3 | 74 | 132 | 228 | 42 | 73 | 510 | 361 | 862 | 221 | 739 |
| glyph | 1 | 16 | 3 | 60 | 156 | 225 | 40 | 78 | 530 | 373 | 896 | 232 | 845 |
| glyph | 15 | 8 | 3 | 74 | 96 | 115 | 31 | 48 | 302 | 193 | 694 | 199 | 199 |
| glyph | 15 | 16 | 3 | 49 | 224 | 179 | 43 | 94 | 582 | 441 | 959 | 248 | 254 |
| glyph | 29 | 8 | 3 | 29 | 136 | 154 | 37 | 68 | 428 | 282 | 770 | 206 | 169 |
| glyph | 29 | 16 | 3 | 20 | 216 | 177 | 43 | 91 | 563 | 387 | 965 | 205 | 192 |
| line | 1 | 8 | 4 | 716 | 132 | 200 | 38 | 73 | 463 | 322 | 637 | 85 | 1,320 |
| line | 1 | 16 | 4 | 269 | 333 | 298 | 44 | 125 | 844 | 683 | 1,019 | 84 | 1,558 |
| line | 15 | 8 | 4 | 938 | 201 | 205 | 46 | 99 | 581 | 422 | 729 | 99 | 478 |
| line | 15 | 16 | 4 | 346 | 355 | 219 | 47 | 131 | 789 | 611 | 954 | 101 | 681 |
| line | 29 | 8 | 4 | 54 | 95 | 106 | 28 | 43 | 290 | 190 | 497 | 63 | 31 |
| line | 29 | 16 | 4 | 22 | 125 | 116 | 30 | 54 | 346 | 231 | 548 | 45 | 38 |
| paragraph | 1 | 8 | 3 | 1,938 | 200 | 291 | 46 | 138 | 708 | 543 | 1,137 | 141 | 1,832 |
| paragraph | 1 | 16 | 3 | 704 | 246 | 242 | 40 | 149 | 694 | 553 | 1,214 | 141 | 2,099 |
| paragraph | 15 | 8 | 3 | 1,941 | 196 | 285 | 43 | 134 | 698 | 535 | 869 | 124 | 895 |
| paragraph | 15 | 16 | 3 | 701 | 289 | 187 | 43 | 170 | 721 | 583 | 902 | 149 | 1,182 |
| paragraph | 29 | 8 | 4 | 2,587 | 170 | 264 | 42 | 137 | 640 | 508 | 862 | 118 | 1,201 |
| paragraph | 29 | 16 | 4 | 907 | 273 | 275 | 40 | 160 | 781 | 666 | 1,254 | 148 | 1,480 |

**Scroll**

| text as | step | T | damage rects | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| glyph | 1 | 8 | 1 | 27,456 | 219 | 374 | 43 | 230 | 904 | 804 | 1,912 | 637 | 9,523 |
| glyph | 1 | 16 | 1 | 9,316 | 201 | 281 | 46 | 266 | 826 | 775 | 1,816 | 606 | 9,643 |
| glyph | 15 | 8 | 1 | 28,593 | 243 | 411 | 47 | 245 | 975 | 824 | 1,976 | 676 | 9,808 |
| glyph | 15 | 16 | 1 | 9,876 | 230 | 312 | 45 | 323 | 944 | 936 | 1,962 | 637 | 10,021 |
| glyph | 29 | 8 | 1 | 28,477 | 221 | 380 | 44 | 237 | 905 | 892 | 2,000 | 668 | 9,803 |
| glyph | 29 | 16 | 1 | 9,868 | 229 | 308 | 48 | 319 | 933 | 875 | 2,049 | 643 | 10,009 |
| line | 1 | 8 | 1 | 25,386 | 223 | 261 | 43 | 212 | 783 | 610 | 1,634 | 376 | 9,962 |
| line | 1 | 16 | 1 | 7,269 | 244 | 268 | 42 | 243 | 845 | 621 | 1,497 | 360 | 10,085 |
| line | 15 | 8 | 1 | 26,338 | 247 | 299 | 44 | 238 | 856 | 699 | 1,681 | 388 | 10,270 |
| line | 15 | 16 | 1 | 7,647 | 261 | 269 | 43 | 251 | 847 | 819 | 1,661 | 358 | 10,485 |
| line | 29 | 8 | 1 | 26,267 | 257 | 298 | 42 | 228 | 848 | 643 | 1,682 | 387 | 10,260 |
| line | 29 | 16 | 1 | 7,627 | 223 | 240 | 42 | 220 | 750 | 629 | 1,511 | 364 | 10,469 |
| paragraph | 1 | 8 | 1 | 25,382 | 238 | 293 | 47 | 233 | 856 | 619 | 1,587 | 358 | 9,952 |
| paragraph | 1 | 16 | 1 | 7,122 | 261 | 268 | 40 | 240 | 843 | 804 | 1,618 | 351 | 10,072 |
| paragraph | 15 | 8 | 1 | 26,332 | 239 | 296 | 41 | 236 | 838 | 751 | 1,705 | 375 | 10,263 |
| paragraph | 15 | 16 | 1 | 7,450 | 269 | 257 | 43 | 248 | 848 | 821 | 1,683 | 356 | 10,483 |
| paragraph | 29 | 8 | 1 | 26,263 | 241 | 298 | 44 | 238 | 852 | 840 | 1,754 | 371 | 10,251 |
| paragraph | 29 | 16 | 1 | 7,409 | 265 | 265 | 41 | 245 | 840 | 822 | 1,661 | 361 | 10,472 |

**Drag**

| text as | step | T | damage rects | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| glyph | 1 | 8 | 4 | 30,497 | 221 | 382 | 47 | 255 | 932 | 939 | 2,081 | 680 | 10,646 |
| glyph | 1 | 16 | 4 | 10,230 | 228 | 299 | 49 | 343 | 953 | 895 | 1,966 | 628 | 10,895 |
| glyph | 15 | 8 | 4 | 31,811 | 243 | 386 | 47 | 256 | 964 | 882 | 2,054 | 686 | 11,046 |
| glyph | 15 | 16 | 4 | 10,664 | 210 | 287 | 48 | 301 | 864 | 910 | 1,934 | 632 | 11,184 |
| glyph | 29 | 8 | 4 | 32,522 | 243 | 382 | 44 | 250 | 950 | 881 | 2,037 | 700 | 11,266 |
| glyph | 29 | 16 | 4 | 10,973 | 232 | 316 | 52 | 348 | 970 | 1,076 | 2,126 | 648 | 11,407 |
| line | 1 | 8 | 14 | 28,351 | 283 | 337 | 50 | 290 | 977 | 1,084 | 2,055 | 412 | 11,094 |
| line | 1 | 16 | 14 | 8,145 | 273 | 271 | 44 | 267 | 880 | 922 | 1,746 | 387 | 11,337 |
| line | 15 | 8 | 14 | 29,606 | 276 | 310 | 48 | 287 | 936 | 966 | 1,920 | 416 | 11,511 |
| line | 15 | 16 | 14 | 8,460 | 295 | 300 | 45 | 309 | 978 | 932 | 1,750 | 388 | 11,646 |
| line | 29 | 8 | 14 | 30,184 | 254 | 300 | 48 | 243 | 862 | 867 | 1,855 | 414 | 11,760 |
| line | 29 | 16 | 14 | 8,710 | 263 | 275 | 44 | 263 | 877 | 845 | 1,736 | 396 | 11,897 |
| paragraph | 1 | 8 | 28 | 28,346 | 277 | 325 | 44 | 282 | 962 | 873 | 1,864 | 398 | 11,077 |
| paragraph | 1 | 16 | 28 | 7,984 | 268 | 270 | 44 | 267 | 871 | 851 | 1,750 | 370 | 11,345 |
| paragraph | 15 | 8 | 28 | 29,604 | 276 | 324 | 47 | 289 | 964 | 871 | 1,868 | 393 | 11,514 |
| paragraph | 15 | 16 | 28 | 8,300 | 295 | 289 | 45 | 267 | 930 | 857 | 1,775 | 379 | 11,650 |
| paragraph | 29 | 8 | 28 | 30,180 | 263 | 297 | 48 | 263 | 880 | 963 | 1,908 | 406 | 11,743 |
| paragraph | 29 | 16 | 28 | 8,553 | 262 | 273 | 43 | 261 | 866 | 850 | 1,743 | 382 | 11,893 |

### Which renderer is fastest, by wall time

| kind of frame | frames | fastest (frames) | `metal` over the fastest | slowest (frames) | `cpu` over `metal` |
|---|---|---|---|---|---|
| whole surface | 12 | `simd` 12 | 2.78 to 5.19 | `cpu` 12 | 6.74 to 10.60 |
| 640 × 400 | 12 | `simd` 12 | 2.70 to 5.25 | `cpu` 12 | 3.68 to 6.05 |
| typing steps | 18 | `simd` 13, `cpu` 5 | 3.49 to 16.15 | `metal` 10, `cpu` 8 | 0.06 to 2.07 |
| scroll steps | 18 | `simd` 18 | 2.92 to 4.72 | `cpu` 18 | 4.88 to 6.93 |
| drag steps | 18 | `simd` 18 | 2.91 to 4.99 | `cpu` 18 | 5.12 to 6.85 |

- **Whole surface and 640 × 400** (24 frames): `simd` is fastest on
  every frame. `metal` takes 2.78 to 5.19 times `simd`'s time on the
  whole surface and 2.70 to 5.25 times at 640 × 400. `cpu` is slowest on
  every frame, at 6.74 to 10.60 times `metal`'s time on the whole
  surface and 3.68 to 6.05 times at 640 × 400.
- **Scroll and drag steps** (36 frames): `simd` is fastest on every
  frame; `metal` takes 2.92 to 4.72 times its time on scroll and 2.91 to
  4.99 times on drag; `cpu` takes 4.88 to 6.93 times `metal`'s.
- **Typing steps** (18 frames, 20 to 2,587 keys): `simd` is fastest on
  13 and `cpu` on 5 (Glyph steps 15 at T = 8 and 29 at both sizes, Line
  step 29 at both sizes; on Glyph step 15 at T = 8 `cpu` and `simd` are
  within 1%). `metal` takes 3.49 to 16.15 times the fastest renderer's
  time and is the slowest renderer on 10 of the 18 frames. Its wall time
  on typing is 497 to 1,254 µs, against 45 to 248 µs for `simd`.
- `metal`'s unsampled command-buffer time alone exceeds `simd`'s whole
  wall time on 76 of 78 frames (the two exceptions are within 3%). Its
  wall time exceeds its command-buffer time by 306 to 1,270 µs.

### Agreement with earlier figures

- `cpu` and `simd` agree with [s3-timing.md](s3-timing.md): at T = 16,
  `simd`'s medians are 1.06 to 1.17 times S3's for the nine multi-app
  rows S3 reports, and `cpu`'s are 1.01 to 1.04 times S3's four.
- `metal`'s figures here do not agree with the companion report's
  back-to-back figures for the same renderer code (its run was at
  `a620013`; the renderer code changed after it only to add item 9's
  level types). On Glyph, whole surface, T = 16, every stage here is
  1.26 (segment) to 2.10 (place) times the companion's, and the
  unsampled command buffer 2.19 times (1,603 against 732 µs); on Glyph
  rounded the factors are 1.98 to 2.65. `metal`'s wall time on the
  twelve multi-app frames at T = 16 is 1.55 to 2.24 times the
  companion's back-to-back wall time with the copy back, and 0.43 to
  0.70 times its wall time at one frame per 16.7 ms. These frames ran
  between `cpu` renders of up to 25 ms, so the GPU here was idle between
  `metal` renders for longer than back to back and shorter than at
  16.7 ms. That this explains the difference is not established: the
  run records no clock state. The stage shares (items 2 and 3) agree
  with the companion's: on Glyph, whole surface, T = 16, composite is
  0.479 of the sampled command buffer here and 0.469 there, place and
  sort 0.479 here and 0.467 there.

## 2. Whether composite is where the time goes

Composite's share is its median GPU time over the sampled command
buffer's median, per frame; "largest stage" counts the frames on which
each stage has the largest median.

| kind of frame | T | frames | composite share | median | largest stage (frames) |
| --- | --- | --- | --- | --- | --- |
| whole surface | 8 | 6 | 0.39 to 0.45 | 0.43 | composite 6 |
| whole surface | 16 | 6 | 0.41 to 0.48 | 0.46 | composite 6 |
| 640 × 400 | 8 | 6 | 0.28 to 0.30 | 0.29 | sort 6 |
| 640 × 400 | 16 | 6 | 0.27 to 0.35 | 0.30 | sort 3, place 2, composite 1 |
| typing steps | 8 | 9 | 0.14 to 0.21 | 0.16 | sort 9 |
| typing steps | 16 | 9 | 0.15 to 0.24 | 0.16 | place 7, sort 2 |
| scroll steps | 8 | 9 | 0.25 to 0.28 | 0.27 | sort 9 |
| scroll steps | 16 | 9 | 0.28 to 0.34 | 0.29 | sort 5, composite 2, place 2 |
| drag steps | 8 | 9 | 0.26 to 0.31 | 0.29 | sort 9 |
| drag steps | 16 | 9 | 0.29 to 0.36 | 0.31 | composite 4, sort 3, place 2 |

Composite's share of the render's GPU time is 0.14 to 0.48 over the 78
frames and below one half on every frame. On the whole surface it is
0.39 to 0.48 and composite is the largest of the four stages on all 12
frames. On damage-sized frames it is 0.14 to 0.36, and place or sort is
the largest stage on 59 of the 66; composite is the largest on 7 (one
640 × 400 frame, two scroll steps and four drag steps, all at T = 16).
With each row's fastest run in place of its median the ranges are
similar: 0.41 to 0.50 on the whole surface, 0.27 to 0.34 at 640 × 400
and 0.11 to 0.34 on the recording steps.

`spinext/reports/s2.md` based S4's order (composite first) on compositing
being where the work is, measured on `cpu`, and says that if S4's stage
timings contradict that (compositing not dominant on Metal), that is a
change of plan and the run stops for Josh. **That condition holds.**
On `metal`, composite is at most 0.36 of the GPU time of any
damage-sized frame, where place and sort together take 0.55 to 0.75
(item 3); on whole-surface frames it is the largest stage but less than
half of the GPU time. By s2.md's rule this is a change of plan and the
run stops for Josh.

## 3. Place and sort in a damage-sized frame

s2.md would reconsider option (e), a persistent key index (keeping keys
between frames, so that keys of unchanged instances need not be placed
and sorted again), if place and sort together take more than about a
fifth of a damage-sized frame; it calls that threshold a judgment, not
a measurement. Two measures of "a frame" follow: the sampled command
buffer, and `metal`'s wall time (the sampled stages over the unsampled
renderer's wall time, as the program computes it).

| kind of frame | T | frames | place + sort, of GPU | median | place + sort, of `metal` wall | median |
| --- | --- | --- | --- | --- | --- | --- |
| whole surface | 8 | 6 | 0.49 to 0.55 | 0.51 | 0.27 to 0.36 | 0.32 |
| whole surface | 16 | 6 | 0.47 to 0.52 | 0.49 | 0.27 to 0.35 | 0.31 |
| 640 × 400 | 8 | 6 | 0.61 to 0.63 | 0.63 | 0.26 to 0.31 | 0.27 |
| 640 × 400 | 16 | 6 | 0.57 to 0.64 | 0.62 | 0.25 to 0.35 | 0.30 |
| typing steps | 8 | 9 | 0.68 to 0.72 | 0.69 | 0.30 to 0.56 | 0.43 |
| typing steps | 16 | 9 | 0.66 to 0.75 | 0.70 | 0.40 to 0.62 | 0.44 |
| scroll steps | 8 | 9 | 0.62 to 0.67 | 0.64 | 0.30 to 0.33 | 0.31 |
| scroll steps | 16 | 9 | 0.57 to 0.63 | 0.62 | 0.26 to 0.34 | 0.31 |
| drag steps | 8 | 9 | 0.62 to 0.66 | 0.64 | 0.29 to 0.32 | 0.31 |
| drag steps | 16 | 9 | 0.55 to 0.63 | 0.61 | 0.26 to 0.34 | 0.31 |

On all 66 damage-sized frames place and sort together exceed a fifth by
both measures: 0.55 to 0.75 of the sampled command buffer, and 0.25 to
0.62 of `metal`'s wall time. The threshold s2.md set for reconsidering
option (e) is passed on every damage-sized frame.

What an index would save depends on how place and sort scale with the
keys, which this data shows only in part. On the typing steps, with 20
to 2,587 keys, place takes 95 to 355 µs and sort 106 to 298 µs; on
Glyph at 640 × 400 and T = 8, with 17,596 keys, they take 149 and 281
µs; on Glyph rounded, whole surface, T = 8, with 69,529 keys, 420 and
458 µs. Place and sort at a few dozen keys take times of the same order
as at tens of thousands; item 4 shows the same for the sort alone. How
much of each stage's time an index would remove is not measured.

## 4. The sort at the scenes' counts

Two measurements. The frame's own sort is the sort stage of item 1,
inside the render's command buffer, with markers. Separately, the
program sorted, alone in a command buffer of its own with the count read
on the GPU (`sort_indirect`), the keys the staged model placed for each
render configuration, and the pieces of each multi-app scene's largest
and median fill, with three configurations of `spinext-sort`: the path
`metal` uses (ranking scatter, threadgroup count, direct write; here
"chosen") with blocks of 1024 keys and of 256, and the look-back path
with its default options and blocks of 2048 (design/006 Q5). Its time
is the command buffer's GPU time, median of 31 runs.

The model's keys are sorted on bits 21 to 63 (design/006's key layout)
and the pieces on bits 30 to 63. Since design/007 `metal` sorts keys and
pieces packed into the bits a frame or batch uses, with fewer passes;
the standalone rows therefore time more passes than the frame's sort
runs, and are a comparison of the three sort configurations, not a
measurement of the frame's sort.

Render keys, 78 key sets grouped by count (µs; ratios per key set):

| keys sorted | key sets | chosen, blocks of 1024 | look-back, blocks of 2048 | chosen, blocks of 256 | look-back over chosen | 256 over 1024 | the frame's sort stage |
|---|---|---|---|---|---|---|---|
| 20 to 999 (20 to 938) | 15 | 226 to 358 | 94 to 195 | 224 to 353 | 0.40 to 0.55 | 0.84 to 1.01 | 106 to 298 |
| 1,000 to 9,999 (1,938 to 9,876) | 24 | 274 to 349 | 226 to 304 | 261 to 316 | 0.75 to 0.92 | 0.88 to 0.98 | 187 to 377 |
| 10,000 to 29,999 (10,230 to 29,606) | 28 | 316 to 379 | 277 to 306 | 267 to 350 | 0.79 to 0.90 | 0.85 to 0.96 | 221 to 604 |
| 30,000 to 69,529 (30,180 to 69,529) | 11 | 370 to 405 | 301 to 325 | 334 to 449 | 0.80 to 0.84 | 0.90 to 1.14 | 297 to 489 |

- Look-back with blocks of 2048 is the fastest of the three on 76 of the
  78 key sets, at 0.40 to 0.92 of the chosen path's time; the chosen
  path with blocks of 256 is fastest on the other 2 (Glyph at 640 × 400,
  T = 8, and Line scroll step 15, T = 16). Look-back's advantage is
  largest below 1,000 keys (0.40 to 0.55).
- The chosen path takes 226 µs or more at every count, including 20
  keys, and 405 µs at 69,529: from 20 to 69,529 keys its time does not
  double. At fewer than 100 keys its medians fall in two groups, 226 to
  238 µs and 284 to 349 µs, with no relation to the count.
- Blocks of 256 against 1024: 0.84 to 1.01 of the time below 30,000
  keys, 0.90 to 1.14 above.
- The frame's sort stage takes 106 to 604 µs over the 78 frames.

Pieces (µs):

| scene | input | pieces | chosen 1024 | look-back 2048 | chosen 256 |
|---|---|---|---|---|---|
| glyph | pieces_largest | 3,286 | 262 | 213 | 246 |
| glyph | pieces_median | 56 | 190 | 82 | 193 |
| line | pieces_largest | 5,953 | 276 | 231 | 260 |
| line | pieces_median | 528 | 230 | 122 | 208 |
| paragraph | pieces_largest | 26,111 | 321 | 266 | 285 |
| paragraph | pieces_median | 354 | 214 | 104 | 199 |
| glyph-rounded | pieces_largest | 3,286 | 267 | 216 | 248 |
| glyph-rounded | pieces_median | 56 | 195 | 84 | 194 |
| line-rounded | pieces_largest | 5,953 | 277 | 229 | 262 |
| line-rounded | pieces_median | 528 | 226 | 120 | 204 |
| paragraph-rounded | pieces_largest | 26,111 | 316 | 265 | 285 |
| paragraph-rounded | pieces_median | 357 | 212 | 105 | 200 |

On pieces too, look-back is fastest on every input, at 0.43 to 0.53 of
the chosen path's time for the median fills (56 to 528 pieces) and 0.81
to 0.84 for the largest (3,286 to 26,111 pieces).

Design/006 Q5 is to be revisited from this item. The data measures the
three configurations on design/006's key layout only; it does not decide
Q5.

## 5. Clip keys

Each rounded scene is the plain scene with each window's group clipped,
so the extra keys of a rounded frame are its clip keys. "place + sort"
is the sum of the two stages' medians (µs) from the sampled renderer.

| scene | damage | T | keys, plain | keys, rounded | clip keys | clip keys over keys | clip span keys over clip keys | place + sort, plain | place + sort, rounded | rounded over plain |
|---|---|---|---|---|---|---|---|---|---|---|
| Glyph | whole | 8 | 53,691 | 69,529 | 15,838 | 0.228 | 0.976 | 795 | 878 | 1.10 |
| Glyph | whole | 16 | 16,971 | 21,039 | 4,068 | 0.193 | 0.953 | 791 | 1,077 | 1.36 |
| Glyph | 640 × 400 | 8 | 17,596 | 23,885 | 6,289 | 0.263 | 0.976 | 430 | 444 | 1.03 |
| Glyph | 640 × 400 | 16 | 5,986 | 7,647 | 1,661 | 0.217 | 0.954 | 661 | 391 | 0.59 |
| Line | whole | 8 | 51,848 | 67,686 | 15,838 | 0.234 | 0.976 | 822 | 1,127 | 1.37 |
| Line | whole | 16 | 14,794 | 18,862 | 4,068 | 0.216 | 0.953 | 561 | 840 | 1.50 |
| Line | 640 × 400 | 8 | 16,967 | 23,256 | 6,289 | 0.270 | 0.976 | 384 | 464 | 1.21 |
| Line | 640 × 400 | 16 | 5,217 | 6,878 | 1,661 | 0.241 | 0.954 | 383 | 460 | 1.20 |
| Paragraph | whole | 8 | 51,848 | 67,686 | 15,838 | 0.234 | 0.976 | 867 | 968 | 1.12 |
| Paragraph | whole | 16 | 14,621 | 18,689 | 4,068 | 0.218 | 0.953 | 563 | 817 | 1.45 |
| Paragraph | 640 × 400 | 8 | 16,967 | 23,256 | 6,289 | 0.270 | 0.976 | 368 | 399 | 1.08 |
| Paragraph | 640 × 400 | 16 | 5,183 | 6,844 | 1,661 | 0.243 | 0.954 | 442 | 401 | 0.91 |

- Clip keys are 0.19 to 0.27 of the keys of the rounded frames (1,661 to
  15,838 clip keys); 0.95 to 0.98 of them are span keys. design/005
  reconsiders building rounded rectangles from shared corner pieces if
  clip keys cost more than a few percent of a frame: by count they are
  above a few percent of the keys. The recording steps have no
  clip keys (their scenes have no rounded windows).
- Rounded over plain, place and sort take 0.59 to 1.50 times as long
  (median 1.16) for 1.24 to 1.37 times the keys. Two of the twelve pairs
  are below 1 (Glyph at 640 × 400, T = 16: 0.59; Paragraph at 640 × 400,
  T = 16: 0.91), which the clip keys cannot cause; the spread described
  under "Data and conditions" is larger than the effect on those pairs.
  The data does not separate clip keys' share of place and sort time
  from that spread on single pairs; over the twelve pairs the median
  increase is 16% of the plain frame's place and sort time.

## 6. Rasterize per fill and batched

Every fill of a multi-app scene rasterized on a renderer holding no
rasters, wall time in µs, median of 31 runs (the rasters released after
each run, untimed). `metal`'s `rasterize()` only queues the fill since
design/007, so `metal`'s rows time the queueing and the `flush()` that
rasterizes the queue on the GPU and waits, together: "per fill" is one
`rasterize()` call per fill and then one flush; "batched" is one
`rasterize_all()` call and then one flush. `simd` and `cpu` rasterize
inside the call; `simd`'s `rasterize_all` is the default of one call per
fill (its parallel override, D-26, is deferred), and `cpu` has per fill
only. "pieces" counts the pieces of every fill as the staged model
emits them.

| scene | fills | segments | pieces | `metal` per fill | `metal` batched | `simd` per fill | `simd` batched | `cpu` per fill |
|---|---|---|---|---|---|---|---|---|
| glyph | 385 | 11,693 | 41,609 | 2,135 | 1,788 | 1,098 | 1,092 | 3,527 |
| line | 122 | 73,709 | 180,876 | 3,376 | 2,722 | 2,643 | 2,681 | 17,112 |
| paragraph | 107 | 78,165 | 190,981 | 4,194 | 3,794 | 3,382 | 3,376 | 18,750 |
| glyph-rounded | 386 | 11,733 | 42,837 | 2,163 | 1,858 | 1,129 | 1,120 | 3,639 |
| line-rounded | 123 | 73,749 | 182,104 | 3,318 | 2,595 | 2,701 | 2,735 | 17,229 |
| paragraph-rounded | 108 | 78,205 | 192,209 | 4,209 | 3,279 | 3,379 | 3,399 | 18,876 |

- `metal` batched is faster than `metal` per fill on every scene: per
  fill takes 1.11 to 1.28 times as long.
- `metal` batched against `simd`: 1.64 and 1.66 times `simd`'s time on
  Glyph and Glyph rounded (385 and 386 fills, 30 segments per fill on
  average); 0.95 to 1.12 times on the Line and Paragraph scenes (107 to
  123 fills, 600 to 731 segments per fill on average). `simd`'s
  per-fill and batched times agree within 1%, as its batched method is
  the per-fill default.
- `cpu` takes 1.96 to 6.64 times `metal` batched.
- `metal`'s batched rows vary by 1.55 to 1.91 between the fastest and
  slowest run, `simd`'s by 1.03 to 1.15. `metal` batched's fastest run
  is below `simd`'s median on every scene (Glyph 1,036 against 1,092
  µs).

## 7. Key counts beside `cpu`'s counters

Columns from `cpu` are its counters for the same frame
(`spinext/COUNTERS.md`): `keys_damage` (instance keys in D_T),
`clip_keys_damage`, edge and span keys and their clip counterparts,
`keys_skipped`, the tiles of D_T, the tiles of D_T with at least one key
("tiles touched"), the most keys in one tile, and `keys_all` (instance
keys on the whole surface). "equal" is yes when `metal`'s keys equal the
staged model's and both equal `keys_damage + clip_keys_damage`.

| scene | damage | T | `metal` keys | model keys | `keys_damage` | `clip_keys_damage` | equal | edge | span | clip edge | clip span | `keys_skipped` | tiles of D_T | tiles touched | most keys in a tile | `keys_all` |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Glyph | whole | 8 | 53,691 | 53,691 | 53,691 | 0 | yes | 8,904 | 44,787 | 0 | 0 | 0 | 16,000 | 14,741 | 12 | 53,691 |
| Glyph | whole | 16 | 16,971 | 16,971 | 16,971 | 0 | yes | 5,437 | 11,534 | 0 | 0 | 0 | 4,000 | 3,710 | 19 | 16,971 |
| Glyph | 640 × 400 | 8 | 17,596 | 17,596 | 17,596 | 0 | yes | 2,806 | 14,790 | 0 | 0 | 0 | 4,131 | 4,131 | 12 | 53,691 |
| Glyph | 640 × 400 | 16 | 5,986 | 5,986 | 5,986 | 0 | yes | 1,845 | 4,141 | 0 | 0 | 0 | 1,066 | 1,066 | 19 | 16,971 |
| Line | whole | 8 | 51,848 | 51,848 | 51,848 | 0 | yes | 7,061 | 44,787 | 0 | 0 | 0 | 16,000 | 14,741 | 10 | 51,848 |
| Line | whole | 16 | 14,794 | 14,794 | 14,794 | 0 | yes | 3,260 | 11,534 | 0 | 0 | 0 | 4,000 | 3,710 | 12 | 14,794 |
| Line | 640 × 400 | 8 | 16,967 | 16,967 | 16,967 | 0 | yes | 2,177 | 14,790 | 0 | 0 | 0 | 4,131 | 4,131 | 10 | 51,848 |
| Line | 640 × 400 | 16 | 5,217 | 5,217 | 5,217 | 0 | yes | 1,076 | 4,141 | 0 | 0 | 0 | 1,066 | 1,066 | 12 | 14,794 |
| Paragraph | whole | 8 | 51,848 | 51,848 | 51,848 | 0 | yes | 7,061 | 44,787 | 0 | 0 | 0 | 16,000 | 14,741 | 10 | 51,848 |
| Paragraph | whole | 16 | 14,621 | 14,621 | 14,621 | 0 | yes | 3,087 | 11,534 | 0 | 0 | 0 | 4,000 | 3,710 | 12 | 14,621 |
| Paragraph | 640 × 400 | 8 | 16,967 | 16,967 | 16,967 | 0 | yes | 2,177 | 14,790 | 0 | 0 | 0 | 4,131 | 4,131 | 10 | 51,848 |
| Paragraph | 640 × 400 | 16 | 5,183 | 5,183 | 5,183 | 0 | yes | 1,042 | 4,141 | 0 | 0 | 0 | 1,066 | 1,066 | 12 | 14,621 |
| Glyph rounded | whole | 8 | 69,529 | 69,529 | 53,691 | 15,838 | yes | 8,904 | 44,787 | 384 | 15,454 | 7 | 16,000 | 14,741 | 12 | 53,691 |
| Glyph rounded | whole | 16 | 21,039 | 21,039 | 16,971 | 4,068 | yes | 5,437 | 11,534 | 193 | 3,875 | 3 | 4,000 | 3,710 | 19 | 16,971 |
| Glyph rounded | 640 × 400 | 8 | 23,885 | 23,885 | 17,596 | 6,289 | yes | 2,806 | 14,790 | 148 | 6,141 | 1 | 4,131 | 4,131 | 12 | 53,691 |
| Glyph rounded | 640 × 400 | 16 | 7,647 | 7,647 | 5,986 | 1,661 | yes | 1,845 | 4,141 | 76 | 1,585 | 1 | 1,066 | 1,066 | 19 | 16,971 |
| Line rounded | whole | 8 | 67,686 | 67,686 | 51,848 | 15,838 | yes | 7,061 | 44,787 | 384 | 15,454 | 7 | 16,000 | 14,741 | 10 | 51,848 |
| Line rounded | whole | 16 | 18,862 | 18,862 | 14,794 | 4,068 | yes | 3,260 | 11,534 | 193 | 3,875 | 3 | 4,000 | 3,710 | 12 | 14,794 |
| Line rounded | 640 × 400 | 8 | 23,256 | 23,256 | 16,967 | 6,289 | yes | 2,177 | 14,790 | 148 | 6,141 | 1 | 4,131 | 4,131 | 10 | 51,848 |
| Line rounded | 640 × 400 | 16 | 6,878 | 6,878 | 5,217 | 1,661 | yes | 1,076 | 4,141 | 76 | 1,585 | 1 | 1,066 | 1,066 | 12 | 14,794 |
| Paragraph rounded | whole | 8 | 67,686 | 67,686 | 51,848 | 15,838 | yes | 7,061 | 44,787 | 384 | 15,454 | 7 | 16,000 | 14,741 | 10 | 51,848 |
| Paragraph rounded | whole | 16 | 18,689 | 18,689 | 14,621 | 4,068 | yes | 3,087 | 11,534 | 193 | 3,875 | 3 | 4,000 | 3,710 | 12 | 14,621 |
| Paragraph rounded | 640 × 400 | 8 | 23,256 | 23,256 | 16,967 | 6,289 | yes | 2,177 | 14,790 | 148 | 6,141 | 1 | 4,131 | 4,131 | 10 | 51,848 |
| Paragraph rounded | 640 × 400 | 16 | 6,844 | 6,844 | 5,183 | 1,661 | yes | 1,042 | 4,141 | 76 | 1,585 | 1 | 1,066 | 1,066 | 12 | 14,621 |

Recording steps (`keys_damage` equals `metal`'s keys and
`clip_keys_damage` is 0 on every step):

| recording | text as | T | keys, step 1 | step 15 | step 29 | span keys over keys | keys over `keys_all` | tiles of D_T | most keys in a tile |
|---|---|---|---|---|---|---|---|---|---|
| typing | glyph | 8 | 74 | 74 | 29 | 0.62 to 0.70 | 0.001 | 9 to 14 | 4 to 9 |
| typing | glyph | 16 | 60 | 49 | 20 | 0.40 to 0.55 | 0.001 to 0.003 | 4 to 8 | 6 to 11 |
| typing | line | 8 | 716 | 938 | 54 | 0.67 to 0.74 | 0.001 to 0.018 | 18 to 186 | 4 to 10 |
| typing | line | 16 | 269 | 346 | 22 | 0.55 to 0.68 | 0.001 to 0.023 | 6 to 64 | 5 to 10 |
| typing | paragraph | 8 | 1,938 | 1,941 | 2,587 | 0.75 to 0.76 | 0.037 to 0.050 | 402 to 536 | 10 |
| typing | paragraph | 16 | 704 | 701 | 907 | 0.68 to 0.69 | 0.048 to 0.062 | 136 to 170 | 10 |
| scroll | glyph | 8 | 27,456 | 28,593 | 28,477 | 0.75 to 0.76 | 0.503 to 0.518 | 4,556 to 4,760 | 12 |
| scroll | glyph | 16 | 9,316 | 9,876 | 9,868 | 0.56 to 0.57 | 0.535 to 0.557 | 1,156 to 1,224 | 17 to 20 |
| scroll | line | 8 | 25,386 | 26,338 | 26,267 | 0.81 to 0.82 | 0.488 to 0.503 | 4,556 to 4,760 | 10 to 11 |
| scroll | line | 16 | 7,269 | 7,647 | 7,627 | 0.72 to 0.73 | 0.491 to 0.511 | 1,156 to 1,224 | 11 to 13 |
| scroll | paragraph | 8 | 25,382 | 26,332 | 26,263 | 0.81 to 0.82 | 0.488 to 0.503 | 4,556 to 4,760 | 10 to 11 |
| scroll | paragraph | 16 | 7,122 | 7,450 | 7,409 | 0.74 | 0.486 to 0.505 | 1,156 to 1,224 | 11 to 12 |
| drag | glyph | 8 | 30,497 | 31,811 | 32,522 | 0.77 | 0.558 to 0.596 | 5,329 | 12 |
| drag | glyph | 16 | 10,230 | 10,664 | 10,973 | 0.58 to 0.59 | 0.592 to 0.632 | 1,369 | 18 |
| drag | line | 8 | 28,351 | 29,606 | 30,184 | 0.83 | 0.546 to 0.582 | 5,329 | 10 to 11 |
| drag | line | 16 | 8,145 | 8,460 | 8,710 | 0.73 to 0.74 | 0.552 to 0.588 | 1,369 | 12 |
| drag | paragraph | 8 | 28,346 | 29,604 | 30,180 | 0.83 | 0.546 to 0.582 | 5,329 | 10 to 11 |
| drag | paragraph | 16 | 7,984 | 8,300 | 8,553 | 0.75 | 0.547 to 0.584 | 1,369 | 12 |

- `metal`'s keys, the model's keys and `cpu`'s counted keys are equal on
  all 78 frames, and on every frame edge plus span keys equal
  `keys_damage`.
- `keys_skipped` is 0 except on the rounded scenes, where it is 1 to 7.
  It is `cpu`'s count of keys whose instance is inside a group whose
  clip skips the tile, which a pipeline that knew each clip's tiles when
  placing need not place; it is not the opaque skip of item 8.
- A damage-sized frame places, as `keys_damage` over `keys_all`, 0.33
  to 0.35 of the whole surface's instance keys at 640 × 400, 0.49 to
  0.63 on the scroll and drag steps and at most 0.062 on the typing
  steps.

## 8. Keys beneath opaque content

The model counts, for each damaged tile, the keys in the tile's sorted
run before its last *opaque root key*: an instance key whose instance
has opacity 255 and an opaque colour, whose raster covers every pixel of
the tile on the surface with coverage 255 inside its clip rectangle,
and every group of whose chain has opacity 255 and no clip or a clip
that covers the tile fully, so that the instance composites onto the
root level and hides everything beneath it (SPEC R41). The share is
that count over the frame's keys. It is computed on the CPU from the
model's frame; it measures what stopping below opaque content could
leave out, not time.

| scene | damage | T | keys | beneath an opaque root key | share |
|---|---|---|---|---|---|
| Glyph | whole | 8 | 53,691 | 27,686 | 0.516 |
| Glyph | whole | 16 | 16,971 | 7,577 | 0.446 |
| Glyph | 640 × 400 | 8 | 17,596 | 10,849 | 0.617 |
| Glyph | 640 × 400 | 16 | 5,986 | 3,394 | 0.567 |
| Line | whole | 8 | 51,848 | 27,185 | 0.524 |
| Line | whole | 16 | 14,794 | 6,988 | 0.472 |
| Line | 640 × 400 | 8 | 16,967 | 10,593 | 0.624 |
| Line | 640 × 400 | 16 | 5,217 | 3,065 | 0.588 |
| Paragraph | whole | 8 | 51,848 | 27,185 | 0.524 |
| Paragraph | whole | 16 | 14,621 | 6,933 | 0.474 |
| Paragraph | 640 × 400 | 8 | 16,967 | 10,593 | 0.624 |
| Paragraph | 640 × 400 | 16 | 5,183 | 3,031 | 0.585 |
| Glyph rounded | whole | 8 | 69,529 | 43,095 | 0.620 |
| Glyph rounded | whole | 16 | 21,039 | 11,365 | 0.540 |
| Glyph rounded | 640 × 400 | 8 | 23,885 | 17,103 | 0.716 |
| Glyph rounded | 640 × 400 | 16 | 7,647 | 5,037 | 0.659 |
| Line rounded | whole | 8 | 67,686 | 42,594 | 0.629 |
| Line rounded | whole | 16 | 18,862 | 10,778 | 0.571 |
| Line rounded | 640 × 400 | 8 | 23,256 | 16,847 | 0.724 |
| Line rounded | 640 × 400 | 16 | 6,878 | 4,708 | 0.684 |
| Paragraph rounded | whole | 8 | 67,686 | 42,594 | 0.629 |
| Paragraph rounded | whole | 16 | 18,689 | 10,723 | 0.574 |
| Paragraph rounded | 640 × 400 | 8 | 23,256 | 16,847 | 0.724 |
| Paragraph rounded | 640 × 400 | 16 | 6,844 | 4,674 | 0.683 |

Recording steps, share at steps 1, 15 and 29:

| recording | text as | share at T = 8 (steps 1, 15, 29) | share at T = 16 |
|---|---|---|---|
| typing | glyph | 0.68, 0.73, 0.34 | 0.60, 0.57, 0.25 |
| typing | line | 0.63, 0.66, 0.35 | 0.62, 0.64, 0.32 |
| typing | paragraph | 0.62, 0.62, 0.64 | 0.59, 0.59, 0.59 |
| scroll | glyph | 0.65, 0.64, 0.64 | 0.55, 0.53, 0.53 |
| scroll | line | 0.68, 0.67, 0.67 | 0.62, 0.60, 0.61 |
| scroll | paragraph | 0.68, 0.67, 0.67 | 0.63, 0.61, 0.61 |
| drag | glyph | 0.64, 0.65, 0.65 | 0.54, 0.56, 0.56 |
| drag | line | 0.66, 0.68, 0.68 | 0.60, 0.62, 0.61 |
| drag | paragraph | 0.66, 0.68, 0.68 | 0.61, 0.62, 0.62 |

The share is 0.45 to 0.52 on the plain scenes' whole surface, 0.54 to
0.63 on the rounded scenes' whole surface, 0.57 to 0.72 at 640 × 400,
0.53 to 0.68 on scroll and drag steps and 0.25 to 0.73 on typing steps.

What `metal` does now: design/007 built the exact form of this skip.
Place marks a key *solid* when its raster covers the whole tile with no
edge in it, its colour and opacity are opaque, no clip rectangle cuts
the tile, and every group of its chain has opacity 255 and no clip or a
clip covering the tile fully; segment moves the tile's range start up
to the last solid key (or to the clip key of the outermost clipped group
on that key's chain), and composite starts there. The skip is on in
every `metal` render of this run. The program does not record how many
keys `metal` skipped, and no row times a render with the skip off, so
this data shows no time saved by the skip. For comparison, the companion's stage-timing
data (`spinext/reports/data/p13-reference/stages.tsv`, its header) gives
the keys `metal` skipped on the retained whole-surface Glyph frames at
T = 16: 7,491 of 16,971 keys (0.441) on Glyph, where the model's count
here is 7,577 (0.446), and 7,699 of 21,039 (0.366) on Glyph rounded,
where the model's count is 11,365 (0.540). The two counts differ in
their conditions: the skip keeps everything from the outermost clipped
group's clip key on and needs a tile with no edge of the solid key's
raster, while the model counts every key before the opaque key. On the
rounded scene, where every window is a clipped group, the skip leaves
out 0.677 of what the model counts. The two runs differ (the
companion's was back to back), but the counts do not depend on timing.

## 9. Composite with the two timing-only level types

Two compile-time variants of the composite kernel's level type and blend
functions (D-27, OQ-28): 16-bit integer levels (**int16**) and
**float16** levels. Each ran on a renderer of its own with the same
markers as the sampled renderer, interleaved with the others in every
run, after the exact sampled renderer. They are not renderers: no
correctness test runs them and their pixels are not compared with
`cpu`'s. One untimed render of each variant per configuration was
compared with the exact mode's frame (which equals `cpu`'s) over D_T;
the pixels outside D_T were checked to be unchanged.

Composite's GPU time in µs, median of 31 runs and fastest run, and the
pixel differences (multi-app scenes):

| scene | damage | T | composite, exact | int16 | float16 | exact, fastest run | int16 | float16 | pixels of D_T | differing, int16 | differing, float16 | largest channel difference |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Glyph | whole | 8 | 668 | 575 | 667 | 413 | 425 | 415 | 1,024,000 | 25,029 | 27,459 | 1 |
| Glyph | whole | 16 | 791 | 810 | 795 | 422 | 414 | 413 | 1,024,000 | 25,029 | 27,459 | 1 |
| Glyph | 640 × 400 | 8 | 190 | 177 | 173 | 159 | 159 | 156 | 264,384 | 3,978 | 4,105 | 1 |
| Glyph | 640 × 400 | 16 | 407 | 333 | 253 | 171 | 168 | 166 | 272,896 | 4,186 | 4,324 | 1 |
| Line | whole | 8 | 701 | 572 | 721 | 419 | 417 | 421 | 1,024,000 | 25,029 | 27,459 | 1 |
| Line | whole | 16 | 503 | 507 | 586 | 431 | 428 | 417 | 1,024,000 | 25,029 | 27,459 | 1 |
| Line | 640 × 400 | 8 | 189 | 166 | 165 | 162 | 154 | 156 | 264,384 | 3,978 | 4,105 | 1 |
| Line | 640 × 400 | 16 | 182 | 178 | 173 | 165 | 158 | 165 | 272,896 | 4,186 | 4,324 | 1 |
| Paragraph | whole | 8 | 742 | 754 | 746 | 417 | 426 | 425 | 1,024,000 | 25,029 | 27,459 | 1 |
| Paragraph | whole | 16 | 502 | 505 | 592 | 424 | 408 | 425 | 1,024,000 | 25,029 | 27,459 | 1 |
| Paragraph | 640 × 400 | 8 | 178 | 166 | 170 | 160 | 157 | 159 | 264,384 | 3,978 | 4,105 | 1 |
| Paragraph | 640 × 400 | 16 | 187 | 179 | 179 | 169 | 164 | 170 | 272,896 | 4,186 | 4,324 | 1 |
| Glyph rounded | whole | 8 | 618 | 632 | 628 | 464 | 466 | 460 | 1,024,000 | 25,143 | 27,592 | 1 |
| Glyph rounded | whole | 16 | 1,079 | 910 | 1,092 | 465 | 435 | 444 | 1,024,000 | 25,143 | 27,592 | 1 |
| Glyph rounded | 640 × 400 | 8 | 206 | 197 | 192 | 172 | 164 | 163 | 264,384 | 3,978 | 4,105 | 1 |
| Glyph rounded | 640 × 400 | 16 | 218 | 213 | 206 | 179 | 171 | 173 | 272,896 | 4,186 | 4,324 | 1 |
| Line rounded | whole | 8 | 987 | 938 | 999 | 467 | 456 | 456 | 1,024,000 | 25,143 | 27,592 | 1 |
| Line rounded | whole | 16 | 852 | 857 | 843 | 467 | 467 | 475 | 1,024,000 | 25,143 | 27,592 | 1 |
| Line rounded | 640 × 400 | 8 | 202 | 185 | 186 | 169 | 162 | 163 | 264,384 | 3,978 | 4,105 | 1 |
| Line rounded | 640 × 400 | 16 | 216 | 198 | 197 | 176 | 169 | 168 | 272,896 | 4,186 | 4,324 | 1 |
| Paragraph rounded | whole | 8 | 803 | 1,001 | 997 | 452 | 455 | 458 | 1,024,000 | 25,143 | 27,592 | 1 |
| Paragraph rounded | whole | 16 | 650 | 655 | 653 | 442 | 440 | 455 | 1,024,000 | 25,143 | 27,592 | 1 |
| Paragraph rounded | 640 × 400 | 8 | 189 | 168 | 170 | 164 | 162 | 164 | 264,384 | 3,978 | 4,105 | 1 |
| Paragraph rounded | 640 × 400 | 16 | 196 | 178 | 178 | 172 | 169 | 167 | 272,896 | 4,186 | 4,324 | 1 |

By kind of frame (ratios are variant over exact, per frame; the last
three columns are the differing pixels as a share of the pixels of D_T,
and the largest difference in one 8-bit channel):

| kind of frame | frames | int16 over exact, medians | median | float16 over exact, medians | median | int16 over exact, fastest runs | float16 over exact, fastest runs | differing pixels over D_T, int16 | float16 | largest channel difference |
|---|---|---|---|---|---|---|---|---|---|---|
| whole surface | 12 | 0.82 to 1.25 | 1.01 | 0.99 to 1.24 | 1.01 | 0.94 to 1.03 | 0.96 to 1.03 | 0.024 to 0.025 | 0.027 | 1 |
| 640 × 400 | 12 | 0.82 to 0.98 | 0.93 | 0.62 to 0.96 | 0.92 | 0.95 to 1.00 | 0.95 to 1.01 | 0.015 | 0.016 | 1 |
| typing steps | 18 | 0.92 to 1.06 | 0.98 | 0.93 to 1.16 | 1.00 | 0.77 to 1.19 | 0.91 to 1.22 | 0.017 to 0.080 | 0.018 to 0.076 | 1 |
| scroll steps | 18 | 0.86 to 1.05 | 0.99 | 0.91 to 1.08 | 0.97 | 0.91 to 1.01 | 0.91 to 1.01 | 0.067 to 0.069 | 0.068 to 0.070 | 1 |
| drag steps | 18 | 0.97 to 1.52 | 0.99 | 0.86 to 1.52 | 0.98 | 0.96 to 1.03 | 0.96 to 1.02 | 0.057 to 0.060 | 0.064 to 0.079 | 1 |

- Time. Over the 78 frames, int16's composite median is 0.82 to 1.52
  times the exact mode's (median 0.98) and float16's 0.62 to 1.52
  (median 0.98); with fastest runs, 0.77 to 1.19 (median 0.98) and 0.91
  to 1.22 (median 0.99). The fastest-run ratios are within 5% of 1 on 66
  (int16) and 68 (float16) of the 78 frames. The exact mode's own
  composite varies by 1.10 to 2.38 between its median and its fastest
  run. float16 over int16, fastest runs: 0.93 to 1.26, median 1.01.
  At 640 × 400 both variants are faster than the exact mode in their
  medians on every frame (0.62 to 0.98), and their fastest-run ratios
  are 0.95 to 1.01; the exact renderer always ran before the variants in
  each run, and the data does not separate that order from the level
  type.
- What this shows: on these frames, changing the level type to 16-bit
  integers or float16 changes composite's time by less than the run's
  spread; neither variant is measurably slower than the exact mode, and
  neither is measurably faster than the other. This is the first data
  for OQ-28 and decides nothing.
- Pixels. Every variant frame differs from the exact mode by at most 1
  in any channel. int16 changes 0.015 to 0.080 of the pixels of D_T and
  float16 0.016 to 0.079: on the whole surface 25,029 (int16) and 27,459
  (float16) of 1,024,000 pixels on the plain scenes, and 25,143 and
  27,592 on the rounded scenes, the same at T = 8 and 16.

## 10. What was not measured

- **`metal` back to back or paced.** The rows here interleave `metal`
  with CPU renders; the GPU's clock state was not recorded, and the
  difference from the companion's back-to-back figures (item 1) is not
  explained by measurement. Every figure here is from one run; no second
  run measures run-to-run agreement of the medians.
- **`render_in_place`** (no copy back) and `metal`'s CPU time: only
  `render()`'s wall time was timed. Wall time minus command-buffer time
  (306 to 1,270 µs) is not a CPU measurement.
- **Unsampled stage times.** Stage times come only from the sampled
  renderer, whose markers serialize the stages. "place" is everything
  between the first two markers: `encode_place`'s dispatches (count,
  scan, write) and whatever it encodes to hand the key count to the
  later stages' parameters; these are not separated. The stage medians
  sum to 0.92 to 1.01 of the sampled command buffer's median.
- **The frame's sort passes.** The number of radix passes the frame's
  sort ran (which depends on the packed key width) is not recorded.
  Item 4's standalone sorts use design/006's key layout (bits 21 to 63
  for keys, 30 to 63 for pieces), not the packed keys `metal` sorts, and
  include a command buffer's fixed cost.
- **Rasterize by stage.** Item 6 has wall time only; the rasterize
  chain's per-stage GPU time is in the companion report for Glyph only.
- **The opaque skip's saving.** No render was timed with the skip off,
  and `metal`'s own count of skipped keys was not recorded in this run.
- **Clip keys' time on its own.** Clip keys were not timed separately
  from the rest of place and sort; item 5 compares the plain and rounded
  scenes, whose difference on single pairs is within the spread.
- **The order of the row kinds within a run.** The exact sampled
  renderer always ran before the two level-type variants; its effect on
  item 9 is not separated.
- **Correctness of the level-type variants.** By design (D-27) not
  checked against `cpu`; only their difference from the exact mode was
  counted.
- **Not timed at all:** T = 4; a fixed small damage on the multi-app
  scenes (S3's 32 × 32); recording steps other than 1, 15 and 29;
  scenes with nested groups; `simd`'s parallel `rasterize_all` (D-26,
  deferred).
