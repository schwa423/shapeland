# Findings: damaged tiles whose pixels do not change

Status: Findings (2026-12-23), for Josh's review; nothing here is approved
Charter: [spinext-same-pixels-damage.md](spinext-same-pixels-damage.md) ·
OQ-69 · Marks: [M] counted here or measured in the table named; [R] read in
the file named; [I] inferred. Nothing is from memory or about other engines.

## Answer

**When a window scrolls, moves or fades, two in five to one in two damaged
tiles need not be damaged, and the charter's idea finds nearly all of those.
But in the recordings that is mostly not the yellow circle's case.** [M]

- On the recordings that scroll, drag or fade, 38 to 51% of damaged tiles have
  the previous frame's pixels. The idea finds 99 to 100% of those, 83 and 84%
  on `scroll_fractional` and `mixed`. It was never wrong in 12.5 million
  comparisons.
- **Most are tiles hidden under another window.** The recordings scroll, drag
  and fade the document, which other windows partly cover, and damage does not
  look at what covers it. "Leave out what is under an opaque cover" finds 88%
  of the unchanged tiles of `drag` by itself, and 99% of `scroll`'s.
- **"A full cover counts only by its paint" is the circle's part.** By itself
  it finds all of the circle's (89% of its damage), and 97% when the *topmost*
  window is dragged, where the first part finds 2%.
- **The fill decides.** An image that moves with the circle leaves only the blank
  tiles outside it (20%); one fixed to the surface is as the flat colour (89%).
- **Detailed drawings gain little:** Tiger 37%, of which three quarters are
  blank paper; Paris 26%, nearly all of it blank.
- Compositing would gain little: 0.1 to 0.2 ms of a 0.6 to 0.9 ms GPU frame on
  `scroll` and `drag` [I]. A compositor or display would touch 40 to 50% fewer
  tiles there.

## Terms

- **Damaged**: a 16 × 16 tile met by the frame's damage as the recordings have
  it: the boxes, old and new, of every instance that changed (`keyed_damage`).
  **Same**: damaged, with the previous frame's pixels; no rule can find more.
- **Covers**: the instance's clip holds the tile and its coverage there is 255
  with no edge in the tile (the test of the opaque skip, `model/solid.rs`).
- **List**: a tile is unchanged if the instances drawn into it are the same, in
  order, at the same places. **Paint**: list, but one that covers counts only
  by its paint. **Opaque**: list, less what lies under the front-most opaque
  cover. **Idea**: both. **Value**: the idea, but an instance that covers only
  part of the tile counts by its coverage there, not by which raster it is.
- **Runs**: the idea, knowing only each raster's box and, for each row of the
  raster's own tiles, its longest run of wholly covered tiles. **Runs, px**:
  the run in pixels, and the row's leftmost and rightmost drawn pixel.

## The shares (questions 1 to 3) [M]

4,000 tiles (1280 × 800); 29 steps, Paris 10; text as glyphs. "Same" is a share
of damaged tiles, the seven columns after it shares of the *same* tiles. Pans
and the circle (radius 300) move by 3, 2 pixels a frame unless said. "Keys": the
share of the damaged tiles' keys, after the opaque skip, in tiles the idea finds.

