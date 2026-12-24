# 036 — Stroke outlines that do not overlap at inner corners
Status: Draft
Answers: OQ-103 (b). Bears on OQ-103 (a), D-16, D-162.
Basis: `research/spinext-corpus-failures.md`; `spinext/SPEC.md` R20, R31, R32, R36; design/023 and 034 (rule I); kurbo 0.13.1, `src/stroke.rs`.

## Summary

**The inner corner of a 1-pixel frame should be 191 and we draw 255, because the outline we are given for the stroke covers a small square at that corner twice, and the renderer adds the two up before it cuts off at full. The renderer does what its rule says; the outline is the thing to fix.**

**Proposed: a stroke function of our own that turns the inner side of a corner where its two edges meet, whenever the pieces beside the corner are long enough.** The covered shape stays the same, by a proof for straight pieces (section 2). It mends all four frame corners in every corpus file that has the frame, and removes edges: a frame goes from 24 to 8. Curved pieces come second, with a stop, because the Tiger's corners are nearly all curved. A stroke that crosses itself stays wrong at a few pixels, by more than 100 levels of 255 at worst; only a general removal of overlaps, or a different coverage rule, mends that.

| Question for the owner | Pick |
|---|---|
| Q1. Which remedy | our own inner corners (section 2) |
| Q2. Corners beside curves | yes, as a second step that may fail on its own |
| Q3. Where the function lives | a small crate here; offered to kurbo later if you wish |
| Q4. When | after rule I merges (step r5), goldens made anew once |
| Q5. Fonts whose contours overlap | not now; decide with Shapeland's text |

Marks: [R] read in source; [M] measured by an earlier study; [C] computed for this document by a small model of the geometry (areas per pixel, no renderer run); [I] estimate or inference.

## Context

### The fault

`V` (R31) is the sum over a pixel of winding number times area; R32 takes min(|V|, one pixel). That equals the covered area only if the winding number inside the pixel takes at most two neighbouring values, which is R36's condition. An outline that overlaps itself has winding 2 there. If the shape's edge runs through the same pixel (winding 0), the surplus fills the empty part.

```
   the frame's top left corner, stroke 1 wide, pixel (1,1) to (2,2)

   (1,1)+----+----+      left half of the top row: covered twice
        | 2  | 1  |      three quarters covered: 0.75 -> 191
        +----+----+      sum 0.25*2 + 0.25 + 0.25 = 1.0 -> 255
        | 1  | 0  |
        +----+----+(2,2)
```

- **Where the loop comes from [R].** At a miter join within its limit, kurbo takes the inner side from the end of one edge to the path's own corner point and on to the start of the next edge (`do_join`). At a round or bevel join, and at a miter over its limit, it goes straight from one to the other, which leaves half as large a loop at a right angle: with round joins the same pixel would read 223 [C].
- **It is not only small strokes.** The worst surplus over 40 random placings of one corner [C]:

| Stroke width, px | Turn 20° | 45° | 90° | 135° |
|---|---|---|---|---|
| 1, miter (round) | 12 (1) | 27 (5) | 55 (32) | 67 (62) |
| 4, miter (round) | 89 (7) | 93 (56) | 62 (62) | 26 (26) |
| 10, miter (round) | 104 (31) | 88 (88) | 54 (54) | 25 (25) |

  It touches one to a few pixels a corner; the rest of the edge is right.
