# What should limit backdrop blurs in a frame: charter and findings

Status: written 2026-12-23 from reading and small sums; no judged figure
yet. Section 6 says how tomorrow's rows of the group `backdrop` fill it in.

**Question.** A frosted-glass panel (backdrop blur) needs what lies beneath
it rendered a second time before the frame. The approved design limits them
by count: four a display, or one. Is a count the right limit?
**Why.** A rough run suggests the second render's cost follows the region's
size, so four small panels and four full-screen ones are not the same load.
**Method.** Reading of design/022, step e8m and its probe's source, the
effects study and its notes; arithmetic on areas. Nothing built or run.
Figures are marked *measured* (source), *rough*, *summed* (by me) or *guess*.

## The answer in short

- **Pick: a budget over second renders, not a count of panels.** Each
  second render is charged its region grown by the blur's reach, plus a
  fixed charge `A0`; a display's charges may sum to `Q`; at most `N`
  renders. All are areas or counts, so the renderer decides from the scene
  alone, before rendering, as the design requires of every fallback.
- **The rough figures do not yet show a fixed part.** The strip that cost
  "about half of a quarter" *is* half of a quarter in area (0.53 with the
  reach, *summed*): cost in proportion to area predicts it. Only the two
  display sizes disagree with pure area, and their content differs a pixel
  too. `A0` may come out near zero.
- **Panels may share one second render** when nothing drawn between them
  lies beneath the later one. It changes a key in design/022 section 4:
  worth it only if `A0` is large.
- **A plain count is preferred** if a sixteenth costs two thirds or more of
  a quarter, or if area does not predict cost within a fifth.

## 1. What is fixed now

- design/022 **section 1, "Allowances"**: "A display has 16° effects, 4°
  backdrop regions and 6° display areas of targets, held by the root
  session." (° marks a provisional constant.)
- **Section 6, "Gate"**: "**Allowance:** section 1. Fixed-cost kernels
  only. **Fallback:** the node's content over the sharp backdrop; a client
  must stay legible so."
- **Section 6, "Retention and damage"**: "A move, even by whole pixels, is
  a miss. Under scrolling content it is never a hit [F 5.2]. Stale reuse is
  not offered (D-107, pick 5)."
- **Steps, row e8**, what it decides: "the count: 1° in place of 4° if a
  region of a quarter of the display costs over 1 ms°".
- e8m.md, **"Fixed before the judged run (2026-12-23)"**: "The design's
  rule names no display. It is read on the largest one timed, the meadow at
  3840 × 2160, moving, a quarter: `frame_wall` of `split` less `image`.
  Over 1 ms there: one backdrop a frame." and "a rough run shows that a
  strip costs about half of a quarter, so a count alone bounds little."

A backdrop thus has two limits already: the count, and its targets' bytes
within the 6° display areas (section 4). Neither is stated as time. Every
fallback is "decided a frame and a node, from the scene alone and never
from what happens to be kept" (section 1).

## 2. What the rough figures say

Regions as the probe makes them: the box grown by 60 px (the reach of sigma
20), cut by the surface. The kind itself grows its region by 72 px at sigma
20, or slightly more, and is not cut by the surface (step e8), so its areas
are a little larger than these. Areas *summed* from the probe's definitions. Costs
*rough*: an unjudged run, relayed in this study's brief; e8m.md has only
the strip's ratio.

| Display | Region | Grown area, px | Of the surface | Of the quarter | Rough cost |
|---|---|---|---|---|---|
| 1920 × 1080 | quarter | 712,800 | 34.4% | 1 | about 0.8 ms |
| | sixteenth | 234,000 | 11.3% | 0.33 | none yet |
| | strip | 374,400 | 18.1% | 0.53 | about 0.4 ms |
| 3840 × 2160 | quarter | 2,448,000 | 29.5% | 1 | about 1.9 ms |
| | sixteenth | 712,800 | 8.6% | 0.29 | none yet |
| | strip | 1,267,200 | 15.3% | 0.52 | none yet |
| 1280 × 800, text | quarter; sixteenth; strip | 395,200; 140,800; 204,800 | 38.6%; 13.8%; 20.0% | 1; 0.36; 0.52 | none yet |

- A line through the two 1080p points: 1.18 ms a megapixel, fixed part
  −0.04 ms (*summed* from rough figures). None.
- A line through the two quarters: 0.63 ms a megapixel, fixed part 0.35 ms
  (*summed*); it predicts 0.59 ms for the 1080p strip, not 0.4. Both cannot
  hold: cost follows something besides area, most likely content. *Guess.*

## 3. Candidate limits

**(a) A count of panels (now).**
- *Allows* four panels of any size, so four full-screen second renders;
  refuses a fifth small chip: *wrong* both ways if cost follows area.