| scene | damaged a step | same | list | paint | opaque | idea | value | runs | runs, px | keys |
|---|---|---|---|---|---|---|---|---|---|---|
| idle | 0.3 | 0% | - | - | - | - | - | - | - | 0% |
| typing | 41 | 50% | 38% | 38% | 100% | 100% | 100% | 95% | 100% | 46% |
| scroll | 1,211 | 41% | 24% | 24% | 99% | 99% | 99% | 92% | 99% | 36% |
| scroll_eased | 1,213 | 41% | 22% | 22% | 99% | 99% | 99% | 92% | 99% | 36% |
| scroll_fractional | 1,332 | 51% | 0% | 59% | 53% | 83% | 94% | 61% | 61% | 23% |
| drag | 1,373 | 50% | 0% | 35% | 88% | 99% | 99% | 92% | 97% | 43% |
| fade | 1,369 | 38% | 0% | 0% | 100% | 100% | 100% | 93% | 100% | 25% |
| highlight | 300 | 28% | 0% | 0% | 91% | 91% | 91% | 91% | 91% | 16% |
| mixed | 1,354 | 50% | 0% | 59% | 55% | 84% | 94% | 82% | 82% | 23% |
| *drag, rounded windows* | 1,386 | 50% | 2% | 36% | 88% | 99% | 99% | 92% | 97% | 43% |
| *drag, topmost window* | 1,221 | 48% | 0% | 97% | 2% | 97% | 97% | 71% | 73% | 30% |
| Tiger, fitted | 2,413 | 37% | 75% | 93% | 75% | 98% | 98% | 22% | 66% | 3% |
| Tiger, by 3.5, 2.25 px | 2,465 | 37% | 76% | 94% | 76% | 98% | 98% | 22% | 68% | 3% |
| Tiger, 8 × | 4,000 | 51% | 0% | 42% | 0% | 96% | 96% | 0% | 24% | 24% |
| Paris, fitted | 4,000 | 26% | 100% | 100% | 100% | 100% | 100% | 0% | 0% | 0% |
| Paris, 8 × | 4,000 | 10% | 0% | 30% | 0% | 77% | 77% | 0% | 0% | 2% |
| circle, one colour | 1,486 | 89% | 23% | 100% | 23% | 100% | 100% | 72% | 95% | 87% |
| circle, half opacity | 1,486 | 89% | 23% | 100% | 23% | 100% | 100% | 72% | 95% | 87% |
| circle, by 3.5, 2.25 px | 1,494 | 89% | 23% | 100% | 23% | 100% | 100% | 72% | 95% | 86% |
| circle, image moving with it | 1,486 | 20% | 100% | 100% | 100% | 100% | 100% | 0% | 90% | 0% |
| circle, image fixed to the surface | 1,486 | 89% | 23% | 100% | 23% | 100% | 100% | 72% | 95% | 87% |

- **Text as lines or paragraphs** changes "same" and "idea" by at most 2
  points on most recordings. On `mixed` the idea falls to 82 and 79%. Typing
  becomes 74 and 86% same, of which the idea finds 70 and 63%: the line is a
  new raster whose other letters did not move. "Value" finds all of those.
- **Blank tiles** (no key at all) are 27 of Tiger's 36 points, nearly all of
  Paris's 26, and 20 of the circle's 89. Tighter boxes would leave them out too.
- **Neither part does without the other** at Tiger 8 × (42%, 0%, together
  96%): the front shape has moved, and so has what it hides.
- **Runs are good enough for windows, not for drawings.** On the recordings
  they find 61 to 95% of the *same* tiles (41% typing a paragraph). On Tiger
  8 × and Paris they find none: a raster's box meets many tiles it draws
  nothing in, so nearly every tile's list holds something that moved [I].
  Offsets that are not whole tiles cost the circle 28% with runs of tiles and
  5% with runs of pixels (a surface tile then needs two rows of raster tiles).

## The check

Every frame is rendered whole by `simd`, and the last of each scene also by
`cpu` (equal). Every rule's verdict is compared with the pixels on **every**
tile, damaged or not, against each of the three frames before: 12,504,000
pairs [M]. No real rule was wrong, and no pixel changed outside the damage.

Two faulty rules were planted. One tests covering without the tile's bottom
pixel row: caught on 10 scenes, all pans or circles, on no recording. The other
forgets where a partial cover lies: caught on 27 scenes, the drags and scrolls
among them. Damaged tiles and keys equal the committed table of `app-counts
damage` (`spinext/reports/data/app-counts/damage.tsv`) on all 27 recordings.

## 4. What must be known to use it

**Which frame the target holds.** The comparison must be with the frame *that
image* was last drawn with. With two or three swapchain images that is two or
three frames back, over the damage of all the frames between. The gain falls
little [M]: same is 48 and 47% on `drag` (50% with one), 40 and 40% on
`scroll`, 88 and 87% on the circle, 48 and 46% on Tiger 8 ×; the idea finds
nearly as large a part of it. After a frame that failed or was dropped, every
tile counts as changed.

**Groups and clips.** A group that passes everything through at the tile
(opacity 255, no clip or one that covers the tile) leaves no trace. Any other
goes into the list with its opacity and clip, its members between an opening
and a closing mark. The rounded windows (clips) and `fade` (opacity) exercised
this; no scene had nested groups.