- **A second fault at round and bevel joins.** If a piece beside the corner is shorter than about half the stroke width, that straight cut removes area nothing else covers, and leaves a hole. Example: width 16, first piece 0.8 long, a right-angled bevel; 26 px² are missing, whole pixels among them [C, by a copy of kurbo's join rule; kurbo itself was not run].

### Who makes stroke outlines today

One call: `stroke_item` in `spinext-testkit/src/corpus.rs`, which already adds the dots that kurbo drops. Through it go the corpus check, the goldens, the benches and the demo's Tiger (52 strokes; Paris has none). The effects code strokes nothing. **Shapeland's own scenes have only rectangles and circles, so no pixel of the product is wrong today.** Its Vello renderer would show the same fault: it strokes with kurbo and clamps a summed area too [R, `vello_common`'s `flatten.rs` and `strip.rs`]. Whatever fixes the outline fixes every renderer behind the seam.

### How much it shows

- 662 of the 665 corpus files in the manifest draw the frame [C, counted in the files]. Beyond it, 402 corners between straight pieces and 26 beside a curve (655 files could be read) [C].
- The Tiger at 4 px a unit: 525 of about 31,500 partly covered stroke pixels are more than 1 level over, 96 more than 32, the worst 119 [C].

## Goals / Non-goals

Goals: every inner corner between straight pieces exact within R36; curved ones where it can be shown safe; one function for every caller. Non-goals: matching resvg or SVG's stroking rules (D-16 stands); a change to `SPEC.md`; strokes inside the renderer; dashing, which stays kurbo's.

## Design

### 1. The remedies compared

| | Cost | Reach | What stays wrong |
|---|---|---|---|
| **1. Inner corners made well (pick)** | about 400 lines [I]; a few multiplications a corner, when an outline is made, never in a frame; 1 to 4 fewer edges a corner | all long straight corners; most curved ones with step s2 | strokes that cross themselves; short pieces; very tight curves; fills that overlap themselves |
| 2. Remove all overlaps on the CPU | 1,000 to 1,500 lines of careful integer geometry [I], or a new dependency (kurbo has none [R]; others unchecked); several times the stroker's own time [I] | everything, fonts and authors' fills too | nothing beyond rounding |
| 3. The renderer resolves the rule below a pixel | a new coverage rule in every renderer | everything | the exactness of ordinary edges |
| 4. Leave it | none; 4 of the 80 pixels each corpus file may miss stay spent | none | all of the above |

**On 2.** It must find every crossing of n edges, about O((n + k) log n) for k crossings, and stay right when crossings nearly coincide. On R20's 1/32-pixel grid that can be done exactly, at the price of moving edges by up to 1/64 px. But that grid exists only after a shape is placed, and shapes placed on the GPU never have it on the CPU. Done earlier, it turns curves into polygons for one range of zoom. It is the right tool for a glyph, cleaned once and kept, and too much for a frame's corner.

**On 3, plainly: not impossible, but it would replace rule I, not amend it.** Rule I is fast and exact because a pixel is one integer to which each edge adds its share in any order (P1). Which part of a pixel is covered twice cannot be read from that sum.
- *With samples*: a winding number at each of 16 points. Vello offers this beside its area mode, whose documentation names our fault ("conflation artifacts") [R]. Per-tile's scratch would grow from 4 to 16 bytes a pixel, and its stored blocks and drawing could stay. The sort-based path, whose sorted keys carry areas, would need a new form. Coverage would come in 17 steps of 15 levels, where rule I is on average 0.54 levels from exact on the corpus [M]. `SPEC.md` sections 4 and 5, every fixture and every renderer would be redone.
- *Exactly*: each pixel would sort and intersect its own edges, with no bound on their number.
- *Per shape*: samples only for a shape its caller marks as overlapping. Two rules side by side; the only form worth a study, should authors' self-overlapping fills ever matter.

### 2. The corner rule

At a corner with turn θ, let h be half the stroke width. The two inner edges cross at a distance h·tan(θ/2) back from the corner.

**Between two straight pieces, if both are at least 2h·max(1, tan(θ/2)) long, the inner side has one point: that crossing.** A right angle asks for pieces as long as the stroke is wide. Otherwise the inner side goes through the path's corner point, at every kind of join; that is never a hole.

**Why the covered shape cannot change.**
1. With every inner side through its corner point, the outline is a sum of simple parts of one direction: a rectangle for each piece, a wedge for each outer corner, the caps. So the winding number at a point is the number of parts that cover it.
2. Turning at the crossing takes away one kite: crossing, edge end, corner, edge start. The kite reaches back at most h·max(1, tan(θ/2)) along either piece, so it lies in both rectangles, in the half of each nearest the corner.
3. So a point (off the pieces' midlines) is in at most one kite for each rectangle, and each kite uses up two rectangles. Of r rectangles over a point, at most r/2 are taken away: the number stays at least 1 where it was.

"Half" matters: a closed triangle with sides only just as long as each corner alone needs would lose its centre. A model run over 3,686 random polylines, open and closed, all three joins, changed no covered area [C].

**Outer side.** Where a miter is drawn between two such straight pieces, its tip replaces three points in a line. That saves two edges more and rounds slanted edges once instead of twice.

**What still overlaps:**

| Case | Result |
|---|---|
| A piece shorter than the condition: sharp corners (a turn of 170° asks for 11 widths), small zigzags, a dash that ends near a corner | the loop stays, as today |
| A stroke that crosses or touches itself | stays: up to 62 levels over at a right-angled crossing, 114 at 15° [C]. The star of `in-use.svg` falls from 40 pixels more than 1 level over, the worst by 82, to 22 with a worst of 59, all at crossings [C] |
| Round or square caps of neighbouring dashes that meet | stays |
| A curve tighter than half the width | kurbo's inner edge folds over itself; stays |
| Round and bevel joins | mended as miters are: the inner side does not depend on the join |

### 3. Corners beside curves (step s2)

The Tiger has 309 real corners; 3 lie between straight pieces [C]. So section 2 alone does nothing for it.

Here the crossing of the two inner edges is found numerically: a line against a curve by kurbo's `intersect_line`, two curves by following both edges in short steps. The one nearest the corner is used, if it lies in the nearer half of each edge; otherwise the corner stays as kurbo makes it, or goes through the corner point if a piece is short. There is no proof here that the covered shape is kept. In the model it was, on all 52 Tiger strokes (largest change 0.3 levels, the model's own error), and the pixels over by more than 1 level fell from 525 to 156 [C].

**Stop:** if any corpus, Tiger or random outline loses or gains covered area beyond the stroker's tolerance, s2 is dropped and s1 stands alone.

### 4. Where it lives

A new crate, `crates/stroke` (`shapeland-stroke`), depending on kurbo alone: a path, a style, dashes and a tolerance in; an outline for the non-zero rule out. It has its own joins and caps, kurbo's public `offset_cubic` for curves and `kurbo::dash`, and takes over the dots from `corpus.rs`. kurbo's join code is private, and repairing its output after the fact would mean guessing which points were a corner. `stroke_item` calls it; so will Shapeland's scene graph when it has strokes.

### 5. What changes, and when

**Not before rule I's merge (design/034, step r5)**: its goldens were checked on the condition that only pixels a slanted edge enters may change. Nor between two halves of a judged comparison, since the Tiger's edges change with s2.

| Protected file | Expected change |
|---|---|
| `goldens.txt`, `goldens-flat.txt` | about 660 of 729 scenes each, nearly all at the frame's four corners only [I] |
| `goldens/images/` | the 12 corpus pictures of 19 [I] |
| `goldens-images.txt`, fixtures, `SPEC.md`, `COUNTERS.md` | none |
| `corpus-exceptions.txt` | `M-A-trimmed.svg` (D-162) should pass, 83 less 4 being 79 of 80, and leave. `M-A-s.svg` had 82 on today's rule and may leave too; its count on rule I is not known here. `M-C.svg` and `invalid-transform.svg` go from exactly 80 to 76. Group K stays: 84 of 80 allowed, on today's rule. The others are known after the run |
| `spinext-timing/tests/demo_second_checked.rs` | its 14 frame hashes, if s2 lands |

An exception that is no longer needed fails the check, so the list must be edited; the final list goes to the owner before the merge.

| Step | Does | Must pass |
|---|---|---|
| s1 | The crate; straight corners; `stroke_item` moved over | "Testing plan", 1 to 4 |
| s2 | Corners beside curves | the same, and section 3's stop |
| s3 | Goldens and exceptions once, for whatever of s1 and s2 stands; the full check | 5 and 6; the owner's word on the list |

**Approval covers** s1, s2 under its stop, and the table's changes; the merge itself waits for the owner's word on the final list.

## Portability notes

The crate is core-portable: geometry only, no graphics dependency, no prototype-only feature. It works above the renderer boundary, so Forma stays unmodified and gets the same outlines; whether Forma's coverage has the same fault is unchecked.

## Testing plan

1. **The covered shape is kept.** Over random polylines (open, closed, every join and cap, pieces from far shorter than the width to far longer), the exact area per pixel equals that of the outline whose corners all go through the corner point, by the existing exact-area oracle. Hand cases: the triangle of section 2; the short piece of "The fault".
2. **R36's condition holds**: a stroke whose corners all qualify, and which does not cross itself, has winding 0 or 1 everywhere.
3. **Pixels**: the frame's corner gives 191 on `cpu`; a frame has 8 edges.
4. **Nothing else moves**: an outline with no qualifying corner and no short piece equals kurbo's, bit for bit.
5. **Goldens**: every changed pixel lies near an inner corner, a miter or a short piece, and is nearer the exact area than before or within R36's bound.
6. **Corpus**: no file that passes today fails; exceptions only leave.

Faults the tests must catch: the length condition dropped, or without its "half"; the crossing on the outer side; the straight cut kept beside a short piece.

## Alternatives considered

- **General removal, samples, leaving it**: section 1.
- **Change kurbo first and wait.** Its authors have thought of it: a test comment speaks of simplifying "inner joins by computing intersections" [R, `src/expand.rs`]. But the date would be theirs. Our function can be offered later.
- **Draw the corpus frame as two rectangles.** Mends one picture element and hides the cause.

## Fills that overlap themselves: text

The same surplus appears wherever a font's contours overlap. Checked: 69 letters, digits and marks of nine fonts at 14 and 28 px [C].

- Six static fonts, Noto Sans (our text scenes' font) among them: no overlap, no wrong pixel.
- Three variable fonts: 13 of 69 characters in Roboto Flex, 15 in macOS's interface font, 6 in its monospaced one, such as K, A, k, 6 and 9. In the whole set 15 to 42 pixels are more than 8 levels over, the worst 55 to 70, where strokes of a letter meet.

So our text scenes are right, and text in such a font would be slightly too heavy at some joints. The built-in test glyphs overlap by design and keep their goldens. The remedy for a font is the second one of section 1, once a glyph.

## Questions for the owner

**Q1. Which remedy?** (a) Our own inner corners (pick): mends the frame and every ordinary corner cheaply, for all renderers; crossings stay wrong. (b) General removal now: also mends crossings and fonts; three times the code, and curves become polygons. (c) A new coverage rule: replaces what was just approved. (d) Leave it.

**Q2. Corners beside curves?** (a) Yes, as step s2 with its stop (pick): without it the Tiger does not improve. (b) Straight corners only: proven throughout, 100 to 150 lines less [I].

**Q3. Where does it live?** (a) `crates/stroke` (pick). (b) Inside the test kit: less to set up, moved when Shapeland gets strokes. (c) A change to kurbo, waiting for its release.

**Q4. When?** (a) After r5, s1 and s2 landing together, goldens made once (pick). (b) s1 alone first: the frame is right sooner, about 660 goldens change twice.

**Q5. Fonts with overlapping contours?** (a) Record it and decide with Shapeland's text design (pick). (b) General removal for glyphs now.

## Open questions introduced

- **OQ-104 — Shapes that overlap themselves:** fonts with overlapping contours, strokes that cross themselves, authors' fills. Remove overlaps once per glyph, sample such shapes only, or accept it? With Shapeland's text design.

## Not known

- kurbo and our renderers were not run for this document; every [C] pixel figure is from the model, which left out R20's rounding and the 1/16 px flattening. It gives the star's worst pixel as 82 and the frame's as 255, as the corpus study measured.
- How often curved corners fail section 3's test in other drawings.
