# Keys an opaque tile hides: how many, what they cost, how to avoid them

Study n5 (`spinext/steps/n5-study.md`), 2026-12-23, present pipeline. Counts and reading only: no GPU was
used, nothing was timed, no source was changed. Marks: **[C]** counted, **[M]** measured earlier (table
named), **[I]** inferred here. Every GPU figure is from one Apple M1 Max.

## Summary

- **Not worth building now.** Hidden keys are many (31 and 48% of Tiger's, 4 and 12% of Paris's, 37 to 71% of
  the scenes with three windows or more, 70 and 76% of the side-scroller) [C], but they are cheap: about 2 to
  7 ns each [I].
- **Upper bound of the gain** (removing them for free): under 1% of the GPU time on Paris 1280, at most 5% on
  the window scenes that are timed, 8% on Tiger 2048's pan, 22% on Paris 2048's deep pan [I].
- **After its own costs** (central estimate), a kernel form ranges from a small loss to a 1% gain on the timed
  scenes, Paris's deep views apart; a map from rectangles gives 2 to 3% on plain windows only [I].
- **It could pay on two scenes that have no stage times yet**: eight windows at 4K (145,000 to 189,000 hidden
  keys) and the side-scroller (74,000 at 1080, 242,000 at 4K) [C]. Time those first.
- **If built:** a tile map from large opaque rectangles for windows (no atomic, no coverage test); option (c),
  its solid test inside `place_count`, for the scroller. Not before n4's hang is explained.

## 1. What the pipeline does today

The brief says `composite` stops at the topmost opaque instance; it is `segment` that skips (`place.metal`,
`composite.metal`). `place_count` tests every candidate (item, tile of its box) and stops at the first row
with anything in it; scans turn the flags into positions; `place_write` repeats the searches for each key (two
a row, 16 rows), writes 8 bytes of key and 196 of record and marks the record *solid*; `sort` orders keys by
tile; `segment`, one thread a tile, finds the last solid key and moves the tile's start to it, or to the start
of its outermost clipped group. So **`composite`, the largest stage, gains nothing**. A hidden key costs its
share of `place_write` and `sort`, and nearly nothing in `segment`.

The solid rule, used unchanged: opaque colour, instance opacity 255, the instance's clip rectangle holds the
tile, every row on the surface has full coverage and no entry, every group above has opacity 255 and either no
clip or a clip that fully covers the tile.

## 2. Counts [C]

A throwaway program outside the tree, linked to the workspace's own model (`spinext_metal::model`), whole
frame, 16 px tiles. "Edge" keys have a coverage entry; "full" have none and are fully covered (a clip's key is
counted apart). "All hidden": keys of instances whose every key is hidden.

