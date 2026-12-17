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

The run reported here is the second of this program. The first (commit
`a290a11`, data in git at `e5dc599`) was followed by a round of review
fixes to the renderer and to the program's notes; the program was then
run again and its output replaced the first run's files. Every figure
below is from the second run. The section "Against the earlier run"
says which figures moved between the two.

## Data and conditions

Data: `spinext/reports/s4-data/`, eight TSV files, each beginning with
comment lines that name the commit, date, machine, load and columns:
`item1-render.tsv` (all render times), `items2-3-shares.tsv` and
`item5-clips.tsv` (derived from item 1's and item 7's rows by the
program), `item4-sort.tsv`, `item6-rasterize.tsv`, `item7-keys.tsv`,
`item8-opaque.tsv` and `item9-levels.tsv`. Every figure below was
computed from these files; ratios and shares are ratios of medians
unless marked otherwise.

- Commit `e0f0867`; run at 2026-12-17 14:59 UTC.
- Apple M1 Max, 64 GiB, macOS 26.6.2 (25G83); release build.
- Each of the 84 configurations (78 render configurations and 6
  rasterize configurations) ran in its own child process with every
  `MTL_*` variable removed, so Metal's API and shader validation were
  off. The run paused 90 s before the first child and 2 s before each
  child. It took 246 s after the first pause. The 1-, 5- and 15-minute
  load averages were 1.28, 1.50 and 1.97 at its start and 1.48, 1.46
  and 1.79 at its end.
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
configurations of (median / fastest run) is 1.20 for `metal`'s wall
time, 1.50 for its command-buffer time and 1.30 for composite's time,
and reaches 1.75, 2.12 and 1.94. For `cpu` it is 1.00 (largest 1.22) and
for `simd` 1.13 (largest 2.34). Some `metal` comparisons between rows
are therefore not monotonic where one would expect them to be: for
example drag step 15 with text as paragraphs takes 856 µs of sampled
command-buffer time at T = 8 and 1,187 µs at T = 16, with 29,604 keys at
T = 8 and 8,300 at T = 16. Single-row comparisons of `metal` figures
below carry that spread; statements are made on ranges over many rows
where possible.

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
  sampled over unsampled is 0.87 to 1.66, median 1.11.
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
| whole | 8 | 53,691 | 291 | 387 | 50 | 482 | 1,242 | 1,181 | 2,093 | 751 | 20,103 |
| whole | 16 | 16,971 | 236 | 391 | 47 | 516 | 1,210 | 1,346 | 2,223 | 707 | 19,504 |
| 640 × 400 | 8 | 17,596 | 134 | 277 | 40 | 180 | 646 | 555 | 1,440 | 467 | 6,423 |
| 640 × 400 | 16 | 5,986 | 142 | 227 | 42 | 204 | 628 | 518 | 1,352 | 451 | 6,664 |

