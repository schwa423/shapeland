# 036 — Stroke outlines that do not overlap at inner corners
Status: Approved (2026-12-24); its stop for step s2 and its claims about curves tighter than half the width amended by D-169
Answers: OQ-103 (b). Bears on OQ-103 (a), D-16, D-162.
Basis: `research/spinext-corpus-failures.md`; `spinext/SPEC.md` R20, R31, R32, R36; design/023 and 034 (rule I); kurbo 0.13.1, `src/stroke.rs`.

## Summary

**The inner corner of a 1-pixel frame should be 191 and we draw 255, because the outline we are given for the stroke covers a small square at that corner twice, and the renderer adds the two up before it cuts off at full. The renderer does what its rule says; the outline is the thing to fix.**

**Proposed: a stroke function of our own that turns the inner side of a corner where its two edges meet, whenever the pieces beside the corner are long enough.** The covered shape stays the same, by a proof for straight pieces (section 2). It mends all four frame corners in every corpus file that has the frame, and removes edges: a frame goes from 24 to 8. Curved pieces come second, with a stop, because the Tiger's corners are nearly all curved. A stroke that crosses itself stays wrong at a few pixels, by more than 100 levels of 255 at worst; only a general removal of overlaps, or a different coverage rule, mends that.

| Question for the owner | Pick |
|---|---|
| Q1. Which remedy | our own inner corners (section 2) |
| Q2. Corners beside curves | yes, as a second step that may fail on its own |
| Q3. Where the function lives | a module of the test kit that needs kurbo alone, moved out when Shapeland draws strokes |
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
- **It is not only small strokes.** The worst surplus seen in about 200 random placings of one corner [C]:

| Stroke width, px | Turn 20° | 45° | 90° | 135° |
|---|---|---|---|---|
| 1, miter (round) | 13 (2) | 28 (5) | 59 (33) | 80 (68) |
| 4, miter (round) | 89 (10) | 93 (57) | 62 (62) | 35 (35) |
| 10, miter (round) | 112 (31) | 96 (96) | 63 (63) | 34 (34) |

  It touches one to a few pixels a corner; the rest of the edge is right.