- *Over the limit:* panels behind the front-most four show their content
  over a sharp backdrop. It changes only when a panel comes or goes.
- *Decidable before rendering:* yes, by counting. Precedent: Android's
  compositor ignores blur requests past 10 (notes, `android.md`).

**(b) A fixed charge plus area.** A second render over grown region `A_i`
(it grows with sigma: a 1080p sixteenth to 1.8 times, *summed*) is charged
`A_i + A0`; the charges may sum to `Q`. `A0` is a render's fixed cost as
the area that costs the same; the blur's own passes (30 to 45 µs at 512 ×
384, *measured*, effects-probe.md) belong in it.
- *Allows* many small panels or one large; refuses four full-screen ones.
  *Wrong* where the content beneath is dense: text may cost more a pixel
  than the meadow, and the charge does not see it.
- *Over the limit:* front-most first, the rest fall back. New against (a):
  a panel that grows, or whose sigma grows, can push another into fallback
  with no panel added: a visible pop, not solved here.
- *Decidable before rendering:* yes: clip boxes, sigma, three constants.

**(c) Sharing and merging.** (b)'s budget, with fewer renders than panels.
- *Share:* two panels under one backdrop root read the same picture if no
  item between them in z-order, the earlier panel included, touches the
  later one's region grown by its reach. One render serves both; each blurs
  its part at its own sigma. *Merge:* shared regions go into one target
  when `A(bounding box) + A0` is under the sum of the separate charges.
- *Allows* a toolbar, a tab bar and a row of chips for one fixed charge.
  *Wrong* for panels with content between: none shared. *Over:* as (b).
- *Decidable before rendering:* yes, by box tests of the items between two
  panels, at worst items × panels a frame, on boxes the scene holds.
- *Its price:* section 4 keys the kept input by effect node; a shared input
  needs a key by root, place in the order and region. A contract change.
- Precedent: Flutter shares one capture among sibling backdrops; Android's
  compositor one blur among regions of one radius (findings 3.3, 4.1).

## 4. A kept backdrop over content that stands still

- By section 4 it is a hit: no second render, no blur pass. In tomorrow's
  "content still" blocks `split` less `image` must be near zero.
- What remains is the image drawn in the frame: over the whole surface, 15
  to 17% dearer to draw than a plain colour (*measured*, reports/images.md,
  a draft). The frame may skip what it hides only where image and clip are
  fully opaque (SPEC R41); the probe's image is, a rounded glass panel is not.
- **The limit must not count hits**: the fallback is decided "never from
  what happens to be kept". A still panel holds its full charge. Rightly:
  misses come when the frame is busy (a scroll beneath, a panel moving).
- No row covers a small change beneath a panel (a cursor). Section 5's rule
  redoes only the changed texels grown by the reach, so that frame costs
  about the fixed part alone; sharing does not help it. *Inference.*

## 5. On a tiling phone GPU

Nothing here is measured by us; the project has no Android device (effects
findings 7.2), and no source has the time of a second pass in a frame on
any phone (findings 1.1, 7.2). Others' figures, from follow-up 2 of the
notes unless said:
- A frame's fixed cost: about 50 µs on a Mali, 94 µs on a PowerVR, one
  source each, neither a bound (findings 1.2).
