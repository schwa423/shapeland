# Draft: SPEC.md amendment for path clips (design/005)

**Superseded in part by D-11 (2026-12-13): Josh chose C′.** Rework
before applying: the pass-through rule in R40 applies to every group
with f_g = 255, with c_g = 255 for a group without a clip; P5 becomes
one statement (no split at opacity 255); add the property that an
unclipped group of opacity 255 equals its instances outside any group;
example 9.5 and any other existing example or fixture with an
opacity-255 group must be recomputed by the prototype and shown
unchanged (the scratch measurement found none changes); the four
goldens listed in design/005 item 6 are regenerated in step c-4 after
the check it describes. The note at the end of this file on coverage
at clip edges is now required by design/005.

Not in the tree. Apply after S2 closes (tag `spinext-s2`), as step c-1.
Numbers below come from the SPEC's own integer formulas (R4, R39),
computed by a throwaway script; the extended prototype must reproduce
them before the text is committed.

## Decisions the text fixes (all follow from design/005)

- Combined factor: f_g = div255(c_g · o_g), the same form as R38's s.
  c = 255 gives exactly o_g; o_g = 255 gives exactly c; c = 0 or
  o_g = 0 gives 0.
- f_g = 255 exactly when c_g = 255 and o_g = 255 (checked for all
  65536 pairs). So "c = 255 and opacity 255" is "f_g = 255".
- The c = 0 case needs no separate procedure: f_g = 0 scales the
  group's buffer to (0, 0, 0, 0), and compositing that changes nothing.
- A group WITHOUT a clip is always isolated, as today, even at opacity
  255. A group WITH a clip is passed through where f_g = 255. The two
  differ by rounding only (source-over is associative in real
  arithmetic), by at most a level or so; example below.
- Consequence for the rectangle equivalence: it has two parts.
  (a) opacity 255: a group with a whole-pixel rectangular clip equals
      the scene in which the group is removed, its instances and
      subgroups belong to its parent, and every instance in its subtree
      has its clip rectangle intersected with the rectangle.
  (b) opacity < 255: it equals the same group without the clip, with
      every instance in its subtree clip-rectangle-intersected.
  Part (a) is NOT "the same group without a clip": that one isolates.
  Tell Josh: this refines what I said in chat.

## R13, replace the first sentence block

**R13 (groups).** A frame has groups numbered 1..G. Group g has a parent
p(g) with 0 ≤ p(g) < g (0 is the root), an opacity 0..255, and
optionally a clip: a raster and an offset (dx, dy) of whole pixels. The
chain ... (unchanged) ... must be ≤ 32. A group with a clip counts
toward the depth like any other.

R7 table: "instance offset (pixels)" row becomes "instance and group
clip offset (pixels)". A clip that names a raster that does not exist is
an invalid group structure (an error, R7).

## New rule after R47 numbering: R48, placed in section 6 after R37

**R48 (group clip coverage and factor).** For a group g with a clip, the
clip coverage c_g at surface pixel (x, y) is the coverage (section 5,
with the clip raster's fill rule) of clip raster pixel (x − dx, y − dy).
No clip rectangle applies to it. The group's factor at the pixel is

    f_g = div255(c_g·o_g)

For a group without a clip, f_g = o_g at every pixel. f_g = 255 with a
clip exactly when c_g = 255 and o_g = 255. A group with a clip is
*passed through* at a pixel where f_g = 255. A group without a clip is
never passed through.

## R40, replace steps 2b and 4 and the closing paragraph

   b. While the open groups are a proper prefix of C_k, open the next
      group g of C_k: if g is passed through at this pixel (R48), it
      becomes open and the stack does not change; otherwise push
      (0, 0, 0, 0).
4. Closing group g: if g was passed through at this pixel, nothing
   else happens. Otherwise pop the top colour t, scale it to
   t' = (div255(t_r·f_g), div255(t_g·f_g), div255(t_b·f_g),
   div255(t_a·f_g)) with f_g of R48, and composite t' onto the new top
   (R39).

Closing paragraph gains: An instance in a group that is passed through
composites onto the buffer of the nearest enclosing group that is not
passed through, or onto the root's. Where f_g = 0 the group and
everything in it leave the pixel unchanged: t' is (0, 0, 0, 0). For a
frame in which no group has a clip, this procedure is the one this rule
defined before clips existed, step for step.

## R41, add to the exact examples

- Skipping a group with a clip, and every instance and group inside
  it, in a tile where its clip coverage is 0 at every pixel: f_g = 0
  there (R48).
- In a tile where a clipped group's coverage is 255 at every pixel:
  compositing its contents directly if its opacity is 255, and treating
  it as a group without a clip otherwise. Both are R48 and R40 read
  literally.
- Lowering a clip whose raster has coverage 0 or 255 at every pixel
  (for example a rectangle on whole-pixel boundaries) to clip
  rectangles, as P5 states.

And to the "must not" list: passing through a group that has no clip,
at any opacity (example 9.7 shows a byte that changes).

## New property P5 (section 6, after R41)