**Line** (209 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 51,848 | 318 | 314 | 51 | 487 | 1,196 | 1,174 | 2,147 | 525 | 20,000 |
| whole | 16 | 14,794 | 258 | 297 | 46 | 510 | 1,125 | 1,298 | 2,192 | 507 | 19,995 |
| 640 × 400 | 8 | 16,967 | 146 | 217 | 40 | 178 | 600 | 515 | 1,342 | 292 | 6,441 |
| 640 × 400 | 16 | 5,217 | 191 | 196 | 40 | 188 | 620 | 504 | 1,322 | 290 | 6,715 |

**Paragraph** (194 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 51,848 | 317 | 316 | 53 | 632 | 1,311 | 1,260 | 2,173 | 525 | 19,994 |
| whole | 16 | 14,621 | 281 | 313 | 47 | 552 | 1,232 | 1,275 | 2,090 | 506 | 19,989 |
| 640 × 400 | 8 | 16,967 | 146 | 217 | 40 | 178 | 596 | 512 | 1,341 | 291 | 6,450 |
| 640 × 400 | 16 | 5,183 | 185 | 196 | 40 | 184 | 620 | 506 | 1,312 | 284 | 6,714 |

**Glyph rounded** (2223 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 69,529 | 475 | 462 | 64 | 617 | 1,626 | 1,856 | 2,902 | 1,107 | 24,572 |
| whole | 16 | 21,039 | 350 | 480 | 54 | 680 | 1,644 | 1,482 | 2,480 | 1,053 | 24,545 |
| 640 × 400 | 8 | 23,885 | 151 | 281 | 43 | 189 | 680 | 588 | 1,493 | 590 | 8,098 |
| 640 × 400 | 16 | 7,647 | 154 | 206 | 42 | 199 | 614 | 603 | 1,398 | 579 | 8,413 |

**Line rounded** (209 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 67,686 | 473 | 355 | 68 | 618 | 1,535 | 1,730 | 2,689 | 906 | 25,052 |
| whole | 16 | 18,862 | 415 | 402 | 60 | 847 | 1,752 | 1,580 | 2,472 | 851 | 25,060 |
| 640 × 400 | 8 | 23,256 | 231 | 290 | 45 | 224 | 834 | 807 | 1,545 | 414 | 8,122 |
| 640 × 400 | 16 | 6,878 | 202 | 202 | 40 | 195 | 651 | 528 | 1,359 | 408 | 8,450 |

**Paragraph rounded** (194 instances)

| damage | T | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|
| whole | 8 | 67,686 | 605 | 480 | 79 | 799 | 1,998 | 1,908 | 2,869 | 889 | 25,063 |
| whole | 16 | 18,689 | 334 | 332 | 50 | 767 | 1,502 | 1,672 | 2,518 | 849 | 25,056 |
| 640 × 400 | 8 | 23,256 | 172 | 218 | 42 | 186 | 627 | 609 | 1,446 | 417 | 8,118 |
| 640 × 400 | 16 | 6,844 | 196 | 201 | 41 | 194 | 647 | 520 | 1,324 | 401 | 8,440 |

### Recording steps

"damage rects" is the number of damage rectangles of the step.

**Typing**

| text as | step | T | damage rects | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| glyph | 1 | 8 | 3 | 74 | 190 | 311 | 44 | 88 | 677 | 510 | 848 | 237 | 736 |
| glyph | 1 | 16 | 3 | 60 | 250 | 321 | 46 | 107 | 773 | 590 | 922 | 246 | 850 |
| glyph | 15 | 8 | 3 | 74 | 117 | 139 | 35 | 65 | 375 | 226 | 598 | 191 | 194 |
| glyph | 15 | 16 | 3 | 49 | 292 | 235 | 50 | 115 | 738 | 557 | 907 | 250 | 262 |
| glyph | 29 | 8 | 3 | 29 | 213 | 233 | 47 | 92 | 632 | 452 | 820 | 219 | 179 |
| glyph | 29 | 16 | 3 | 20 | 289 | 231 | 47 | 119 | 728 | 551 | 920 | 203 | 199 |
| line | 1 | 8 | 4 | 716 | 153 | 240 | 40 | 83 | 547 | 408 | 701 | 79 | 1,326 |
| line | 1 | 16 | 4 | 269 | 231 | 248 | 40 | 109 | 659 | 508 | 822 | 85 | 1,428 |
| line | 15 | 8 | 4 | 938 | 102 | 131 | 33 | 69 | 354 | 235 | 533 | 87 | 442 |
| line | 15 | 16 | 4 | 346 | 171 | 137 | 34 | 81 | 443 | 317 | 610 | 89 | 623 |
| line | 29 | 8 | 4 | 54 | 176 | 200 | 45 | 82 | 539 | 379 | 671 | 62 | 34 |
| line | 29 | 16 | 4 | 22 | 190 | 160 | 38 | 79 | 497 | 338 | 653 | 46 | 41 |
| paragraph | 1 | 8 | 3 | 1,938 | 150 | 254 | 40 | 117 | 594 | 411 | 780 | 123 | 1,827 |
| paragraph | 1 | 16 | 3 | 704 | 190 | 205 | 39 | 127 | 583 | 456 | 1,102 | 134 | 2,061 |
| paragraph | 15 | 8 | 3 | 1,941 | 198 | 296 | 47 | 135 | 702 | 538 | 895 | 121 | 892 |
| paragraph | 15 | 16 | 3 | 701 | 243 | 182 | 43 | 154 | 649 | 490 | 815 | 137 | 1,177 |
| paragraph | 29 | 8 | 4 | 2,587 | 198 | 294 | 47 | 154 | 724 | 567 | 883 | 121 | 1,199 |
| paragraph | 29 | 16 | 4 | 907 | 204 | 219 | 39 | 129 | 612 | 464 | 788 | 143 | 1,479 |

**Scroll**

| text as | step | T | damage rects | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| glyph | 1 | 8 | 1 | 27,456 | 202 | 332 | 43 | 196 | 808 | 732 | 1,605 | 644 | 9,515 |
| glyph | 1 | 16 | 1 | 9,316 | 152 | 232 | 41 | 220 | 660 | 572 | 1,473 | 599 | 9,624 |
| glyph | 15 | 8 | 1 | 28,593 | 183 | 331 | 43 | 212 | 788 | 722 | 1,658 | 679 | 9,794 |
| glyph | 15 | 16 | 1 | 9,876 | 194 | 275 | 44 | 280 | 816 | 629 | 1,530 | 625 | 10,002 |
| glyph | 29 | 8 | 1 | 28,477 | 209 | 375 | 45 | 243 | 909 | 802 | 1,670 | 657 | 9,790 |
| glyph | 29 | 16 | 1 | 9,868 | 194 | 276 | 43 | 278 | 811 | 761 | 1,627 | 622 | 10,016 |
| line | 1 | 8 | 1 | 25,386 | 209 | 262 | 42 | 206 | 748 | 625 | 1,488 | 376 | 9,953 |
| line | 1 | 16 | 1 | 7,269 | 229 | 270 | 42 | 244 | 808 | 853 | 1,648 | 354 | 10,073 |
| line | 15 | 8 | 1 | 26,338 | 237 | 279 | 45 | 235 | 795 | 753 | 1,623 | 379 | 10,273 |
| line | 15 | 16 | 1 | 7,647 | 199 | 237 | 41 | 227 | 733 | 587 | 1,430 | 363 | 10,493 |
| line | 29 | 8 | 1 | 26,267 | 231 | 296 | 44 | 231 | 840 | 820 | 1,644 | 390 | 10,251 |
| line | 29 | 16 | 1 | 7,627 | 200 | 239 | 40 | 243 | 752 | 594 | 1,437 | 358 | 10,467 |
| paragraph | 1 | 8 | 1 | 25,382 | 214 | 259 | 42 | 209 | 746 | 636 | 1,529 | 367 | 9,953 |
| paragraph | 1 | 16 | 1 | 7,122 | 211 | 233 | 41 | 218 | 732 | 600 | 1,433 | 349 | 10,074 |
| paragraph | 15 | 8 | 1 | 26,332 | 276 | 333 | 51 | 274 | 965 | 748 | 1,642 | 380 | 10,281 |
| paragraph | 15 | 16 | 1 | 7,450 | 247 | 268 | 45 | 249 | 840 | 615 | 1,525 | 353 | 10,484 |
| paragraph | 29 | 8 | 1 | 26,263 | 240 | 273 | 42 | 229 | 809 | 739 | 1,521 | 375 | 10,261 |
| paragraph | 29 | 16 | 1 | 7,409 | 245 | 291 | 47 | 287 | 901 | 805 | 1,649 | 349 | 10,470 |

**Drag**

| text as | step | T | damage rects | keys | place | sort | segment | composite | command buffer, sampled | command buffer | `metal` wall | `simd` wall | `cpu` wall |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| glyph | 1 | 8 | 4 | 30,497 | 173 | 315 | 43 | 217 | 782 | 694 | 1,737 | 662 | 10,653 |
| glyph | 1 | 16 | 4 | 10,230 | 230 | 302 | 47 | 334 | 925 | 875 | 1,759 | 636 | 10,889 |
| glyph | 15 | 8 | 4 | 31,811 | 230 | 374 | 46 | 251 | 927 | 848 | 1,740 | 669 | 11,039 |
| glyph | 15 | 16 | 4 | 10,664 | 219 | 309 | 48 | 346 | 951 | 902 | 1,782 | 643 | 11,175 |
| glyph | 29 | 8 | 4 | 32,522 | 251 | 370 | 45 | 251 | 945 | 953 | 1,880 | 713 | 11,695 |
| glyph | 29 | 16 | 4 | 10,973 | 201 | 284 | 45 | 292 | 846 | 817 | 1,725 | 652 | 11,402 |
| line | 1 | 8 | 14 | 28,351 | 268 | 311 | 47 | 250 | 898 | 852 | 1,761 | 403 | 11,089 |
| line | 1 | 16 | 14 | 8,145 | 267 | 289 | 44 | 271 | 909 | 851 | 1,664 | 383 | 11,353 |
| line | 15 | 8 | 14 | 29,606 | 247 | 301 | 47 | 253 | 865 | 875 | 1,783 | 405 | 11,537 |
| line | 15 | 16 | 14 | 8,460 | 255 | 291 | 45 | 273 | 895 | 913 | 1,776 | 399 | 11,641 |
| line | 29 | 8 | 14 | 30,184 | 256 | 302 | 48 | 250 | 872 | 869 | 1,752 | 418 | 11,750 |
| line | 29 | 16 | 14 | 8,710 | 239 | 275 | 44 | 269 | 844 | 893 | 1,795 | 403 | 11,894 |
| paragraph | 1 | 8 | 28 | 28,346 | 272 | 304 | 44 | 249 | 882 | 864 | 1,699 | 389 | 11,089 |
| paragraph | 1 | 16 | 28 | 7,984 | 277 | 300 | 45 | 301 | 928 | 903 | 1,773 | 368 | 11,350 |
| paragraph | 15 | 8 | 28 | 29,604 | 243 | 298 | 44 | 250 | 856 | 871 | 1,756 | 399 | 11,512 |
| paragraph | 15 | 16 | 28 | 8,300 | 343 | 362 | 48 | 392 | 1,187 | 1,111 | 1,967 | 375 | 11,661 |
| paragraph | 29 | 8 | 28 | 30,180 | 256 | 300 | 46 | 244 | 867 | 849 | 1,710 | 410 | 11,772 |
| paragraph | 29 | 16 | 28 | 8,553 | 247 | 275 | 45 | 265 | 851 | 926 | 1,805 | 388 | 11,898 |

### Which renderer is fastest, by wall time

| kind of frame | frames | fastest (frames) | `metal` over the fastest | slowest (frames) | `cpu` over `metal` |
|---|---|---|---|---|---|
| whole surface | 12 | `simd` 12 | 2.35 to 4.32 | `cpu` 12 | 8.47 to 10.14 |
| 640 × 400 | 12 | `simd` 12 | 2.42 to 4.62 | `cpu` 12 | 4.46 to 6.37 |
| typing steps | 18 | `simd` 14, `cpu` 4 | 3.13 to 19.79 | `metal` 10, `cpu` 8 | 0.05 to 2.34 |
| scroll steps | 18 | `simd` 18 | 2.44 to 4.73 | `cpu` 18 | 5.86 to 7.34 |
| drag steps | 18 | `simd` 18 | 2.60 to 5.25 | `cpu` 18 | 5.93 to 6.89 |

- **Whole surface and 640 × 400** (24 frames): `simd` is fastest on
  every frame. `metal` takes 2.35 to 4.32 times `simd`'s time on the
  whole surface and 2.42 to 4.62 times at 640 × 400. `cpu` is slowest on
  every frame, at 8.47 to 10.14 times `metal`'s time on the whole
  surface and 4.46 to 6.37 times at 640 × 400.
- **Scroll and drag steps** (36 frames): `simd` is fastest on every
  frame; `metal` takes 2.44 to 4.73 times its time on scroll and 2.60 to
  5.25 times on drag; `cpu` takes 5.86 to 7.34 times `metal`'s.
- **Typing steps** (18 frames, 20 to 2,587 keys): `simd` is fastest on
  14 and `cpu` on 4 (Glyph step 29 and Line step 29, each at both tile
  sizes; on Glyph step 15 at T = 8 `simd` is fastest by under 2%, 191
  against 194 µs). `metal` takes 3.13 to 19.79 times the fastest
  renderer's time and is the slowest renderer on 10 of the 18 frames.
  Its wall time on typing is 533 to 1,102 µs, against 46 to 250 µs for
  `simd`.
- `metal`'s unsampled command-buffer time alone exceeds `simd`'s whole
  wall time on 76 of 78 frames (the two exceptions, Glyph rounded at
  640 × 400 and T = 8 and scroll step 1 with text as glyphs at T = 16,
  are within 5%). Its wall time exceeds its command-buffer time by 292
  to 1,046 µs.

### Against earlier figures

- `cpu` and `simd` beside [s3-timing.md](s3-timing.md): at T = 16,
  `simd`'s medians are 1.07 to 1.28 times S3's for the nine multi-app
  rows S3 reports at 8 threads (1.07 to 1.11 for eight of them; 1.28 for
  Line at 640 × 400, 290 against 226 µs), and `cpu`'s are 0.97 to 1.01
  times S3's four (Glyph and Line, whole and 640 × 400).
- `metal`'s figures here differ from the companion program's for the
  same commit (`e0f0867`; its runs, `reference-timing` and
  `stage_timing`, are in `spinext/reports/data/s4f-reference/`). That
  program renders back to back, or one frame every 16.7 ms, with the
  measuring thread at the user-interactive quality-of-service class (its
  files' headers say so; this program's headers record no class), and
  `reference-timing`'s medians are upper medians of 62 runs. On Glyph,
  whole surface, T = 16, each stage here is 1.23 (composite) to 1.55
  (place) times the companion's back-to-back stage time (`stages.tsv`,
  retained whole-surface frame), and the unsampled command buffer 1.83 times
  (1,346 against 736 µs); on Glyph rounded the stage factors are 1.39 to
  1.83 and the command buffer's 1.88. `metal`'s wall time on the twelve
  multi-app frames at T = 16 (whole surface and 640 × 400) is 1.60 to
  2.27 times the companion's back-to-back wall time with the copy back
  (`reference-timing.tsv`, frames `retained-whole` and `window`), and
  0.45 to 0.78 times its wall time at one frame per 16.7 ms. These
  frames ran between `cpu` renders of up to 25 ms, so the GPU here was
  idle between `metal` renders for longer than back to back and shorter
  than at 16.7 ms. That this explains the difference is not
  established: neither run records the GPU's clock state. The stage
  shares (items 2 and 3) differ from the companion's by less than 0.05
  on Glyph, whole surface, T = 16: composite is 0.427 of the sampled
  command buffer here and 0.472 there, place and sort 0.518 here and
  0.470 there.
- The companion's `gpu_render` rows (its `full` and `full-new` frames)
  are the render command buffer, which also carries the flush's
  rasterize chain (one command buffer per frame), so they are not a
  render's GPU time alone and are not compared here. The companion
  frames compared above, `retained-whole` and `window`, render only.

## 2. Whether composite is where the time goes

Composite's share is its median GPU time over the sampled command
buffer's median, per frame; "largest stage" counts the frames on which
each stage has the largest median.

| kind of frame | T | frames | composite share | median | largest stage (frames) |
| --- | --- | --- | --- | --- | --- |
| whole surface | 8 | 6 | 0.38 to 0.48 | 0.40 | composite 6 |
| whole surface | 16 | 6 | 0.41 to 0.51 | 0.45 | composite 6 |
| 640 × 400 | 8 | 6 | 0.27 to 0.30 | 0.29 | sort 6 |
| 640 × 400 | 16 | 6 | 0.30 to 0.32 | 0.30 | sort 5, place 1 |
| typing steps | 8 | 9 | 0.13 to 0.21 | 0.17 | sort 9 |
| typing steps | 16 | 9 | 0.14 to 0.24 | 0.17 | place 5, sort 4 |
| scroll steps | 8 | 9 | 0.24 to 0.30 | 0.28 | sort 9 |
| scroll steps | 16 | 9 | 0.30 to 0.34 | 0.32 | sort 6, composite 3 |
| drag steps | 8 | 9 | 0.27 to 0.29 | 0.28 | sort 9 |
| drag steps | 16 | 9 | 0.30 to 0.36 | 0.32 | composite 5, sort 4 |

Composite's share of the render's GPU time is 0.13 to 0.51 over the 78
frames and below one half on 77 of them; the exception is Paragraph
rounded, whole surface, T = 16, at 0.51. On the whole surface it is
0.38 to 0.51 and composite is the largest of the four stages on all 12
frames. On damage-sized frames it is 0.13 to 0.36, and place or sort is
the largest stage on 58 of the 66; composite is the largest on 8 (three
scroll steps and five drag steps, all at T = 16). With each row's
fastest run in place of its median the ranges are similar: 0.43 to 0.50
on the whole surface, 0.27 to 0.34 at 640 × 400 and 0.15 to 0.36 on the
recording steps.

`spinext/reports/s2.md` based S4's order (composite first) on compositing
being where the work is, measured on `cpu`, and says that if S4's stage
timings contradict that (compositing not dominant on Metal), that is a
change of plan and the run stops for Josh. **That condition holds on
this run.** On `metal`, composite is at most 0.36 of the GPU time of any
of the 66 damage-sized frames, where place and sort together take 0.56
to 0.74 (item 3), and composite is the largest stage on 8 of the 66; on
the 12 whole-surface frames it is the largest stage and 0.38 to 0.51 of
the GPU time. By s2.md's rule this is a change of plan on which the run
stops for Josh; the question is open with him.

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
| whole surface | 8 | 6 | 0.48 to 0.58 | 0.54 | 0.29 to 0.38 | 0.32 |
| whole surface | 16 | 6 | 0.44 to 0.52 | 0.49 | 0.25 to 0.33 | 0.28 |
| 640 × 400 | 8 | 6 | 0.61 to 0.64 | 0.62 | 0.27 to 0.34 | 0.28 |
| 640 × 400 | 16 | 6 | 0.59 to 0.63 | 0.61 | 0.26 to 0.30 | 0.29 |
| typing steps | 8 | 9 | 0.66 to 0.74 | 0.70 | 0.43 to 0.59 | 0.55 |
| typing steps | 16 | 9 | 0.65 to 0.74 | 0.70 | 0.36 to 0.62 | 0.54 |
| scroll steps | 8 | 9 | 0.63 to 0.66 | 0.63 | 0.31 to 0.37 | 0.32 |
| scroll steps | 16 | 9 | 0.58 to 0.62 | 0.59 | 0.26 to 0.34 | 0.31 |
| drag steps | 8 | 9 | 0.62 to 0.66 | 0.64 | 0.28 to 0.35 | 0.33 |
| drag steps | 16 | 9 | 0.56 to 0.62 | 0.61 | 0.28 to 0.36 | 0.30 |

On all 66 damage-sized frames place and sort together exceed a fifth by
both measures: 0.56 to 0.74 of the sampled command buffer, and 0.26 to
0.62 of `metal`'s wall time. The threshold s2.md set for reconsidering
option (e) is passed on every damage-sized frame.

What an index would save depends on how place and sort scale with the
keys, which this data shows only in part. On the typing steps, with 20
to 2,587 keys, place takes 102 to 292 µs and sort 131 to 321 µs; on
Glyph at 640 × 400 and T = 8, with 17,596 keys, they take 134 and 277
µs; on Glyph rounded, whole surface, T = 8, with 69,529 keys, 475 and
462 µs. Place and sort at a few dozen keys take times of the same order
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

What the standalone rows sort, as the program's notes state: the key
rows sort the model's unpacked keys, design/006's `KEY` layout, on bits
`KEY_SORT_LO` (21) to 63; the piece rows sort design/006's piece keys on
bits `PIECE_SORT_LO` (30) to 63. Since design/007 `metal` sorts keys and
pieces packed into the bits a frame or batch uses, which takes fewer
radix passes. The standalone sort therefore runs more passes than the
frame's sort. These rows measure the three sort configurations against
each other on the unpacked layout, at the frames' counts; they do not
measure the frame's sort, and the last column (the frame's sort stage)
is not a like-for-like comparison with them.

Render keys, 78 key sets grouped by count (µs; ratios per key set):

| keys sorted | key sets | chosen, blocks of 1024 | look-back, blocks of 2048 | chosen, blocks of 256 | look-back over chosen | 256 over 1024 | the frame's sort stage |
|---|---|---|---|---|---|---|---|
| 20 to 999 (20 to 938) | 15 | 228 to 548 | 95 to 239 | 226 to 546 | 0.40 to 0.53 | 0.80 to 1.00 | 131 to 321 |
| 1,000 to 9,999 (1,938 to 9,876) | 24 | 299 to 346 | 226 to 306 | 261 to 321 | 0.74 to 0.93 | 0.87 to 0.96 | 196 to 362 |
| 10,000 to 29,999 (10,230 to 29,606) | 28 | 347 to 380 | 292 to 308 | 303 to 347 | 0.79 to 0.86 | 0.83 to 0.93 | 217 to 480 |
| 30,000 to 69,529 (30,180 to 69,529) | 11 | 361 to 397 | 303 to 324 | 337 to 452 | 0.81 to 0.84 | 0.91 to 1.14 | 300 to 480 |

- Look-back with blocks of 2048 is the fastest of the three on 76 of the
  78 key sets, at 0.40 to 0.93 of the chosen path's time; the chosen
  path with blocks of 256 is fastest on the other 2 (Glyph rounded at
  640 × 400, T = 16, and Line scroll step 15, T = 16). Look-back's
  advantage is largest below 1,000 keys (0.40 to 0.53).
- The chosen path takes 228 µs or more at every count, including 20
  keys (239 µs), and 389 µs at 69,529 keys; its largest median, 548 µs,
  is at 74 keys (Glyph typing step 15, T = 8). At fewer than 100 keys
  its medians fall in two groups, 228 to 244 µs (5 key sets) and 380 to
  548 µs (3 key sets), with no relation to the count.
- Blocks of 256 against 1024: 0.80 to 1.00 of the time below 30,000
  keys, 0.91 to 1.14 above.
- The frame's sort stage takes 131 to 480 µs over the 78 frames.

Pieces (µs):

| scene | input | pieces | chosen 1024 | look-back 2048 | chosen 256 |
|---|---|---|---|---|---|
| glyph | pieces_largest | 3,286 | 268 | 213 | 243 |
| glyph | pieces_median | 56 | 194 | 83 | 194 |
| line | pieces_largest | 5,953 | 280 | 233 | 265 |
| line | pieces_median | 528 | 229 | 124 | 206 |
| paragraph | pieces_largest | 26,111 | 315 | 265 | 287 |
| paragraph | pieces_median | 354 | 214 | 104 | 197 |
| glyph-rounded | pieces_largest | 3,286 | 268 | 213 | 246 |
| glyph-rounded | pieces_median | 56 | 191 | 83 | 188 |
| line-rounded | pieces_largest | 5,953 | 277 | 231 | 262 |
| line-rounded | pieces_median | 528 | 227 | 124 | 207 |
| paragraph-rounded | pieces_largest | 26,111 | 315 | 264 | 289 |
| paragraph-rounded | pieces_median | 357 | 212 | 103 | 202 |

On pieces too, look-back is fastest on every input, at 0.43 to 0.54 of
the chosen path's time for the median fills (56 to 528 pieces) and 0.80
to 0.84 for the largest (3,286 to 26,111 pieces).

Design/006 Q5 is to be revisited from this item. The data measures the
three configurations on design/006's unpacked layout only, not on the
packed keys and pieces `metal` sorts; it does not decide Q5.

## 5. Clip keys

Each rounded scene is the plain scene with each window's group clipped,
so the extra keys of a rounded frame are its clip keys. "place + sort"
is the sum of the two stages' medians (µs) from the sampled renderer.

| scene | damage | T | keys, plain | keys, rounded | clip keys | clip keys over keys | clip span keys over clip keys | place + sort, plain | place + sort, rounded | rounded over plain |
|---|---|---|---|---|---|---|---|---|---|---|
| Glyph | whole | 8 | 53,691 | 69,529 | 15,838 | 0.228 | 0.976 | 679 | 936 | 1.38 |
| Glyph | whole | 16 | 16,971 | 21,039 | 4,068 | 0.193 | 0.953 | 627 | 830 | 1.32 |
| Glyph | 640 × 400 | 8 | 17,596 | 23,885 | 6,289 | 0.263 | 0.976 | 411 | 433 | 1.05 |
| Glyph | 640 × 400 | 16 | 5,986 | 7,647 | 1,661 | 0.217 | 0.954 | 369 | 360 | 0.98 |
| Line | whole | 8 | 51,848 | 67,686 | 15,838 | 0.234 | 0.976 | 632 | 829 | 1.31 |
| Line | whole | 16 | 14,794 | 18,862 | 4,068 | 0.216 | 0.953 | 555 | 817 | 1.47 |
| Line | 640 × 400 | 8 | 16,967 | 23,256 | 6,289 | 0.270 | 0.976 | 364 | 522 | 1.43 |
| Line | 640 × 400 | 16 | 5,217 | 6,878 | 1,661 | 0.241 | 0.954 | 388 | 404 | 1.04 |
| Paragraph | whole | 8 | 51,848 | 67,686 | 15,838 | 0.234 | 0.976 | 634 | 1,084 | 1.71 |
| Paragraph | whole | 16 | 14,621 | 18,689 | 4,068 | 0.218 | 0.953 | 594 | 665 | 1.12 |
| Paragraph | 640 × 400 | 8 | 16,967 | 23,256 | 6,289 | 0.270 | 0.976 | 363 | 390 | 1.08 |
| Paragraph | 640 × 400 | 16 | 5,183 | 6,844 | 1,661 | 0.243 | 0.954 | 381 | 397 | 1.04 |

- Clip keys are 0.19 to 0.27 of the keys of the rounded frames (1,661 to
  15,838 clip keys); 0.95 to 0.98 of them are span keys. design/005
  reconsiders building rounded rectangles from shared corner pieces if
  clip keys cost more than a few percent of a frame: by count they are
  above a few percent of the keys. The recording steps have no
  clip keys (their scenes have no rounded windows).
- Rounded over plain, place and sort take 0.98 to 1.71 times as long
  (median 1.22) for 1.24 to 1.37 times the keys. One of the twelve pairs
  is below 1 (Glyph at 640 × 400, T = 16: 0.98), which the clip keys
  cannot cause; the spread described under "Data and conditions" is
  larger than the effect on that pair. The data does not separate clip
  keys' share of place and sort time from that spread on single pairs;
  over the twelve pairs the median increase is 22% of the plain frame's
  place and sort time.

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
| glyph | 385 | 11,693 | 41,609 | 1,832 | 1,437 | 1,093 | 1,086 | 3,545 |
| line | 122 | 73,709 | 180,876 | 3,440 | 2,519 | 2,661 | 2,690 | 17,222 |
| paragraph | 107 | 78,165 | 190,981 | 4,105 | 3,668 | 3,371 | 3,348 | 18,865 |
| glyph-rounded | 386 | 11,733 | 42,837 | 1,953 | 1,604 | 1,139 | 1,130 | 3,648 |
| line-rounded | 123 | 73,749 | 182,104 | 3,085 | 2,564 | 2,710 | 2,732 | 17,321 |
| paragraph-rounded | 108 | 78,205 | 192,209 | 4,084 | 3,278 | 3,403 | 3,388 | 18,984 |

- `metal` batched is faster than `metal` per fill on every scene: per
  fill takes 1.12 to 1.37 times as long.
- `metal` batched against `simd`: 1.32 and 1.42 times `simd`'s time on
  Glyph and Glyph rounded (385 and 386 fills, 30 segments per fill on
  average); 0.94 to 1.10 times on the Line and Paragraph scenes (107 to
  123 fills, 600 to 731 segments per fill on average). `simd`'s
  per-fill and batched times agree within 1.1%, as its batched method is
  the per-fill default.
- `cpu` takes 2.27 to 6.84 times `metal` batched.
- `metal`'s batched rows vary by 1.62 to 1.92 between the fastest and
  slowest run, `simd`'s by 1.03 to 1.14. `metal` batched's fastest run
  is below `simd`'s median on every scene (Glyph 965 against 1,086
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
model's frame with the opaque skip off, as the program's notes state.
It measures what stopping below opaque content could leave out, not
time, and it is not the number of keys `metal` skips: `metal` skips
the keys under a key it has marked *solid*, a narrower condition
described below.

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

What `metal` does: design/007 built the exact form of this skip.
Place marks a key *solid* when its raster covers the whole tile with no
edge in it, its colour and opacity are opaque, no clip rectangle cuts
the tile, and every group of its chain has opacity 255 and no clip or a
clip covering the tile fully; segment moves the tile's range start up
to the last solid key (or to the clip key of the outermost clipped group
on that key's chain), and composite starts there. The skip is on in
every `metal` render of this run. The program does not record how many
keys `metal` skipped, and no row times a render with the skip off, so
this data shows no time saved by the skip.

For comparison, the companion program's stage data for the same commit
(`spinext/reports/data/s4f-reference/stages.tsv`, its header) gives the
keys `metal` skipped on the retained whole-surface frames at T = 16:
7,491 of 16,971 keys (0.441) on Glyph, where the model's count here is
7,577 (0.446), and 7,699 of 21,039 (0.366) on Glyph rounded, where the
model's count is 11,365 (0.540). The two counts differ in their
conditions: the skip keeps everything from the outermost clipped
group's clip key on and needs a tile with no edge of the solid key's
raster, while the model counts every key before the opaque root key.
On the rounded scene, where every window is a clipped group, the skip
leaves out 0.677 of what the model counts. The two programs' runs
differ (the companion's was back to back), but the counts do not depend
on timing.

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
| Glyph | whole | 8 | 482 | 495 | 564 | 424 | 432 | 421 | 1,024,000 | 25,029 | 27,459 | 1 |
| Glyph | whole | 16 | 516 | 521 | 517 | 422 | 415 | 433 | 1,024,000 | 25,029 | 27,459 | 1 |
| Glyph | 640 × 400 | 8 | 180 | 163 | 163 | 161 | 152 | 158 | 264,384 | 3,978 | 4,105 | 1 |
| Glyph | 640 × 400 | 16 | 204 | 174 | 175 | 170 | 165 | 164 | 272,896 | 4,186 | 4,324 | 1 |
| Line | whole | 8 | 487 | 486 | 568 | 436 | 420 | 418 | 1,024,000 | 25,029 | 27,459 | 1 |
| Line | whole | 16 | 510 | 506 | 525 | 444 | 439 | 412 | 1,024,000 | 25,029 | 27,459 | 1 |
| Line | 640 × 400 | 8 | 178 | 165 | 165 | 170 | 160 | 158 | 264,384 | 3,978 | 4,105 | 1 |
| Line | 640 × 400 | 16 | 188 | 168 | 174 | 177 | 163 | 162 | 272,896 | 4,186 | 4,324 | 1 |
| Paragraph | whole | 8 | 632 | 486 | 572 | 432 | 415 | 435 | 1,024,000 | 25,029 | 27,459 | 1 |
| Paragraph | whole | 16 | 552 | 502 | 506 | 416 | 414 | 422 | 1,024,000 | 25,029 | 27,459 | 1 |
| Paragraph | 640 × 400 | 8 | 178 | 166 | 162 | 171 | 160 | 156 | 264,384 | 3,978 | 4,105 | 1 |
| Paragraph | 640 × 400 | 16 | 184 | 169 | 177 | 178 | 161 | 166 | 272,896 | 4,186 | 4,324 | 1 |
| Glyph rounded | whole | 8 | 617 | 628 | 625 | 487 | 451 | 461 | 1,024,000 | 25,143 | 27,592 | 1 |
| Glyph rounded | whole | 16 | 680 | 681 | 677 | 453 | 446 | 446 | 1,024,000 | 25,143 | 27,592 | 1 |
| Glyph rounded | 640 × 400 | 8 | 189 | 171 | 173 | 171 | 163 | 164 | 264,384 | 3,978 | 4,105 | 1 |
| Glyph rounded | 640 × 400 | 16 | 199 | 180 | 187 | 191 | 173 | 173 | 272,896 | 4,186 | 4,324 | 1 |
| Line rounded | whole | 8 | 618 | 624 | 620 | 452 | 465 | 469 | 1,024,000 | 25,143 | 27,592 | 1 |
| Line rounded | whole | 16 | 847 | 851 | 843 | 541 | 548 | 465 | 1,024,000 | 25,143 | 27,592 | 1 |
| Line rounded | 640 × 400 | 8 | 224 | 170 | 171 | 167 | 162 | 165 | 264,384 | 3,978 | 4,105 | 1 |
| Line rounded | 640 × 400 | 16 | 195 | 176 | 178 | 172 | 170 | 166 | 272,896 | 4,186 | 4,324 | 1 |
| Paragraph rounded | whole | 8 | 799 | 806 | 802 | 451 | 462 | 460 | 1,024,000 | 25,143 | 27,592 | 1 |
| Paragraph rounded | whole | 16 | 767 | 655 | 647 | 455 | 448 | 440 | 1,024,000 | 25,143 | 27,592 | 1 |
| Paragraph rounded | 640 × 400 | 8 | 186 | 168 | 170 | 166 | 163 | 161 | 264,384 | 3,978 | 4,105 | 1 |
| Paragraph rounded | 640 × 400 | 16 | 194 | 177 | 178 | 189 | 168 | 171 | 272,896 | 4,186 | 4,324 | 1 |

By kind of frame (ratios are variant over exact, per frame; the last
three columns are the differing pixels as a share of the pixels of D_T,
and the largest difference in one 8-bit channel):

| kind of frame | frames | int16 over exact, medians | median | float16 over exact, medians | median | int16 over exact, fastest runs | float16 over exact, fastest runs | differing pixels over D_T, int16 | float16 | largest channel difference |
|---|---|---|---|---|---|---|---|---|---|---|
| whole surface | 12 | 0.77 to 1.03 | 1.00 | 0.84 to 1.17 | 1.00 | 0.93 to 1.03 | 0.86 to 1.04 | 0.024 to 0.025 | 0.027 | 1 |
| 640 × 400 | 12 | 0.76 to 0.93 | 0.91 | 0.76 to 0.96 | 0.91 | 0.89 to 0.99 | 0.91 to 0.99 | 0.015 | 0.016 | 1 |
| typing steps | 18 | 0.87 to 1.03 | 0.99 | 0.90 to 1.03 | 0.99 | 0.68 to 1.00 | 0.78 to 1.02 | 0.017 to 0.080 | 0.018 to 0.076 | 1 |
| scroll steps | 18 | 0.92 to 1.13 | 0.98 | 0.95 to 1.18 | 0.98 | 0.92 to 1.01 | 0.90 to 1.04 | 0.067 to 0.069 | 0.068 to 0.070 | 1 |
| drag steps | 18 | 0.86 to 1.00 | 0.98 | 0.79 to 1.13 | 0.97 | 0.93 to 1.02 | 0.92 to 1.02 | 0.057 to 0.060 | 0.064 to 0.079 | 1 |

- Time. Over the 78 frames, int16's composite median is 0.76 to 1.13
  times the exact mode's (median 0.98) and float16's 0.76 to 1.18
  (median 0.98); with fastest runs, 0.68 to 1.03 (median 0.97) and 0.78
  to 1.04 (median 0.97). No fastest-run ratio is above 1.05; they are
  within 5% of 1 on 51 (int16) and 54 (float16) of the 78 frames and
  below 0.95 on 27 and 24. The exact mode's own composite varies by
  1.03 to 1.94 between its median and its fastest run. float16 over
  int16, fastest runs: 0.85 to 1.22, median 1.00. At 640 × 400 both
  variants are below the exact mode on every frame, in medians (0.76 to
  0.96) and in fastest runs (0.89 to 0.99).
- Run order. The exact renderer always ran before the variants in each
  run. The variants' place stage, whose kernels the level type does not
  change, is also below the exact renderer's: the median over the 78
  frames of variant over exact is 0.97 (int16) and 0.98 (float16) for
  place. The data does not separate that order from the level type.
- What this shows: on these frames neither variant's composite is
  slower than the exact mode's beyond 5% in fastest runs, and the two
  variants do not differ from each other (median ratio 1.00). Both are
  below the exact mode on every 640 × 400 frame, and below it by more
  than 5% in fastest runs on 27 (int16) and 24 (float16) of the 78
  frames; whether that is the level type or the run order is not
  established. This is the first data for OQ-28 and decides nothing.
- Pixels. Every variant frame differs from the exact mode by at most 1
  in any channel. int16 changes 0.015 to 0.080 of the pixels of D_T and
  float16 0.016 to 0.079: on the whole surface 25,029 (int16) and 27,459
  (float16) of 1,024,000 pixels on the plain scenes, and 25,143 and
  27,592 on the rounded scenes, the same at T = 8 and 16.

## 10. What was not measured

- **`metal` back to back or paced.** The rows here interleave `metal`
  with CPU renders; the GPU's clock state was not recorded, and the
  difference from the companion's back-to-back figures (item 1) is not
  explained by measurement. The two runs of this program are at
  different commits (see "Against the earlier run"); no repeat at one
  commit measures run-to-run agreement of the medians.
- **`render_in_place`** (no copy back) and `metal`'s CPU time: only
  `render()`'s wall time was timed. Wall time minus command-buffer time
  (292 to 1,046 µs) is not a CPU measurement.
- **Unsampled stage times.** Stage times come only from the sampled
  renderer, whose markers serialize the stages. "place" is everything
  between the first two markers: `encode_place`'s dispatches (count,
  scan, write) and whatever it encodes to hand the key count to the
  later stages' parameters; these are not separated. The stage medians
  sum to 0.92 to 1.01 of the sampled command buffer's median.
- **The frame's sort on its own.** The number of radix passes the
  frame's sort ran (which depends on the packed key width) is not
  recorded, and no row sorts the packed keys alone. Item 4's standalone
  sorts use design/006's unpacked layout (bits 21 to 63 for keys, 30 to
  63 for pieces), so they run more passes than the frame's sort, and
  include a command buffer's fixed cost.
- **Rasterize by stage.** Item 6 has wall time only. The companion
  program's stage data (`s4f-reference/stages.tsv`) times the rasterize
  chain by stage for Glyph, Glyph rounded and one set of three fills
  only.
- **The opaque skip's saving.** No render was timed with the skip off,
  and `metal`'s own count of skipped keys was not recorded in this run;
  item 8's share is the model's count with the skip off.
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

## Against the earlier run

The earlier run (commit `a290a11`, 2026-12-17 07:47 UTC; its files are
in git at `e5dc599`) and this one used the same program options,
configurations and machine. Here a time *moved by more than the spread
within a run* when this run's median lies outside the earlier run's
fastest-to-slowest range for the same row and the earlier median lies
outside this run's range.

- **Counts.** Every count is the same in both runs: the keys of every
  frame and `cpu`'s counters (item 7), the model's keys beneath opaque
  content (item 8), the counts sorted (item 4), the fills, segments and
  pieces (item 6), and the level types' differing pixels (item 9).
- **`cpu` and `simd`.** No render time moved. This run's medians are
  0.92 to 1.10 times the earlier ones for `cpu` and 0.87 to 1.12 for
  `simd`, median 1.00 for both. In item 6 one `cpu` row moved, by 0.5%
  (Line rounded, 17,229 to 17,321 µs).
- **`metal` render times.** Of the 1,482 time rows of item 1 (19 per
  render configuration, without the `passes`, tick-ratio and span rows),
  49 moved, all of them `metal` rows (the unsampled, sampled or
  level-type renderers), on 7 of the 78 configurations: 48 on six typing
  steps (Line step 15 at both tile sizes and Glyph step 15 at T = 8
  lower; Line step 29 at both tile sizes and Glyph step 29 at T = 8
  higher) and 1 on Glyph at 640 × 400 and T = 16 (`metal` wall, 1,876 to
  1,352 µs). On Line step 15 and step 29 at T = 8, 14 and 16 of the 17
  GPU-side rows of the configuration moved together, in one direction
  per configuration, while its `cpu` and `simd` rows did not. Over all
  78 configurations `metal`'s wall-time medians are 0.63 to 1.35 times
  the earlier ones (median 0.92) and its command-buffer medians 0.51 to
  1.99 (median 0.97).
- **Whole-surface frames.** `metal`'s wall-time median is lower on 10
  of the 12 (new over earlier 0.72 to 1.07, median 0.89) and its
  command-buffer median on 8 (0.71 to 1.12, median 0.88), but no row
  moved by more than the spread, and the fastest runs moved less: 0.83
  to 1.03 (median 0.95) for wall time and 0.97 to 1.13 (median 1.01) for
  the command buffer.
- **Standalone sorts and rasterize.** Of item 4's 234 key rows, 7
  moved, all higher, on three typing configurations (Glyph step 15 at
  T = 8, Line step 15 and step 1 at T = 16); no piece row moved. No
  `metal` or `simd` rasterize row moved; `metal` batched is 0.80 to 1.00
  times its earlier median, within its spread.
- **Conclusions.** s2.md's condition (item 2) holds in both runs, and
  place and sort exceed a fifth of every damage-sized frame in both
  (item 3). Per frame, composite's share changed by -0.059 to +0.096
  and place and sort's by -0.078 to +0.052 (medians 0.003 and 0.000).
  What differs from the earlier report's statements: one whole-surface
  frame now has composite at 0.51 of the GPU time (all were below one
  half before); composite is the largest stage on 8 damage-sized frames,
  not 7; on typing `cpu` is fastest on 4 frames, not 5 (Glyph step 15
  at T = 8, where `cpu` and `simd` were within 1%, now goes to `simd`);
  and in item 9 the fastest-run ratios are within 5% of 1 on 51 and 54
  frames, not 66 and 68.

Which of the fixes between the two commits, if any, accounts for a
difference is not separated by this data; a repeat at one commit would
measure how much the `metal` medians move between runs of the same
code.
