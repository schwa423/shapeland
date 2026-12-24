# Findings: storing coverage in fewer bytes

Answers `research/spinext-coverage-storage.md`, 2026-12-24. Reading and
arithmetic; nothing built, run on the GPU or timed. Sources: design/023;
the per-tile studies in `research/` and FU; `spinext/reports/per-tile-*.md`
with `data/pt0t-pan` and `data/pt0t-today-trim`; branch `spinext-pt0` at
`98828de`; VELLO at `9f56470`, SKIA at `152a8256`, FLUTTER at `31362466`
(Impeller paths are under `engine/src/flutter/impeller/`). Marks: [M]
measured, [C] counted from tables or code, [R] read in source at the
commit named, [I] inferred, [G] guessed, [K] counted on a model: a Python
reference of R24 to R26 over 3,000 random straight lines through one
tile, not committed. Every timing is from one Apple GPU (M1 Max).

## In plain words

- **An edge tile is mostly not edge.** A tile crossed by one straight line
  has 19 pixels of 256 that are neither 0 nor 255 [K]; the other bytes say
  "empty" or "full" again and again. But on Tiger and Paris a tile with
  bytes holds 4 to 8 segments on average [C], so the room there is
  smaller, and not known.
- **An edge equation cannot give the rule's bytes, with one exception.** A
  half-plane formula differs from rule I on almost every partly covered
  pixel, by up to 34 of 255; the true area on half of them, by up to 4
  [K]. The exception: keep the tile's segments and let the drawing stage
  evaluate rule I itself. Exact, 80 bytes for a one-segment tile, and the
  coverage work then falls on every frame, pans included.
- **The best exact form found** keeps bytes only for the 4 × 4 cells of a
  tile that an edge can touch, behind a small mask: 83 bytes for a
  one-line tile [K], at most 260. The mask follows from the segments, so
  the size is known before coverage and no dispatch is added [I]. Both of
  the owner's ideas land here: it is "full coverage treated specially",
  inside the tile; and differences along a row are nearly all zero for
  the same reason, but a pixel cannot be read at random through them.
- **Not worth a probe now.** On this Mac reading every kept byte once is
  at most 0.3 ms of a 6.8 ms pan [I], and the memory over budget is
  reserve, not coverage (D-140). A phone has perhaps a tenth of the
  bandwidth [G]: the question returns with the port (OQ-38). One CPU-only
  count is missing and prices every form (section 1).
- **Other renderers keep nothing like it.** Compute Vello, Skia Graphite's
  default and Impeller hold no coverage between frames; they pay in fixed
  buffers (Vello, 165 MiB) or multisampled targets (36 bytes a pixel, free
  only on Apple GPUs). Vello's sparse strips hold about 110 bytes where
  we hold 260, and make them again each frame.

## The forms

A tile is 16 × 16; "one line" is a tile crossed by one straight line [K];
"Paris" is the kept bytes at 2048 × 2048, 72.3 MB of blocks today [C].