- Loads and stores are a pass's dear part: about 3.9 ms of a 10.6 ms frame
  on an Adreno headset; a split pass ran at 41 against 49 frames a second
  on a Samsung device (vendors' figures, 3D scenes, chips unnamed).

For the limit, all *inference*:
- The fixed part is likely larger beside the area part, so `A0` is larger,
  sharing gains more and a count is nearer right. The area part stays: a
  stored target costs bandwidth by its size.
- Spinext draws the frame once with the blurred image as an item; it does
  not stop the parent's pass and resume it with a load, as Skia does. Its
  composite is compute; whether a dispatch between passes costs a pass
  boundary on a tiler is unknown (findings 7.2, A3).
- `A0`, `Q`, `N` belong to a renderer and a device class, not to Vulkan.

## 6. The pick, and how tomorrow's rows set it

**A display's second renders are limited by `Σ (A_i + A0) ≤ Q` and a count
`N`**; `A_i` is a render's region grown by its reach, cut by the surface.
Front-most first; the rest fall back as section 6 says. Sharing by 3 (c) is
specified now and built only if `A0` is large.
Unknowns: `a` (ms a megapixel), `F` (ms a render), `A0 = F / a`, `T` (ms a
frame may spend on second renders: the owner's), `Q = T / a`, `N`.

- **Rows.** For each unit (`meadow-1920x1080`, `meadow-3840x2160`,
  `glyph-1280x800`) and region, the "content moves" blocks, `image`
  against `split`: `d = frame_wall(split) − frame_wall(image)`, with its
  interval; `gpu_second` and `second_wall` give the GPU's and CPU's share.
  A text-page row counts only by e8m's rule on the GPU probes.
- **Formula.** In each unit the least-squares line `d = F + a · A` through
  the three regions, areas from section 2. Three points, two unknowns: the
  one residual is the test of the model.
- **Checks first.** "Content still": `d` near zero in every block, else
  nothing is set. `once` against `split`, a panel's whole price, sets none.
- **Setting.** `a` and `F` from the meadow at 3840 × 2160, where e8m reads
  the rule; the other units show how far content and size move them. `N`
  stays 4° unless `F` alone passes a quarter of `T`. `T` is not ours: the
  design's rule implies about 4 ms for four quarters (*guess* at intent).

**The plain count is the better limit if:**
1. `d(sixteenth) ≥ ⅔ · d(quarter)` on both meadow units: `A0` is then a
   grown quarter or more (*summed*: 0.65 to 0.66 at that point), the fixed
   part outweighs a quarter's area, and sharing is the thing to build.
2. The line's residual passes a fifth of `d(quarter)` in a meadow unit, or
   `a` differs by over a factor of 2 between the 3840 × 2160 meadow and the
   text page: area does not predict cost. (Thresholds mine: *guess*.)
3. `d(quarter) ≤ 1 ms` at 3840 × 2160, and section 4's memory sum already
   refuses several full-screen panels: the approved 4 stands by its own
   rule and a third limit buys little. (That sum is not done here.)
If none holds and `F` is under a tenth of `d(quarter)`: `A0 = 0`, plain area.

## 7. The judged rows (2026-12-24)

`spinext/reports/data/backdrop-image-split`, build `35cb41c`, 16 runs a side, power mode high.
`d` is `frame_wall` of `split` less `image` where the content beneath moves: the second render
alone, **without the blur** (e8m.md). All nine rows are established and none is `drift`. The GPU
probe after each of the nine blocks reads 255 µs on both sides, the top clock. Before the six
meadow blocks it wanders between clock levels (medians 256 to 679 µs, every interval includes no
change); before the text page it reads 255.

| `d`, ms | quarter | sixteenth | strip | `a`, ms a megapixel | `F`, ms | largest residual, of the limit |
|---|---|---|---|---|---|---|
| meadow 1920 × 1080 | 0.83 | 0.49 | 0.43 | 0.81 | 0.22 | 0.10 of 0.17 |
| meadow 3840 × 2160 | 1.79 | 0.75 | 0.78 | 0.64 | 0.17 | 0.19 of 0.36 |
| text 1280 × 800 | 0.41 | 0.28 | 0.26 | 0.56 | 0.18 | 0.03 of 0.08 |

- **The approved rule:** a quarter at 3840 × 2160 costs 1.79 ms, over 1 ms: **one backdrop a
  display** until the owner decides otherwise.
- **The checks of section 6 speak for area.** A sixteenth costs 0.58 and 0.42 of a quarter on the
  two meadow units (limit two thirds); the residuals stay under a fifth of the quarter; `a` differs
  by 1.15 between the 3840 × 2160 meadow and the text page (limit 2); a quarter costs over 1 ms.
- **`A0`:** at 3840 × 2160 `F` is 9.4% of a quarter's cost, just under the tenth, so by the rule
  `A0 = 0`, plain area. It is a near thing: at the smaller sizes `F` is 27 and 44% of a quarter.
  The ceiling `N` covers that case.
- **What the line hides:** the strip has 1.6 to 1.8 times a sixteenth's area and costs the same.
  It lies along the top, where the meadow is sky and the page has fewer lines [G]. Content moves
  the cost as much as the fixed part does.
- **Content that stands still:** `split` less `image` reads 0.989 to 1.021, no row established.
- **`backdrop-once-split`** (against the frame drawn once): the same differences, 0.80, 0.50, 0.45,
  1.87, 0.70, 0.91, 0.40, 0.28 and 0.30 ms, but 16 of its 18 blocks are `drift`; only the quarter
  at 3840 × 2160 (1.283) and one row of still content (the strip there, 1.020, 0.13 ms) are
  established. Not used.
- **`Q`:** `T / 0.64` megapixels of grown region: 1 ms is 1.6, 2 ms is 3.1, 4 ms is 6.3 (a quarter
  of 3840 × 2160 is 2.4 with its reach). The blur's own time comes on top and is not in `T`.

## The question for the owner

design/022 allows a display four frosted-glass panels, or one if they prove
dear. The price seems to depend on how big the panels are, not how many.
**Should the limit become a total area of panels a display (each counted
with a small fixed surcharge, and a ceiling on their number), in place of
the count of four or one?** If yes, one number is yours to give: how many
milliseconds of a frame the panels may take.