**P5 (rectangular clips agree).** Let group g have a clip whose
coverage is 255 at every pixel of a whole-pixel rectangle Q and 0 at
every other surface pixel. Then F is the same as for the frame in which
g has no clip and every instance whose chain contains g has its clip
rectangle intersected with Q, with one further change when o_g = 255:
g is removed, so that its instances and subgroups belong to p(g).
Reason: inside Q, f_g = o_g, which is the group without a clip, or
passed through when o_g = 255; outside Q, f_g = 0 and the intersected
clip rectangles give every instance coverage 0 (R37), so in both frames
the group's buffer contributes nothing.

(Check before committing: with o_g = 255, outside Q the comparison
frame has no group and instances with coverage 0: nothing. Inside Q:
instances composite onto the parent's level directly in both. With
o_g < 255: inside Q both isolate and scale by o_g. Outside Q the clipped
frame scales by 0; the comparison frame's buffer is (0,0,0,0) scaled by
o_g. Subgroups of g: in the comparison frame for o_g = 255 a subgroup
h with p(h) = g gets p(h) = p(g); depth drops by one, so validity is
kept. R15 contiguity is kept since removing a group from chains keeps
runs contiguous.)

## R47, add item 11

11. R48, R40 and P5 on frames with clipped groups: byte-identical to
    `cpu`; a whole-pixel rectangular clip against the frame P5 names;
    and items 9 and 10 on such frames.

## Worked example 9.7: a clipped group

Surface 3 × 1, background (200, 200, 200, 255). Group 1: parent 0,
opacity 255, with a clip whose coverage is 255 at pixel 0, 128 at pixel
1 (the left half, V = −1024) and 0 at pixel 2. Two instances in group
1, both covering all three pixels, opacity 255: A (128, 0, 0, 128),
then B (0, 0, 128, 128).

- Pixel 0: f = div255(255·255) = 255, so group 1 is passed through.
  A onto the background: (128 + div255(200·127), 100, 100, 255) =
  (228, 100, 100, 255). B onto that: (div255(228·127),
  div255(100·127), 128 + div255(100·127), 255) = (114, 50, 178, 255).
- Pixel 1: f = div255(128·255) = 128. Group 1 is opened. A onto
  (0, 0, 0, 0): (128, 0, 0, 128). B onto that: (64, 0, 128, 192).
  Scaled by 128: (32, 0, 64, 96). Onto the background (255 − 96 = 159;
  div255(200·159) = 125): (157, 125, 189, 255).
- Pixel 2: f = 0. The buffer scales to (0, 0, 0, 0): (200, 200, 200,
  255).

F = (114, 50, 178, 255), (157, 125, 189, 255), (200, 200, 200, 255).

The same group without a clip is isolated at pixel 0: its buffer
(64, 0, 128, 192) composites onto the background as (64 + 49, 49,
128 + 49, 255) = (113, 49, 177, 255), one level lower in three
channels. So a group without a clip must not be passed through, and a
group with one must be where f = 255.

With group opacity 128 instead: pixel 0 has f = div255(255·128) = 128
and equals pixel 1 above, (157, 125, 189, 255); pixel 1 has
f = div255(128·128) = 64, the buffer scales to (16, 0, 32, 48), and
F = (178, 162, 194, 255) (div255(200·207) = 162).

## Worked example 9.8: nested clips

Background (255, 255, 255, 255), one pixel. Group 1: parent 0, opacity
255, clip coverage 128. Group 2: parent 1, opacity 200, clip coverage
128. Red (255, 0, 0, 255) in group 1, then blue (0, 0, 255, 255) in
group 2, both covering the pixel, opacity 255.

- f_1 = 128, f_2 = div255(128·200) = 100. Both groups are opened.
- Red onto group 1's buffer: (255, 0, 0, 255).
- Blue onto group 2's buffer: (0, 0, 255, 255); scaled by 100:
  (0, 0, 100, 100); onto group 1's: (155, 0, 100, 255).
- Close group 1: scaled by 128: (78, 0, 50, 128); onto white:
  (205, 127, 177, 255).

If group 1's clip coverage is 255 instead, group 1 is passed through:
red composites onto white directly, (255, 0, 0, 255). Group 2 has
opacity 255 in this variant and clip coverage 128, so f_2 = 128; blue
scales to (0, 0, 128, 128) and composites onto the root's buffer:
(127, 0, 128, 255).

## Other SPEC places to touch

- R46 list: "whether a clip raster is also used by an instance".
- Section 7 (damage): no change; add one informative sentence that a
  pixel's value still depends on the scene at that pixel only.
- R8: section 6 still needs only values ≤ 65025 + 255.

## To add when this is applied (from Josh's question, 2026-12-13)

A non-normative note under R48: a clip acts on a pixel through one
number, its coverage c, and a pixel's content through its own coverage
a, so the result is a·c/255 whatever the geometry inside the pixel. The
true area of the intersection lies anywhere from max(0, a + c − 255) to
min(a, c), so the result can be off by up to a quarter of a pixel's
coverage, only at pixels that both an edge of the clip and an edge of
the content cross. Two cases to name: content on the far side of the
clip's edge leaks (a = c = 128, true 0, result 64); content whose edge
coincides with the clip's edge is eroded (a = c = 128, true 128, result
64). The second is the common one in a UI (a background the same
rounded shape as its window's clip), and the note says how to avoid it:
content inside a clipped group should extend past the clip's edge (a
plain rectangle), so the clip alone supplies the edge. Rectangle clips
on whole pixels are exact (R48's equivalence). Add a worked pixel for
each case to example 9.7 or a new 9.9.