- **A second fault at round and bevel joins.** If a piece beside the corner is shorter than half the stroke width times the sine of the turn, that straight cut can remove area nothing else covers, and leave a hole. Example: width 16, first piece 0.8 long, a right-angled bevel; 26 px² are missing, whole pixels among them [C, by a copy of kurbo's join rule; kurbo itself was not run].

### Who makes stroke outlines today

One call: `stroke_item` in `spinext-testkit/src/corpus.rs`, which already adds the dots that kurbo drops. Through it go the corpus check, the goldens, the benches and the demo's Tiger (52 strokes; Paris has none). The effects code strokes nothing. **Shapeland's own scenes have only rectangles and circles, so no pixel of the product is wrong today.** Its Vello renderer would show the same fault: it strokes with kurbo and clamps a summed area too [R, `vello_common`'s `flatten.rs` and `strip.rs`]. Whatever fixes the outline fixes every renderer behind the seam.

### How much it shows

- 662 of the 665 corpus files in the manifest draw the frame [C, counted in the files]. Beyond it, 402 corners between straight pieces and 26 beside a curve (655 files could be read) [C].
- The Tiger at 4 px a unit: 525 of about 31,500 partly covered stroke pixels are more than 1 level over, 96 more than 32, the worst 119 [C].

## Goals / Non-goals

Goals: every inner corner between straight pieces of enough length exact within R36; curved ones where it can be shown safe; one function for every caller. Non-goals: matching resvg or SVG's stroking rules (D-16 stands); a change to `SPEC.md`; strokes inside the renderer; dashing, which stays kurbo's.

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
- *With samples*: a winding number at each of 16 points. Vello offers this beside its area mode, whose documentation names our fault ("conflation artifacts") [R]. Per-tile's scratch would grow from 4 to 16 bytes a pixel, and its stored blocks and drawing could stay. The sort-based path, whose sorted keys carry areas, would need a new form. Coverage would take 17 values, 16 levels apart, where rule I is on average 0.54 levels from exact on the corpus [M]. `SPEC.md` sections 4 and 5, every fixture and every renderer would be redone.
- *Exactly*: each pixel would sort and intersect its own edges, with no bound on their number.
- *Per shape*: samples only for a shape its caller marks as overlapping. Two rules side by side; the only form worth a study, should authors' self-overlapping fills ever matter.

### 2. The corner rule

Let θ be the turn at a corner and h half the stroke width. The two inner edges cross h·tan(θ/2) back from the corner.

**Between two straight pieces the inner side takes the first of these that applies, at every kind of join:**
1. **both pieces at least h·max(sin θ, tan(θ/2)) long: one point, the crossing;**
2. **both at least h·sin θ long: straight from the end of one edge to the start of the next, as kurbo's round and bevel joins do;**
3. **otherwise: through the path's corner point.**

**On a closed path one corner may have to give way:** if every corner takes 1 or 2, and every piece is shorter than the reaches (the lengths above) of its two corners together, the closing corner takes 3.

**Beside a curve:** where a piece's other end is a corner beside a curve, the piece must also be at least as long as this corner's reach and h·sin of the turn at that other corner together; otherwise the next case is tried.

A right angle thus asks for pieces half as long as the stroke is wide. Case 2 matters only for turns above 90°: up to there sin θ is the larger of the two lengths, and cases 1 and 2 ask the same. Case 3 applies only where kurbo's straight cut can leave a hole; it overlaps more than that cut, but is never a hole.

**Why the covered shape cannot change.**
- With every inner side through its corner point, the outline is a sum of simple parts of one direction: a rectangle for each piece, a wedge for each outer corner, the caps. So the winding number at a point is the number of parts that cover it.
- Case 1 takes away one kite (crossing, edge end, corner, edge start). Seen along either piece, its far points are the crossing, at h·tan(θ/2), and the other edge's end, at h·sin θ; so it lies inside both rectangles. Case 2 takes away the half of the kite next to the corner, which reaches back h·sin θ: inside both again.
- Take a point covered by r rectangles. A cut lies over a point only if both pieces of its corner do, so each cut over it belongs to a corner between two of those r, neighbours on the path. On an open path r pieces, neighbours or not, have at most r − 1 such corners among them, so at least one layer is left. On a closed path there can be r cuts only if the point is in the cut of every corner; one piece as long as its two reaches together excludes that, and so does one corner in case 3.

Without the closing rule a closed triangle with sides 0.9 of the stroke's width loses its centre [C]. A model run over 1,500 random polylines, open and closed, with all three joins and many short pieces, changed no covered area; without the closing rule 19 of them had holes [C]. The argument is for the non-zero rule, which every stroke uses; under even-odd it does not hold. It is for paths of straight pieces.

**Why curves need the rule beside them.** kurbo's straight cut at a corner beside a curve takes a layer too, and the curve may be too short to have put one there. Example, h = 1, round or bevel joins: a straight piece 3 long, a turn of 90°, a straight piece 1 long, a turn of 90° the same way, a gentle curve 0.1 long. With case 1 at the first corner, both cuts lie over the same points, which only the two straight pieces cover: 0.41 h² is lost, against 0.16 with kurbo's outline today [C]. Under the rule the middle piece would have to be 2 long, so the first corner takes case 3 and nothing is lost. The two cuts then never share a point of the straight piece, so ours adds nothing to what kurbo's cut may lose alone. In s2 the same holds for every curve corner that keeps kurbo's join. A curved strip counts as a part only if the curve is no tighter than h, so test 1 includes mixed paths [I].

**Details.**
- *Outer side.* Where case 1 meets a miter, the tip replaces three points in a line. That saves two edges more and rounds a slanted edge once instead of twice.
- *Closing a path.* The last corner is known only at the end, and then moves the first point already written on both contours: to the crossing on the inner one, to the miter's tip on the outer.
- *Very small turns.* Below kurbo's threshold (sine of the turn under twice the tolerance over the width) no join is made, as now: the edge misses its true place by at most the tolerance, and nothing overlaps.

**What still overlaps:**

| Case | Result |
|---|---|
| Pieces too short for case 1: sharp corners (a turn of 170° asks for 5.7 widths), small zigzags, a dash that ends near a corner | a loop stays; in case 3 it can be larger than kurbo's |
| A stroke that crosses or touches itself | stays: up to 62 levels over at a right-angled crossing, 114 at 15° [C]. The star of `in-use.svg` falls from 40 pixels more than 1 level over, the worst by 82, to 22 with a worst of 59, all at crossings [C] |
| Round or square caps of neighbouring dashes that meet | stays |
| A curve tighter than half the width | kurbo's inner edge folds over itself; stays |

### 3. Corners beside curves (step s2)

**Until s2 a corner with a curve on either side is made exactly as kurbo makes it**, its fault beside a short piece included. The Tiger has 309 real corners, 3 of them between straight pieces [C], so s1 alone does nothing for it.

In s2 the crossing of the two inner edges is found numerically: a line against a curve by kurbo's `intersect_line`, two curves by following both edges in short steps. The one nearest the corner is used, if it lies in the nearer half of each edge (stricter than section 2 on purpose, since nothing is proven here); otherwise the corner stays kurbo's. There is no proof here that the covered shape is kept. In the model it was, on all 52 Tiger strokes (largest change 0.3 levels, the model's own error), and the pixels over by more than 1 level fell from 525 to 156 [C].

**Stop:** if any corpus, Tiger or random outline loses or gains covered area beyond the stroker's tolerance, s2 is dropped and s1 stands alone.

### 4. Where it lives

**One module of the test kit, `spinext-testkit/src/stroke.rs`, that uses kurbo and nothing else of ours, so that it can move out unchanged when Shapeland draws strokes.** design/003 rules that no Spinext crate depends on a Shapeland crate, so a crate under `crates/` could not serve the test kit, today its only user. A crate of its own, `spinext/crates/spinext-stroke`, is the alternative: tidier, for one caller.

A path, a style, dashes and a tolerance go in; an outline for the non-zero rule comes out. It has its own joins and caps, kurbo's public `offset_cubic` for curves and `kurbo::dash`, and takes over the dots from `corpus.rs`. kurbo's join code is private, and repairing its output afterwards would mean guessing which points were a corner. Where kurbo's code is adapted its copyright notice stays; the licences are the same as ours.

### 5. What changes, and when

**Not before rule I's merge (design/034, step r5)**: its goldens were checked on the condition that only pixels a slanted edge enters may change. Nor between two halves of a judged comparison, since the Tiger's edges change with s2.

**Pixels change along slanted edges too, not only at corners.** Moving an edge's end changes how R20 rounds it, and so the whole edge by a hair: 5 to 7 levels at worst in two models [C], and at most 16 by geometry. Such an edge is as close to its true place as before.

| Protected file | Expected change |
|---|---|
| `goldens.txt`, `goldens-flat.txt` | about 660 of 729 scenes each, most at the frame's four corners only [I] |
| `goldens/images/` | the 12 corpus pictures of 19 [I] |
| `corpus-exceptions.txt` | `M-A-trimmed.svg` (D-162) should pass, 83 less 4 being 79 of 80, and leave. `M-A-s.svg` had 82 on today's rule and may leave too; its count on rule I is not known here. Group K stays: 84 of 80 allowed, on today's rule. The others are known after the run |
| `spinext-testkit/tests/compare.rs` | its literal list of the exceptions |
| `spinext-timing/tests/demo_second_checked.rs` | already with s1, since two of its strokes have straight corners: the 14 frame hashes, the segment counts (298, 547) and the byte counts (2424, 4416, 6840) |
| `goldens-images.txt`, fixtures, `SPEC.md`, `COUNTERS.md` | none |

`M-C.svg` and `invalid-transform.svg` leave the exceptions with rule I, at exactly 80 of 80; this change takes them to 76. An exception that is no longer needed fails the check, so the list must be edited. As in design/034, the tests of every crate run on the changed tree, any further failing file joins the list, and the final list goes to the owner before the merge.

| Step | Does | Must pass |
|---|---|---|
| s1 | The module; straight corners; `stroke_item` moved over; the largest change along slanted edges measured | "Testing plan", 1 to 4 |
| s2 | Corners beside curves | the same, and section 3's stop |
| s3 | Goldens and exceptions once, for whatever of s1 and s2 stands; the full check | 5 and 6; the owner's word on the list |

**Approval covers** s1, s2 under its stop, and the table's changes; the merge itself waits for the owner's word on the final list.

## Portability notes

The module is core-portable: geometry only, no graphics dependency, no prototype-only feature. It works above the renderer boundary, so Forma stays unmodified and gets the same outlines; whether Forma's coverage has the same fault is unchecked.

## Testing plan

1. **The covered shape is kept.** Over random polylines (open, closed, every join and cap, pieces from far shorter than the width to far longer), the exact area per pixel equals that of the outline whose straight corners all go through the corner point, by the existing exact-area oracle; over paths that mix lines and curves, no more area is lost than with kurbo's outline. Hand cases: the triangle of section 2 and its example beside a curve; the short piece of "The fault"; round join, width 1, a right angle at (1, 1), an end piece 0.9 long: 178, where kurbo's outline gives 210.
2. **R36's condition holds**: a stroke whose corners all take case 1, and where no two parts (rectangles, outer corners, caps) overlap except the two rectangles that meet at a corner, has winding 0 or 1 everywhere.
3. **Pixels**: the frame's corner gives 191 on `cpu`; a frame has 8 edges; both contours of a closed path start at the moved point.
4. **Nothing else moves**: an outline whose corners are all beside curves, or below kurbo's threshold, equals kurbo's bit for bit (in s1).
5. **Goldens**: every changed pixel is near a corner between straight pieces, or is entered by a slanted edge that ends at one. The latter change by at most a stated number of levels, set from s1's measurement and never above 16 plus the rule's own rounding. The former are nearer the exact area than before or within R36's bound; any that are neither are listed for the owner.
6. **Corpus**: no file that passes today fails; exceptions only leave.

Faults the tests must catch: either length condition dropped or halved; sin θ left out of the first; the closing rule dropped; the rule beside a curve dropped; the crossing on the outer side; the first point of a closed contour not moved.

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

**Q2. Corners beside curves?** (a) Yes, as step s2 with its stop (pick): without it the Tiger does not improve. (b) Straight corners only: proven for paths of straight pieces, 100 to 150 lines less [I].

**Q3. Where does it live?** (a) A module of the test kit that needs kurbo alone, moved out when Shapeland draws strokes (pick). (b) A crate of its own, `spinext/crates/spinext-stroke`. (c) A change to kurbo, waiting for its release.

**Q4. When?** (a) After r5, s1 and s2 landing together, goldens made once (pick). (b) s1 alone first: the frame is right sooner, about 660 goldens change twice.

**Q5. Fonts with overlapping contours?** (a) Record it and decide with Shapeland's text design (pick). (b) General removal for glyphs now.

## Open questions introduced

- **OQ-104 — Shapes that overlap themselves:** fonts with overlapping contours, strokes that cross themselves, authors' fills. Remove overlaps once per glyph, sample such shapes only, or accept it? With Shapeland's text design.

## Not known

- kurbo and our renderers were not run for this document; every [C] pixel figure is from the model, which left out the 1/16 px flattening and, except for the slanted edges of section 5, R20's rounding. It gives the star's worst pixel as 82 and the frame's as 255, as the corpus study measured.
- How often curved corners fail section 3's test in other drawings.