| Scene | Candidates | Keys | Edge / full | Hidden | Share | Hidden edge / full | All hidden: instances, keys |
|---|---|---|---|---|---|---|---|
| Tiger 1280 × 800 | 23,372 | 9,168 | 5,731 / 3,434 | 2,826 | 31% | 815 / 2,009 | 0, 0 |
| Tiger 2048 × 2048 | 140,070 | 44,788 | 16,129 / 28,658 | 21,595 | 48% | 2,772 / 18,822 | 0, 0 |
| Paris 1280 | 183,806 | 113,608 | 106,366 / 7,091 | 4,646 | 4% | 71 / 4,575 | 7, 22 |
| Paris 2048 | 636,864 | 256,877 | 209,333 / 46,785 | 31,276 | 12% | 545 / 30,731 | 7, 41 |
| Paris 1280, deep view | 55,050 | 27,571 | 54 / 27,517 | 23,571 | 85% | 54 / 23,517 | 6, 23,571 |
| Paris 2048, deep view | 229,376 | 114,688 | 0 / 114,688 | 98,304 | 86% | 0 / 98,304 | 6, 98,304 |
| Text pages (8 of 020's) | 5,917 to 98,248 | 5,725 to 97,294 | | 0 | 0% | | 0, 0 |
| Side-scroller 1920 × 1080 | 223,036 | 105,577 | 73,624 / 31,947 | 74,370 | 70% | 50,546 / 23,822 | 2,178, 31,398 |
| Side-scroller 3840 × 2160 | 799,108 | 317,665 | 157,261 / 160,377 | 242,148 | 76% | 114,083 / 128,044 | 2,348, 102,629 |

Zoom, rotate and fractional-pan frames differ from these by under 5% in hidden keys. The scroller was rebuilt
on the CPU from design/020's public scene functions, frames 0 and 32, policy `whole`.

`multiapp` (synthetic glyphs; Noto Sans is within 3 points of share):

| Surface, windows | Glyph: keys, hidden | Glyph rounded: keys, hidden | Line rounded: keys, hidden |
|---|---|---|---|
| 1280 × 800, 1 | 10,358, 2,080 (20%) | 11,726, 2,080 (18%) | 10,215, 1,998 (20%) |
| 1280 × 800, 3 | 16,971, 7,491 (44%) | 21,039, 7,699 (37%) | 18,862, 7,132 (38%) |
| 1280 × 800, 3, damage 640 × 400 | 5,986, 3,316 (55%) | 7,647, 3,567 (47%) | 6,878, 3,256 (47%) |
| 1280 × 800, 8 | 35,935, 24,816 (69%) | 46,846, 30,459 (65%) | 40,786, 26,246 (64%) |
| 3840 × 2160, 8 | 203,914, 144,935 (71%) | 289,377, 189,053 (65%) | 277,556, 183,055 (66%) |

Whole hidden instances are the smaller part: 578 of 2,223 at 1280 with three windows (1,613 of 7,491 hidden
keys), 4,140 of 6,324 with eight (8,016 of 24,816), 11,255 of 144,935 keys at 4K with eight. Typing frames
(harness steps 1, 15, 29): glyph 60, 49, 20 keys, of which 36, 28, 5 hidden; line 269, 346, 22 and 166, 222,
7; paragraph 704, 701, 907 and 416, 417, 531.

Sessions (Noto, plain windows, frames 1 to 29 summed):

| Session | Glyph: keys, hidden | Line: keys, hidden | Known from the last frame (b), glyph |
|---|---|---|---|
| typing | 9,783, 5,478 (56%) | 13,395, 8,485 (63%) | all |
| scroll | 281,967, 151,515 (54%) | 218,290, 133,358 (61%) | all |
| drag | 309,400, 169,106 (55%) | 245,971, 148,761 (60%) | 63% |
| fade | 299,918, 95,294 (32%) | 237,278, 77,923 (33%) | all but 57 keys |
| mixed | 271,991, 155,982 (57%) | 233,712, 138,179 (59%) | 44% |

About 5,000 hidden keys in a scroll or drag frame. Eased scroll is as scroll; idle has 12 hidden keys in all;
paragraph is as line; fractional scroll is as mixed, highlight too with a fifth of the keys;
rounded windows hide 28 to 52%.

**Checks.**

- *Coverage recomputed another way:* keys, solid keys and hidden keys taken from `spinext-cpu`'s raster
  values, not the place model, are equal on 11 frames (Tiger and Paris 1280 in two views each, four window
  frames, three typing frames).
- *The GPU's own counters* [M, `spinext/reports/s4-metal-performance.md`]: Glyph 18,278 candidates, 16,971
  keys, 4,786 solid, 7,491 skipped; Glyph rounded 22,348, 21,039, 4,780, 7,699. All equal to mine.
- *Other tables* agree, but share the model's code: `tr2-bench/b/runs.tsv`, `sp1/b/runs.tsv`, 020's
  `app-counts/damage.tsv` (glyph sessions).

## 3. Where the time is

Medians, µs, stages sampled [M]: `tr2-bench/b/summary.tsv`, `sp1/b/summary.tsv`, `p13-reference/stages.tsv`
(whole surface; its sort is older, four passes). On zoom frames the first marker's span holds the flush as
well as `place`, so the pan's `place` is used for both. The bound's three columns are the **upper bound** [I]:
hidden keys removed at no cost, at 1.9 to 6.9 ns each (below), the high end also limited to their share of
`place` above 70 µs (its time on 290 empty tiles, `p13-reference`) plus 0.32 ns each.

| Frame | place | sort | segment | composite | GPU, pan | GPU, zoom | Bound, µs | of pan | of zoom |
|---|---|---|---|---|---|---|---|---|---|
| Tiger 1280 | 151 | 141 | 42 | 318 | 669 | 1,240 | 5 to 19 | 0.8 to 2.9% | 0.4 to 1.6% |
| Tiger 2048 | 389 | 161 | 43 | 1,302 | 1,912 | 2,872 | 41 to 149 | 2.1 to 7.8% | 1.4 to 5.2% |
| Paris 1280 | 708 | 180 | 119 | 2,022 | 3,048 | 6,115 | 9 to 28 | 0.3 to 0.9% | 0.1 to 0.5% |
| Paris 2048 | 1,817 | 224 | 139 | 4,506 | 6,701 | 10,225 | 59 to 216 | 0.9 to 3.2% | 0.6 to 2.1% |
| Paris deep, 1280 | 235 | 151 | 35 | 426 | 866 | 2,685 | 45 to 148 | 5 to 17% | 1.7 to 5.5% |
| Paris deep, 2048 | 644 | 179 | 42 | 1,521 | 2,412 | 3,799 | 187 to 524 | 8 to 22% | 4.9 to 13.8% |
| Glyph, whole surface | 157 | 266 | 39 | 425 | 905 | | 14 to 41 | 1.6 to 4.5% | |
| Glyph, 640 × 400 | 115 | 133 | 34 | 172 | 475 | | 6 to 23 | 1.3 to 4.8% | |
| Typing, glyph step 1 | 103 | 113 | 28 | 49 | 313 | | under 1 | 0.1% | |
| Typing, paragraph step 29 | 165 | 135 | 32 | 107 | 457 | | 1 to 4 | 0.2 to 0.8% | |

No stage time exists for eight windows at 4K (bound 275 to 1,300 µs) or the side-scroller (1080: 141 to 513;
4K: 460 to 1,670). Text pages: 0.

**What scales with keys** [I, least squares over the six pan rows]:

- *Sort*: 142 µs + 0.32 ns a key, within 4 µs on all six. Its passes follow the tile bits, not the keys:
  nearly all of it stays.
- *Place*: 57 µs + 1.7 ns a candidate + 2.6 ns a key (off by up to 96 µs on 644). Subsets of rows give 1.8 to
  3.6 ns a key; blaming keys for everything gives 6.6. Candidates and keys rise together, so the tables cannot
  separate them better.
- *Not keys*: `segment`, `composite`, dispatches, barriers, and all work on candidates that make no key
  (14,200 of 23,400 on Tiger 1280 [C]).

## 4. How it could be done

One fact makes every form simple [C: asserted on every tile counted]: the start `segment` picks is the tile's
**largest** `k0` (the solid key's own index, or its outermost clipped group's first instance). One 32-bit
maximum of `k0` a tile is enough, and dropping every key with a smaller index, instance or clip, gives today's
result exactly. No 64-bit atomic is needed. The map is 4 bytes a tile: 16 KB at 1280 × 800, 130 KB at 4K.
Records and keys are allocated by candidates, so no other memory shrinks.

| | (a) A pass over solid candidates first | (b) Last frame's map | (c) Drop between count and write | (d) CPU: large opaque rectangles |
|---|---|---|---|---|
| Passes | +1, and a clear | none; the map must be kept | +1 to drop, and a clear | none |
| Work | inner candidates of opaque items: 17,933 on Tiger 1280 to find 3,434; 64,538 on Paris to find 7,030; 5,279 on Glyph to find 4,786 [C] | a comparison of instances on the CPU | 15 more rows, only on candidates that are full | a few rectangles by tile arithmetic |
| Atomics | one max a solid key | none to read | one max a solid key | none: the CPU writes the map |
| Saves | keys, and the count of candidates below | the same, where valid | keys | keys and candidates |
| Finds | all | 43 to 100% on sessions; nothing on pan, zoom or rotate [I] | all | 99% on plain windows, 53% on Paris 1280, 0 on Tiger, scroller and rounded windows [C] |

- **(a)** costs more than it saves on Tiger and Paris, where most inner candidates are not solid [I]. It suits
  windows, where (d) is cheaper.
- **(b)** needs instance, groups and raster unchanged, and indices renumbered on an insert. It fails on the
  costly frames. Reject.
- **(c)**, best form: `place_count` goes on to the last row only while each row is full, then takes the
  maximum; a small pass clears the flags of keys below it; the scans and `place_write` run unchanged.
  `place_write`'s own solid test, and later `segment`'s search, can go.
- **(d) by whole instance** touches no kernel, but finds little: 22% of the hidden keys on Glyph, 10% on Line,
  none on Tiger or Paris; 34% and all of them on Paris's deep views [C]. It costs a test an instance (50,620
  on Paris's pan, for nothing). **By tile** (as in the table): the CPU fills the map from opaque, unclipped,
  axis-aligned rectangles of 64 inner tiles or more, and `place_count` rejects a lower candidate before any
  search. Rounded windows need the clip's inner rectangle as well; not counted, expected close to plain
  windows [I].

**A frame with nothing opaque.** The CPU knows whether any opaque item lies above another item. If none does,
the old kernels run and the frame pays one test an item. A text page has one opaque item, its background, at
the bottom: it must be excluded by this rule, or (c) costs it about 16 to 28 µs for nothing [I].

**Atomics on tile-based Vulkan GPUs.** 32-bit `atomicMax` is core (`spinext-vulkan-feasibility-findings.md`,
3.3). A tile takes 1 to 7 writes on average, 45 at most (scroller, 4K) [C], so one word is lightly contended.
But 16 neighbouring tiles share 64 bytes, and one shape's neighbouring tiles are written together. Arm advises
spacing contended atomics 64 bytes apart, which would make the map 2 MB at 4K. The cost on a phone is not
measured. (d) by tile avoids the question.

**Damage** is made of whole tiles, so it adds no condition: the map covers the damage's box, and undamaged
tiles have no key. No scene counted is large enough to be drawn in bands (2^21 candidates).

## 5. Recommendation

**Do not build it now.** What (c) would leave, at 2.9 ns a hidden key, less 1.5 ns a solid test and 8 µs for
the pass and the clear [I]; in brackets, the range from the pessimistic to the optimistic figures. (d)'s
figures do not subtract the CPU's writing of the map.

| Frame | (c), µs | (d) by tile, µs |
|---|---|---|
| Tiger 1280 | -5 (-14 to 10) | 0 |
| Tiger 2048 | 12 (-22 to 107) | 0 |
| Paris 1280 | -5 (-17 to 18) | 8 |
| Paris 2048 | 14 (-33 to 151) | 54 |
| Paris deep, 1280 and 2048 | 19, 105 | 34, 334 |
| Glyph, whole surface; 640 × 400; rounded, 640 × 400 | 7; -2; -1 | 23; 10; 0 as counted |
| Windows, 4K, eight: plain; rounded | 253; 381 | 438; 0 as counted |
| Side-scroller 1080; 4K | 160; 454 | 0 |

1. **Measure first, with no kernel change:** stage times for eight windows at 4K and for the side-scroller;
   and Glyph with eight windows at 1280, as it is and without its 4,140 wholly hidden instances (8,016 keys,
   8,414 candidates). The difference is the missing cost of a hidden key with its candidate.
2. **Go on only if** hidden keys at that cost are over 5% of the GPU time on one of those scenes, and n4's
   hang is explained: both forms change `place_count`, the kernel n4 changed, and (c) lengthens its loop.
3. **Then (d) by tile for windows**, or (c) if the scroller is the target.
4. **Revert** if `gpu_cb_plain` on the scene it was built for is not at or under 0.97 of before, or if any of
   Tiger 1280 pan, Paris 1280 pan, typing or a text page is established slower twice (D-66).

Typing frames would lose about 8 µs under (c) [I]. On Paris, `composite` and the candidates that make no key
are the larger targets: 2,022 and 708 µs of the pan at 1280, against at most 28 here.