| Form | Bytes a tile | Exact | Expected MB, Paris 2048 | Expected ms | Verdict |
|---|---|---|---|---|---|
| Today | 256 + 4 | yes | 72.3 | | |
| A. Segments and carries, rule I evaluated when drawn ("edge equation") | 16 a record + 32 to 64; 80 to 112 with one record | yes | more than today where a tile has over 12 records; a saving only on one-record tiles, share not known | zoom: less coverage work; pan: 25 to 60 ps more a key and pixel in such tiles [G] | no on these scenes; a later option for windows and cards |
| A'. A half-plane or true-area formula | 12 to 16 | **no**: 7.3% of a tile's pixels differ, at most 34; true area 4.0%, at most 4 [K] | | | no (OQ-62 only) |
| B. 4 × 4 cells, mask from the records | 4 + 16 a mixed cell; 83 one line, at most 260 | yes | 37 to 55 if 8 to 12 cells of 16 are mixed [G] | pan: one more dependent read; at most 0.15 ms of traffic saved [I]. Zoom: not known | **best; later, after the count** |
| C. Rows or columns all alike: 16 bytes, the word's spare kind | 16 | yes | about 0 (752 such slots known [C]) | none | cheap; only for scenes of rectangles; with B or alone |
| D. 8 × 8 quarters with marks | 156 one line | yes | | | no: B is smaller at the same cost |
| E. Rows with marks | 165 one line | yes | | | no: as D |
| F. Row runs (first and last partial pixel a row) | 51 + 16 to 32 of row offsets, one line | yes | | zoom: coverage twice or through scratch | no: size is known only after coverage |
| G. One value and a mask | 64 of masks + partial bytes: 83 one line | yes | | pan: two mask words and a count over up to 8 words a read | no: B reads less |
| H. Differences along a row | variable | yes | | up to 15 values decoded for one pixel | no: not readable at random |
| I. Fewer bits a pixel | 128 (4 bits), 192 (6 bits) | **no**: up to 8 and 2 of 255 | 36, 54 | none | no (OQ-62 only) |
| J. 8 × 8 tiles | 64 a mixed quarter, 16 of words a tile where there are 4 today | yes | words 4 to 16 MB | the box stage, 1.25 ns a slot [I], on four times the slots | no |
| K. Shared blocks for equal tiles | 256 a distinct tile | yes | not known | a hash with compare-and-swap, or a sort | no; C takes the common case |

## 1. What the 256 bytes hold

Known, home views, rule I [C, `data/pt0t-pan`, `move` rows]:

| | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Slots (trimmed boxes) | 23,419 | 140,456 | 351,349 | 988,023 |
| empty | 14,247 | 95,684 | 131,727 | 658,560 |
| solid: a mark, no bytes | 3,437 | 28,649 | 6,986 | 46,928 |
| with bytes | 5,735 | 16,123 | 212,636 | 282,535 |
| Bytes of blocks, MB | 1.47 | 4.13 | 54.4 | 72.3 |
| Slot words, MB | 0.09 | 0.56 | 1.41 | 3.95 |
| Segments of the view over slots with bytes | 8.1 | 4.5 | 5.2 | 4.3 |