**What identifies a raster or an image** [R]. The count uses raster ids, which
are never reused. The GPU's tables name a raster by its slot in the pool, and
slots are reused after a release (`model/pool.rs`): a hash of slots could call
a changed tile unchanged, so it needs a generation number, or coverage by
value. An image whose texels are written again keeps its id: its paint needs a
version. Instance indexes must stay out: they shift when one is added.

**Where it would live.**

| | above the renderer, CPU | on the GPU, after `segment` |
|---|---|---|
| knows | runs, boxes | everything: place marks solid keys, segment finds the front-most, composite starts there [R] |
| finds | the "runs" columns | the "idea" or "value" column |
| skips | place, sort, segment and composite for those tiles | composite only; the rest is already spent |
| kept | 4 or 8 bytes a row of raster tiles: 3 or 7 KB on the desktop (828 rows), 0.4 or 0.9 MB on Paris (107,190) [M rows, I bytes] | one 8-byte hash a tile a target image: 32 KB at 1280 × 800, 128 KB at 2048 × 2048 [I] |
| each frame | the CPU visits each instance's tiles, which place does now on the GPU: 18,278 on the whole glyph desktop [M, `s4-metal-performance.md`] | one more read of each damaged tile's keys, a compare and a write [I] |
| obstacle | the runs come from coverage, which `metal` makes on the GPU and a frame does not read back [R, `renderer.rs`, `render_in_place`]; it needs a read-back or a second way to compute them | whoever presents must learn the tiles that changed: a list written by the GPU |

A third place needs no coverage at all: the scene layer, which knows that a
window is an opaque rectangle, could cut damage by the opaque windows above
it. That would address the hidden tiles, which are most of what `scroll`,
`drag` and `fade` could save [I; not counted as a rule of its own].

Neither cost is measured. `metal` draws no images yet [R]; the image rows come
from the CPU renderers.

## 5. What is saved

**Compositing** [I]. Composite's time times the share of keys (low) or of
tiles (high) in tiles the idea finds. Times are for text as glyphs from
`s4-timing.md`, an older build with a wide spread; Tiger's and Paris's from
`data/o3-bench` (moves, blocks with markers).

| | composite, µs [M] | whole command buffer, µs [M] | saved, µs [I] |
|---|---|---|---|
| scroll | 220 to 280 | 572 to 761 | 80 to 110 |
| drag | 292 to 346 | 817 to 902 | 120 to 170 |
| Tiger, fitted | 319 | 674 | 10 to 115, near the low end: the tiles found are mostly blank |
| Paris, fitted | 2,026 | 3,066 | about none: the tiles found are blank |

The hash's cost comes off this. A rule on the CPU would also save part of
place; sort and segment barely follow damage (`app-damage-swapchain.md` 1).

**For a compositor or a display** [M tiles, I bytes, 1 KB a tile]. Tiles a
step that must be redrawn or read again, before and after the idea:

| | before | after |
|---|---|---|
| scroll | 1,211 (1.2 MB) | 725 |
| drag | 1,373 (1.4 MB) | 696 |
| drag, topmost window | 1,221 (1.3 MB) | 658 |
| Tiger, 8 × | 4,000 (4.1 MB) | 2,052 |
| circle, one colour | 1,486 (1.5 MB) | 166 |

This counts only where something downstream takes damage; on macOS each frame
ends in a whole-surface pass (`app-damage-swapchain.md` section 2).

## What the figures do not show

- Any time or energy: nothing was timed, and no GPU work was run.
- Real applications. The recordings are generated, with three windows; which
  part of the idea matters turns on whether the moving window is on top. Two
  rows (in italics) were added to show that; they are not among the nine.
- Gradients as such: the image stands in for one. Its colours change every 2
  to 5 pixels; a very slow gradient would leave more tiles the same.
- Zooms, rotations, other tile and surface sizes; why the idea misses 23% of
  what is the same on Paris 8 ×.

## Reproducing it

`spinext/crates/spinext-timing/examples/same_pixels.rs`, 15 to 18 s in release
on 4 threads, with `SPINEXT_CORPUS` and `SPINEXT_BENCH_SCENES` set:
`cargo run --release -p spinext-timing --example same_pixels`. It prints
every count used here and exits 1 if a rule is wrong or a planted fault missed.
