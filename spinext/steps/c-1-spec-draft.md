# Draft: SPEC.md amendment for path clips (design/005)

This is the text for step c-1, reworked for D-11 (C′): every group whose
factor is 255 is passed through, clipped or not. Numbers come from the
SPEC's own integer formulas (R4, R39), computed by hand and a throwaway
script; the extended prototype must reproduce every one before the text
is committed, and a number it disagrees with stops the step.

## Decisions the text fixes (design/005 as amended, D-11)

- Factor: f_g = div255(c_g · o_g), the same form as R38's s, with
  c_g = 255 at every pixel for a group without a clip (so f_g = o_g).
- f_g = 255 exactly when c_g = 255 and o_g = 255 (checked for all
  65536 pairs).
- A group is passed through at a pixel where f_g = 255, whether or not
  it has a clip. A group without a clip is therefore passed through
  everywhere when o_g = 255, and nowhere otherwise. This changes the
  SPEC for frames without clips: such a group used to be isolated.
- f_g = 0 needs no separate procedure: the buffer scales to
  (0, 0, 0, 0), and compositing that changes nothing.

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

For a group without a clip, c_g = 255 and so f_g = o_g at every pixel.
f_g = 255 exactly when c_g = 255 and o_g = 255. A group is *passed
through* at a pixel where f_g = 255, whether or not it has a clip. So a
group without a clip is passed through at every pixel when o_g = 255,
and at none otherwise.

Note (not a rule). A clip acts on a pixel through one number, c_g, and
an instance through its own coverage a, so the two combine as their
product whatever the geometry inside the pixel. The true area of the
intersection can be anywhere from max(0, a + c_g − 255) to min(a, c_g),
so the result can be off by up to a quarter of a pixel's coverage, only
at pixels that both an edge of the clip and an edge of the content
cross (example 9.9). Content whose edge coincides with the clip's edge
is eroded there; content inside a clipped group should extend past the
clip's edge, so that the clip alone supplies the edge. A clip whose
coverage is 0 or 255 everywhere has no such pixel (P5).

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
everything in it leave the pixel unchanged: t' is (0, 0, 0, 0).

Any sentence elsewhere in the SPEC that says every group is isolated,
or that a group of opacity 255 has a buffer, is to be found by the
builder and reported, not rewritten.

## R41, add to the exact examples

- Skipping a group with a clip, and every instance and group inside
  it, in a tile where its clip coverage is 0 at every pixel: f_g = 0
  there (R48).
- In a tile where a group's factor is 255 at every pixel (a group of
  opacity 255 with no clip, or with clip coverage 255 throughout the
  tile): compositing its contents directly, with no buffer.
- Lowering a clip whose raster has coverage 0 or 255 at every pixel
  (for example a rectangle on whole-pixel boundaries) to clip
  rectangles, as P5 states.
- Removing a group of opacity 255 that has no clip, as P6 states.

And to the "must not" list: isolating a group at a pixel where its
factor is 255 (example 9.7 shows a byte that changes).

## New property P5 (section 6, after R41)

**P5 (rectangular clips agree).** Let group g have a clip whose
coverage is 255 at every pixel of a whole-pixel rectangle Q and 0 at
every other surface pixel. Then F is the same as for the frame in which
g has no clip and every instance whose chain contains g has its clip
rectangle intersected with Q. Reason: inside Q, f_g = o_g in both
frames. Outside Q the clipped frame has f_g = 0, and in the other frame
every such instance has coverage 0 (R37), so the group's buffer, or the
level it is passed through to, receives nothing from them.

**P6 (an opaque group is no group).** Let group g have opacity 255 and
no clip. Then F is the same as for the frame in which g is removed and
its instances and subgroups belong to p(g). Reason: g is passed through
at every pixel (R48), which is R40 run on that frame. The frame stays
valid: every chain that contained g is one shorter, and each remaining
group's instances stay consecutive (R15).

## R47, add item 11

11. R48, R40, P5 and P6: frames with clipped groups byte-identical to
    `cpu`; a whole-pixel rectangular clip against the frame P5 names; a
    group of opacity 255 without a clip against the frame P6 names,
    nested inside an isolated group and around one; and items 9 and 10
    on such frames.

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

Isolating group 1 at pixel 0 would give a different byte: its buffer
(64, 0, 128, 192) composites onto the background as (64 + 49, 49,
128 + 49, 255) = (113, 49, 177, 255), one level lower in three
channels. So a group must not be isolated where f = 255. The same
group with no clip is passed through at all three pixels, and F is
(114, 50, 178, 255) three times (P6).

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

## Worked example 9.9: coverage at a clip's edge

One pixel, background (255, 255, 255, 255). Group 1: parent 0, opacity
255, clip coverage 128. One instance in it, red (255, 0, 0, 255),
opacity 255, coverage 128 at the pixel.

- f_1 = 128, so group 1 is opened. The instance has s = div255(128·255)
  = 128 and composites onto (0, 0, 0, 0) as (128, 0, 0, 128).
- Close: scaled by 128, (64, 0, 0, 64); onto white (255 − 64 = 191):
  (255, 191, 191, 255).

The pixel shows red at 64 of 255, a quarter, wherever in the pixel the
clip's half and the instance's half lie. If they are the same half, the
true overlap is a half (128): the edge is eroded. If they are opposite
halves, the true overlap is nothing: red leaks. If the instance covers
the whole pixel (coverage 255), the buffer is (255, 0, 0, 255), scaled
to (128, 0, 0, 128), and F = (255, 127, 127, 255): exactly the clip's
half.