- Records a slot: mean 10, at most 315 on Paris [C, design/023 section 3,
  the probe's grid]. Segments are short (flattened curves), so a tile
  crossed by one smooth outline still holds several: **one-record tiles
  are a minority on both scenes** [I]; how small is not known.
- Slots with no record whose rows differ: 147 and 752 on Paris [C, FU 10].
- One straight line through a tile [K]: 19.3 partial pixels (90th
  percentile 27, at most 35); 37% of rows and 41% of 8 × 8 quarters wholly
  0 or 255; 4.9 of the 16 cells of 4 × 4 mixed.
- **Not known, in no table:** for real tiles, the records, partial
  pixels, uniform rows, quarters and cells, and how many equal another.

**The smallest count that supplies the rest.** CPU only, test-only code,
about 60 lines [G], over each tile with bytes of the four home views
(from `simd`'s 16 × 16 tiles, or step pt1's rule I in Rust): records a
tile as a histogram (1, 2, 3 to 4, 5 to 8, more); 4 × 4 cells that are
mixed, by the bytes and by section 2 B's mask; tiles whose rows are all
alike, or whose columns are; partial pixels a tile. One scene of
rectangles and rounded rectangles beside Tiger and Paris, which have
almost no axis-aligned edge.

## 2. The forms, one by one

Today [R, `per_tile.metal`]: a read is the slot word, then one byte at
`block·256 + row·16 + column` (`pt_byte`); a write is one 32-bit store by
a thread that holds 4 pixels of a row, 64 threads a slot (`pt_cover`); a
block is a slot's rank in a prefix sum over flags, before coverage runs
(`pt_kinds`, `pt_slots`). A slot word has one kind unused, 24 bits of
block index and 6 of page.

**A. An edge equation.** Three things go by this name:

- *A linear ramp across the edge* differs from rule I on 7.3% of a
  one-line tile's pixels, nearly every partial one, by up to 34 of 255
  [K]; *the true area in floating point* on 4.0%, by up to 4 [K]. Rule I
  rounds each row cut to 1/32 pixel and floors once a column line
  (design/023, proof 7); no closed form skips that. Both are float
  coverage, set aside by D-109.
- *The rule itself, from the kept record.* Bytes are a function of a
  slot's records and 16 carries, so keeping those and running `pt_band`
  in the drawing stage gives the same bytes: design/023's option (a),
  slot by slot. One record is 16 bytes, plus 16 carries of 2 or 4 bytes.
  The drawing stage then computes two row cuts and two K values for each
  key and pixel of such a tile, every frame (an exact evaluation was 25
  to 39 ps under today's rule [M, FU 6]), inlined at the blend's two read
  sites. A zoom frame saves that slot's coverage once; a pan pays each
  frame, and pans are the path's reason. Smaller than a block only below
  12 records.

**B. Cells with a mask** [I, not designed]. A block becomes a 32-bit mask
(2 bits a 4 × 4 cell: empty, solid, bytes) and 16 bytes for each cell
with bytes.

- *The mask is known before coverage.* A pixel that no segment meets is
  exact interior or exterior (design/023, proof 5). A cell can be mixed
  only if a record crosses it, or if the cover entering it differs
  between its four rows (a record ending inside the tile left of it, or
  carries that differ). `pt_count` already visits each record a tile; it
  would OR a 16-bit cell mask into the slot, one atomic operation beside
  its count. A cell named in vain keeps bytes; nothing is wrong.
- *Placing:* the prefix sum runs over sizes where it runs over flags, in
  the same dispatches; the index counts 16-byte units (256 MiB a page).
  *Writing:* a thread of `pt_cover` holds one row of one cell and stores
  at the cell's rank, or nothing. *Reading:* slot word, mask, a bit
  count, the byte: one dependent read more for every key and pixel of an
  edge tile.
- *Size:* 83 bytes on a one-line tile [K]; a tile of ten short records
  may have most cells mixed. OQ-83's bound would count cells: about 9
  for a piece under 16 pixels, 148 bytes where 4 blocks are 1,024 [I].

**C. Sixteen bytes for a tile whose rows are all alike, or whose columns
are:** a rectangle's side, and the 752 row-uniform slots. Known before
coverage (one vertical record of full height and equal carries, or no
record). Read: one byte at `base + row` or `base + column`, through the
word's unused kind. Nothing on Tiger or Paris; on a window's frame, most
edge tiles but the corners [I].

H, differences: 237 of 256 along rows are zero in a one-line tile, but a
read would decode up to 15 values; made readable at random it becomes F
or B. The other forms are judged in the table.

## 3. Bandwidth

Bytes of coverage moved a frame [C from section 1, I for the reading]:

| | Tiger 1280 | Tiger 2048 | Paris 1280 | Paris 2048 |
|---|---|---|---|---|
| Written by a zoom frame (every block once), MB | 1.5 | 4.1 | 54.4 | 72.3 |
| Read by a pan frame, at most (every block once a placement), MB | 1.5 | 4.1 | 54.4 | 72.3 |
| The pan frame, ms [M] | 0.64 | 1.87 | 3.63 | 6.76 |
| That read at 240 GB/s, ms | 0.006 | 0.017 | 0.23 | 0.30 |
| The same at 20 GB/s, ms | 0.07 | 0.2 | 2.7 | 3.6 |

- 240 GB/s is `spinext-per-tile-slots.md`'s inference for the slot stage
  here, not a measurement of the blend; 20 GB/s stands for a phone's GPU
  [G, from memory: LPDDR5 phones are quoted at 30 to 70 GB/s at the pins].
- So on the M1 Max no form gains more than 0.3 ms a Paris pan (4%) from
  traffic, B at half the bytes 0.15 ms, before its extra read. Whether
  the blend is bound by traffic is not known: beside each coverage byte
  a thread reads a slot word, a raster header and an instance row.
- On a phone the same content would be 2 to 4 ms a frame if traffic
  binds [G]; that, and 8 to 12 GB shared with the system, is where a
  smaller form would pay.

## 4. Other renderers

What each holds for path coverage and its intermediates. N is the
target's pixels: 1,024,000 and 4,194,304.

| | Kept between frames | Within a frame | 1280 × 800 | 2048 × 2048 |
|---|---|---|---|---|
| Spinext per-tile, content [C] | 260 B an edge tile, 4 B any other box tile | records 16 B each, 92 B a box slot of scratch | Tiger 1.56, Paris 55.8 MB | 4.69, 76.3 MB |
| Spinext per-tile, capacity [C] | by doubling until D-140 | | Paris 102 to 223 MB | 140 to 497 MB |
| Spinext present pool, capacity [C] | compact rasters | | Paris 147 to 281 MB | 289 to 558 MB |
| Compute Vello [R] | no coverage; buffers pooled, contents made again | 165 MiB of fixed buffers at any size and scene, plus the target (4N) | 173 + 4.1 MB | 173 + 16.8 MB |
| Vello CPU (sparse strips) [R] | capacity of its vectors only | 16 B a 4 × 4 location an edge crosses, 8 B a strip, 8 B a (line, location) to sort | not computable here | |
| Vello hybrid [R] | as CPU, plus textures that only grow | the same alphas uploaded each frame as a texture of 16 B texels, 24 B a strip instance | not computable here | |
| Skia Graphite, default without Vello [R] | no coverage | 4 samples: 16N colour + 20N depth and stencil, nominal | 36.9 MB, memoryless on Apple GPUs | 151 MB, the same |
| Skia Graphite, raster atlas [R] | 1 B a pixel of each mask's box plus 1 px padding, keyed by path; pages of 4.19 MB, up to 12 | | at most 50.3 MB | the same |
| Impeller [R] | no coverage; the resolve target (4N) for 4 frames | as Graphite's 36N, transient; 8 B a vertex and an index, made each frame; host buffers from 8.2 MB | 4.1 MB kept | 16.8 MB kept |

Compute Vello [R, VELLO]: sizes fixed at
`vello_encoding/src/config.rs:398-408` (2^21 tiles, lines, segment counts
and segments, 2^23 command words); tile 8 B, segment 24 B, count 8 B
(`vello_encoding/src/path.rs:415`, `:216`, `:204`). Area is computed from
a tile's segments each frame (`vello_shaders/shader/fine.wgsl:1005-1055`);
a tile with no segment is one command word
(`vello_shaders/shader/coarse.wgsl:92-107`). In use: 8 B a box tile of
each path in view, 32 B a (line, tile) crossing. With about 1 and 2
million crossings on Paris (10 records a slot [I]) that is 35 and 70 MB,
at the limit of 2^21: it fits `vello-scenes.md`'s inference that Paris
sits near the fixed sizes [I]. Nothing grows on overflow
(`vello/src/lib.rs:762`); freed buffers are pooled
(`vello/src/wgpu_engine.rs:757-767`).

Sparse strips [R, VELLO]: a strip is 8 B
(`sparse_strips/vello_common/src/strip.rs:17-28`), tiles 4 × 4
(`sparse_strips/vello_common/src/tile.rs:263-266`), 16 alpha bytes a
location (`strip.rs:500`); a solid span is a flag on the next strip
(`strip.rs:178-193`). Cleared each frame
(`sparse_strips/vello_common/src/strip_generator.rs:52-54`). Hybrid
uploads the alphas whole each frame
(`sparse_strips/vello_hybrid/src/render/wgpu/mod.rs:2704-2741`). A
one-line tile of ours crosses 4.9 locations [K]: 79 B of alpha and 32 B
of strips against 260, form B's grain, bought with a sort.

Skia Graphite [R, SKIA]: default Vello if built in (not found whether it
is), else the raster atlas where multisampling is avoided, else
tessellation (`src/gpu/graphite/RendererProvider.cpp:102-111`), whose 4
samples (`include/gpu/graphite/ContextOptions.h:61`) are memoryless on
Apple silicon (`src/gpu/graphite/mtl/MtlCaps.mm:329-331`). The atlas:
three of 2048 × 2048 A8 pages (`src/gpu/graphite/RasterPathAtlas.cpp:23-41`),
up to 4 pages each (`src/gpu/graphite/DrawAtlas.h:144`); it stores a
mask's whole box, interior included.

Impeller [R, FLUTTER]: fills tessellated each frame
(`entity/geometry/fill_path_geometry.cc:42-58`), stencil-then-cover at 4
samples (`renderer/render_target.cc:426`), colour and stencil transient
(`renderer/render_target.h:65-76`), memoryless on Metal
(`renderer/backend/metal/allocator_mtl.mm:95-105`). Kept: resolve targets
for 4 frames (`entity/render_target_cache.cc:25-36`). No coverage atlas
or path cache was found, by a search of file names only.

Only Spinext and Graphite's atlas keep coverage and can pan without
rasterizing. Without memoryless targets the others' 36 bytes a pixel are
151 MB at 2048 × 2048, twice our Paris content.

**Which of our Vello runs could report sizes** [R]: the `vello-scenes`
baselines. Compute Vello returns its counters only from a deprecated call
under the feature `debug_layers` (`vello/src/lib.rs:642-650`, `:730`;
bytes by `vello_encoding/src/config.rs:51`), or estimates them on the CPU
under `bump_estimate` (`vello/src/scene.rs:68`); neither is on in our
build. For the sparse renderers the lengths of the strip and alpha
vectors would do; whether the pinned revision exposes them was not
checked.

## 5. Is a probe worth it

**Not now.** For it: a factor of 3 on tiles of one edge, exact; a tighter
reservation bound; no new dispatch. Against it: nothing to gain in time
on this machine (section 3) and a read more in the kernel every pan
runs; the memory that is over budget is reserve (D-140, OQ-83), content
being 0.23 to 0.39 of the present pool's capacity [C]; the saving on
Paris and Tiger is not known; and it rewrites `pt_count`, `pt_kinds`,
`pt_slots`, `pt_cover` and `pt_byte` under the kernel-safety procedure,
beside the rule's request, form F1 and the pan switch, which wait.

1. The count of section 1, when a CPU is free: no GPU, no kernel.
2. A probe of B, with C as the word's spare kind, only if the count gives
   a mean of at most 8 mixed cells by the record mask on Paris 2048 (132
   B a tile) or at most 6 on a scene of rectangles, and only once a phone
   or a memory budget makes content the figure that binds.
3. Its rule, fixed before any run: 0 pixels differ; kept bytes at most
   0.60 of today's on Paris 2048; no pan or zoom row with its whole
   interval above 1.02 of the per-tile path as it stands, 16 runs a side.
   About 150 kernel lines and 45 minutes at a gate [G]. A pan row above
   1.02 ends it: pans are what the bytes are kept for.
4. Form A stays a note for content of large rectangles; float and
   fewer-bit forms stay with OQ-62.

## What assumes Metal or an Apple GPU (D-103)

Section 3's 240 GB/s; "memoryless" targets (real memory on Vulkan without
lazy allocation); form B's atomic OR a record (contended atomics are
unmeasured on Mali and Adreno, VF 2 to 4).

## Not known

- Records, partial pixels and mixed cells of real tiles, and the
  one-record tiles of a scene of windows and cards: the count.
- Whether the blend is bound by memory traffic; any figure for a phone.
- Form B as a kernel: its read, its mask's looseness, the coverage
  stage's time when most threads store nothing.
- The other renderers' bytes on Tiger and Paris as counts; whether
  Graphite builds Vello in by default.
